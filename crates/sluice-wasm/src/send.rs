//! Sending from a tab (ADR 0040): the files a page hands over become a manifest, packs and blobs
//! in the tab's memory, and the tab serves them through its relay to whoever holds the ticket,
//! once, as a native one-time send does.
//!
//! A single file is a manifest of one entry and a folder is a manifest of many, as on the native
//! side, so the ticket is a hash sequence either way and a native `sluice recv` and the website's
//! receive page read it the same way.

mod content;
mod delivery;
mod serve;
mod tree;

#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) mod tests;

use iroh::{Endpoint, RelayUrl, endpoint::presets};
use js_sys::{Array, Function, Object, Promise, Reflect, Uint8Array};
use sluice_ticket::{Body, Format, Ticket};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, future_to_promise, spawn_local};

use crate::{Bad, RELAY_WAIT, pq, relay, relay_only};
use content::Content;
use serve::{Phase, Serving, Status};
use tree::Listed;

/// The mode a tab writes for a file: it cannot read one, and this is what the native sender writes
/// for a writable file on Windows. A receiver keeps owner read and write whatever it says.
const FILE_MODE: u32 = 0o644;
/// The mode a tab writes for a folder, as the native sender does on Windows.
const FOLDER_MODE: u32 = 0o755;

/// A send that is serving, returned by [`send`]. The page shows [`SendSession::ticket`], waits on
/// [`SendSession::done`], and calls [`SendSession::close`] when it no longer wants to serve.
#[wasm_bindgen]
pub struct SendSession {
    ticket: String,
    serving: Serving,
    hook: serve::PostQuantum,
}

#[wasm_bindgen]
impl SendSession {
    /// The ticket, `sluice1...`, which a native `sluice recv` and the website's receive page
    /// accept. It is a secret: whoever holds it can take the files until the send is done.
    #[wasm_bindgen(getter)]
    pub fn ticket(&self) -> String {
        self.ticket.clone()
    }

    /// The key exchange a receiver's connection agreed on, `X25519MLKEM768`, or `undefined` before
    /// any receiver has connected. A connection on any other group is closed before it is served.
    #[wasm_bindgen(getter, js_name = "keyExchange")]
    pub fn key_exchange(&self) -> Option<String> {
        self.hook.agreed().map(str::to_string)
    }

    /// Resolves when one receiver has fetched every blob and closed, or 30 s after the last blob
    /// went out to a receiver that keeps its connection open. The send serves no more after that.
    /// Rejects when the send is closed first.
    #[wasm_bindgen(unchecked_return_type = "Promise<void>")]
    pub fn done(&self) -> Promise {
        let mut status = self.serving.status();
        future_to_promise(async move {
            status
                .wait_for(|status| status.phase == Phase::Done)
                .await
                .map_err(|_| {
                    error(Bad(
                        "the send was closed before a receiver had everything".to_string()
                    ))
                })?;
            Ok(JsValue::UNDEFINED)
        })
    }

    /// Stops serving and closes the tab's endpoint. A receiver in the middle of the transfer is cut
    /// off. Closing twice is not an error.
    #[wasm_bindgen(unchecked_return_type = "Promise<void>")]
    pub fn close(&self) -> Promise {
        let serving = self.serving.clone();
        future_to_promise(async move {
            serving.close().await;
            Ok(JsValue::UNDEFINED)
        })
    }
}

/// Sends `entries` through `relayUrl`: reads and hashes every file, builds the manifest and the
/// packs a native sender would, binds an endpoint on the relay, and resolves to the session once
/// the relay has answered and the ticket can be shown.
///
/// One entry whose path is the file's name is a single file. Several entries, or any path with a
/// `/` in it (a dropped folder's `webkitRelativePath`), are a folder tree: the folders are the
/// parents of the paths. `onProgress` is called with `{ phase, bytesDone, bytesTotal, receivers }`:
/// `hashing` while the files are read, `waiting` once the ticket is ready, `sending` once a
/// receiver has asked, and `done` once one has everything.
///
/// The bytes are held in the tab's memory while it serves them, so a send is at most 1 GiB.
///
/// # Errors
///
/// A JS `Error` with a sentence a page can show: a relay URL that is not one, an entry that is not
/// `{ path, file }`, a name a receiver would refuse (quoting at most 32 characters of it), a send
/// over 1 GiB, a file that cannot be read, an endpoint that cannot be bound, and a relay that does
/// not answer in 20 s. No message names the relay's host or a path on the sender's disk.
#[wasm_bindgen]
pub async fn send(
    #[wasm_bindgen(js_name = "relayUrl")] relay_url: String,
    #[wasm_bindgen(unchecked_param_type = "Array<{ path: string, file: File }>")] entries: Array,
    #[wasm_bindgen(
        js_name = "onProgress",
        unchecked_param_type = "(event: { phase: \"hashing\" | \"waiting\" | \"sending\" | \"done\", bytesDone: number, bytesTotal: number, receivers: number }) => void"
    )]
    on_progress: Function,
) -> Result<SendSession, JsValue> {
    let url = relay(&relay_url).map_err(error)?;
    let (listing, files) = read_entries(&entries).map_err(error)?;
    let plan = tree::plan(&listing, |_, newest| (newest, FOLDER_MODE)).map_err(error)?;
    let total = plan.size();
    report(&on_progress, "hashing", 0, total, 0);
    let content = content::import(
        &plan,
        |index, offset, len| read_slice(files[index].clone(), offset, len),
        |done| report(&on_progress, "hashing", done, total, 0),
    )
    .await
    .map_err(error)?;
    let hook = serve::PostQuantum::default();
    let endpoint = Endpoint::builder(presets::Minimal)
        .crypto_provider(pq::provider())
        .relay_mode(relay_only(url.clone()))
        .hooks(hook.clone())
        .bind()
        .await
        .map_err(|e| error(Bad(format!("cannot open an endpoint: {e}"))))?;
    if n0_future::time::timeout(RELAY_WAIT, endpoint.online())
        .await
        .is_err()
    {
        endpoint.close().await;
        return Err(error(Bad(format!(
            "the relay did not answer in {} s",
            RELAY_WAIT.as_secs()
        ))));
    }
    let (serving, ticket) = match start(endpoint.clone(), &content, Some(&url)) {
        Ok(started) => started,
        Err(bad) => {
            endpoint.close().await;
            return Err(error(bad));
        }
    };
    let mut status = serving.status();
    let first = *status.borrow_and_update();
    tell(&on_progress, first);
    spawn_local(async move {
        while status.changed().await.is_ok() {
            let now = *status.borrow_and_update();
            tell(&on_progress, now);
            if now.phase == Phase::Done {
                break;
            }
        }
    });
    Ok(SendSession {
        ticket,
        serving,
        hook,
    })
}

