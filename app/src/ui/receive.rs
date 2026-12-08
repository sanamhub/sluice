//! Receive: a pasted or opened ticket, what it offers, and the receive itself.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use sluice_embed::{Listed, ReceiveConfig};

use super::{App, pick, post, with};
use crate::engine::Failure;
use crate::format::{count, size};
use crate::links::{looks_like_ticket, ticket_in, ticket_in_url};
use crate::platform::files::Pick;
use crate::rows::Retry;
use crate::{ReceiveStage, ReceiveState};

/// What the Receive panel holds besides what it shows.
#[derive(Default)]
pub struct View {
    /// Bumped by each edit, so an answer to an older ticket is dropped.
    asked: u64,
    offer: Option<Offer>,
    /// The folder chosen for this receive; `None` is the inbox.
    out: Option<PathBuf>,
    /// Waits for typing to pause before the sender is asked, so each key does not dial it.
    pause: Timer,
}

/// What Receive says to text that holds no ticket.
const NOT_A_TICKET: &str = "That is not a Sluice ticket or link. A ticket starts with sluice1.";
/// How long typing pauses before the sender is asked what a ticket offers.
const PAUSE: Duration = Duration::from_millis(300);

struct Offer {
    ticket: String,
    title: String,
    total: u64,
}

pub fn wire(app: &App) {
    let state = app.window.global::<ReceiveState>();
    state.on_edited(|text| with(|app| check(app, text.as_str())));
    state.on_choose_out(|| {
        with(|app| {
            pick(
                app,
                Pick::Folder,
                "Choose where to save",
                |app, mut paths| {
                    if let Some(path) = paths.pop() {
                        app.window
                            .global::<ReceiveState>()
                            .set_save_to(path.display().to_string().into());
                        app.receive.borrow_mut().out = Some(path);
                    }
                },
            );
        });
    });
    state.on_take(|| with(take));
    show_save_to(app);
}

/// Shows where the next receive saves, after the inbox changed.
pub fn refresh_save_to(app: &App) {
    show_save_to(app);
}

fn show_save_to(app: &App) {
    let out = app.receive.borrow().out.clone();
    let text = match out {
        Some(path) => path.display().to_string(),
        None => app.engine.inbox().display().to_string(),
    };
    app.window.global::<ReceiveState>().set_save_to(text.into());
}

/// A `sluice://` link or the website's receive page opened the app with a ticket.
pub fn open_link(app: &App, link: &str) {
    let state = app.window.global::<ReceiveState>();
    let Some(ticket) = ticket_in_url(link) else {
        app.receive.borrow_mut().asked += 1;
        state.set_stage(ReceiveStage::Empty);
        state.set_error(NOT_A_TICKET.into());
        return;
    };
    state.set_text(ticket.as_str().into());
    check(app, &ticket);
}

/// Asks the sender what the ticket offers, once the text looks like one.
fn check(app: &App, text: &str) {
    let state = app.window.global::<ReceiveState>();
    state.set_error(SharedString::new());
    let asked = {
        let mut view = app.receive.borrow_mut();
        view.asked += 1;
        view.offer = None;
        view.asked
    };
    if !looks_like_ticket(text) {
        app.receive.borrow().pause.stop();
        state.set_stage(ReceiveStage::Empty);
        if !text.trim().is_empty() {
            state.set_error(NOT_A_TICKET.into());
        }
        return;
    }
    state.set_stage(ReceiveStage::Checking);
    let ticket = ticket_in(text).to_string();
    // Each edit starts the pause again; the sender is asked once typing stops.
    app.receive
        .borrow()
        .pause
        .start(TimerMode::SingleShot, PAUSE, move || {
            let ticket = ticket.clone();
            with(move |app| inspect(app, asked, ticket));
        });
}

/// Asks the sender what `ticket` offers, unless the text changed since.
fn inspect(app: &App, asked: u64, ticket: String) {
    if app.receive.borrow().asked != asked {
        return;
    }
    let engine = Arc::clone(&app.engine);
    app.engine.runtime.spawn_blocking(move || {
        let result = engine.client().inspect(&ticket).map_err(Failure::from);
        post(move |app| offered(app, asked, ticket, result));
    });
}

fn offered(app: &App, asked: u64, ticket: String, result: Result<Vec<Listed>, Failure>) {
    if app.receive.borrow().asked != asked {
        return;
    }
    let state = app.window.global::<ReceiveState>();
    let listed = match result {
        Ok(listed) => listed,
        Err(failure) => {
            state.set_stage(ReceiveStage::Empty);
            state.set_error(failure.message.into());
            return;
        }
    };
    let summary = Summary::of(&listed);
    state.set_title(summary.title.as_str().into());
    state.set_sum(summary.sum.into());
    let shown: Vec<SharedString> = if summary.top.len() > 1 {
        summary
            .top
            .iter()
            .take(4)
            .map(|n| n.as_str().into())
            .collect()
    } else {
        Vec::new()
    };
    state.set_items(ModelRc::from(Rc::new(VecModel::from(shown))));
    let more = summary.top.len().saturating_sub(4);
    state.set_more(if summary.top.len() > 4 {
        format!("and {more} more").into()
    } else {
        SharedString::new()
    });
    show_save_to(app);
    state.set_stage(ReceiveStage::Offer);
    app.receive.borrow_mut().offer = Some(Offer {
        ticket,
        title: summary.title,
        total: summary.total,
    });
}

