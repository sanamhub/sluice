//! My devices (ADR 0039): the app is a daemon for the computers paired with it, and a device that
//! delivers to the daemons it paired with.
//!
//! Two lists live in the Sluice home. `devices.json` holds the devices that may deliver into this
//! app's inbox, and `paired.json` the computers this app may deliver to. The app listens on its
//! identity only while the first list has someone in it or a pairing ticket is waiting, so a fresh
//! install holds no connection open and tells no relay it is online.

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use sluice_core::{
    Error, Home,
    device::{Devices as Granted, Grant, default_label},
    engine::{
        self, DEFAULT_INBOX_QUOTA, Delivery, InboxFolder, Listener, PairOutcome, RelayModeChoice,
    },
    paired::{Paired, PairedDaemon, hex, id_from_hex},
    ticket::{Body, Ticket},
};
use tokio::sync::broadcast::error::RecvError;

use crate::engine::{Engine, Report, lock};
use crate::rows::End;
use crate::settings::Settings;
use crate::ui;

mod landing;

use landing::Landing;

/// The app's listener, and how many deliveries are running into the inbox now.
#[derive(Default)]
pub struct Devices {
    /// Held only to read or swap, never across an `await`, so a read never waits for a bind.
    listener: Mutex<Option<Arc<Listener>>>,
    /// Held across a bind or a restart, so two binds never race and a restart waits for a bind.
    binding: tokio::sync::Mutex<()>,
    listening: AtomicBool,
    running: Arc<AtomicUsize>,
    /// Why the listener could not start at launch, until it starts.
    problem: Mutex<Option<String>>,
}

impl Devices {
    /// Whether the app listens for its devices or a delivery is landing, so closing the window
    /// keeps the app in the tray where a device can still reach it.
    pub fn busy(&self) -> bool {
        self.listening.load(Ordering::Relaxed) || self.running() > 0
    }

    /// How many deliveries are landing now.
    pub fn running(&self) -> usize {
        self.running.load(Ordering::Relaxed)
    }

    fn current(&self) -> Option<Arc<Listener>> {
        lock(&self.listener).clone()
    }
}

/// One device that may deliver into this app's inbox.
pub struct Trusted {
    pub id: String,
    pub label: String,
    pub paired_ms: u64,
}

/// One computer this app may deliver to.
#[derive(Clone)]
pub struct Target {
    pub id: String,
    pub name: String,
    pub paired_ms: u64,
}

/// Both lists, and whether the app is listening for deliveries now.
pub struct Overview {
    pub trusted: Vec<Trusted>,
    pub targets: Vec<Target>,
    pub listening: bool,
    /// Why the app is not listening when it should be.
    pub problem: Option<String>,
}

/// A pairing ticket for another device to redeem.
pub struct Invitation {
    pub ticket: String,
    pub expires_ms: u64,
}

fn home_dir() -> Result<PathBuf, Error> {
    Home::locate()
}

/// The relay the listener answers through: the one the settings name.
fn relay_for(settings: &Settings) -> Result<RelayModeChoice, Error> {
    RelayModeChoice::from_flags(settings.relay_url().as_deref(), settings.uses_n0())
}

/// Both lists as the window shows them. It reads two files, so it runs off the window's thread.
pub fn overview(state: &Devices) -> Result<Overview, Error> {
    let dir = home_dir()?;
    let trusted = Granted::open(&dir)
        .list()?
        .into_iter()
        .filter(|device| device.grant == Grant::Deliver)
        .map(|device| Trusted {
            id: hex(&device.endpoint_id),
            label: device.label,
            paired_ms: device.paired_ms,
        })
        .collect();
    let targets = Paired::open(&dir)
        .list()?
        .into_iter()
        .map(|daemon| Target {
            id: hex(&daemon.endpoint_id),
            name: daemon.name,
            paired_ms: daemon.paired_ms,
        })
        .collect();
    Ok(Overview {
        trusted,
        targets,
        listening: state.listening.load(Ordering::Relaxed),
        problem: lock(&state.problem).clone(),
    })
}

