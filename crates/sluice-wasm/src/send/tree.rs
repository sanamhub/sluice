//! The manifest of what a tab sends, `SPEC.md` sections 8 and 9, built from names and sizes and
//! not from a disk.
//!
//! The native builder walks a folder; a tab is handed files, each with the path the page read from
//! the drop, so the folders are the parents of those paths. The paths, the packing algorithm, the
//! bytes and the rules are `sluice-manifest`'s, the crate the native build uses, and
//! [`Manifest::new`] checks the result as a receiver would before anything is served.
//! `send/tests.rs` builds one tree both ways and compares the bytes.

use std::collections::{BTreeMap, HashMap};

use sluice_manifest::{
    Entry, Kind, Loc, Manifest, PackRef,
    pack::{Place, layout},
    path::{ManifestPath, fold_key},
};
use unicode_normalization::UnicodeNormalization;

use crate::Bad;

/// The entry limit a receiver applies by default (`SPEC.md` section 8, decoding rule 2). A sender
/// refuses a tree over it, because a receiver on the default would refuse the manifest.
const MAX_ENTRIES: usize = 1_000_000;
/// How many characters of a name a refusal quotes.
const QUOTED_CHARS: usize = 32;

/// One file the page hands the tab: its path in the transfer, its size, its modification time in
/// UTC milliseconds and its permission bits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Listed {
    /// Relative, with `/` between folders, as the page read it. It is written in NFC.
    pub path: String,
    /// Bytes.
    pub size: u64,
    /// UTC milliseconds, 0 for a time before 1970.
    pub mtime_ms: u64,
    /// Permission bits, at most `0o7777`.
    pub mode: u32,
}

/// One entry of the manifest, before the roots are known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Planned {
    /// The path, checked by the path rules.
    pub path: ManifestPath,
    /// Bytes, 0 for a folder.
    pub size: u64,
    /// UTC milliseconds.
    pub mtime_ms: u64,
    /// Permission bits.
    pub mode: u32,
    /// For a file, the index of its [`Listed`] and where its bytes go; `None` for a folder.
    pub file: Option<(usize, Place)>,
}

/// The entries in manifest order and the size of each pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    /// Sorted by path, byte by byte, each folder before what it holds.
    pub entries: Vec<Planned>,
    /// The size of each pack, in order of index.
    pub pack_sizes: Vec<u64>,
}

impl Plan {
    /// The sum of the sizes of every file, which is the size a ticket names.
    pub(crate) fn size(&self) -> u64 {
        self.entries
            .iter()
            .filter(|entry| entry.file.is_some())
            .map(|entry| entry.size)
            .sum()
    }

    /// The manifest, once every `Blob` file's root (by entry index) and every pack's root are
    /// known. It is checked by every rule a receiver applies.
    pub(crate) fn manifest(
        &self,
        blob_roots: &[Option<[u8; 32]>],
        pack_roots: &[[u8; 32]],
    ) -> Result<Manifest, Bad> {
        let entries = self
            .entries
            .iter()
            .zip(blob_roots)
            .map(|(entry, root)| Entry {
                path: entry.path.clone(),
                kind: if entry.file.is_some() {
                    Kind::File
                } else {
                    Kind::Dir
                },
                size: entry.size,
                mtime_ms: entry.mtime_ms,
                mode: entry.mode,
                loc: match entry.file {
                    Some((
                        _,
                        Place::Packed {
                            pack_index,
                            offset,
                            len,
                        },
                    )) => Loc::Packed {
                        pack_index,
                        offset,
                        len,
                    },
                    Some(_) => Loc::Blob {
                        root: root.unwrap_or_default(),
                    },
                    None => Loc::None,
                },
                link_target: None,
            })
            .collect();
        let packs = pack_roots
            .iter()
            .zip(&self.pack_sizes)
            .map(|(root, size)| PackRef {
                root: *root,
                size: *size,
            })
            .collect();
        Manifest::new(entries, packs).map_err(|e| Bad(format!("the manifest is not valid: {e}")))
    }
}

