//! Receiving a file or a folder in a tab: the hash sequence and the manifest first, every rule of
//! `SPEC.md` section 8 applied by `sluice-manifest`, the person asked, and then each file fetched
//! a window at a time and handed to the page's writer once the window is verified (ADR 0040
//! point 4). Packed small files are split back into their own writers as the pack arrives.
//!
//! The page decides where the bytes go: a `FileSystemWritableFileStream`, a service worker's
//! stream, or memory. The module holds one window of 8 MiB at most, of a file or of a pack.

use std::collections::{BTreeSet, HashMap};

use iroh::{Endpoint, EndpointAddr, EndpointId, address_lookup::MemoryLookup, endpoint::presets};
use iroh_blobs::{
    Hash,
    api::proto::BlobStatus,
    protocol::{ChunkRanges, ChunkRangesExt},
    store::mem::MemStore,
};
use js_sys::{Function, Object, Promise, Reflect, Uint8Array};
use sluice_manifest::{Kind, Limits, Loc, Manifest, pack::Unpacker, parse_sequence};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

use crate::fetch::{WINDOW, download, fetch_window};
use crate::{Bad, RELAY_WAIT, hash, pq, relay, relay_only, sender_id};

/// The message of a receive the person or the page stopped. The JS error carries the name
/// `AbortError` as well, so a page tells it from a failure without reading the text.
const CANCELLED: &str = "the receive was cancelled";

/// What a receive offers, shown to the person before any file's bytes are fetched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Summary {
    /// Each file, in manifest order: its path, checked by the path rules, and its size.
    pub files: Vec<(String, u64)>,
    /// The sum of their sizes.
    pub bytes: u64,
}

/// Where a receive's files go, and how it reports. The page's functions on the target, a map in
/// memory in a test.
pub(crate) trait Sink {
    /// One open file.
    type File;
    /// Whether to go on, once the manifest is checked and before any file's bytes are fetched.
    async fn start(&mut self, summary: &Summary) -> Result<bool, Bad>;
    /// Opens the file at `path`, of `size` bytes.
    async fn open(&mut self, path: &str, size: u64) -> Result<Self::File, Bad>;
    /// Writes verified bytes at `offset` of the file.
    async fn write(&mut self, file: &Self::File, bytes: Vec<u8>, offset: u64) -> Result<(), Bad>;
    /// Closes a file whose last byte was written.
    async fn close(&mut self, file: Self::File) -> Result<(), Bad>;
    /// The bytes written so far, of `total`, and the file they were written to.
    fn progress(&mut self, done: u64, total: u64, file: &str);
    /// Whether the receive is to stop before its next window.
    fn cancelled(&self) -> bool;
}

/// What a receive wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Received {
    pub files: u64,
    pub bytes: u64,
}

