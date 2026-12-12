//! The Sluice desktop app: a Slint window over the engine, which runs in this process through
//! `sluice-embed` (ADR 0009). This file wires the parts together and runs the event loop.

// No console window behind the app on Windows in a release build.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assistant;
mod atomic;
mod devices;
mod engine;
mod format;
mod links;
mod platform;
mod qr;
mod rows;
mod settings;
#[cfg(feature = "snapshot")]
mod snapshot;
mod ui;

/// The code Slint generates from `ui/app.slint`. It is not written by hand, so the crate's lints do
/// not apply to it.
#[allow(clippy::all, clippy::pedantic, unsafe_code, unused_qualifications)]
mod window {
    slint::include_modules!();
}

use std::process::ExitCode;
use std::sync::Arc;

use slint::ComponentHandle;

pub use window::*;

use crate::engine::Engine;
use crate::platform::instance::{self, Claim};
use crate::settings::Settings;

fn main() -> ExitCode {
    #[cfg(feature = "snapshot")]
    if let Some(dir) = std::env::args().skip_while(|a| a != "--snapshot").nth(1) {
        return match snapshot::run(std::path::Path::new(&dir)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("snapshot: {error}");
                ExitCode::FAILURE
            }
        };
    }
    // A link the system started the app with: `sluice://receive#<ticket>` or a share-page URL.
    let links: Vec<String> = std::env::args()
        .skip(1)
        .filter(|arg| arg.starts_with("sluice:") || arg.starts_with("https://"))
        .collect();

    let listener = match instance::claim(&links) {
        Ok(Claim::Primary(listener)) => Some(listener),
        Ok(Claim::Secondary) => return ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("sluice: running without the one-instance check: {error}");
            None
        }
    };
    platform::register::register();

    let loaded = Settings::load();
    let engine = match Engine::new(loaded.settings, loaded.problem) {
        Ok(engine) => Arc::new(engine),
        Err(error) => {
            eprintln!("sluice: cannot start the engine: {error}");
            return ExitCode::FAILURE;
        }
    };
    let window = match MainWindow::new() {
        Ok(window) => window,
        Err(error) => {
            eprintln!("sluice: cannot open the window: {error}");
            return ExitCode::FAILURE;
        }
    };
    // In a Flatpak the desktop file is named for the app id, and the window manager matches the
    // window to it by this id. Elsewhere the id stays the binary's name, which the `.deb`'s
    // desktop file matches.
    #[cfg(target_os = "linux")]
    if let Some(id) = std::env::var_os("FLATPAK_ID")
        && let Err(error) = slint::set_xdg_app_id(id.to_string_lossy().as_ref())
    {
        eprintln!("sluice: could not set the window's app id: {error}");
    }
    window.global::<Theme>().set_mono(MONO.into());
    ui::start(window, Arc::clone(&engine));
    devices::start_if_trusted(&engine);

    if let Some(listener) = listener {
        instance::serve(listener, |links| {
            ui::post(move |app| opened(app, &links));
        });
    }
    #[cfg(target_os = "macos")]
    platform::macos::listen(|link| ui::with(|app| opened(app, &[link])));

    ui::with(|app| opened(app, &links));
    let result = slint::run_event_loop_until_quit();
    if let Err(error) = &result {
        eprintln!("sluice: the window stopped: {error}");
    }
    // The runtime's tasks hold the engine; ending here skips dropping a runtime they still use.
    std::process::exit(i32::from(result.is_err()));
}

/// Brings the window forward and hands it the tickets of `links`.
fn opened(app: &ui::App, links: &[String]) {
    ui::show(app);
    for link in links {
        ui::open_link(app, link);
    }
}

/// A monospaced face every system of the kind has, for tickets and codes.
#[cfg(windows)]
const MONO: &str = "Consolas";
#[cfg(target_os = "macos")]
const MONO: &str = "Menlo";
#[cfg(not(any(windows, target_os = "macos")))]
const MONO: &str = "DejaVu Sans Mono";
