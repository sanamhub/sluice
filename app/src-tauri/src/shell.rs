//! What the app does outside its window: the tray icon, staying open while a transfer runs, and
//! opening the tickets that `sluice://` links and the website's receive page hand it.

use std::sync::Mutex;

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Runtime, Url, WindowEvent};

/// The website page a shared link opens. The ticket rides in the fragment, which a browser never
/// sends to the server.
pub const SHARE_PAGE: &str = "https://sluicedrop.com/r#";

/// A ticket a link carried before the window was ready to take it.
#[derive(Default)]
pub struct Pending(pub Mutex<Option<String>>);

/// The ticket in a `sluice://` link or a share-page URL: the fragment, or a `ticket` query value.
pub fn ticket_in(url: &Url) -> Option<String> {
    let ticket = url.fragment().map(str::to_string).or_else(|| {
        url.query_pairs()
            .find(|(key, _)| key == "ticket")
            .map(|(_, value)| value.into_owned())
    })?;
    let ticket = ticket.trim();
    ticket.starts_with("sluice1").then(|| ticket.to_string())
}

/// Hands the window a ticket from a link, and brings the window forward.
pub fn open_links<R: Runtime>(app: &AppHandle<R>, urls: &[Url]) {
    let Some(ticket) = urls.iter().find_map(ticket_in) else {
        return;
    };
    if let Some(pending) = app.try_state::<Pending>() {
        *pending.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(ticket.clone());
    }
    let _ = app.emit("open-ticket", ticket);
    show(app);
}

/// Shows, restores and focuses the main window.
pub fn show<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// The tray icon: a click opens the window, and its menu opens it or quits.
pub fn tray<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Sluice", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Sluice", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("Sluice")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

/// Closing the window while a transfer runs, or while the app listens for paired devices, hides it
/// to the tray, so a send keeps serving, a receive keeps going and a device can still deliver; with
/// nothing running, closing quits.
pub fn on_window_event<R: Runtime>(window: &tauri::Window<R>, event: &WindowEvent, busy: bool) {
    if let WindowEvent::CloseRequested { api, .. } = event
        && busy
    {
        api.prevent_close();
        let _ = window.hide();
        let _ = window.emit("hidden-to-tray", ());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ticket_comes_from_the_fragment_or_the_query_and_nothing_else_is_one() {
        let ticket = "sluice1abc";
        for url in [
            format!("sluice://receive#{ticket}"),
            format!("sluice://receive?ticket={ticket}"),
            format!("{SHARE_PAGE}{ticket}"),
        ] {
            assert_eq!(
                ticket_in(&url.parse().unwrap()).as_deref(),
                Some(ticket),
                "{url}"
            );
        }
        for url in [
            "sluice://receive",
            "sluice://receive#hello",
            "https://sluicedrop.com/r",
        ] {
            assert_eq!(ticket_in(&url.parse().unwrap()), None, "{url}");
        }
    }
}