/// Receives the transfer whose hash sequence is `root`, of `size` bytes of files, from `sender`
/// through `endpoint`, into `sink`.
pub(crate) async fn receive_into<S: Sink>(
    endpoint: &Endpoint,
    sender: EndpointId,
    root: Hash,
    size: u64,
    sink: &mut S,
) -> Result<Received, Bad> {
    let limits = Limits::default();
    let sequence = whole(endpoint, sender, root, limits).await?;
    let roots = parse_sequence(&sequence, limits).map_err(|e| Bad(e.to_string()))?;
    let manifest = whole(endpoint, sender, Hash::from_bytes(roots[0]), limits).await?;
    let manifest = Manifest::decode(&manifest, limits).map_err(|e| Bad(e.to_string()))?;
    // Before the first content request: no root missing, extra, repeated or moved.
    if manifest.hash_sequence() != roots {
        return Err(Bad(
            "the ticket's hash sequence is not the one its manifest yields".to_string(),
        ));
    }
    if pq::Probe::tab().agreed() != Some(pq::HYBRID_NAME) {
        return Err(Bad(
            "the connection was not post-quantum, so its content was not used".to_string(),
        ));
    }
    let entries = manifest.entries();
    let files: Vec<(String, u64)> = entries
        .iter()
        .filter(|entry| entry.kind == Kind::File)
        .map(|entry| (entry.path.as_str().to_string(), entry.size))
        .collect();
    let total = files
        .iter()
        .try_fold(0u64, |sum, (_, size)| sum.checked_add(*size));
    if total != Some(size) {
        return Err(Bad(format!(
            "the manifest's files are not the {size} bytes the ticket names"
        )));
    }
    let summary = Summary { files, bytes: size };
    if !sink.start(&summary).await? {
        return Err(Bad(CANCELLED.to_string()));
    }

    let mut done = 0u64;
    let mut packs = BTreeSet::new();
    for entry in entries {
        if entry.kind != Kind::File {
            continue;
        }
        let path = entry.path.as_str();
        match entry.loc {
            Loc::Blob { root } => {
                let file = sink.open(path, entry.size).await?;
                let mut offset = 0;
                while offset < entry.size {
                    stop_if_cancelled(sink)?;
                    let end = offset.saturating_add(WINDOW).min(entry.size);
                    let bytes = fetch_window(
                        endpoint,
                        sender,
                        Hash::from_bytes(root),
                        entry.size,
                        offset..end,
                    )
                    .await?;
                    sink.write(&file, bytes, offset).await?;
                    done += end - offset;
                    sink.progress(done, size, path);
                    offset = end;
                }
                sink.close(file).await?;
            }
            Loc::Packed { pack_index, .. } => {
                if packs.insert(pack_index) {
                    unpack(
                        endpoint, sender, &manifest, pack_index, sink, &mut done, size,
                    )
                    .await?;
                }
            }
            Loc::None => {}
        }
    }
    Ok(Received {
        files: summary.files.len() as u64,
        bytes: size,
    })
}

/// Fetches pack `pack_index` a window at a time and hands each file's bytes to its own writer.
async fn unpack<S: Sink>(
    endpoint: &Endpoint,
    sender: EndpointId,
    manifest: &Manifest,
    pack_index: u32,
    sink: &mut S,
    done: &mut u64,
    total: u64,
) -> Result<(), Bad> {
    let pack = manifest.packs()[pack_index as usize];
    let root = Hash::from_bytes(pack.root);
    let mut unpacker = Unpacker::new(manifest, pack_index).map_err(|e| Bad(e.to_string()))?;
    let mut open: HashMap<usize, (S::File, u64)> = HashMap::new();
    let mut offset = 0;
    while offset < pack.size {
        stop_if_cancelled(sink)?;
        let end = offset.saturating_add(WINDOW).min(pack.size);
        let bytes = fetch_window(endpoint, sender, root, pack.size, offset..end).await?;
        let runs = unpacker.feed(&bytes).map_err(|e| Bad(e.to_string()))?;
        for run in runs {
            let entry = &manifest.entries()[run.entry];
            let path = entry.path.as_str();
            if let std::collections::hash_map::Entry::Vacant(slot) = open.entry(run.entry) {
                slot.insert((sink.open(path, entry.size).await?, 0));
            }
            let len = (run.bytes.end - run.bytes.start) as u64;
            if len > 0 {
                let (file, written) = &open[&run.entry];
                let at = *written;
                sink.write(file, bytes[run.bytes.clone()].to_vec(), at)
                    .await?;
                if let Some((_, written)) = open.get_mut(&run.entry) {
                    *written += len;
                }
                *done += len;
                sink.progress(*done, total, path);
            }
            if run.ends
                && let Some((file, _)) = open.remove(&run.entry)
            {
                sink.close(file).await?;
            }
        }
        offset = end;
    }
    unpacker.finish().map_err(|e| Bad(e.to_string()))
}

fn stop_if_cancelled<S: Sink>(sink: &S) -> Result<(), Bad> {
    if sink.cancelled() {
        return Err(Bad(CANCELLED.to_string()));
    }
    Ok(())
}

/// A whole blob whose size is not known yet: its last chunk first, which proves the size, then the
/// size checked against the manifest limit before any more is fetched.
async fn whole(
    endpoint: &Endpoint,
    sender: EndpointId,
    hash: Hash,
    limits: Limits,
) -> Result<Vec<u8>, Bad> {
    let store = MemStore::new();
    download(endpoint, sender, hash, &store, ChunkRanges::last_chunk()).await?;
    let size = match store.blobs().status(hash).await {
        Ok(BlobStatus::Complete { size }) | Ok(BlobStatus::Partial { size: Some(size) }) => size,
        _ => {
            return Err(Bad(
                "the sender did not prove the content's size".to_string()
            ));
        }
    };
    limits.check_bytes(size).map_err(|e| Bad(e.to_string()))?;
    if size == 0 {
        return Err(Bad("the sender's blob is empty".to_string()));
    }
    fetch_window(endpoint, sender, hash, size, 0..size).await
}

