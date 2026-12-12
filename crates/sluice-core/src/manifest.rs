//! Directory manifests: what a sender lists and what a receiver checks before it writes anything.
//!
//! The manifest, its bytes and its rules are `sluice-manifest`'s, re-exported here, so the browser
//! build reads and writes manifests with the same code. This module adds the walk of a folder into
//! one ([`FromDisk`]), which reads a disk and so stays in the native build.

mod build;

pub(crate) use build::mtime_ms_of;
pub use build::{Below, Build, Built, ConfinedArg, DiskPaths, Finding, FromDisk, Reason, Refusal};
pub use build::{EntryKind, FolderEntry, Listing, list_folder};
pub use sluice_manifest::{
    Entry, Kind, Limits, Loc, Manifest, PackRef, link, pack, parse_sequence, path,
};

/// The key two path spellings share when a file system may treat them as one name, which is the one
/// key path rule 9 defines and every question about the same name is answered by.
///
/// A receiver uses it wherever it has to look a path up in the manifest while the operating system
/// will look it up on disk: on a case-insensitive volume the disk finds `A` when asked for `a`, so a
/// check that looked for the exact text would see a plain folder where the operating system follows
/// a link.
pub(crate) fn folded_key(path: &str) -> String {
    path::fold_key(path)
}
