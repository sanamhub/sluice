//! The one Rust surface every Sluice language binding wraps: a [`Client`] that sends paths, receives
//! tickets, lists what a ticket offers and reads its files in place. It owns a tokio runtime, so a
//! caller in any language needs none, and every transfer runs in the background as a [`Transfer`]
//! the caller polls for events, waits on or cancels.
//!
//! Following ADR 0003, nothing here carries file content into a transfer: a send takes paths and a
//! receive writes to a folder. [`Opened::read`] returns bytes of a file the ticket offers, for a
//! caller that reads in place, as a mount does.
//!
//! ```no_run
//! use sluice_embed::{Client, ClientConfig, ReceiveConfig, SendConfig};
//!
//! let client = Client::new(ClientConfig::default())?;
//! let send = client.send(&["notes.txt".into()], &SendConfig::default())?;
//! let ticket = send.ticket().unwrap().to_string();
//! let recv = client.receive(&ticket, "inbox".as_ref(), &ReceiveConfig::default())?;
//! while let Some(event) = recv.next_event(std::time::Duration::from_secs(1)) {
//!     println!("{}", event.json());
//! }
//! recv.wait()?;
//! # Ok::<(), sluice_embed::Error>(())
//! ```

mod transfer;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub use sluice_core::Error;
use sluice_core::{
    Home,
    engine::{self, Keep, RelayModeChoice},
    manifest::{Kind, Limits},
};
pub use transfer::{Outcome, Transfer};

/// An error as one JSON object, `{"kind": ..., "message": ...}`, the form every binding hands to its
/// language. `kind` is one of `network`, `verify`, `storage`, `policy`, `cancelled` and `bug`.
pub fn error_json(error: &Error) -> String {
    let kind = match error {
        Error::Network(_) => "network",
        Error::Verify(_) => "verify",
        Error::Storage(_) => "storage",
        Error::Policy(_) => "policy",
        Error::Cancelled => "cancelled",
        Error::Bug(_) => "bug",
    };
    serde_json::json!({ "kind": kind, "message": error.to_string() }).to_string()
}

/// How a [`Client`] reaches peers.
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClientConfig {
    /// The Sluice home that holds send stores. `None` is the home the CLI uses.
    pub home: Option<PathBuf>,
    /// A relay URL to use, such as a self-hosted `sluice-relay`. `None` is direct connections only,
    /// unless `n0_relays` is set.
    pub relay: Option<String>,
    /// Use the public relays run by n0, the makers of iroh.
    pub n0_relays: bool,
}

/// How a send serves its ticket.
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SendConfig {
    /// `None` stops after one complete download. `Some(0)` serves until cancelled, and `Some(n)`
    /// serves n receivers (ADR 0031).
    pub keep: Option<u32>,
    /// Seconds until the ticket expires. `None` is the default expiry the CLI uses.
    pub expires_in: Option<u64>,
}

/// How a receive writes.
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReceiveConfig {
    /// Replace paths already in the output folder.
    pub force: bool,
    /// Take only the entries matching these globs, such as `photos/**`.
    pub include: Vec<String>,
    /// Tickets of other senders of the same content, fetched from at once.
    pub mirrors: Vec<String>,
}

/// One entry a ticket offers.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Listed {
    /// The path, with `/` between names.
    pub path: String,
    /// `file`, `dir` or `symlink`.
    pub kind: String,
    /// Bytes, zero for a folder or a link.
    pub size: u64,
    /// Modification time in UTC milliseconds.
    pub mtime_ms: u64,
}

/// A Sluice endpoint for one application. Cheap to share: clone the `Arc` it lives in.
pub struct Client {
    runtime: tokio::runtime::Runtime,
    config: ClientConfig,
    relay: RelayModeChoice,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").finish_non_exhaustive()
    }
}

impl Client {
    /// Starts the client's runtime. Nothing touches the network until a call needs it.
    pub fn new(config: ClientConfig) -> Result<Self, Error> {
        let relay = RelayModeChoice::from_flags(config.relay.as_deref(), config.n0_relays)?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("sluice")
            .build()
            .map_err(|e| Error::Storage(format!("cannot start the runtime: {e}")))?;
        Ok(Self {
            runtime,
            config,
            relay,
        })
    }