/// Receives a ticket for a file or a folder into the page's writers, and resolves to
/// `{ files, bytes, keyExchange }`.
///
/// `relayUrl` is the relay to reach the sender through, or `null` for the ticket's own. `onStart`
/// is called with `{ files, bytesTotal, entries: [{ path, size }] }` once the manifest has passed
/// every rule of `SPEC.md` section 8, before any file's bytes are fetched; the receive goes on only
/// when it returns `true` or a promise of `true`. Every `path` is relative, uses `/`, and passed
/// the path rules, so a page can use it under a folder of its own. `openFile({ path, size })`
/// returns a promise of a writer `{ write(bytes, offset), close() }`; `write` and `close` may
/// return promises, which are awaited. A file's bytes reach `write` only once they are verified
/// against the ticket. `onProgress` is called with `{ bytesDone, bytesTotal, file }`. `signal`, an
/// optional `AbortSignal`, stops the receive before its next window.
///
/// # Errors
///
/// A JS `Error` with a sentence a page can show: a ticket the rules refuse, one that is not for a
/// file or a folder, a ticket with no relay and no `relayUrl`, a relay that does not answer, a
/// manifest a rule refuses, content that does not verify, a writer that fails, and a connection
/// that was not post-quantum. A receive that `onStart` declined or `signal` aborted is an `Error`
/// named `AbortError`. No message quotes the ticket.
#[wasm_bindgen]
pub async fn receive(
    #[wasm_bindgen(js_name = "ticketText")] ticket_text: String,
    #[wasm_bindgen(js_name = "relayUrl")] relay_url: Option<String>,
    #[wasm_bindgen(
        js_name = "onStart",
        unchecked_param_type = "(summary: { files: number, bytesTotal: number, entries: Array<{ path: string, size: number }> }) => Promise<boolean> | boolean"
    )]
    on_start: Function,
    #[wasm_bindgen(
        js_name = "openFile",
        unchecked_param_type = "(entry: { path: string, size: number }) => Promise<{ write(bytes: Uint8Array, offset: number): Promise<void> | void, close(): Promise<void> | void }>"
    )]
    open_file: Function,
    #[wasm_bindgen(
        js_name = "onProgress",
        unchecked_param_type = "(event: { bytesDone: number, bytesTotal: number, file: string }) => void"
    )]
    on_progress: Function,
    #[wasm_bindgen(unchecked_param_type = "AbortSignal | undefined")] signal: JsValue,
) -> Result<JsValue, JsValue> {
    let parts = crate::ticket::parts(&ticket_text).map_err(error)?;
    if parts.layout != "collection" {
        return Err(error(Bad(
            "this ticket is for a stream of bytes, not a file or a folder".to_string(),
        )));
    }
    let relay_text = relay_url.or(parts.relay).ok_or_else(|| {
        error(Bad(
            "the ticket names no relay, and a tab reaches a sender only through one".to_string(),
        ))
    })?;
    let url = relay(&relay_text).map_err(error)?;
    let sender = sender_id(&parts.sender).map_err(error)?;
    let root = hash(&parts.root).map_err(error)?;
    let lookup = MemoryLookup::new();
    lookup.add_endpoint_info(EndpointAddr::new(sender).with_relay_url(url.clone()));
    let endpoint = Endpoint::builder(presets::Minimal)
        .crypto_provider(pq::provider())
        .relay_mode(relay_only(url))
        .address_lookup(lookup)
        .bind()
        .await
        .map_err(|e| error(Bad(format!("cannot open an endpoint: {e}"))))?;
    let mut sink = PageSink {
        on_start,
        open_file,
        on_progress,
        signal,
    };
    let outcome = match n0_future::time::timeout(RELAY_WAIT, endpoint.online()).await {
        Ok(()) => receive_into(&endpoint, sender, root, parts.size, &mut sink).await,
        Err(_) => Err(Bad(format!(
            "the relay did not answer in {} s",
            RELAY_WAIT.as_secs()
        ))),
    };
    endpoint.close().await;
    let received = outcome.map_err(error)?;
    let result = Object::new();
    set(&result, "files", JsValue::from_f64(received.files as f64));
    set(&result, "bytes", JsValue::from_f64(received.bytes as f64));
    set(
        &result,
        "keyExchange",
        pq::Probe::tab().agreed().unwrap_or_default().into(),
    );
    Ok(result.into())
}

