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

mod assistant;
mod devices;
mod settings;
mod shell;

use settings::Settings;

/// What the window holds: the client, the transfers it started, and the settings they ran with.
struct App {
    client: Mutex<Arc<Client>>,
    transfers: Mutex<HashMap<u64, Arc<Transfer>>>,
    next: AtomicU64,
    settings: Mutex<Settings>,
}

impl App {
    /// The next id for a row in the window, shared by transfers and deliveries.
    fn next_id(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }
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

/// A send that is ready: its id for events and cancel, its ticket, the link that opens it, and the
/// link as a QR code, so a phone's camera lands on the receive page.
#[derive(Serialize)]
struct Ready {
    id: u64,
    ticket: String,
    link: String,
    qr: String,
}

/// One message to the window about a transfer.
#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Report {
    Event {
        id: u64,
        event: serde_json::Value,
    },
    Ended {
        id: u64,
        outcome: serde_json::Value,
    },
    Failed {
        id: u64,
        kind: String,
        message: String,
    },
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
            state
                .transfers
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&id);
        }
    });
}

fn register(app: &AppHandle, state: &App, transfer: Transfer) -> (u64, Arc<Transfer>) {
    let id = state.next_id();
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
    state
        .client
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

#[tauri::command]
async fn send(app: AppHandle, state: State<'_, App>, paths: Vec<String>) -> Result<Ready, Failure> {
    let client = current(&state);
    let keep = state
        .settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .keep;
    // Preparing reads and hashes every file, so it runs off the window's thread.
    let transfer = tauri::async_runtime::spawn_blocking(move || {
        let paths: Vec<PathBuf> = paths.into_iter().map(Into::into).collect();
        client.send(
            &paths,
            &SendConfig {
                keep,
                expires_in: None,
            },
        )
    })
    .await
    .map_err(bug)??;
    let ticket = transfer.ticket().unwrap_or_default().to_string();
    let link = format!("{}{ticket}", shell::SHARE_PAGE);
    let qr = qr_svg(&link);
    let (id, _) = register(&app, &state, transfer);
    Ok(Ready {
        id,
        ticket,
        link,
        qr,
    })
}

/// Delivers files to a computer this app paired with. The row's id comes back at once.
#[tauri::command]
async fn deliver(
    app: AppHandle,
    state: State<'_, App>,
    paths: Vec<String>,
    device: String,
) -> Result<u64, Failure> {
    let client = current(&state);
    // One file lands in a folder named after it; several in one folder.
    let name = match paths.as_slice() {
        [one] => std::path::Path::new(one)
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned()),
        _ => Some("Files".to_string()),
    };
    let transfer = tauri::async_runtime::spawn_blocking(move || {
        let paths: Vec<PathBuf> = paths.into_iter().map(Into::into).collect();
        client.deliver(&paths, &device, name.as_deref())
    })
    .await
    .map_err(bug)??;
    Ok(register(&app, &state, transfer).0)
}

/// Both device lists.
#[tauri::command]
async fn devices(state: State<'_, devices::Devices>) -> Result<devices::Overview, Failure> {
    Ok(devices::overview(&state).await?)
}

/// A pairing code for another device, so it can deliver here.
#[tauri::command]
async fn invite_device(
    app: AppHandle,
    label: Option<String>,
) -> Result<devices::Invitation, Failure> {
    Ok(devices::invite(&app, label).await?)
}

/// Pairs with another computer from the code it showed. Returns the name it is kept under.
#[tauri::command]
async fn join_device(ticket: String, name: Option<String>) -> Result<String, Failure> {
    Ok(devices::join(&ticket, name).await?)
}

#[tauri::command]
async fn forget_trusted(app: AppHandle, id: String) -> Result<(), Failure> {
    Ok(devices::forget_trusted(&app, &id).await?)
}

#[tauri::command]
fn rename_trusted(id: String, label: String) -> Result<(), Failure> {
    Ok(devices::rename_trusted(&id, &label)?)
}

#[tauri::command]
fn forget_target(id: String) -> Result<(), Failure> {
    Ok(devices::forget_target(&id)?)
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
        None => state
            .settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .inbox(),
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
    if let Some(transfer) = state
        .transfers
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&id)
    {
        transfer.cancel();
    }
}

