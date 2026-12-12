//! Settings: the relay, the inbox, how long a send serves, and the AI assistants.

use std::sync::Arc;

use slint::{ComponentHandle, SharedString};

use super::{App, pick, with};
use crate::platform::files::Pick;
use crate::settings::Settings;
use crate::{SettingsState, assistant};

/// What the dialog holds besides what it shows: the inbox chosen before Save.
#[derive(Default)]
pub struct View {
    inbox: Option<String>,
}

pub fn wire(app: &App) {
    app.window.on_settings_opened(|| with(load));
    let state = app.window.global::<SettingsState>();
    state.on_choose_inbox(|| {
        with(|app| {
            let title = "Choose where received files go";
            pick(app, Pick::Folder, title, |app, mut paths| {
                if let Some(path) = paths.pop() {
                    let text = path.display().to_string();
                    app.window
                        .global::<SettingsState>()
                        .set_inbox(text.as_str().into());
                    app.settings.borrow_mut().inbox = Some(text);
                }
            });
        });
    });
    state.on_save(|| with(save));
    state.on_add_claude(|| {
        with(|app| {
            let note = match assistant_root(app)
                .and_then(|root| assistant::add_to_claude_desktop(&root))
            {
                Ok(path) => format!(
                    "Added to {}. Restart Claude Desktop to use it.",
                    path.display()
                ),
                Err(message) => message,
            };
            app.window
                .global::<SettingsState>()
                .set_ai_note(note.into());
            show_assistants(app);
        });
    });
    state.on_copy_claude_code(|| {
        with(|app| {
            if let Ok(root) = assistant_root(app)
                && let Some(line) = assistant::describe(&root).claude_code
            {
                app.clipboard.copy(&line);
            }
        });
    });
}

fn load(app: &App) {
    let settings = app.engine.settings();
    let state = app.window.global::<SettingsState>();
    let (relay, url) = match settings.relay.as_str() {
        "n0" => (0, String::new()),
        "none" => (1, String::new()),
        url => (2, url.to_string()),
    };
    state.set_relay(relay);
    state.set_url(url.into());
    state.set_inbox(inbox_text(&settings).into());
    state.set_keep(i32::from(settings.keep.is_some()));
    // What went wrong with the settings at launch stays said here until they are saved.
    state.set_error(app.engine.notice().unwrap_or_default().into());
    state.set_ai_note(SharedString::new());
    app.settings.borrow_mut().inbox = None;
    show_assistants(app);
}

fn inbox_text(settings: &Settings) -> String {
    if settings.inbox.is_empty() {
        format!(
            "{} (Downloads, in a Sluice folder)",
            settings.inbox().display()
        )
    } else {
        settings.inbox.clone()
    }
}

/// The folder an assistant may work in: the inbox, made if it is not there yet.
fn assistant_root(app: &App) -> Result<std::path::PathBuf, String> {
    let root = app.engine.inbox();
    std::fs::create_dir_all(&root).map_err(|e| format!("cannot make {}: {e}", root.display()))?;
    Ok(root)
}

fn show_assistants(app: &App) {
    let found = assistant::describe(&app.engine.inbox());
    let state = app.window.global::<SettingsState>();
    state.set_ai_available(found.command.is_some());
    state.set_ai_in_claude(found.claude_desktop);
    state.set_ai_can_add_claude(found.can_add_to_claude_desktop);
    state.set_ai_has_code(found.claude_code.is_some());
}

fn save(app: &App) {
    let state = app.window.global::<SettingsState>();
    let mut settings = app.engine.settings();
    settings.relay = match state.get_relay() {
        0 => "n0".to_string(),
        1 => "none".to_string(),
        _ => state.get_url().trim().to_string(),
    };
    settings.keep = (state.get_keep() == 1).then_some(0);
    // The chosen folder is kept until a save succeeds, so a failed save can be tried again.
    if let Some(inbox) = app.settings.borrow().inbox.clone() {
        settings.inbox = inbox;
    }
    match app.engine.set_settings(settings) {
        Ok(()) => {
            app.settings.borrow_mut().inbox = None;
            state.set_error(SharedString::new());
            super::show_notice(app);
            app.window.set_settings_open(false);
            // The listener answers through the relay and into the inbox it was bound with.
            let engine = Arc::clone(&app.engine);
            app.engine
                .runtime
                .spawn(async move { crate::devices::restart(&engine).await });
            super::receive::refresh_save_to(app);
        }
        Err(failure) => state.set_error(failure.message.into()),
    }
}
