//! Sluice for Python, Kotlin and Swift. UniFFI generates each language's module from this file;
//! the work is done by `sluice-embed`, which the C ABI and the Node module also wrap.

use std::{sync::Arc, time::Duration};

uniffi::setup_scaffolding!("sluice");

/// Why a call failed. The kinds are those of the CLI's exit codes.
///
/// Flat: each language gets the kind and the text, as its own exception's message. A field named
/// `message` would clash with Kotlin's `Throwable.message`, and the generated Kotlin would not
/// compile.
#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum SluiceError {
    /// The network failed or the peer went away; trying again may work.
    #[error("{message}")]
    Network {
        /// What happened.
        message: String,
    },
    /// Received bytes did not match the ticket.
    #[error("{message}")]
    Verify {
        /// What happened.
        message: String,
    },
    /// A file or the disk failed.
    #[error("{message}")]
    Storage {
        /// What happened.
        message: String,
    },
    /// The request was refused, such as an expired ticket or a path that is not allowed.
    #[error("{message}")]
    Policy {
        /// What happened.
        message: String,
    },
    /// The transfer was cancelled.
    #[error("the transfer was cancelled")]
    Cancelled,
    /// A bug in Sluice.
    #[error("{message}")]
    Bug {
        /// What happened.
        message: String,
    },
}

impl From<sluice_embed::Error> for SluiceError {
    fn from(error: sluice_embed::Error) -> Self {
        let message = error.to_string();
        match error {
            sluice_embed::Error::Network(_) => Self::Network { message },
            sluice_embed::Error::Verify(_) => Self::Verify { message },
            sluice_embed::Error::Storage(_) => Self::Storage { message },
            sluice_embed::Error::Policy(_) => Self::Policy { message },
            sluice_embed::Error::Cancelled => Self::Cancelled,
            sluice_embed::Error::Bug(_) => Self::Bug { message },
        }
    }
}

/// How a client reaches peers.
#[derive(Debug, Default, uniffi::Record)]
pub struct Config {
    /// The Sluice home that holds send stores; `None` is the CLI's.
    #[uniffi(default = None)]
    pub home: Option<String>,
    /// A relay URL, such as a self-hosted `sluice-relay`.
    #[uniffi(default = None)]
    pub relay: Option<String>,
    /// Use the public relays run by n0.
    #[uniffi(default = false)]
    pub n0_relays: bool,
}

/// One entry a ticket offers.
#[derive(Debug, uniffi::Record)]
pub struct Entry {
    /// The path, with `/` between names.
    pub path: String,
    /// `file`, `dir` or `symlink`.
    pub kind: String,
    /// Bytes.
    pub size: u64,
    /// Modification time in UTC milliseconds.
    pub mtime_ms: u64,
}

/// A Sluice client.
#[derive(Debug, uniffi::Object)]
pub struct Sluice {
    client: sluice_embed::Client,
}

#[uniffi::export]
impl Sluice {
    /// Starts a client.
    #[uniffi::constructor]
    pub fn new(config: Config) -> Result<Arc<Self>, SluiceError> {
        let client = sluice_embed::Client::new(sluice_embed::ClientConfig {
            home: config.home.map(Into::into),
            relay: config.relay,
            n0_relays: config.n0_relays,
        })?;
        Ok(Arc::new(Self { client }))
    }

    /// Sends `paths`. `keep` of `None` stops after one download, `0` serves until cancelled, and
    /// `n` serves n receivers. The ticket is ready on return.
    #[uniffi::method(default(keep = None, expires_in = None))]
    pub fn send(
        &self,
        paths: Vec<String>,
        keep: Option<u32>,
        expires_in: Option<u64>,
    ) -> Result<Arc<Transfer>, SluiceError> {
        let paths: Vec<std::path::PathBuf> = paths.into_iter().map(Into::into).collect();
        let inner = self
            .client
            .send(&paths, &sluice_embed::SendConfig { keep, expires_in })?;
        Ok(Arc::new(Transfer { inner }))
    }

    /// Receives `ticket` into the folder `out`.
    #[uniffi::method(default(force = false, include = [], mirrors = []))]
    pub fn receive(
        &self,
        ticket: String,
        out: String,
        force: bool,
        include: Vec<String>,
        mirrors: Vec<String>,
    ) -> Result<Arc<Transfer>, SluiceError> {
        let inner = self.client.receive(
            &ticket,
            out.as_ref(),
            &sluice_embed::ReceiveConfig {
                force,
                include,
                mirrors,
            },
        )?;
        Ok(Arc::new(Transfer { inner }))
    }

    /// What `ticket` offers, without fetching content.
    pub fn inspect(&self, ticket: String) -> Result<Vec<Entry>, SluiceError> {
        Ok(self
            .client
            .inspect(&ticket)?
            .into_iter()
            .map(|l| Entry {
                path: l.path,
                kind: l.kind,
                size: l.size,
                mtime_ms: l.mtime_ms,
            })
            .collect())
    }
}

/// A send or a receive running in the background.
#[derive(Debug, uniffi::Object)]
pub struct Transfer {
    inner: sluice_embed::Transfer,
}

#[uniffi::export]
impl Transfer {
    /// The ticket of a send; `None` for a receive.
    pub fn ticket(&self) -> Option<String> {
        self.inner.ticket().map(str::to_string)
    }

    /// The next event as JSON, waiting up to `timeout_ms`; `None` when none arrived or the
    /// transfer has ended. The event names are those of `sluice --json`.
    #[uniffi::method(default(timeout_ms = 1000))]
    pub fn next_event(&self, timeout_ms: u32) -> Option<String> {
        self.inner
            .next_event(Duration::from_millis(u64::from(timeout_ms)))
            .map(|e| e.json())
    }

    /// Blocks until the transfer ends, and returns its outcome as JSON.
    pub fn wait(&self) -> Result<String, SluiceError> {
        Ok(self.inner.wait()?.json())
    }

    /// Stops the transfer. A receive keeps its partial store, so receiving again resumes.
    pub fn cancel(&self) {
        self.inner.cancel();
    }
}

/// The library's version.
#[uniffi::export]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}
