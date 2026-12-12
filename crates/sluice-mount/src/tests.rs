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

#[test]
fn a_name_in_another_case_finds_the_entry_and_an_exact_name_wins() {
    let entries = [
        entry("Read.me", Kind::File, 1),
        entry("read.ME", Kind::File, 2),
        entry("Photos/a.jpg", Kind::File, 3),
    ];
    let tree = Tree::new(&entries);
    assert_eq!(
        tree.lookup_ignoring_case(ROOT, "photos").unwrap().kind,
        Kind::Dir
    );
    assert_eq!(tree.lookup(ROOT, "read.ME").unwrap().size, 2);
    assert!(tree.lookup_ignoring_case(ROOT, "READ.ME").is_some());
    assert!(tree.lookup_ignoring_case(ROOT, "missing").is_none());
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn macfuse_mounts_read_only_without_finder_metadata() {
    let options = crate::fuse::macos::options(std::path::Path::new("/Users/a/my, odd\\mount"));
    assert_eq!(
        options,
        [
            "ro",
            "fsname=sluice",
            "default_permissions",
            "volname=my_ odd_mount",
            "noappledouble",
            "noapplexattr"
        ]
    );
    let root = crate::fuse::macos::options(std::path::Path::new("/"));
    assert!(root.contains(&"volname=sluice".to_string()));
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn a_volume_name_keeps_only_safe_characters() {
    let options = crate::fuse::macos::options(std::path::Path::new("/tmp/Q4 report-v1.2_x=$y;é"));
    assert!(
        options.contains(&"volname=Q4 report-v1.2_x__y__".to_string()),
        "{options:?}"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn a_mac_without_macfuse_is_told_what_to_install() {
    let missing = crate::macfuse::not_installed(false);
    assert!(missing.contains("needs macFUSE"), "{missing}");
    assert!(missing.contains("brew install --cask macfuse"), "{missing}");
    let broken = crate::macfuse::not_installed(true);
    assert!(broken.contains("reinstall"), "{broken}");
}

#[cfg(target_os = "macos")]
#[test]
fn the_mount_call_is_found_wherever_macfuse_is_installed() {
    let installed = std::path::Path::new(crate::macfuse::LIBRARY.to_str().unwrap()).exists();
    match crate::macfuse::check() {
        Ok(()) => assert!(installed),
        Err(e) => {
            assert!(!installed, "macFUSE is installed but did not load: {e}");
            assert!(e.to_string().contains("macFUSE"), "{e}");
        }
    }
}

#[test]
fn names_that_differ_only_in_case_are_found_with_their_paths() {
    let clean = [
        entry("a/One.txt", Kind::File, 1),
        entry("b/one.txt", Kind::File, 1),
    ];
    assert_eq!(Tree::new(&clean).case_clash(), None);
    let clash = [
        entry("docs/Notes/a.txt", Kind::File, 1),
        entry("docs/notes/b.txt", Kind::File, 1),
    ];
    assert_eq!(
        Tree::new(&clash).case_clash(),
        Some(("docs/Notes".to_string(), "docs/notes".to_string()))
    );
}
