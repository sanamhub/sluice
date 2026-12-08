//! The window's side of the app. Everything here runs on the window's thread: a Slint component is
//! not `Send`, so work on other threads hands its result back through [`post`].

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::engine::{Engine, Report};
use crate::platform::files::{Clipboard, Pick};
use crate::rows::{Row, Rows};
use crate::{MainWindow, SluiceTray, TransferRow, TransfersState};

mod devices;
mod list;
mod receive;
mod send;
mod settings;
mod window;

pub use receive::open_link;
pub use window::show;

thread_local! {
    static APP: RefCell<Option<Rc<App>>> = const { RefCell::new(None) };
}

/// The window and the state behind it.
pub struct App {
    pub window: MainWindow,
    pub engine: Arc<Engine>,
    pub rows: RefCell<Rows>,
    model: Rc<VecModel<TransferRow>>,
    pub clipboard: Clipboard,
    pub send: RefCell<send::View>,
    pub receive: RefCell<receive::View>,
    pub devices: RefCell<devices::View>,
    pub settings: RefCell<settings::View>,
    tray: RefCell<Option<SluiceTray>>,
    /// A file or folder picker is open, so another is not.
    picking: Cell<bool>,
}

/// Runs `work` on the window's thread with the app, from any thread. Nothing happens once the app
/// has quit.
pub fn post(work: impl FnOnce(&App) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || with(work));
}

/// Runs `work` with the app, on the window's thread.
pub fn with(work: impl FnOnce(&App)) {
    let app = APP.with(|slot| slot.borrow().clone());
    if let Some(app) = app {
        work(&app);
    }
}

/// Builds the app around `window`, wires every panel and keeps it for [`with`].
pub fn start(window: MainWindow, engine: Arc<Engine>) {
    let model = Rc::new(VecModel::default());
    window
        .global::<TransfersState>()
        .set_rows(ModelRc::from(model.clone()));
    let app = Rc::new(App {
        window,
        engine,
        rows: RefCell::default(),
        model,
        clipboard: Clipboard::default(),
        send: RefCell::default(),
        receive: RefCell::default(),
        devices: RefCell::default(),
        settings: RefCell::default(),
        tray: RefCell::default(),
        picking: Cell::new(false),
    });
    APP.with(|slot| *slot.borrow_mut() = Some(Rc::clone(&app)));
    send::wire(&app);
    receive::wire(&app);
    devices::wire(&app);
    settings::wire(&app);
    window::wire(&app);
    wire_transfers(&app);
    show_notice(&app);
}

/// Shows what went wrong with the settings at launch, until they are saved.
pub fn show_notice(app: &App) {
    let notice = app.engine.notice().unwrap_or_default();
    app.window.set_notice(notice.into());
}

/// Opens the system's picker over the window, unless one is open already, and hands what it chose
/// to `done` on the window's thread. A cancelled picker hands nothing on.
pub fn pick(
    app: &App,
    kind: Pick,
    title: &str,
    done: impl FnOnce(&App, Vec<PathBuf>) + Send + 'static,
) {
    if app.picking.replace(true) {
        return;
    }
    let mut dialog = Some(rfd::AsyncFileDialog::new().set_title(title));
    // Over the window, so the picker is modal to it and comes up in front of it.
    app.window.window().with_winit_window(|window| {
        dialog = dialog.take().map(|dialog| dialog.set_parent(window));
    });
    let Some(dialog) = dialog else {
        app.picking.set(false);
        return;
    };
    let picked = crate::platform::files::pick(dialog, kind);
    app.engine.runtime.spawn(async move {
        let paths = picked.await;
        post(move |app| {
            app.picking.set(false);
            if !paths.is_empty() {
                done(app, paths);
            }
        });
    });
}

fn wire_transfers(app: &App) {
    let state = app.window.global::<TransfersState>();
    state.on_stop(|id| with(|app| app.engine.cancel(row_id(id))));
    state.on_reveal(|id| {
        with(|app| {
            let path = app
                .rows
                .borrow()
                .find(row_id(id))
                .and_then(|row| row.path.clone());
            if let Some(path) = path {
                crate::platform::files::reveal(&path);
            }
        });
    });
    state.on_retry(|id| with(|app| receive::retry(app, row_id(id))));
}

/// Row ids are small counters, so they fit the window's `int`.
fn row_id(id: i32) -> u64 {
    u64::try_from(id).unwrap_or_default()
}

fn slint_row(row: &Row) -> TransferRow {
    TransferRow {
        id: i32::try_from(row.id).unwrap_or(i32::MAX),
        sending: row.sending,
        name: row.name.as_str().into(),
        status: row.status().into(),
        level: row.level(),
        phase: row.phase_name().into(),
        can_stop: row.can_stop(),
        can_reveal: row.can_reveal(),
        can_retry: row.can_retry(),
    }
}

impl App {
    /// Adds a row at the top of the list and says it started.
    pub fn track(&self, id: u64, sending: bool, name: &str, total: u64, note: Option<String>) {
        let mut rows = self.rows.borrow_mut();
        rows.track(id, sending, name, total, note);
        rows.say_started(id);
        drop(rows);
        self.refresh_all();
    }

    /// One message from a transfer.
    pub fn on_report(&self, id: u64, report: Report) {
        let changed = match report {
            Report::Event(event) => self.rows.borrow_mut().apply(id, &event),
            Report::End(end) => {
                self.rows.borrow_mut().end(id, end);
                true
            }
        };
        if changed {
            self.refresh(id);
        }
    }

    /// A delivery from a paired device started landing.
    pub fn on_arrival(&self, id: u64, from: &str, name: &str, size: u64) {
        self.track(
            id,
            false,
            &format!("{name} from {from}"),
            size,
            Some(format!("{from} is sending")),
        );
    }

    /// Redraws the row `id`.
    fn refresh(&self, id: u64) {
        let rows = self.rows.borrow();
        match rows.index(id) {
            Some(at) if at < self.model.row_count() => {
                self.model.set_row_data(at, slint_row(&rows.rows[at]));
                self.speak(&rows.spoken);
            }
            _ => {
                drop(rows);
                self.refresh_all();
            }
        }
    }

    /// Brings the whole list up to date in place, so a focused row button keeps its focus.
    pub fn refresh_all(&self) {
        let rows = self.rows.borrow();
        let wanted: Vec<TransferRow> = rows.rows.iter().map(slint_row).collect();
        list::sync(&self.model, &wanted, |row| row.id);
        self.speak(&rows.spoken);
    }

    fn speak(&self, text: &str) {
        let state = self.window.global::<TransfersState>();
        if state.get_spoken() != text {
            state.set_spoken(text.into());
        }
    }
}
