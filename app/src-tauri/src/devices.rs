//! My devices (ADR 0039): the app is a daemon for the computers paired with it, and a device that
//! delivers to the daemons it paired with.
//!
//! Two lists live in the Sluice home. `devices.json` holds the devices that may deliver into this
//! app's inbox, and `paired.json` the computers this app may deliver to. The app listens on its
//! identity only while the first list has someone in it or a pairing ticket is waiting, so a fresh
//! install holds no connection open and tells no relay it is online.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use serde::Serialize;
use sluice_core::{
    Error, Home,
    device::{Devices as Granted, Grant, default_label},
    engine::{
        self, DEFAULT_INBOX_QUOTA, Delivery, InboxFolder, Listener, PairOutcome, RelayModeChoice,
    },
    paired::{Paired, PairedDaemon, hex, id_from_hex},
    ticket::{Body, Ticket},
};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Mutex;

use crate::{App, Failure, Report, settings::Settings};

/// The app's listener, and how many deliveries are running into the inbox now.
#[derive(Default)]
pub struct Devices {
    listener: Mutex<Option<Arc<Listener>>>,
    listening: AtomicBool,
    running: Arc<AtomicUsize>,
}

impl Devices {
    /// Whether the app listens for its devices or a delivery is landing, so closing the window
    /// keeps the app in the tray where a device can still reach it.
    pub fn busy(&self) -> bool {
        self.listening.load(Ordering::Relaxed) || self.running.load(Ordering::Relaxed) > 0
    }
}

/// One device that may deliver into this app's inbox.
#[derive(Serialize)]
pub struct Trusted {
    id: String,
    label: String,
    paired_ms: u64,
}

/// One computer this app may deliver to.
#[derive(Serialize)]
pub struct Target {
    id: String,
    name: String,
    paired_ms: u64,
}

/// Both lists, and whether the app is listening for deliveries now.
#[derive(Serialize)]
pub struct Overview {
    trusted: Vec<Trusted>,
    targets: Vec<Target>,
    listening: bool,
}

/// A pairing ticket for another device to redeem, with its QR code.
#[derive(Serialize)]
pub struct Invitation {
    ticket: String,
    qr: String,
    expires_ms: u64,
}

/// A delivery that started landing, for the window to add a row.
#[derive(Clone, Serialize)]
struct Arrival {
    id: u64,
    from: String,
    name: String,
    size: u64,
}

fn home_dir() -> Result<PathBuf, Error> {
    Home::locate()
}

/// The relay the listener answers through: the one the settings name.
fn relay_for(settings: &Settings) -> Result<RelayModeChoice, Error> {
    RelayModeChoice::from_flags(settings.relay_url().as_deref(), settings.uses_n0())
}

/// Both lists as the window shows them.
pub async fn overview(state: &Devices) -> Result<Overview, Error> {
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
        listening: state.listener.lock().await.is_some(),
    })
}

/// Starts listening at launch when some device is already trusted.
pub fn start_if_trusted(app: &AppHandle) {
    let trusted = home_dir()
        .map(|dir| {
            Granted::open(&dir)
                .list()
                .is_ok_and(|list| !list.is_empty())
        })
        .unwrap_or(false);
    if !trusted {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // A send that holds the home makes this fail; the next pairing or restart tries again.
        let _ = listening(&app).await;
    });
}

