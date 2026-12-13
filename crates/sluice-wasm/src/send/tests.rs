//! A tab's send against the native build, on the host: the manifest a tab builds is the native
//! builder's byte for byte, and a native receive fetches what a tab serves and writes the same
//! bytes. The tab's side is the code the page runs, with direct addresses on loopback in place of
//! a relay, which only a tab in a browser needs.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use iroh::{Endpoint, RelayMode, endpoint::presets};
use sluice_core::{
    engine::{Congestion, ReceiveOptions, receive},
    manifest::{Build, FromDisk, Kind, Limits, Manifest},
};
use tempfile::TempDir;

use super::{
    content::{self, Content},
    serve::{Phase, PostQuantum},
    start,
    tree::{self, Listed},
};
use crate::{Bad, pq};

/// Bytes of no pattern a wrong offset would pass for.
pub(crate) fn bytes(len: usize, seed: u8) -> Vec<u8> {
    let mut state = u32::from(seed).wrapping_mul(2_654_435_761) | 1;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect()
}

/// A tree with every kind of place: packed files, a blob over the threshold, an empty file, a
/// nested folder, two files with one content, and a file beside the folder.
pub(crate) fn tree(dir: &Path) -> Vec<PathBuf> {
    let top = dir.join("photos");
    fs::create_dir_all(top.join("2026").join("june")).unwrap();
    fs::write(top.join("a.txt"), b"hello").unwrap();
    fs::write(top.join("same.txt"), b"hello").unwrap();
    fs::write(top.join("2026").join("big.bin"), bytes(3 << 20, 1)).unwrap();
    fs::write(top.join("2026").join("empty"), b"").unwrap();
    fs::write(
        top.join("2026").join("june").join("c.bin"),
        bytes(70_000, 2),
    )
    .unwrap();
    fs::write(dir.join("notes.md"), bytes(900, 3)).unwrap();
    vec![top, dir.join("notes.md")]
}

/// What a page would hand the tab for the same tree, with the times and modes the native builder
/// read, since the test is of the bytes and not of what a browser can read.
fn listing(native: &Manifest) -> Vec<Listed> {
    native
        .entries()
        .iter()
        .filter(|entry| entry.kind == Kind::File)
        .map(|entry| Listed {
            path: entry.path.as_str().to_string(),
            size: entry.size,
            mtime_ms: entry.mtime_ms,
            mode: entry.mode,
        })
        .collect()
}

/// The tab's import of `listing`, reading each file from under `dir`.
async fn import(dir: &Path, listing: &[Listed], native: &Manifest) -> Content {
    let folder = |path: &str, _: u64| {
        let entry = native
            .entries()
            .iter()
            .find(|entry| entry.path.as_str() == path)
            .expect("the native manifest has the folder");
        (entry.mtime_ms, entry.mode)
    };
    let plan = tree::plan(listing, folder).unwrap();
    content::import(
        &plan,
        |index, offset, len| {
            let file = dir.join(&listing[index].path);
            async move {
                let all = fs::read(file).map_err(|e| Bad(e.to_string()))?;
                Ok(all[offset as usize..(offset + len) as usize].to_vec())
            }
        },
        |_| {},
    )
    .await
    .unwrap()
}

fn native(paths: &[PathBuf]) -> Manifest {
    let Build::Ready(built) = Manifest::build_paths(paths).unwrap() else {
        panic!("nothing in the tree is refused");
    };
    built.manifest
}

/// The manifest, the packs and the hash sequence a tab builds are the native builder's, byte for
/// byte, for a tree that has every kind of place.
#[tokio::test]
async fn a_tabs_manifest_is_the_native_one_byte_for_byte() {
    let dir = TempDir::new().unwrap();
    let paths = tree(dir.path());
    let native = native(&paths);
    let content = import(dir.path(), &listing(&native), &native).await;

    let manifest_root = content.roots[1].0;
    let manifest = content
        .store
        .blobs()
        .get_bytes(manifest_root)
        .await
        .unwrap();
    assert_eq!(manifest.as_ref(), native.encode().as_slice());
    assert_eq!(*content.sequence.as_bytes(), native.sequence_root());
    let decoded = Manifest::decode(&manifest, Limits::default()).unwrap();
    assert_eq!(decoded, native);
    // The sequence and every blob it names are served, each once, but for the empty file's, which
    // no receiver asks for.
    let empty = *iroh_blobs::Hash::new(b"").as_bytes();
    let mut named = native.hash_sequence();
    named.retain(|root| *root != empty);
    assert_eq!(content.roots.len(), named.len() + 1);
    let size: u64 = native.entries().iter().map(|entry| entry.size).sum();
    assert_eq!(content.size, size);
}

