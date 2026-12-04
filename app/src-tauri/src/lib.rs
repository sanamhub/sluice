//! The desktop app: the engine runs in this process through `sluice-embed`, and the window talks to
//! it through the commands below. Every transfer runs in the background and reports to the window
//! as `transfer` events, with the same event objects `sluice --json` prints.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use serde::{Deserialize, Serialize};
use sluice_embed::{Client, ClientConfig, ReceiveConfig, SendConfig, Transfer};
use tauri::{AppHandle, Emitter, Manager, State};

mod settings;

use settings::Settings;

/// What the window holds: the client, the transfers it started, and the settings they ran with.
struct App {
    client: Mutex<Arc<Client>>,
    transfers: Mutex<HashMap<u64, Arc<Transfer>>>,
    next: AtomicU64,
    settings: Mutex<Settings>,
}

/// A failure as the window shows it: the error's kind and its message.
#[derive(Serialize)]
struct Failure {
    kind: String,
    message: String,
}

impl From<sluice_embed::Error> for Failure {
    fn from(error: sluice_embed::Error) -> Self {
        let json: serde_json::Value =
            serde_json::from_str(&sluice_embed::error_json(&error)).unwrap_or_default();
        Self {
            kind: json["kind"].as_str().unwrap_or("bug").to_string(),
            message: json["message"].as_str().unwrap_or_default().to_string(),
        }
    }
}

fn bug(message: impl ToString) -> Failure {
    Failure {
        kind: "bug".to_string(),
        message: message.to_string(),
    }
}

/// A send that is ready: its id for events and cancel, its ticket, and the ticket as a QR code.
#[derive(Serialize)]
struct Ready {
    id: u64,
    ticket: String,
    qr: String,
}

/// One message to the window about a transfer.
#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Report {
    Event { id: u64, event: serde_json::Value },
    Ended { id: u64, outcome: serde_json::Value },
    Failed { id: u64, kind: String, message: String },
}

fn client_for(settings: &Settings) -> Result<Client, sluice_embed::Error> {
    Client::new(ClientConfig {
        home: None,
        relay: settings.relay_url(),
        n0_relays: settings.uses_n0(),
    })
}

/// Starts forwarding a transfer's events to the window, then its end.
fn watch(app: AppHandle, id: u64, transfer: Arc<Transfer>) {
    tauri::async_runtime::spawn(async move {
        while let Some(event) = transfer.next_event_async().await {
            let event = serde_json::from_str(&event.json()).unwrap_or_default();
            let _ = app.emit("transfer", Report::Event { id, event });
        }
        let report = match transfer.wait_async().await {
            Ok(outcome) => Report::Ended {
                id,
                outcome: serde_json::from_str(&outcome.json()).unwrap_or_default(),
            },
            Err(error) => {
                let failure = Failure::from(error);
                Report::Failed {
                    id,
                    kind: failure.kind,
                    message: failure.message,
                }
            }
        };
        let _ = app.emit("transfer", report);
        if let Some(state) = app.try_state::<App>() {
            state.transfers.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        }
    });
}

fn register(app: &AppHandle, state: &App, transfer: Transfer) -> (u64, Arc<Transfer>) {
    let id = state.next.fetch_add(1, Ordering::Relaxed);
    let transfer = Arc::new(transfer);
    state
        .transfers
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(id, transfer.clone());
    watch(app.clone(), id, transfer.clone());
    (id, transfer)
}

fn current(state: &App) -> Arc<Client> {
    state.client.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[tauri::command]
async fn send(app: AppHandle, state: State<'_, App>, paths: Vec<String>) -> Result<Ready, Failure> {
    let client = current(&state);
    let keep = state.settings.lock().unwrap_or_else(|e| e.into_inner()).keep;
    // Preparing reads and hashes every file, so it runs off the window's thread.
    let transfer = tauri::async_runtime::spawn_blocking(move || {
        let paths: Vec<PathBuf> = paths.into_iter().map(Into::into).collect();
        client.send(&paths, &SendConfig { keep, expires_in: None })
    })
    .await
    .map_err(bug)??;
    let ticket = transfer.ticket().unwrap_or_default().to_string();
    let qr = qr_svg(&ticket);
    let (id, _) = register(&app, &state, transfer);
    Ok(Ready { id, ticket, qr })
}

#[derive(Deserialize)]
struct ReceiveRequest {
    ticket: String,
    out: Option<String>,
}

#[tauri::command]
async fn receive(
    app: AppHandle,
    state: State<'_, App>,
    request: ReceiveRequest,
) -> Result<u64, Failure> {
    let out = match request.out {
        Some(out) => PathBuf::from(out),
        None => state.settings.lock().unwrap_or_else(|e| e.into_inner()).inbox(),
    };
    let transfer = current(&state).receive(
        &request.ticket,
        &out,
        &ReceiveConfig {
            force: false,
            include: Vec::new(),
            mirrors: Vec::new(),
        },
    )?;
    Ok(register(&app, &state, transfer).0)
}

#[tauri::command]
async fn inspect(state: State<'_, App>, ticket: String) -> Result<serde_json::Value, Failure> {
    let client = current(&state);
    let listed = tauri::async_runtime::spawn_blocking(move || client.inspect(&ticket))
        .await
        .map_err(bug)??;
    serde_json::to_value(listed).map_err(bug)
}

#[tauri::command]
fn cancel(state: State<'_, App>, id: u64) {
    if let Some(transfer) = state.transfers.lock().unwrap_or_else(|e| e.into_inner()).get(&id) {
        transfer.cancel();
    }
}

#[tauri::command]
fn get_settings(state: State<'_, App>) -> Settings {
    state.settings.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[tauri::command]
fn set_settings(app: AppHandle, state: State<'_, App>, settings: Settings) -> Result<(), Failure> {
    settings.check()?;
    let client = client_for(&settings)?;
    settings.save(&app).map_err(bug)?;
    *state.client.lock().unwrap_or_else(|e| e.into_inner()) = Arc::new(client);
    *state.settings.lock().unwrap_or_else(|e| e.into_inner()) = settings;
    Ok(())
}

/// The ticket as an SVG QR code, drawn with the window's ink colour so it follows the theme.
fn qr_svg(text: &str) -> String {
    use qrcodegen::{QrCode, QrCodeEcc};
    let Ok(code) = QrCode::encode_text(text, QrCodeEcc::Medium) else {
        return String::new();
    };
    let size = code.size();
    let border = 2;
    let mut path = String::new();
    for y in 0..size {
        for x in 0..size {
            if code.get_module(x, y) {
                path.push_str(&format!("M{},{}h1v1h-1z", x + border, y + border));
            }
        }
    }
    let full = size + border * 2;
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {full} {full}" shape-rendering="crispEdges" role="img" aria-label="QR code of the ticket"><path d="{path}" fill="currentColor"/></svg>"#
    )
}

/// Builds and runs the app.
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let settings = Settings::load(app.handle());
            let client = client_for(&settings).or_else(|_| client_for(&Settings::default()))?;
            app.manage(App {
                client: Mutex::new(Arc::new(client)),
                transfers: Mutex::new(HashMap::new()),
                next: AtomicU64::new(1),
                settings: Mutex::new(settings),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            send,
            receive,
            inspect,
            cancel,
            get_settings,
            set_settings
        ])
        .run(tauri::generate_context!())
        .expect("the app failed to start");
}