/// The computers this app delivers to, for the Send to choice. It reads a file, so it runs off the
/// window's thread.
pub fn targets() -> Vec<Target> {
    home_dir()
        .and_then(|dir| Paired::open(&dir).list())
        .map(|list| {
            list.into_iter()
                .map(|daemon| Target {
                    id: hex(&daemon.endpoint_id),
                    name: daemon.name,
                    paired_ms: daemon.paired_ms,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Starts listening at launch when some device is already trusted.
pub fn start_if_trusted(engine: &Arc<Engine>) {
    let trusted = home_dir().is_ok_and(|dir| {
        Granted::open(&dir)
            .list()
            .is_ok_and(|list| !list.is_empty())
    });
    if !trusted {
        return;
    }
    let task = Arc::clone(engine);
    engine.runtime.spawn(async move {
        // A send that holds the home makes this fail; the next pairing or restart tries again.
        if let Err(error) = listening(&task).await {
            let problem = format!(
                "Sluice is not listening for your devices, so they cannot send here now: {error}"
            );
            eprintln!("sluice: {problem}");
            *lock(&task.devices.problem) = Some(problem);
        }
    });
}

/// The listener, bound now if it is not running.
async fn listening(engine: &Arc<Engine>) -> Result<Arc<Listener>, Error> {
    let state = &engine.devices;
    if let Some(listener) = state.current() {
        return Ok(listener);
    }
    let _binding = state.binding.lock().await;
    if let Some(listener) = state.current() {
        return Ok(listener);
    }
    let settings = engine.settings();
    let relay = relay_for(&settings)?;
    let inbox = InboxFolder {
        path: settings.inbox(),
        quota: DEFAULT_INBOX_QUOTA,
    };
    // The home is opened only to bind: the listener keeps its key, and a send started later opens
    // the home again and attaches to this endpoint.
    let home = Home::open(&home_dir()?).map_err(|e| busy_home(&e))?;
    let listener = Listener::bind(&home, relay, Some(inbox)).await?;
    drop(home);
    listener.register();
    forward(engine, &listener, Arc::clone(&state.running));
    *lock(&state.listener) = Some(Arc::clone(&listener));
    *lock(&state.problem) = None;
    state.listening.store(true, Ordering::Relaxed);
    Ok(listener)
}

/// The home is locked while a send serves from it, and that is the likely reason it cannot open.
fn busy_home(error: &Error) -> Error {
    match error {
        Error::Policy(_) => {
            Error::Policy("Sluice is busy with a send. Try again when it has finished.".to_string())
        }
        other => Error::Storage(other.to_string()),
    }
}

/// Stops the listener, so the next use binds one with the current settings.
pub async fn restart(engine: &Arc<Engine>) {
    let state = &engine.devices;
    let binding = state.binding.lock().await;
    let old = lock(&state.listener).take();
    state.listening.store(false, Ordering::Relaxed);
    drop(binding);
    if let Some(old) = old {
        old.stop();
        old.endpoint().close().await;
        start_if_trusted(engine);
    }
}

/// Shows every delivery in the window as a receive, under an id from the window's own counter.
/// The count of running deliveries is the size of the map, so the two cannot drift apart.
fn forward(engine: &Arc<Engine>, listener: &Listener, running: Arc<AtomicUsize>) {
    let mut reports = listener.deliveries();
    let task = Arc::clone(engine);
    engine.runtime.spawn(async move {
        let mut landing = Landing::default();
        loop {
            let report = match reports.recv().await {
                Ok(report) => report,
                Err(RecvError::Lagged(missed)) => {
                    // An end may be among the missed reports, so every row open now is closed
                    // rather than left moving for ever.
                    eprintln!("sluice: missed {missed} delivery reports");
                    post_ends(landing.lost());
                    running.store(0, Ordering::Relaxed);
                    continue;
                }
                Err(RecvError::Closed) => {
                    post_ends(landing.lost());
                    running.store(0, Ordering::Relaxed);
                    return;
                }
            };
            match report {
                Delivery::Started {
                    id,
                    from,
                    path,
                    size,
                } => {
                    let row = task.next_id();
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    landing.started(id, row, path);
                    let from = label_of(&from);
                    ui::post(move |app| app.on_arrival(row, &from, &name, size));
                }
                Delivery::Progress { id, event } => {
                    if let Some(row) = landing.row(id) {
                        ui::post(move |app| app.on_report(row, Report::Event(event)));
                    }
                }
                Delivery::Ended { id, error } => post_ends(landing.ended(id, error)),
            }
            running.store(landing.count(), Ordering::Relaxed);
        }
    });
}

fn post_ends(ends: impl IntoIterator<Item = (u64, End)>) {
    for (row, end) in ends {
        ui::post(move |app| app.on_report(row, Report::End(end)));
    }
}

/// What this app calls the device with `id`.
fn label_of(id: &[u8; 32]) -> String {
    home_dir()
        .ok()
        .and_then(|dir| Granted::open(&dir).list().ok())
        .and_then(|list| list.into_iter().find(|d| &d.endpoint_id == id))
        .map_or_else(|| default_label(id), |device| device.label)
}

/// A pairing ticket another device redeems to deliver into this app's inbox, for ten minutes.
pub async fn invite(engine: &Arc<Engine>, label: Option<String>) -> Result<Invitation, Error> {
    let listener = listening(engine).await?;
    let label = label
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty());
    let made = listener.pair(Grant::Deliver, None, label.as_deref(), None)?;
    Ok(Invitation {
        ticket: made.text,
        expires_ms: made.expires_ms,
    })
}

/// Redeems a pairing ticket another computer made, and keeps it on the list this app delivers to.
pub async fn join(text: &str, name: Option<String>) -> Result<String, Error> {
    let text = text.trim();
    let ticket = Ticket::decode(text)?;
    if !matches!(ticket.body(), Body::Pairing { .. }) {
        return Err(Error::Policy(
            "This is a ticket for a file. To pair, paste the code from the other computer's My \
             devices window."
                .to_string(),
        ));
    }
    let home = Home::open(&home_dir()?).map_err(|e| busy_home(&e))?;
    match engine::redeem(&home, text).await? {
        PairOutcome::Accepted(grant) => {
            let name = name
                .map(|n| n.trim().to_string())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| default_label(ticket.endpoint_id()));
            Paired::open(home.path()).add(PairedDaemon {
                name: name.clone(),
                endpoint_id: *ticket.endpoint_id(),
                addrs: ticket.addrs().to_vec(),
                relay: ticket.relay_url().map(str::to_string),
                grant,
                paired_ms: engine::now_ms(),
            })?;
            Ok(name)
        }
        PairOutcome::Refused => Err(Error::Policy(
            "The other computer refused this code. It expired, was already used, or was \
             withdrawn. Make a new one there."
                .to_string(),
        )),
        PairOutcome::Unreadable => Err(Error::Storage(
            "The other computer could not read or write its list of devices.".to_string(),
        )),
    }
}

/// Stops trusting a device: it can no longer deliver here, and a delivery it has open is closed.
/// It writes a file, so it runs off the window's thread.
pub fn untrust(engine: &Arc<Engine>, id: &str) -> Result<(), Error> {
    let id = parse_id(id)?;
    match engine.devices.current() {
        Some(listener) => {
            listener.revoke(&id)?;
        }
        None => {
            Granted::open(&home_dir()?).revoke(&id)?;
        }
    }
    Ok(())
}

/// Renames a device that may deliver here. It writes a file, so it runs off the window's thread.
pub fn relabel(id: &str, label: &str) -> Result<(), Error> {
    Granted::open(&home_dir()?).rename(&parse_id(id)?, label.trim())?;
    Ok(())
}

/// Takes a computer off the list this app delivers to. It writes a file, so it runs off the
/// window's thread.
pub fn drop_target(id: &str) -> Result<(), Error> {
    Paired::open(&home_dir()?).remove(&parse_id(id)?)?;
    Ok(())
}

fn parse_id(text: &str) -> Result<[u8; 32], Error> {
    id_from_hex(text).ok_or_else(|| Error::Bug(format!("not an endpoint id: {text}")))
}
