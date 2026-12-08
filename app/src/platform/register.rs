//! `sluice://` links open the app. The website's receive page links to `sluice://receive#<ticket>`.
//!
//! - Windows: the app registers the scheme for this user under `HKCU\Software\Classes\sluice` each
//!   time it starts, so a moved or updated app keeps answering. Windows passes the link in `argv`.
//! - Linux: the `.deb` installs a `.desktop` file that claims `x-scheme-handler/sluice`. An `AppImage`
//!   writes one for this user, and `xdg-open` passes the link in `argv`.
//! - macOS: the bundle's `Info.plist` claims the scheme, and the link arrives as an Apple Event
//!   (`macos.rs`).

/// Registers the scheme where the system needs the app to do it. Failing is not fatal: the app
/// still opens pasted links.
pub fn register() {
    #[cfg(windows)]
    if let Err(error) = windows() {
        eprintln!("sluice: could not register sluice:// links: {error}");
    }
    #[cfg(target_os = "linux")]
    if let Err(error) = linux() {
        eprintln!("sluice: could not register sluice:// links: {error}");
    }
}

#[cfg(windows)]
fn windows() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.display().to_string();
    let set = || -> windows_registry::Result<()> {
        let scheme = windows_registry::CURRENT_USER.create(r"Software\Classes\sluice")?;
        scheme.set_string("", "URL:Sluice")?;
        scheme.set_string("URL Protocol", "")?;
        scheme
            .create("DefaultIcon")?
            .set_string("", format!("\"{exe}\",0"))?;
        scheme
            .create(r"shell\open\command")?
            .set_string("", format!("\"{exe}\" \"%1\""))?;
        Ok(())
    };
    set().map_err(|e| e.to_string())
}

/// An `AppImage` claims the scheme for this user. An installed app's `.desktop` file already does.
#[cfg(target_os = "linux")]
fn linux() -> std::io::Result<()> {
    let Some(appimage) = std::env::var_os("APPIMAGE") else {
        return Ok(());
    };
    let Some(dir) = dirs::data_dir().map(|d| d.join("applications")) else {
        return Ok(());
    };
    std::fs::create_dir_all(&dir)?;
    let name = "dev.sluice.app-links.desktop";
    let exec = appimage.to_string_lossy().replace('"', "\\\"");
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=Sluice\nExec=\"{exec}\" %u\nNoDisplay=true\n\
         MimeType=x-scheme-handler/sluice;\n"
    );
    std::fs::write(dir.join(name), entry)?;
    std::process::Command::new("xdg-mime")
        .args(["default", name, "x-scheme-handler/sluice"])
        .status()
        .map(|_| ())
}