/// The folder an assistant may work in: the inbox, made if it is not there yet.
fn assistant_root(state: &App) -> Result<PathBuf, Failure> {
    let root = state
        .settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .inbox();
    std::fs::create_dir_all(&root).map_err(bug)?;
    Ok(root)
}

/// The command lines that give an assistant Sluice, and whether Claude Desktop has it already.
#[tauri::command]
fn assistants(state: State<'_, App>) -> Result<assistant::Assistants, Failure> {
    Ok(assistant::describe(&assistant_root(&state)?))
}

/// Adds Sluice to Claude Desktop, working in the inbox. Returns the config file it changed.
#[tauri::command]
fn add_to_claude_desktop(state: State<'_, App>) -> Result<String, Failure> {
    let root = assistant_root(&state)?;
    assistant::add_to_claude_desktop(&root)
        .map(|path| path.display().to_string())
        .map_err(|message| Failure {
            kind: "policy".to_string(),
            message,
        })
}

/// The ticket a link opened the app with, once: the window asks when it loads.
#[tauri::command]
fn take_opened_ticket(pending: State<'_, shell::Pending>) -> Option<String> {
    pending.0.lock().unwrap_or_else(|e| e.into_inner()).take()
}

#[tauri::command]
fn get_settings(state: State<'_, App>) -> Settings {
    state
        .settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

#[tauri::command]
fn set_settings(app: AppHandle, state: State<'_, App>, settings: Settings) -> Result<(), Failure> {
    settings.check()?;
    let client = client_for(&settings)?;
    settings.save(&app).map_err(bug)?;
    *state.client.lock().unwrap_or_else(|e| e.into_inner()) = Arc::new(client);
    *state.settings.lock().unwrap_or_else(|e| e.into_inner()) = settings;
    // The listener answers through the relay and into the inbox it was bound with.
    let app = app.clone();
    tauri::async_runtime::spawn(async move { devices::restart(&app).await });
    Ok(())
}

/// Text as an SVG QR code, drawn with the window's ink colour so it follows the theme.
pub(crate) fn qr_svg(text: &str) -> String {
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
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {full} {full}" shape-rendering="crispEdges" role="img" aria-label="QR code of the link"><path d="{path}" fill="currentColor"/></svg>"#
    )
}

/// Builds and runs the app.
pub fn run() {
    tauri::Builder::default()
        // A second launch, from a link or a double click, hands its link to this one and exits.
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            let urls: Vec<_> = args.iter().filter_map(|a| a.parse().ok()).collect();
            shell::open_links(app, &urls);
            shell::show(app);
        }))
        .plugin(tauri_plugin_deep_link::init())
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
            app.manage(shell::Pending::default());
            app.manage(devices::Devices::default());
            devices::start_if_trusted(app.handle());
            shell::tray(app.handle())?;
            use tauri_plugin_deep_link::DeepLinkExt;
            // Installed builds register `sluice://` themselves; a development run registers it here.
            #[cfg(any(windows, target_os = "linux"))]
            let _ = app.deep_link().register_all();
            if let Ok(Some(urls)) = app.deep_link().get_current() {
                shell::open_links(app.handle(), &urls);
            }
            let handle = app.handle().clone();
            app.deep_link()
                .on_open_url(move |event| shell::open_links(&handle, &event.urls()));
            Ok(())
        })
        .on_window_event(|window, event| {
            let busy = window.try_state::<App>().is_some_and(|state| {
                !state
                    .transfers
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .is_empty()
            }) || window
                .try_state::<devices::Devices>()
                .is_some_and(|devices| devices.busy());
            shell::on_window_event(window, event, busy);
        })
        .invoke_handler(tauri::generate_handler![
            send,
            receive,
            inspect,
            cancel,
            take_opened_ticket,
            assistants,
            add_to_claude_desktop,
            deliver,
            devices,
            invite_device,
            join_device,
            forget_trusted,
            rename_trusted,
            forget_target,
            get_settings,
            set_settings
        ])
        .run(tauri::generate_context!())
        .expect("the app failed to start");
}
