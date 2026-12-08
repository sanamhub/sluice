//! The system's file and folder pickers, the folder a file is in, and the clipboard.

use std::path::{Path, PathBuf};

/// Files to send, or `None` when the picker was closed. On Linux the picker is the XDG portal over
/// D-Bus, which rfd drives itself.
pub fn pick_files() -> Option<Vec<PathBuf>> {
    rfd::FileDialog::new()
        .set_title("Choose files to send")
        .pick_files()
}

/// A folder, or `None` when the picker was closed.
pub fn pick_folder(title: &str) -> Option<PathBuf> {
    rfd::FileDialog::new().set_title(title).pick_folder()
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
