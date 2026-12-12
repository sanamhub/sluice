//! The bytes of a send, read in manifest order into the tab's memory store, which hashes them and
//! keeps the outboard a provider serves verified ranges from.
//!
//! The store is `iroh-blobs`' memory store, so a tab holds every byte it sends for as long as it
//! sends. A store that read each range from the page's `File` when a receiver asks would hold
//! none, and `iroh-blobs` has no such store: its read path is synchronous and a `File` is read
//! through a promise. [`MAX_BYTES`] keeps a send inside what a tab's memory can hold.

use std::future::Future;

use iroh_blobs::{Hash, store::mem::MemStore};

use sluice_manifest::pack::Place;

use super::tree::Plan;
use crate::Bad;

/// The most bytes a tab sends at once: 1 GiB. The module's memory is at most 4 GiB in every
/// browser, a phone's tab gets less, and the bytes are held whole while they are served. A larger
/// transfer is the desktop app's.
pub(crate) const MAX_BYTES: u64 = 1 << 30;

/// How many bytes of a file are read from the page at a time.
const CHUNK: u64 = 8 << 20;

/// What a send serves: the store, the root the ticket names and every blob below it.
pub(crate) struct Content {
    /// Every blob of the send, verified and with its outboard.
    pub store: MemStore,
    /// The hash sequence, which is the ticket's root.
    pub sequence: Hash,
    /// Every blob a receiver asks for, the sequence included, each once, with its size.
    pub roots: Vec<(Hash, u64)>,
    /// The sum of the files' sizes, which is the size the ticket names.
    pub size: u64,
}

/// Reads every file of `plan` through `read` and adds it to a new store, a pack at a time for the
/// small ones, then adds the manifest and the hash sequence. `read(index, offset, len)` returns
/// `len` bytes of the file `listing[index]` from `offset`. `progress` is told the bytes read so far
/// after each read.
///
/// # Errors
///
/// A send over [`MAX_BYTES`], a read that fails or returns another number of bytes than asked
/// (the file changed after it was picked), and a store that refuses the bytes.
pub(crate) async fn import<R, F>(
    plan: &Plan,
    mut read: R,
    mut progress: impl FnMut(u64),
) -> Result<Content, Bad>
where
    R: FnMut(usize, u64, u64) -> F,
    F: Future<Output = Result<Vec<u8>, Bad>>,
{
    let size = plan.size();
    if size > MAX_BYTES {
        return Err(Bad(format!(
            "a tab sends at most 1 GiB at once, and this is {size} bytes; the desktop app sends \
             any size"
        )));
    }
    let store = MemStore::new();
    let mut blob_roots: Vec<Option<[u8; 32]>> = vec![None; plan.entries.len()];
    let mut pack_roots: Vec<[u8; 32]> = Vec::with_capacity(plan.pack_sizes.len());
    let mut pack: Vec<u8> = Vec::new();
    let mut done = 0u64;
    for (at, entry) in plan.entries.iter().enumerate() {
        let Some((index, place)) = entry.file else {
            continue;
        };
        let mut bytes = match place {
            Place::Blob | Place::None => Vec::with_capacity(entry.size as usize),
            Place::Packed { pack_index, .. } => {
                if pack.is_empty() {
                    pack.reserve_exact(plan.pack_sizes[pack_index as usize] as usize);
                }
                std::mem::take(&mut pack)
            }
        };
        let start = bytes.len();
        let mut offset = 0u64;
        while offset < entry.size {
            let len = CHUNK.min(entry.size - offset);
            let chunk = read(index, offset, len).await?;
            if chunk.len() as u64 != len {
                return Err(Bad(
                    "a file changed after it was picked, so it was not sent".to_string(),
                ));
            }
            bytes.extend_from_slice(&chunk);
            offset += len;
            done += len;
            progress(done);
        }
        debug_assert_eq!(bytes.len() - start, entry.size as usize);
        match place {
            Place::Blob | Place::None => blob_roots[at] = Some(add(&store, bytes).await?),
            Place::Packed { pack_index, .. } => {
                if bytes.len() as u64 == plan.pack_sizes[pack_index as usize] {
                    pack_roots.push(add(&store, bytes).await?);
                } else {
                    pack = bytes;
                }
            }
        }
    }
    let manifest = plan.manifest(&blob_roots, &pack_roots)?;
    let manifest_bytes = manifest.encode();
    let manifest_len = manifest_bytes.len() as u64;
    let manifest_root = add(&store, manifest_bytes).await?;
    let sequence_bytes = manifest.sequence_bytes();
    let sequence_len = sequence_bytes.len() as u64;
    let sequence_root = add(&store, sequence_bytes).await?;

    // Every blob once: a file whose bytes are a pack's, or two files with one content, is one blob.
    // An empty file's blob is left out: a receiver has nothing to ask for, and a native one asks
    // for nothing, so a send that waited for it would never be done.
    let mut sizes: Vec<(Hash, u64)> =
        Vec::with_capacity(plan.entries.len() + plan.pack_sizes.len() + 2);
    let mut seen = std::collections::BTreeSet::new();
    let blobs = blob_roots
        .iter()
        .zip(&plan.entries)
        .filter_map(|(root, entry)| root.map(|root| (root, entry.size)));
    for (root, len) in [(sequence_root, sequence_len), (manifest_root, manifest_len)]
        .into_iter()
        .chain(
            pack_roots
                .iter()
                .copied()
                .zip(plan.pack_sizes.iter().copied()),
        )
        .chain(blobs)
    {
        if len > 0 && seen.insert(root) {
            sizes.push((Hash::from_bytes(root), len));
        }
    }
    Ok(Content {
        store,
        sequence: Hash::from_bytes(sequence_root),
        roots: sizes,
        size,
    })
}

/// Adds `bytes` to the store as one blob and returns its root, which is its BLAKE3 hash.
async fn add(store: &MemStore, bytes: Vec<u8>) -> Result<[u8; 32], Bad> {
    let tag = store
        .blobs()
        .add_bytes(bytes)
        .await
        .map_err(|e| Bad(format!("the tab could not hold the bytes: {e}")))?;
    Ok(*tag.hash.as_bytes())
}