    fn home(&self) -> Result<Home, Error> {
        let path = match &self.config.home {
            Some(path) => path.clone(),
            None => Home::locate()?,
        };
        Home::open(&path)
    }

    /// Prepares a send of `paths` and starts serving it. The ticket is ready when this returns.
    pub fn send(&self, paths: &[PathBuf], config: &SendConfig) -> Result<Transfer, Error> {
        let paths = paths
            .iter()
            .map(|p| {
                std::path::absolute(p)
                    .map_err(|e| Error::Policy(format!("cannot resolve {}: {e}", p.display())))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let keep = match config.keep {
            None => Keep::One,
            Some(0) => Keep::UntilStopped,
            Some(n) => Keep::Receivers(n),
        };
        let seconds = config.expires_in.or(Some(engine::DEFAULT_SECONDS));
        let expiry = engine::deadline(engine::now_ms(), seconds);
        let home = self.home()?;
        let relay = self.relay.clone();
        let mut outgoing = self.runtime.block_on(engine::prepare_send_paths(
            &home,
            &paths,
            relay,
            engine::Congestion::Cubic,
            expiry,
            None,
        ))?;
        outgoing.reserve(keep);
        let ticket = outgoing.ticket.encode();
        Ok(Transfer::spawn(
            self.runtime.handle(),
            Some(ticket),
            move |events| async move {
                // The home stays open, and locked, for as long as its store is served.
                let _home = home;
                outgoing.serve(keep, &events).await.map(Outcome::Sent)
            },
        ))
    }

    /// Delivers `paths` to `device`, a daemon or app this home paired with, named by its name or a
    /// prefix of its endpoint id (ADR 0039). The device receives into its inbox, under the top-level
    /// name `name` when one is given. A name already in its inbox is tried again as `name 2`, then
    /// `name 3`, up to `name 9`. The transfer serves one receiver, the device, and ends when it has
    /// every byte.
    pub fn deliver(
        &self,
        paths: &[PathBuf],
        device: &str,
        name: Option<&str>,
    ) -> Result<Transfer, Error> {
        let paths = paths
            .iter()
            .map(|p| {
                std::path::absolute(p)
                    .map_err(|e| Error::Policy(format!("cannot resolve {}: {e}", p.display())))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let home = self.home()?;
        let daemon = sluice_core::paired::Paired::open(home.path()).find(device)?;
        // The device answers where its pairing ticket said it would, and the delivery dials it
        // there whatever this client's own relay is.
        let relay = match &daemon.relay {
            Some(url) => RelayModeChoice::Url(url.clone()),
            None => RelayModeChoice::Disabled,
        };
        let expiry = engine::deadline(engine::now_ms(), Some(engine::DEFAULT_SECONDS));
        let names: Vec<Option<String>> = match name {
            Some(name) => std::iter::once(name.to_string())
                .chain((2..10).map(|n| format!("{name} {n}")))
                .map(Some)
                .collect(),
            None => vec![None],
        };
        let mut outgoing = self.runtime.block_on(engine::prepare_send_paths(
            &home,
            &paths,
            relay,
            engine::Congestion::Cubic,
            expiry,
            None,
        ))?;
        outgoing.reserve(Keep::One);
        let ticket = outgoing.ticket.encode();
        let endpoint = outgoing.provider.endpoint().clone();
        let mut status = 0x01;
        for name in &names {
            status = self.runtime.block_on(engine::deliver_to(
                &endpoint,
                &daemon,
                &ticket,
                name.as_deref(),
            ))?;
            // 0x01 is a refusal for any reason, a taken name among them, so the next name is
            // worth one more round trip; anything else will not change with the name.
            if status != 0x01 {
                break;
            }
        }
        if status != 0x00 {
            let _ = self.runtime.block_on(outgoing.provider.shutdown());
            return Err(match status {
                0x02 => Error::Storage(format!("{} could not start the receive", daemon.name)),
                _ => Error::Policy(format!(
                    "{} refused the delivery: its inbox is full, or it no longer trusts this                      device",
                    daemon.name
                )),
            });
        }
        Ok(Transfer::spawn(
            self.runtime.handle(),
            Some(ticket),
            move |events| async move {
                // The home stays open, and locked, for as long as its store is served.
                let _home = home;
                outgoing.serve(Keep::One, &events).await.map(Outcome::Sent)
            },
        ))
    }

    /// Starts receiving `ticket` into the folder `out`.
    pub fn receive(
        &self,
        ticket: &str,
        out: &Path,
        config: &ReceiveConfig,
    ) -> Result<Transfer, Error> {
        let out = std::path::absolute(out)
            .map_err(|e| Error::Policy(format!("cannot resolve {}: {e}", out.display())))?;
        let include = (!config.include.is_empty())
            .then(|| engine::Selection::new(&config.include))
            .transpose()?;
        let mirrors = config
            .mirrors
            .iter()
            .map(|t| sluice_core::ticket::Ticket::decode(t.trim()))
            .collect::<Result<_, _>>()?;
        let options = engine::ReceiveOptions {
            out,
            force: config.force,
            no_times: false,
            links: false,
            allow_hidden: false,
            limits: Limits::default(),
            free_bytes: None,
            max_size: None,
            congestion: engine::Congestion::Cubic,
            rate: None,
            write_limit: None,
            max_network_failures: sluice_core::queue::MAX_NETWORK_FAILURES,
            include,
            receipt: None,
            delta_from: None,
            delta_wait: None,
            mirrors,
        };
        let text = ticket.trim().to_string();
        // Refused here, so a caller learns of a mistyped ticket from the call and not the wait.
        sluice_core::ticket::Ticket::decode(&text)?;
        Ok(Transfer::spawn(
            self.runtime.handle(),
            None,
            move |events| async move {
                engine::receive(&text, &options, &events)
                    .await
                    .map(|r| Outcome::Received {
                        path: r.path,
                        bytes: r.bytes,
                        files: r.files,
                    })
            },
        ))
    }

    /// What a ticket offers, read from its manifest without fetching any content.
    pub fn inspect(&self, ticket: &str) -> Result<Vec<Listed>, Error> {
        let opened = self.open(ticket)?;
        let listed = opened.entries();
        opened.close()?;
        Ok(listed)
    }

    /// Opens a ticket for reading its files in place. Blocks are fetched as they are read and kept
    /// in a temporary store that [`Opened::close`] removes.
    pub fn open(&self, ticket: &str) -> Result<Opened, Error> {
        let root = std::env::temp_dir().join("sluice-open");
        std::fs::create_dir_all(&root)
            .map_err(|e| Error::Storage(format!("cannot create {}: {e}", root.display())))?;
        let (events, _) = tokio::sync::mpsc::unbounded_channel();
        let remote = self.runtime.block_on(engine::Remote::open(
            ticket.trim(),
            &root,
            Limits::default(),
            events,
        ))?;
        Ok(Opened {
            remote,
            handle: self.runtime.handle().clone(),
        })
    }

    /// The runtime the client runs on, for a binding that awaits a [`Transfer`] from async code.
    pub fn handle(&self) -> &tokio::runtime::Handle {
        self.runtime.handle()
    }
}

/// A ticket opened with [`Client::open`].
#[derive(Debug)]
pub struct Opened {
    remote: Arc<engine::Remote>,
    handle: tokio::runtime::Handle,
}

impl Opened {
    /// Every entry, in the order [`Opened::read`] indexes them.
    pub fn entries(&self) -> Vec<Listed> {
        self.remote
            .entries()
            .iter()
            .map(|e| Listed {
                path: e.path.as_str().to_string(),
                kind: match e.kind {
                    Kind::File => "file",
                    Kind::Dir => "dir",
                    Kind::Symlink => "symlink",
                }
                .to_string(),
                size: e.size,
                mtime_ms: e.mtime_ms,
            })
            .collect()
    }

    /// Up to `len` bytes at `offset` of the file at `index`, verified against the ticket's root.
    pub fn read(&self, index: usize, offset: u64, len: u64) -> Result<Vec<u8>, Error> {
        self.handle.block_on(self.remote.read(index, offset, len))
    }

    /// The shared reader, for a binding or a mount that reads from async code.
    pub fn remote(&self) -> &Arc<engine::Remote> {
        &self.remote
    }

    /// Closes the connection and removes the temporary store.
    pub fn close(self) -> Result<(), Error> {
        self.handle.block_on(engine::Remote::close(self.remote))
    }
}
