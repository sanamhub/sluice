//! The engine side of the app: the client, the transfers it started and the settings they run with.
//! It is `Send` and `Sync`; every result reaches the window through `ui::post`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use sluice_embed::{Client, ClientConfig, Outcome, Transfer};

use crate::rows::End;
use crate::settings::Settings;
use crate::ui;

/// A failure as the window says it.
#[derive(Clone, Debug)]
pub struct Failure {
    pub cancelled: bool,
    pub message: String,
}

impl From<sluice_embed::Error> for Failure {
    fn from(error: sluice_embed::Error) -> Self {
        Self {
            cancelled: matches!(error, sluice_embed::Error::Cancelled),
            message: error.to_string(),
        }
    }
}

impl Failure {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            cancelled: false,
            message: message.into(),
        }
    }
}

/// One message from a running transfer.
pub enum Report {
    Event(sluice_core::engine::Event),
    End(End),
}

pub struct Engine {
    /// The app's own runtime: watches, device listening and work that must not block the window.
    pub runtime: tokio::runtime::Runtime,
    client: Mutex<Arc<Client>>,
    transfers: Mutex<HashMap<u64, Arc<Transfer>>>,
    next: AtomicU64,
    settings: Mutex<Settings>,
    /// What the window shows above everything until the settings are saved: settings that could
    /// not be read, or a relay setting the app could not start with.
    notice: Mutex<Option<String>>,
    pub devices: crate::devices::Devices,
}

/// A poisoned lock still holds a usable value: the app keeps going rather than ending.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub fn client_for(settings: &Settings) -> Result<Client, sluice_embed::Error> {
    Client::new(ClientConfig {
        home: None,
        relay: settings.relay_url(),
        n0_relays: settings.uses_n0(),
    })
}

impl Engine {
    /// Starts the engine with `settings`. `problem` is what went wrong reading them, if anything.
    pub fn new(settings: Settings, problem: Option<String>) -> std::io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("sluice-app")
            .build()?;
        let mut notes: Vec<String> = problem.into_iter().collect();
        // A relay setting the client refuses would leave the app with no window at all. The app
        // starts on the default relays instead, keeps the setting as it is, and says so.
        let client = match client_for(&settings) {
            Ok(client) => client,
            Err(error) => {
                let note = fallback_note(&settings.relay, &error.to_string());
                eprintln!("sluice: {note}");
                notes.push(note);
                client_for(&Settings::default())
                    .map_err(|e| std::io::Error::other(e.to_string()))?
            }
        };
        Ok(Self {
            runtime,
            client: Mutex::new(Arc::new(client)),
            transfers: Mutex::new(HashMap::new()),
            next: AtomicU64::new(1),
            settings: Mutex::new(settings),
            notice: Mutex::new((!notes.is_empty()).then(|| notes.join(" "))),
            devices: crate::devices::Devices::default(),
        })
    }

    /// What the window shows above everything until the settings are saved, if anything.
    pub fn notice(&self) -> Option<String> {
        lock(&self.notice).clone()
    }

    /// The next id for a row in the window, shared by transfers and deliveries.
    pub fn next_id(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    pub fn client(&self) -> Arc<Client> {
        lock(&self.client).clone()
    }

    pub fn settings(&self) -> Settings {
        lock(&self.settings).clone()
    }

    /// Checks and saves new settings, and starts a client with them.
    pub fn set_settings(&self, settings: Settings) -> Result<(), Failure> {
        settings.check()?;
        let client = client_for(&settings)?;
        settings.save().map_err(|e| Failure::new(e.to_string()))?;
        *lock(&self.client) = Arc::new(client);
        *lock(&self.settings) = settings;
        *lock(&self.notice) = None;
        Ok(())
    }

    /// Keeps a transfer and forwards its events, then its end, to the window under a new row id.
    pub fn register(self: &Arc<Self>, transfer: Transfer) -> u64 {
        let id = self.next_id();
        let transfer = Arc::new(transfer);
        lock(&self.transfers).insert(id, transfer.clone());
        let engine = Arc::clone(self);
        self.runtime.spawn(async move {
            while let Some(event) = transfer.next_event_async().await {
                ui::post(move |app| app.on_report(id, Report::Event(event)));
            }
            let end = match transfer.wait_async().await {
                Ok(Outcome::Received { path, .. }) => End::Received(path),
                Ok(Outcome::Sent(end)) => End::Sent(end),
                Err(error) => {
                    let failure = Failure::from(error);
                    End::Failed {
                        cancelled: failure.cancelled,
                        message: failure.message,
                    }
                }
            };
            lock(&engine.transfers).remove(&id);
            ui::post(move |app| app.on_report(id, Report::End(end)));
        });
        id
    }

    pub fn cancel(&self, id: u64) {
        if let Some(transfer) = lock(&self.transfers).get(&id) {
            transfer.cancel();
        }
    }

    /// Whether closing the window should keep the app in the tray: a transfer runs, a delivery is
    /// landing, or the app listens for its paired devices.
    pub fn busy(&self) -> bool {
        !lock(&self.transfers).is_empty() || self.devices.busy()
    }

    /// How many transfers and deliveries run now.
    pub fn running(&self) -> usize {
        lock(&self.transfers).len() + self.devices.running()
    }

    /// The folder received files go into.
    pub fn inbox(&self) -> PathBuf {
        lock(&self.settings).inbox()
    }
}

/// What the window says when the relay in the settings cannot be used.
fn fallback_note(relay: &str, error: &str) -> String {
    format!(
        "Sluice could not use the relay in your settings, {relay} ({error}). Until you change it \
         in Settings, it reaches other computers through n0's public relays."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fallback_names_the_relay_that_failed_and_the_one_in_use() {
        let note = fallback_note("https://relay.example", "bad address");
        assert!(
            note.contains("https://relay.example (bad address)"),
            "{note}"
        );
        assert!(note.contains("n0's public relays"), "{note}");
    }
}
