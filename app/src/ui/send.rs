//! Send: files dropped on the window or chosen, sent to anyone with the link or delivered to a
//! paired computer.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use sluice_embed::SendConfig;

use super::{App, pick, post, with};
use crate::devices::Target;
use crate::engine::Failure;
use crate::links::SHARE_PAGE;
use crate::platform::files::Pick;
use crate::{SendStage, SendState};

/// What the Send panel holds besides what it shows.
#[derive(Default)]
pub struct View {
    preparing: bool,
    ticket: String,
    link: String,
    /// The computers this app delivers to, in the order the Send to choice lists them after
    /// "Anyone with the link".
    targets: Vec<Target>,
}

pub fn wire(app: &App) {
    let state = app.window.global::<SendState>();
    state.on_choose_files(|| {
        with(|app| pick(app, Pick::Files, "Choose files to send", start));
    });
    state.on_choose_folder(|| {
        with(|app| pick(app, Pick::Folder, "Choose a folder to send", start));
    });
    state.on_again(|| {
        with(|app| {
            let state = app.window.global::<SendState>();
            state.set_stage(SendStage::Idle);
            state.set_sent_to(SharedString::new());
            load_targets(app);
        });
    });
    state.on_copy_link(|| with(|app| app.clipboard.copy(&app.send.borrow().link)));
    state.on_copy_ticket(|| with(|app| app.clipboard.copy(&app.send.borrow().ticket)));
    load_targets(app);
}

/// Refreshes the Send to choice from the list of paired computers, read off the window's thread.
pub fn load_targets(app: &App) {
    app.engine.runtime.spawn_blocking(|| {
        let targets = crate::devices::targets();
        post(move |app| show_targets(app, targets));
    });
}

fn show_targets(app: &App, targets: Vec<Target>) {
    let mut names: Vec<SharedString> = vec!["Anyone with the link".into()];
    names.extend(targets.iter().map(|t| SharedString::from(t.name.as_str())));
    let state = app.window.global::<SendState>();
    let chosen = usize::try_from(state.get_target()).unwrap_or(0);
    if chosen >= names.len() {
        state.set_target(0);
    }
    state.set_targets(ModelRc::from(Rc::new(VecModel::from(names))));
    app.send.borrow_mut().targets = targets;
}

/// What Send says to files dropped or chosen while it still reads the last ones.
const BUSY: &str = "Wait for the current send to finish, then send these.";

/// `report.pdf`, or `report.pdf and 2 more`.
fn label(paths: &[PathBuf]) -> String {
    let first = paths
        .first()
        .and_then(|p| p.file_name())
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    match paths.len() {
        0 | 1 => first,
        n => format!("{first} and {} more", n - 1),
    }
}

/// Files dropped on the window.
pub fn dropped(app: &App, paths: Vec<PathBuf>) {
    let state = app.window.global::<SendState>();
    state.set_drag_over(false);
    if state.get_stage() == SendStage::Ready {
        state.set_stage(SendStage::Idle);
    }
    start(app, paths);
}

/// Reads and hashes `paths` off the window's thread, then shows the ticket or the delivery's row.
pub fn start(app: &App, paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    let state = app.window.global::<SendState>();
    if app.send.borrow().preparing {
        state.set_error(BUSY.into());
        return;
    }
    let label = label(&paths);
    state.set_error(SharedString::new());
    state.set_sent_to(SharedString::new());
    state.set_preparing(label.as_str().into());
    state.set_stage(SendStage::Preparing);
    let target = usize::try_from(state.get_target())
        .ok()
        .and_then(|i| i.checked_sub(1))
        .and_then(|i| app.send.borrow().targets.get(i).cloned());
    app.send.borrow_mut().preparing = true;

    let engine = Arc::clone(&app.engine);
    let keep = engine.settings().keep;
    app.engine.runtime.spawn_blocking(move || {
        let client = engine.client();
        let result = match &target {
            Some(target) => client.deliver(&paths, &target.id, folder_name(&paths).as_deref()),
            None => client.send(
                &paths,
                &SendConfig {
                    keep,
                    expires_in: None,
                },
            ),
        };
        let result = result.map_err(Failure::from);
        post(move |app| prepared(app, result, target, &label));
    });
}

/// One file lands in a folder named after it; several in one folder.
fn folder_name(paths: &[PathBuf]) -> Option<String> {
    match paths {
        [one] => Path::new(one)
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned()),
        _ => Some("Files".to_string()),
    }
}

fn prepared(
    app: &App,
    result: Result<sluice_embed::Transfer, Failure>,
    target: Option<Target>,
    label: &str,
) {
    app.send.borrow_mut().preparing = false;
    let state = app.window.global::<SendState>();
    let transfer = match result {
        Ok(transfer) => transfer,
        Err(failure) => {
            state.set_stage(SendStage::Idle);
            state.set_error(failure.message.into());
            return;
        }
    };
    state.set_error(SharedString::new());
    let ticket = transfer.ticket().unwrap_or_default().to_string();
    let id = app.engine.register(transfer);
    if let Some(target) = target {
        let name = format!("{label} to {}", target.name);
        let note = format!("Waiting for {} to connect", target.name);
        app.track(id, true, &name, 0, Some(note));
        state.set_stage(SendStage::Idle);
        state.set_sent_to(target.name.into());
        return;
    }
    app.track(id, true, label, 0, None);
    let link = format!("{SHARE_PAGE}{ticket}");
    state.set_qr(crate::qr::image(&link));
    state.set_link(link.as_str().into());
    state.set_stage(SendStage::Ready);
    let mut view = app.send.borrow_mut();
    view.ticket = ticket;
    view.link = link;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_send_is_named_for_its_first_file() {
        assert_eq!(label(&[PathBuf::from("/a/report.pdf")]), "report.pdf");
        assert_eq!(
            label(&[
                PathBuf::from("a.txt"),
                PathBuf::from("b.txt"),
                PathBuf::from("c")
            ]),
            "a.txt and 2 more"
        );
        assert_eq!(
            folder_name(&[PathBuf::from("/x/photo.jpg")]).as_deref(),
            Some("photo")
        );
        assert_eq!(
            folder_name(&[PathBuf::from("a"), PathBuf::from("b")]).as_deref(),
            Some("Files")
        );
    }
}