/// The listener, bound now if it is not running.
async fn listening(app: &AppHandle) -> Result<Arc<Listener>, Error> {
    let state = app.state::<Devices>();
    let mut slot = state.listener.lock().await;
    if let Some(listener) = slot.as_ref() {
        return Ok(Arc::clone(listener));
    }
    let settings = app
        .state::<App>()
        .settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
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
    forward(app.clone(), &listener, Arc::clone(&state.running));
    *slot = Some(Arc::clone(&listener));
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
pub async fn restart(app: &AppHandle) {
    let state = app.state::<Devices>();
    let old = state.listener.lock().await.take();
    state.listening.store(false, Ordering::Relaxed);
    if let Some(old) = old {
        old.stop();
        old.endpoint().close().await;
        start_if_trusted(app);
    }
}

/// Shows every delivery in the window as a receive, under an id from the window's own counter.
fn forward(app: AppHandle, listener: &Listener, running: Arc<AtomicUsize>) {
    let mut reports = listener.deliveries();
    tauri::async_runtime::spawn(async move {
        let mut ids: HashMap<u64, (u64, PathBuf)> = HashMap::new();
        loop {
            let report = match reports.recv().await {
                Ok(report) => report,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
            };
            match report {
                Delivery::Started {
                    id,
                    from,
                    path,
                    size,
                } => {
                    let row = app.state::<App>().next_id();
                    running.fetch_add(1, Ordering::Relaxed);
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    ids.insert(id, (row, path));
                    let _ = app.emit(
                        "delivery",
                        Arrival {
                            id: row,
                            from: label_of(&from),
                            name,
                            size,
                        },
                    );
                }
                Delivery::Progress { id, event } => {
                    if let Some((row, _)) = ids.get(&id) {
                        let event = serde_json::from_str(&event.json()).unwrap_or_default();
                        let _ = app.emit("transfer", Report::Event { id: *row, event });
                    }
                }
                Delivery::Ended { id, error } => {
                    let Some((row, path)) = ids.remove(&id) else {
                        continue;
                    };
                    running.fetch_sub(1, Ordering::Relaxed);
                    let report = match error {
                        None => Report::Ended {
                            id: row,
                            outcome: serde_json::json!({
                                "outcome": "received",
                                "path": path.display().to_string(),
                            }),
                        },
                        Some(message) => Report::Failed {
                            id: row,
                            kind: "network".to_string(),
                            message,
                        },
                    };
                    let _ = app.emit("transfer", report);
                }
            }
        }
    });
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
pub async fn invite(app: &AppHandle, label: Option<String>) -> Result<Invitation, Error> {
    let listener = listening(app).await?;
    let label = label
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty());
    let made = listener.pair(Grant::Deliver, None, label.as_deref())?;
    Ok(Invitation {
        qr: crate::qr::svg(&made.text),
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
pub async fn untrust(app: &AppHandle, id: &str) -> Result<(), Error> {
    let id = parse_id(id)?;
    let state = app.state::<Devices>();
    let listener = state.listener.lock().await.clone();
    match listener {
        Some(listener) => {
            listener.revoke(&id)?;
        }
        None => {
            Granted::open(&home_dir()?).revoke(&id)?;
        }
    }
    Ok(())
}

/// Renames a device that may deliver here.
pub fn relabel(id: &str, label: &str) -> Result<(), Error> {
    Granted::open(&home_dir()?).rename(&parse_id(id)?, label.trim())?;
    Ok(())
}

/// Takes a computer off the list this app delivers to.
pub fn drop_target(id: &str) -> Result<(), Error> {
    Paired::open(&home_dir()?).remove(&parse_id(id)?)?;
    Ok(())
}

fn parse_id(text: &str) -> Result<[u8; 32], Error> {
    id_from_hex(text).ok_or_else(|| Error::Bug(format!("not an endpoint id: {text}")))
}

// The window's commands. Each is registered under the name the window calls.

/// Both device lists.
#[tauri::command]
pub async fn devices(state: State<'_, Devices>) -> Result<Overview, Failure> {
    Ok(overview(&state).await?)
}

/// A pairing code for another device, so it can deliver here.
#[tauri::command]
pub async fn invite_device(app: AppHandle, label: Option<String>) -> Result<Invitation, Failure> {
    Ok(invite(&app, label).await?)
}

/// Pairs with another computer from the code it showed. Returns the name it is kept under.
#[tauri::command]
pub async fn join_device(ticket: String, name: Option<String>) -> Result<String, Failure> {
    Ok(join(&ticket, name).await?)
}

#[tauri::command]
pub async fn forget_trusted(app: AppHandle, id: String) -> Result<(), Failure> {
    Ok(untrust(&app, &id).await?)
}

#[tauri::command]
pub fn rename_trusted(id: String, label: String) -> Result<(), Failure> {
    Ok(relabel(&id, &label)?)
}

#[tauri::command]
pub fn forget_target(id: String) -> Result<(), Failure> {
    Ok(drop_target(&id)?)
}
