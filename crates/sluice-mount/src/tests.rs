//! The tree a mount builds from a manifest.

use sluice_core::manifest::{Entry, Kind, Loc, path::ManifestPath};

use crate::tree::{ROOT, Tree};

fn entry(path: &str, kind: Kind, size: u64) -> Entry {
    Entry {
        path: ManifestPath::parse(path).unwrap(),
        kind,
        size,
        mtime_ms: 1_000,
        mode: 0o644,
        loc: if kind == Kind::File && size > 0 {
            Loc::Blob { root: [7; 32] }
        } else {
            Loc::None
        },
        link_target: None,
    }
}

#[test]
fn every_path_is_reachable_and_implied_folders_are_made() {
    let entries = [
        entry("photos", Kind::Dir, 0),
        entry("photos/a.jpg", Kind::File, 10),
        entry("docs/notes/today.txt", Kind::File, 5),
    ];
    let tree = Tree::new(&entries);
    let photos = tree.lookup(ROOT, "photos").unwrap();
    assert_eq!(photos.kind, Kind::Dir);
    assert_eq!(photos.entry, Some(0));
    let a = tree.lookup(photos.ino, "a.jpg").unwrap();
    assert_eq!((a.size, a.entry, a.parent), (10, Some(1), photos.ino));
    let docs = tree.lookup(ROOT, "docs").unwrap();
    let notes = tree.lookup(docs.ino, "notes").unwrap();
    assert_eq!(notes.entry, None);
    assert_eq!(tree.lookup(notes.ino, "today.txt").unwrap().entry, Some(2));
    assert!(tree.lookup(ROOT, "missing").is_none());
    assert_eq!(tree.bytes(), 15);
    assert_eq!(tree.len(), 6);
}

#[test]
fn a_folder_listed_after_its_files_keeps_one_node() {
    let entries = [entry("a/b.txt", Kind::File, 1), entry("a", Kind::Dir, 0)];
    let tree = Tree::new(&entries);
    let a = tree.lookup(ROOT, "a").unwrap();
    assert_eq!(a.entry, Some(1));
    assert_eq!(a.children.len(), 1);
    assert_eq!(tree.len(), 3);
}
