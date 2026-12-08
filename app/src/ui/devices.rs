//! My devices: the two lists, a pairing code for another device, and pairing with another computer.

use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use sluice_core::Error;

use super::{App, post, with};
use crate::devices::{self as engine_devices, Overview};
use crate::{DeviceRow, DevicesState, MainWindow};

/// What the dialog holds besides what it shows.
#[derive(Default)]
pub struct View {
    /// When the pairing code on screen stops working, in UTC milliseconds.
    expires_ms: Option<u64>,
    ticket: String,
    /// Ticks once a second while a code is on screen.
    clock: Option<Timer>,
}

pub fn wire(app: &App) {
    app.window.on_devices_opened(|| with(load));
    // However the dialog closes, a code on screen goes with it and its clock stops.
    app.window.on_devices_closed(|| with(end_invitation));
    let state = app.window.global::<DevicesState>();
    state.on_join(|| with(join));
    state.on_invite(|| with(invite));
    state.on_copy_invite(|| with(|app| app.clipboard.copy(&app.devices.borrow().ticket)));
    state.on_invite_done(|| with(end_invitation));
    state.on_forget_target(|id| {
        with(|app| {
            let id = id.to_string();
            change(app, move |_| engine_devices::drop_target(&id));
        });
    });
    state.on_rename(|id| {
        with(|app| {
            let state = app.window.global::<DevicesState>();
            let label = state.get_new_label().to_string();
            state.set_renaming(SharedString::new());
            let id = id.to_string();
            change(app, move |_| engine_devices::relabel(&id, &label));
        });
    });
    state.on_forget_trusted(|id| {
        with(|app| {
            let id = id.to_string();
            change(app, move |engine| engine_devices::untrust(engine, &id));
        });
    });
}

/// Runs a change to a list off the window's thread, since it writes a file, then shows how it went.
fn change(
    app: &App,
    work: impl FnOnce(&Arc<crate::engine::Engine>) -> Result<(), Error> + Send + 'static,
) {
    let engine = Arc::clone(&app.engine);
    app.engine.runtime.spawn_blocking(move || {
        let result = work(&engine);
        post(move |app| after(app, result.map(|()| None)));
    });
}

/// Reads both lists in the background, then shows them.
fn load(app: &App) {
    let state = app.window.global::<DevicesState>();
    state.set_error(SharedString::new());
    state.set_joined(SharedString::new());
    let engine = Arc::clone(&app.engine);
    app.engine.runtime.spawn_blocking(move || {
        let result = engine_devices::overview(&engine.devices);
        post(move |app| match result {
            Ok(overview) => show(app, &overview),
            Err(error) => app
                .window
                .global::<DevicesState>()
                .set_error(error.to_string().into()),
        });
    });
}

fn show(app: &App, overview: &Overview) {
    let state = app.window.global::<DevicesState>();
    let targets: Vec<DeviceRow> = overview
        .targets
        .iter()
        .map(|t| row(&t.id, &t.name, t.paired_ms))
        .collect();
    let trusted: Vec<DeviceRow> = overview
        .trusted
        .iter()
        .map(|t| row(&t.id, &t.label, t.paired_ms))
        .collect();
    state.set_targets(ModelRc::from(Rc::new(VecModel::from(targets))));
    state.set_trusted(ModelRc::from(Rc::new(VecModel::from(trusted))));
    state.set_listening(overview.listening);
    if let Some(problem) = &overview.problem
        && state.get_error().is_empty()
    {
        state.set_error(problem.as_str().into());
    }
    state.set_loaded(true);
    super::send::load_targets(app);
}

fn row(id: &str, name: &str, paired_ms: u64) -> DeviceRow {
    DeviceRow {
        id: id.into(),
        name: name.into(),
        meta: format!("paired {}", date(paired_ms)).into(),
    }
}

/// `5 Dec 2026`, from UTC milliseconds.
fn date(ms: u64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let days = i64::try_from(ms / 86_400_000).unwrap_or(0);
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let name = MONTHS[usize::try_from(month - 1).unwrap_or(0)];
    format!("{day} {name} {year}")
}

/// Shows the outcome of a change and reads the lists again.
fn after(app: &App, result: Result<Option<String>, Error>) {
    let state = app.window.global::<DevicesState>();
    match result {
        Ok(Some(joined)) => state.set_joined(joined.into()),
        Ok(None) => {}
        Err(error) => state.set_error(error.to_string().into()),
    }
    load(app);
}

fn join(app: &App) {
    let state = app.window.global::<DevicesState>();
    let code = state.get_code().trim().to_string();
    if code.is_empty() || state.get_joining() {
        return;
    }
    let name = Some(state.get_code_name().to_string());
    state.set_joining(true);
    state.set_error(SharedString::new());
    state.set_joined(SharedString::new());
    app.engine.runtime.spawn(async move {
        let result = engine_devices::join(&code, name).await;
        post(move |app| {
            let state = app.window.global::<DevicesState>();
            state.set_joining(false);
            if result.is_ok() {
                state.set_code(SharedString::new());
                state.set_code_name(SharedString::new());
            }
            after(app, result.map(Some));
        });
    });
}

fn invite(app: &App) {
    let state = app.window.global::<DevicesState>();
    if state.get_inviting() {
        return;
    }
    let label = Some(state.get_invite_label().to_string());
    state.set_inviting(true);
    state.set_error(SharedString::new());
    let engine = Arc::clone(&app.engine);
    app.engine.runtime.spawn(async move {
        let result = engine_devices::invite(&engine, label).await;
        post(move |app| {
            app.window.global::<DevicesState>().set_inviting(false);
            match result {
                // A code made after the dialog closed is not shown, so no clock runs unseen.
                Ok(_) if !app.window.get_devices_open() => {}
                Ok(invitation) => {
                    show_invitation(app, invitation.ticket, invitation.expires_ms);
                    load(app);
                }
                Err(error) => after(app, Err(error)),
            }
        });
    });
}

fn show_invitation(app: &App, ticket: String, expires_ms: u64) {
    let state = app.window.global::<DevicesState>();
    state.set_invite_qr(crate::qr::image(&ticket));
    state.set_invite_ticket(ticket.as_str().into());
    state.set_has_invitation(true);
    let clock = Timer::default();
    let window = app.window.as_weak();
    clock.start(TimerMode::Repeated, Duration::from_secs(1), move || {
        if let Some(window) = window.upgrade() {
            tick(&window, expires_ms);
        }
    });
    tick(&app.window, expires_ms);
    let mut view = app.devices.borrow_mut();
    view.ticket = ticket;
    view.expires_ms = Some(expires_ms);
    view.clock = Some(clock);
}

fn tick(window: &MainWindow, expires_ms: u64) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    window
        .global::<DevicesState>()
        .set_invite_left(time_left(expires_ms.saturating_sub(now) / 1000).into());
}

/// `Works for 9:05 more, once.`, or that the code expired.
fn time_left(seconds: u64) -> String {
    if seconds == 0 {
        return "This code has expired.".to_string();
    }
    format!("Works for {}:{:02} more, once.", seconds / 60, seconds % 60)
}

fn end_invitation(app: &App) {
    app.window
        .global::<DevicesState>()
        .set_has_invitation(false);
    *app.devices.borrow_mut() = View::default();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_countdowns_read_plainly() {
        assert_eq!(date(0), "1 Jan 1970");
        assert_eq!(date(1_796_428_800_000), "5 Dec 2026");
        assert_eq!(date(951_782_400_000), "29 Feb 2000");
        assert_eq!(time_left(545), "Works for 9:05 more, once.");
        assert_eq!(time_left(0), "This code has expired.");
    }
}
