//! A fetch that writes as it goes (ADR 0040 point 4): the page passes a function that takes each
//! verified window and its offset, and the module never holds more than one window of the file.
//!
//! The page's function is where the bytes go: a `FileSystemWritableFileStream` in Chromium, a
//! service worker's stream in Firefox and Safari. It may return a promise, and the next window is
//! not asked for until that promise settles, so a slow disk slows the fetch instead of filling
//! memory.

use iroh::{Endpoint, EndpointAddr, address_lookup::MemoryLookup, endpoint::presets};
use iroh_blobs::Hash;
use js_sys::{Function, Promise, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

use crate::fetch::{WINDOW, fetch_windows};
use crate::{Bad, RELAY_WAIT, byte_count, hash, pq, relay, relay_only, sender_id, to_js};

/// Fetches the blob with `root` from `sender` through `relay_url`, as [`crate::fetch_blob`] does,
/// and calls `write(bytes, offset)` for each window of 8 MiB, in order, once every byte of it is
/// verified against `root`. A promise that `write` returns is awaited before the next window, and a
/// rejected one stops the fetch. Resolves to the number of bytes written.
///
/// # Errors
///
/// The same refusals as `fetch_blob`, a `write` that throws or rejects, and a connection that was
/// not post-quantum. A window the page has been given is never taken back: on an error the page
/// decides what to do with what it wrote.
#[wasm_bindgen]
pub async fn fetch_blob_to(
    relay_url: &str,
    sender: &str,
    root: &str,
    size: f64,
    write: Function,
) -> Result<f64, JsValue> {
    let url = relay(relay_url).map_err(to_js)?;
    let sender = sender_id(sender).map_err(to_js)?;
    let hash = hash(root).map_err(to_js)?;
    let size = byte_count(size).map_err(to_js)?;
    if size == 0 {
        if hash != Hash::new(b"") {
            return Err(to_js(Bad(
                "the content is 0 bytes, and the root is not the empty content's".to_string(),
            )));
        }
        return Ok(0.0);
    }
    let lookup = MemoryLookup::new();
    lookup.add_endpoint_info(EndpointAddr::new(sender).with_relay_url(url.clone()));
    let endpoint = Endpoint::builder(presets::Minimal)
        .crypto_provider(pq::provider())
        .relay_mode(relay_only(url))
        .address_lookup(lookup)
        .bind()
        .await
        .map_err(|e| to_js(Bad(format!("cannot open an endpoint: {e}"))))?;
    let outcome = fetch_to(&endpoint, sender, hash, size, &write).await;
    endpoint.close().await;
    outcome.map(|()| size as f64).map_err(to_js)
}

async fn fetch_to(
    endpoint: &Endpoint,
    sender: iroh::EndpointId,
    hash: Hash,
    size: u64,
    write: &Function,
) -> Result<(), Bad> {
    n0_future::time::timeout(RELAY_WAIT, endpoint.online())
        .await
        .map_err(|_| {
            Bad(format!(
                "the relay did not answer in {} s",
                RELAY_WAIT.as_secs()
            ))
        })?;
    fetch_windows(endpoint, sender, hash, size, WINDOW, |offset, bytes| {
        // Checked before a window reaches the page, as the native build checks before it serves.
        let post_quantum = pq::Probe::tab().agreed() == Some(pq::HYBRID_NAME);
        let handed = post_quantum.then(|| {
            let chunk = Uint8Array::from(bytes.as_slice());
            write.call2(&JsValue::NULL, &chunk, &JsValue::from_f64(offset as f64))
        });
        async move {
            match handed {
                None => Err(Bad(
                    "the connection was not post-quantum, so its content was not used".to_string(),
                )),
                Some(Err(thrown)) => Err(Bad(format!("the page's writer failed: {thrown:?}"))),
                Some(Ok(returned)) => match returned.dyn_into::<Promise>() {
                    Ok(promise) => JsFuture::from(promise)
                        .await
                        .map(|_| ())
                        .map_err(|e| Bad(format!("the page's writer failed: {e:?}"))),
                    Err(_) => Ok(()),
                },
            }
        }
    })
    .await
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use iroh::{Endpoint, protocol::Router};
    use iroh_blobs::{BlobsProtocol, store::mem::MemStore};

    use crate::fetch::fetch_windows;

    /// A provider serving `content` and a consumer that knows where it is, both on loopback with
    /// the tab's provider.
    async fn pair(content: Vec<u8>) -> (Router, Endpoint, iroh_blobs::Hash) {
        let store = MemStore::new();
        let hash = store.blobs().add_bytes(content).await.unwrap().hash;
        let provider = Endpoint::builder(iroh::endpoint::presets::Empty)
            .crypto_provider(crate::pq::provider())
            .relay_mode(iroh::RelayMode::Disabled)
            .bind()
            .await
            .unwrap();
        let router = Router::builder(provider.clone())
            .accept(iroh_blobs::ALPN, BlobsProtocol::new(&store, None))
            .spawn();
        let lookup = iroh::address_lookup::MemoryLookup::new();
        lookup.add_endpoint_info(provider.addr());
        let consumer = Endpoint::builder(iroh::endpoint::presets::Empty)
            .crypto_provider(crate::pq::provider())
            .relay_mode(iroh::RelayMode::Disabled)
            .address_lookup(lookup)
            .bind()
            .await
            .unwrap();
        (router, consumer, hash)
    }

    fn content(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 31 % 251) as u8).collect()
    }

    /// Windows arrive in order, each at its offset, and together they are the content.
    #[tokio::test]
    async fn the_windows_arrive_in_order_and_make_the_content() {
        let body = content(300 * 1024 + 7);
        let (router, consumer, hash) = pair(body.clone()).await;
        let mut got = Vec::new();
        let mut offsets = Vec::new();
        let size = body.len() as u64;
        fetch_windows(
            &consumer,
            router.endpoint().id(),
            hash,
            size,
            64 * 1024,
            |offset, bytes| {
                offsets.push(offset);
                assert_eq!(offset, got.len() as u64, "a window out of order");
                got.extend_from_slice(&bytes);
                async { Ok(()) }
            },
        )
        .await
        .unwrap();
        assert_eq!(got, body);
        assert_eq!(offsets, [0, 65536, 131072, 196608, 262144]);
        router.shutdown().await.unwrap();
    }

    /// Content longer than the ticket names is refused before the last window is handed on, and
    /// content shorter is refused where it runs out.
    #[tokio::test]
    async fn content_of_another_length_is_refused() {
        let body = content(256 * 1024);
        let (router, consumer, hash) = pair(body).await;
        let sender = router.endpoint().id();
        let mut handed = 0u64;
        let longer = fetch_windows(&consumer, sender, hash, 100 * 1024, 64 * 1024, |_, b| {
            handed += b.len() as u64;
            async { Ok(()) }
        })
        .await
        .unwrap_err();
        assert!(longer.to_string().contains("262144 bytes"), "{longer}");
        assert_eq!(handed, 64 * 1024, "the last window was handed on");
        let shorter = fetch_windows(
            &consumer,
            sender,
            hash,
            512 * 1024,
            64 * 1024,
            |_, _| async { Ok(()) },
        )
        .await;
        assert!(shorter.is_err());
        router.shutdown().await.unwrap();
    }
}
