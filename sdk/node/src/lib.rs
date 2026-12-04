//! Sluice for Node.js. Every call that touches the disk or the network returns a promise, so the
//! event loop never waits on a transfer; the work is done by `sluice-embed`.

#![allow(missing_docs)]

use std::sync::Arc;

use napi::bindgen_prelude::*;
use napi_derive::napi;

fn fail(error: sluice_embed::Error) -> Error {
    Error::new(Status::GenericFailure, sluice_embed::error_json(&error))
}

async fn off_thread<T: Send + 'static>(
    work: impl FnOnce() -> std::result::Result<T, sluice_embed::Error> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| Error::from_reason(e.to_string()))?
        .map_err(fail)
}

/// How a client reaches peers.
#[napi(object)]
#[derive(Default)]
pub struct Config {
    /// The Sluice home that holds send stores; the CLI's when absent.
    pub home: Option<String>,
    /// A relay URL, such as a self-hosted `sluice-relay`.
    pub relay: Option<String>,
    /// Use the public relays run by n0.
    pub n0_relays: Option<bool>,
}

/// How a send serves its ticket.
#[napi(object)]
#[derive(Default)]
pub struct SendOptions {
    /// Absent stops after one download; 0 serves until cancelled; n serves n receivers.
    pub keep: Option<u32>,
    /// Seconds until the ticket expires.
    pub expires_in: Option<u32>,
}

/// How a receive writes.
#[napi(object)]
#[derive(Default)]
pub struct ReceiveOptions {
    /// Replace paths already in the output folder.
    pub force: Option<bool>,
    /// Take only entries matching these globs.
    pub include: Option<Vec<String>>,
    /// Tickets of other senders of the same content, fetched from at once.
    pub mirrors: Option<Vec<String>>,
}

/// One entry a ticket offers.
#[napi(object)]
pub struct Entry {
    pub path: String,
    pub kind: String,
    pub size: f64,
    pub mtime_ms: f64,
}

/// A Sluice client.
#[napi]
pub struct Sluice {
    client: Arc<sluice_embed::Client>,
}

#[napi]
impl Sluice {
    #[napi(constructor)]
    pub fn new(config: Option<Config>) -> Result<Self> {
        let config = config.unwrap_or_default();
        let client = sluice_embed::Client::new(sluice_embed::ClientConfig {
            home: config.home.map(Into::into),
            relay: config.relay,
            n0_relays: config.n0_relays.unwrap_or(false),
        })
        .map_err(fail)?;
        Ok(Self {
            client: Arc::new(client),
        })
    }

    /// Sends `paths`; resolves once the ticket is ready.
    #[napi]
    pub async fn send(&self, paths: Vec<String>, options: Option<SendOptions>) -> Result<Transfer> {
        let client = self.client.clone();
        let options = options.unwrap_or_default();
        let inner = off_thread(move || {
            let paths: Vec<std::path::PathBuf> = paths.into_iter().map(Into::into).collect();
            client.send(
                &paths,
                &sluice_embed::SendConfig {
                    keep: options.keep,
                    expires_in: options.expires_in.map(u64::from),
                },
            )
        })
        .await?;
        Ok(Transfer {
            inner: Arc::new(inner),
        })
    }

    /// Receives `ticket` into the folder `out`.
    #[napi]
    pub fn receive(
        &self,
        ticket: String,
        out: String,
        options: Option<ReceiveOptions>,
    ) -> Result<Transfer> {
        let options = options.unwrap_or_default();
        let inner = self
            .client
            .receive(
                &ticket,
                out.as_ref(),
                &sluice_embed::ReceiveConfig {
                    force: options.force.unwrap_or(false),
                    include: options.include.unwrap_or_default(),
                    mirrors: options.mirrors.unwrap_or_default(),
                },
            )
            .map_err(fail)?;
        Ok(Transfer {
            inner: Arc::new(inner),
        })
    }

    /// What `ticket` offers, without fetching content.
    #[napi]
    pub async fn inspect(&self, ticket: String) -> Result<Vec<Entry>> {
        let client = self.client.clone();
        let listed = off_thread(move || client.inspect(&ticket)).await?;
        Ok(listed
            .into_iter()
            .map(|l| Entry {
                path: l.path,
                kind: l.kind,
                size: l.size as f64,
                mtime_ms: l.mtime_ms as f64,
            })
            .collect())
    }
}

/// A send or a receive running in the background.
#[napi]
pub struct Transfer {
    inner: Arc<sluice_embed::Transfer>,
}

#[napi]
impl Transfer {
    /// The ticket of a send; null for a receive.
    #[napi]
    pub fn ticket(&self) -> Option<String> {
        self.inner.ticket().map(str::to_string)
    }

    /// The next event as a JSON string, or null once the transfer has ended.
    #[napi]
    pub async fn next_event(&self) -> Option<String> {
        let inner = self.inner.clone();
        inner.next_event_async().await.map(|e| e.json())
    }

    /// Resolves with the outcome as a JSON string when the transfer ends.
    #[napi]
    pub async fn wait(&self) -> Result<String> {
        let inner = self.inner.clone();
        inner.wait_async().await.map(|o| o.json()).map_err(fail)
    }

    /// Stops the transfer.
    #[napi]
    pub fn cancel(&self) {
        self.inner.cancel();
    }
}

/// The library's version.
#[napi]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}