/// What a ticket offers, as the panel says it.
struct Summary {
    title: String,
    sum: String,
    top: Vec<String>,
    total: u64,
}

impl Summary {
    fn of(listed: &[Listed]) -> Self {
        let files: Vec<&Listed> = listed.iter().filter(|e| e.kind == "file").collect();
        // The sizes come from the sender, so a sum that would overflow stops at the top.
        let total = files
            .iter()
            .map(|e| e.size)
            .fold(0_u64, u64::saturating_add);
        let mut seen = BTreeSet::new();
        let top: Vec<String> = listed
            .iter()
            .filter_map(|e| e.path.split('/').next())
            .filter(|name| seen.insert(name.to_string()))
            .map(str::to_string)
            .collect();
        let title = match top.as_slice() {
            [one] => one.clone(),
            many => format!("{} items", many.len()),
        };
        let sum = if files.len() == 1 {
            size(total)
        } else {
            format!("{}, {}", count(files.len(), "file", "files"), size(total))
        };
        Self {
            title,
            sum,
            top,
            total,
        }
    }
}

fn take(app: &App) {
    let Some(offer) = app.receive.borrow_mut().offer.take() else {
        return;
    };
    let retry = Retry {
        ticket: offer.ticket,
        out: app.receive.borrow().out.clone(),
        name: offer.title,
        size: offer.total,
    };
    let state = app.window.global::<ReceiveState>();
    match begin(app, &retry) {
        Ok(_) => {
            state.set_text(SharedString::new());
            state.set_stage(ReceiveStage::Empty);
            app.receive.borrow_mut().out = None;
            show_save_to(app);
        }
        Err(failure) => {
            state.set_error(failure.message.into());
            app.receive.borrow_mut().offer = Some(Offer {
                ticket: retry.ticket,
                title: retry.name,
                total: retry.size,
            });
        }
    }
}

/// Starts a receive and its row, which keeps what it needs to try again.
fn begin(app: &App, retry: &Retry) -> Result<u64, Failure> {
    let out = retry.out.clone().unwrap_or_else(|| app.engine.inbox());
    let transfer = app.engine.client().receive(
        &retry.ticket,
        &out,
        &ReceiveConfig {
            force: false,
            include: Vec::new(),
            mirrors: Vec::new(),
        },
    )?;
    let id = app.engine.register(transfer);
    app.track(id, false, &retry.name, retry.size, None);
    app.rows.borrow_mut().set_retry(id, retry.clone());
    app.refresh_all();
    Ok(id)
}

/// Starts a failed receive again in its row's place: it resumes from what it already holds.
pub fn retry(app: &App, id: u64) {
    let Some(retry) = app.rows.borrow().find(id).and_then(|row| row.retry.clone()) else {
        return;
    };
    match begin(app, &retry) {
        Ok(fresh) => {
            app.rows.borrow_mut().replace(id, fresh);
            app.refresh_all();
        }
        Err(failure) => {
            app.window
                .global::<ReceiveState>()
                .set_error(failure.message.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, kind: &str, size: u64) -> Listed {
        Listed {
            path: path.to_string(),
            kind: kind.to_string(),
            size,
            mtime_ms: 0,
        }
    }

    #[test]
    fn one_file_is_named_and_a_folder_is_counted() {
        let one = Summary::of(&[entry("report.pdf", "file", 4_200_000)]);
        assert_eq!(
            (one.title.as_str(), one.sum.as_str()),
            ("report.pdf", "4.2 MB")
        );
        let tree = Summary::of(&[
            entry("photos", "dir", 0),
            entry("photos/a.jpg", "file", 1_000_000),
            entry("photos/b.jpg", "file", 2_000_000),
        ]);
        assert_eq!(
            (tree.title.as_str(), tree.sum.as_str()),
            ("photos", "2 files, 3.0 MB")
        );
        let several = Summary::of(&[entry("a.txt", "file", 1), entry("b.txt", "file", 2)]);
        assert_eq!(several.title, "2 items");
        assert_eq!(several.top, ["a.txt", "b.txt"]);
    }

    #[test]
    fn sizes_a_sender_makes_up_cannot_overflow_the_sum() {
        let huge = Summary::of(&[
            entry("a", "file", u64::MAX),
            entry("b", "file", u64::MAX),
            entry("c", "file", 7),
        ]);
        assert_eq!(huge.total, u64::MAX);
    }
}
