//! The system's file and folder pickers, the folder a file is in, and the clipboard.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;

/// What a picker chooses.
#[derive(Clone, Copy)]
pub enum Pick {
    Files,
    Folder,
}

/// What a picker hands back once it closes: the chosen paths, or none when it was cancelled.
pub type Picked = Pin<Box<dyn Future<Output = Vec<PathBuf>> + Send>>;

/// Opens the system's picker now and returns what it chose, to await off the window's thread.
/// On Linux the picker is the XDG portal over D-Bus, which rfd drives itself; on macOS it must be
/// opened on the main thread, which is why this opens it and only the waiting moves.
pub fn pick(dialog: rfd::AsyncFileDialog, kind: Pick) -> Picked {
    match kind {
        Pick::Files => {
            let chosen = dialog.pick_files();
            Box::pin(async move {
                chosen
                    .await
                    .map(|files| files.iter().map(|f| f.path().to_path_buf()).collect())
                    .unwrap_or_default()
            })
        }
        Pick::Folder => {
            let chosen = dialog.pick_folder();
            Box::pin(async move {
                chosen
                    .await
                    .map(|folder| vec![folder.path().to_path_buf()])
                    .unwrap_or_default()
            })
        }
    }
}

/// Opens the folder `path` is in, with `path` selected where the system can do that.
pub fn reveal(path: &Path) {
    #[cfg(windows)]
    let launched = {
        let mut select = std::ffi::OsString::from("/select,");
        select.push(path);
        std::process::Command::new("explorer").arg(select).spawn()
    };
    #[cfg(target_os = "macos")]
    let launched = std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn();
    #[cfg(not(any(windows, target_os = "macos")))]
    let launched = {
        let folder = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        std::process::Command::new("xdg-open").arg(folder).spawn()
    };
    if let Err(error) = launched {
        eprintln!(
            "sluice: could not open the folder of {}: {error}",
            path.display()
        );
    }
}

/// The clipboard, kept open for the life of the app: on Linux the app serves what it copied, and a
/// clipboard dropped right after a copy can lose it.
#[derive(Default)]
pub struct Clipboard(std::cell::RefCell<Option<arboard::Clipboard>>);

impl Clipboard {
    /// Copies `text`. Failure is quiet: the text is also on screen to select.
    pub fn copy(&self, text: &str) {
        let mut slot = self.0.borrow_mut();
        if slot.is_none() {
            *slot = arboard::Clipboard::new().ok();
        }
        if let Some(clipboard) = slot.as_mut()
            && let Err(error) = clipboard.set_text(text.to_string())
        {
            eprintln!("sluice: could not copy: {error}");
        }
    }
}