/// The plan of `listing`: every name checked, the folders above the files added, the entries
/// sorted and each file placed by the packing algorithm. `folder` gives a folder's modification
/// time and mode from its path and the newest modification time of the files below it.
///
/// # Errors
///
/// No file, a name a receiver would refuse, two files with one path after NFC, a path that is both
/// a file and a folder, two paths a disk that ignores case reads as one, and more entries than a
/// receiver accepts. A refusal quotes at most 32 characters of the name.
pub(crate) fn plan(
    listing: &[Listed],
    folder: impl Fn(&str, u64) -> (u64, u32),
) -> Result<Plan, Bad> {
    if listing.is_empty() {
        return Err(Bad("there is nothing to send".to_string()));
    }
    let mut files: BTreeMap<String, usize> = BTreeMap::new();
    for (index, item) in listing.iter().enumerate() {
        let path: String = item.path.nfc().collect();
        if let Err(e) = ManifestPath::parse(&path) {
            return Err(Bad(format!("this name cannot be sent: {e}")));
        }
        if item.mode > 0o7777 {
            return Err(Bad(format!("{} has a mode above 0o7777", quote(&path))));
        }
        if files.insert(path.clone(), index).is_some() {
            return Err(Bad(format!("{} is in the transfer twice", quote(&path))));
        }
    }
    let mut folders: BTreeMap<String, u64> = BTreeMap::new();
    for (path, &index) in &files {
        let mut at = 0;
        while let Some(slash) = path[at..].find('/') {
            let parent = &path[..at + slash];
            let newest = folders.entry(parent.to_string()).or_default();
            *newest = (*newest).max(listing[index].mtime_ms);
            at += slash + 1;
        }
    }
    if let Some(both) = folders.keys().find(|path| files.contains_key(*path)) {
        return Err(Bad(format!("{} is both a file and a folder", quote(both))));
    }
    if files.len() + folders.len() > MAX_ENTRIES {
        return Err(Bad(format!(
            "{} entries are more than the {MAX_ENTRIES} a receiver accepts",
            files.len() + folders.len()
        )));
    }
    // The manifest refuses a collision too, by its rule number; this names the two files, so the
    // person knows which one to rename.
    let mut keys: HashMap<String, &str> = HashMap::new();
    for path in files.keys().chain(folders.keys()) {
        if let Some(other) = keys.insert(fold_key(path), path) {
            return Err(Bad(format!(
                "{} and {} are one name on a disk that ignores case",
                quote(other),
                quote(path)
            )));
        }
    }

    // One sorted list of both kinds. `String` orders by bytes, which is the manifest's order, and a
    // folder sorts before every path below it because it is a prefix of them.
    let mut sorted: BTreeMap<&str, Option<usize>> = BTreeMap::new();
    sorted.extend(
        files
            .iter()
            .map(|(path, &index)| (path.as_str(), Some(index))),
    );
    sorted.extend(folders.keys().map(|path| (path.as_str(), None)));
    let sizes: Vec<Option<u64>> = sorted
        .values()
        .map(|file| file.map(|index| listing[index].size))
        .collect();
    let layout = layout(&sizes);

    let mut entries = Vec::with_capacity(sorted.len());
    for ((path, file), place) in sorted.into_iter().zip(layout.places) {
        // A folder is a prefix of a checked path, so it passes as well.
        let checked = ManifestPath::parse(path).map_err(|e| Bad(e.to_string()))?;
        entries.push(match file {
            Some(index) => {
                let item = &listing[index];
                Planned {
                    path: checked,
                    size: item.size,
                    mtime_ms: item.mtime_ms,
                    mode: item.mode,
                    file: Some((index, place)),
                }
            }
            None => {
                let (mtime_ms, mode) = folder(path, folders[path]);
                Planned {
                    path: checked,
                    size: 0,
                    mtime_ms,
                    mode,
                    file: None,
                }
            }
        });
    }
    Ok(Plan {
        entries,
        pack_sizes: layout.pack_sizes,
    })
}

/// A name in a refusal: the first 32 characters, with control characters escaped.
fn quote(path: &str) -> String {
    let shown: String = path.chars().take(QUOTED_CHARS).collect();
    let cut = path.chars().nth(QUOTED_CHARS).is_some();
    format!("{shown:?}{}", if cut { "..." } else { "" })
}

#[cfg(test)]
mod tests {
    use sluice_manifest::pack::Place;

    use super::{Listed, plan};

    fn file(path: &str, size: u64) -> Listed {
        Listed {
            path: path.to_string(),
            size,
            mtime_ms: 1_800_000_000_000,
            mode: 0o644,
        }
    }

    fn folder(_: &str, newest: u64) -> (u64, u32) {
        (newest, 0o755)
    }

    /// The folders above the files are added, sorted before what they hold, with the newest time
    /// below them, and the plan is a manifest a receiver accepts.
    #[test]
    fn the_folders_come_from_the_paths() {
        let mut listing = vec![file("photos/b.jpg", 5), file("photos/2026/a.jpg", 3)];
        listing[1].mtime_ms = 1_900_000_000_000;
        let plan = plan(&listing, folder).unwrap();
        let paths: Vec<_> = plan.entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(
            paths,
            ["photos", "photos/2026", "photos/2026/a.jpg", "photos/b.jpg"]
        );
        assert_eq!(plan.entries[0].mtime_ms, 1_900_000_000_000);
        assert_eq!(plan.entries[0].file, None);
        assert_eq!(plan.size(), 8);
        assert_eq!(plan.pack_sizes, [8]);
        assert_eq!(
            plan.entries[3].file,
            Some((
                0,
                Place::Packed {
                    pack_index: 0,
                    offset: 3,
                    len: 5
                }
            ))
        );
        let manifest = plan.manifest(&[None; 4], &[[1; 32]]).unwrap();
        assert_eq!(manifest.entries().len(), 4);
    }

    /// A name a receiver refuses is refused before anything is read, and so are the tree's own
    /// faults.
    #[test]
    fn a_tree_a_receiver_would_refuse_is_refused() {
        for bad in [
            vec![file("a:b", 1)],
            vec![file("con.txt", 1)],
            vec![file("../a", 1)],
            vec![file("Readme.md", 1), file("README.md", 1)],
            vec![file("a", 1), file("a/b", 1)],
            vec![file("e\u{301}", 1), file("\u{e9}", 1)],
            vec![],
        ] {
            assert!(plan(&bad, folder).is_err(), "{bad:?}");
        }
        let refused = plan(&[file("x/.sluice-partial-1", 1)], folder).unwrap_err();
        assert!(refused.0.contains("rule 9"), "{refused}");
    }

    /// A name in another normal form is written in NFC, as the native sender writes it.
    #[test]
    fn a_name_is_written_in_nfc() {
        let plan = plan(&[file("e\u{301}.txt", 1)], folder).unwrap();
        assert_eq!(plan.entries[0].path.as_str(), "\u{e9}.txt");
    }
}