/// The page's functions, as a [`Sink`].
struct PageSink {
    on_start: Function,
    open_file: Function,
    on_progress: Function,
    signal: JsValue,
}

impl Sink for PageSink {
    type File = JsValue;

    async fn start(&mut self, summary: &Summary) -> Result<bool, Bad> {
        let list = js_sys::Array::new();
        for (path, size) in &summary.files {
            list.push(&entry(path, *size));
        }
        let object = Object::new();
        set(
            &object,
            "files",
            JsValue::from_f64(summary.files.len() as f64),
        );
        set(
            &object,
            "bytesTotal",
            JsValue::from_f64(summary.bytes as f64),
        );
        set(&object, "entries", list.into());
        let answer = settle(self.on_start.call1(&JsValue::NULL, &object))
            .await
            .map_err(|e| Bad(format!("the page's onStart failed: {e:?}")))?;
        Ok(answer.as_bool() == Some(true))
    }

    async fn open(&mut self, path: &str, size: u64) -> Result<JsValue, Bad> {
        settle(self.open_file.call1(&JsValue::NULL, &entry(path, size)))
            .await
            .map_err(|e| Bad(format!("the page could not open a file: {e:?}")))
    }

    async fn write(&mut self, file: &JsValue, bytes: Vec<u8>, offset: u64) -> Result<(), Bad> {
        let chunk = Uint8Array::from(bytes.as_slice());
        let returned = method(file, "write")
            .and_then(|write| write.call2(file, &chunk, &JsValue::from_f64(offset as f64)));
        settle(returned)
            .await
            .map(|_| ())
            .map_err(|e| Bad(format!("the page's writer failed: {e:?}")))
    }

    async fn close(&mut self, file: JsValue) -> Result<(), Bad> {
        let returned = method(&file, "close").and_then(|close| close.call0(&file));
        settle(returned)
            .await
            .map(|_| ())
            .map_err(|e| Bad(format!("the page's writer failed to close: {e:?}")))
    }

    fn progress(&mut self, done: u64, total: u64, file: &str) {
        let event = Object::new();
        set(&event, "bytesDone", JsValue::from_f64(done as f64));
        set(&event, "bytesTotal", JsValue::from_f64(total as f64));
        set(&event, "file", file.into());
        let _ = self.on_progress.call1(&JsValue::NULL, &event);
    }

    fn cancelled(&self) -> bool {
        !self.signal.is_undefined()
            && !self.signal.is_null()
            && Reflect::get(&self.signal, &"aborted".into())
                .ok()
                .and_then(|aborted| aborted.as_bool())
                == Some(true)
    }
}

/// A value a page's function returned, awaited when it is a promise.
async fn settle(returned: Result<JsValue, JsValue>) -> Result<JsValue, JsValue> {
    let value = returned?;
    match value.dyn_into::<Promise>() {
        Ok(promise) => JsFuture::from(promise).await,
        Err(value) => Ok(value),
    }
}

fn method(object: &JsValue, name: &str) -> Result<Function, JsValue> {
    Reflect::get(object, &name.into())?.dyn_into::<Function>()
}

fn entry(path: &str, size: u64) -> JsValue {
    let object = Object::new();
    set(&object, "path", path.into());
    set(&object, "size", JsValue::from_f64(size as f64));
    object.into()
}

fn set(object: &Object, key: &str, value: JsValue) {
    let _ = Reflect::set(object, &key.into(), &value);
}

/// A refusal as the JS `Error` a page catches; a cancel is named `AbortError`.
fn error(bad: Bad) -> JsValue {
    let error = js_sys::Error::new(&bad.0);
    if bad.0 == CANCELLED {
        error.set_name("AbortError");
    }
    error.into()
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