/// The tab's endpoint as the page binds it, on loopback with no relay, and its hook.
async fn tab_endpoint() -> (Endpoint, PostQuantum) {
    let hook = PostQuantum::default();
    let endpoint = Endpoint::builder(presets::Empty)
        .crypto_provider(pq::provider())
        .relay_mode(RelayMode::Disabled)
        .hooks(hook.clone())
        .bind()
        .await
        .unwrap();
    (endpoint, hook)
}

fn options(out: &Path) -> ReceiveOptions {
    ReceiveOptions {
        out: out.to_path_buf(),
        force: false,
        no_times: false,
        links: false,
        allow_hidden: false,
        limits: Limits::default(),
        free_bytes: None,
        max_size: None,
        congestion: Congestion::Cubic,
        rate: None,
        write_limit: None,
        max_network_failures: 3,
        include: None,
        receipt: None,
        delta_from: None,
        delta_wait: None,
        mirrors: Vec::new(),
    }
}

/// Sends `paths` from a tab and receives the ticket with the native receive into a new folder,
/// then waits for the tab to say it is done.
async fn send_and_receive(dir: &Path, paths: &[PathBuf]) -> TempDir {
    let native = native(paths);
    let content = import(dir, &listing(&native), &native).await;
    let (endpoint, hook) = tab_endpoint().await;
    assert_eq!(hook.agreed(), None);
    let (serving, ticket) = start(endpoint.clone(), &content, None).unwrap();
    let mut status = serving.status();
    assert_eq!(status.borrow().phase, Phase::Waiting);

    let out = TempDir::new().unwrap();
    let events = tokio::sync::mpsc::unbounded_channel().0;
    let received = receive(&ticket, &options(out.path()), &events)
        .await
        .unwrap();
    assert_eq!(received.bytes, content.size);

    tokio::time::timeout(
        Duration::from_secs(45),
        status.wait_for(|status| status.phase == Phase::Done),
    )
    .await
    .expect("the tab is done after one receive")
    .unwrap();
    let last = *status.borrow();
    assert_eq!(last.sent, last.total);
    assert_eq!(last.receivers, 1);
    assert_eq!(hook.agreed(), Some(pq::HYBRID_NAME));
    serving.close().await;
    endpoint.close().await;
    out
}

/// Every file under `from` has the same bytes under `to`.
pub(crate) fn same_tree(from: &Path, to: &Path) {
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let there = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            assert!(there.is_dir(), "{}", there.display());
            same_tree(&entry.path(), &there);
        } else {
            assert_eq!(
                fs::read(entry.path()).unwrap(),
                fs::read(&there).unwrap(),
                "{}",
                there.display()
            );
        }
    }
}

/// A native receive takes a tab's ticket for one file and writes its bytes.
#[tokio::test]
async fn a_native_receive_takes_a_tabs_file() {
    let dir = TempDir::new().unwrap();
    let file = dir.path().join("report.pdf");
    fs::write(&file, bytes(2 << 20, 9)).unwrap();
    let out = send_and_receive(dir.path(), std::slice::from_ref(&file)).await;
    assert_eq!(
        fs::read(out.path().join("report.pdf")).unwrap(),
        fs::read(&file).unwrap()
    );
}

/// A native receive takes a tab's ticket for a folder tree and writes every file's bytes.
#[tokio::test]
async fn a_native_receive_takes_a_tabs_folder() {
    let dir = TempDir::new().unwrap();
    let paths = tree(dir.path());
    let out = send_and_receive(dir.path(), &paths).await;
    same_tree(dir.path(), out.path());
}

/// A send over 1 GiB is refused before a byte is read.
#[tokio::test]
async fn a_send_over_a_gibibyte_is_refused() {
    let listing = [Listed {
        path: "big.iso".to_string(),
        size: content::MAX_BYTES + 1,
        mtime_ms: 0,
        mode: 0o644,
    }];
    let plan = tree::plan(&listing, |_, newest| (newest, 0o755)).unwrap();
    let refused = content::import(
        &plan,
        |_, _, _| async { Err(Bad("nothing is read".to_string())) },
        |_| {},
    )
    .await
    .err()
    .unwrap();
    assert!(refused.0.contains("1 GiB"), "{refused}");
}
