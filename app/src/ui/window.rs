//! The window itself: the tray, closing to the tray while something runs, files dropped from other
//! apps, and bringing the window forward when a link opens the app.

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Duration;

use slint::winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent};
use slint::{CloseRequestResponse, ComponentHandle, Timer};

use super::{App, with};
use crate::{SendState, SluiceTray};

thread_local! {
    /// Files of one drop: winit reports each file of a drop as its own event.
    static DROPPED: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

pub fn wire(app: &App) {
    match SluiceTray::new() {
        Ok(tray) => {
            tray.on_open(|| with(show));
            tray.on_quit(|| {
                let _ = slint::quit_event_loop();
            });
            *app.tray.borrow_mut() = Some(tray);
        }
        Err(error) => eprintln!("sluice: no tray icon: {error}"),
    }

    // Closing the window while a transfer runs, or while the app listens for paired devices, hides
    // it to the tray, so a send keeps serving and a device can still deliver. With nothing running,
    // closing quits.
    app.window.window().on_close_requested(|| {
        let mut keep = false;
        with(|app| keep = app.engine.busy() && app.tray.borrow().is_some());
        if !keep {
            let _ = slint::quit_event_loop();
        }
        CloseRequestResponse::HideWindow
    });

    // The winit window exists once the event loop runs, so the drop filter is added then.
    let window = app.window.as_weak();
    Timer::single_shot(Duration::ZERO, move || {
        if let Some(window) = window.upgrade() {
            window
                .window()
                .on_winit_window_event(|_, event| on_winit_event(event));
        }
    });
}

fn on_winit_event(event: &WindowEvent) -> EventResult {
    match event {
        WindowEvent::HoveredFile(_) => {
            with(|app| app.window.global::<SendState>().set_drag_over(true));
        }
        WindowEvent::HoveredFileCancelled => {
            with(|app| app.window.global::<SendState>().set_drag_over(false));
        }
        WindowEvent::DroppedFile(path) => {
            let first = DROPPED.with(|files| {
                let mut files = files.borrow_mut();
                files.push(path.clone());
                files.len() == 1
            });
            // The rest of the drop arrives in the same turn of the loop; send them together.
            if first {
                Timer::single_shot(Duration::from_millis(50), || {
                    let paths = DROPPED.with(|files| std::mem::take(&mut *files.borrow_mut()));
                    with(|app| super::send::dropped(app, paths));
                });
            }
        }
        _ => {}
    }
    EventResult::Propagate
}

/// Shows, restores and focuses the window.
pub fn show(app: &App) {
    let _ = app.window.show();
    app.window.window().set_minimized(false);
    app.window
        .window()
        .with_winit_window(slint::winit_030::winit::window::Window::focus_window);
}