/// Serves `content` from `endpoint` and writes the ticket that names it: the endpoint's id, its
/// direct addresses (a tab has none) and `relay`.
fn start(
    endpoint: Endpoint,
    content: &Content,
    relay: Option<&RelayUrl>,
) -> Result<(Serving, String), Bad> {
    let addr = endpoint.addr();
    let ticket = Ticket::new(
        *addr.id.as_bytes(),
        addr.ip_addrs().copied().collect(),
        relay.map(RelayUrl::to_string),
        None,
        Body::Static {
            root: *content.sequence.as_bytes(),
            size: content.size,
            format: Format::HashSequence,
        },
    )
    .map_err(|e| Bad(format!("the ticket cannot be written: {e}")))?
    .encode();
    Ok((serve::serve(endpoint, content), ticket))
}

/// The listing of `entries` and the `File` behind each item, in the same order.
fn read_entries(entries: &Array) -> Result<(Vec<Listed>, Vec<JsValue>), Bad> {
    let bad = || Bad("each entry is { path, file } with a File".to_string());
    let mut listing = Vec::with_capacity(entries.length() as usize);
    let mut files = Vec::with_capacity(entries.length() as usize);
    for entry in entries.iter() {
        let path = Reflect::get(&entry, &"path".into())
            .ok()
            .and_then(|path| path.as_string())
            .ok_or_else(bad)?;
        let file = Reflect::get(&entry, &"file".into()).map_err(|_| bad())?;
        let number = |key: &str| {
            Reflect::get(&file, &key.into())
                .ok()
                .and_then(|value| value.as_f64())
                .filter(|value| value.is_finite() && *value >= 0.0)
        };
        let size = number("size").ok_or_else(bad)?;
        // A time before 1970 is written as 0, as the native sender writes it.
        let mtime_ms = number("lastModified").unwrap_or(0.0);
        listing.push(Listed {
            path,
            size: size as u64,
            mtime_ms: mtime_ms as u64,
            mode: FILE_MODE,
        });
        files.push(file);
    }
    Ok((listing, files))
}

/// `len` bytes of `file` from `offset`, through `File.slice` and `Blob.arrayBuffer`, so only that
/// range is read into memory at a time.
async fn read_slice(file: JsValue, offset: u64, len: u64) -> Result<Vec<u8>, Bad> {
    let unreadable =
        |_| Bad("a file could not be read; it may have been moved or changed".to_string());
    let slice: Function = Reflect::get(&file, &"slice".into())
        .and_then(JsCast::dyn_into)
        .map_err(unreadable)?;
    let part = slice
        .call2(
            &file,
            &JsValue::from_f64(offset as f64),
            &JsValue::from_f64((offset + len) as f64),
        )
        .map_err(unreadable)?;
    let read: Function = Reflect::get(&part, &"arrayBuffer".into())
        .and_then(JsCast::dyn_into)
        .map_err(unreadable)?;
    let promise: Promise = read
        .call0(&part)
        .and_then(JsCast::dyn_into)
        .map_err(unreadable)?;
    let buffer = JsFuture::from(promise).await.map_err(unreadable)?;
    Ok(Uint8Array::new(&buffer).to_vec())
}

/// Tells the page where a send is. A function that throws is not the send's concern.
fn tell(on_progress: &Function, status: Status) {
    let phase = match status.phase {
        Phase::Waiting => "waiting",
        Phase::Sending => "sending",
        Phase::Done => "done",
    };
    report(
        on_progress,
        phase,
        status.sent,
        status.total,
        status.receivers,
    );
}

fn report(on_progress: &Function, phase: &str, done: u64, total: u64, receivers: u32) {
    let event = Object::new();
    for (key, value) in [
        ("phase", JsValue::from_str(phase)),
        ("bytesDone", JsValue::from_f64(done as f64)),
        ("bytesTotal", JsValue::from_f64(total as f64)),
        ("receivers", JsValue::from_f64(f64::from(receivers))),
    ] {
        let _ = Reflect::set(&event, &key.into(), &value);
    }
    let _ = on_progress.call1(&JsValue::NULL, &event);
}

/// A refusal as the JS `Error` a page catches and shows.
fn error(bad: Bad) -> JsValue {
    js_sys::Error::new(&bad.0).into()
}
