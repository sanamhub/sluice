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
    let exec = exec_arg(&appimage.to_string_lossy());
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=Sluice\nExec={exec} %u\nNoDisplay=true\n\
         MimeType=x-scheme-handler/sluice;\n"
    );
    std::fs::write(dir.join(name), entry)?;
    let status = std::process::Command::new("xdg-mime")
        .args(["default", name, "x-scheme-handler/sluice"])
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "xdg-mime default {name} failed: {status}"
        )))
    }
}

/// One argument of a Desktop Entry `Exec` key, quoted as the Desktop Entry Specification says.
/// Inside the quotes `"`, `` ` ``, `$` and `\` take a backslash; then the key's value is a string,
/// whose own escapes double every backslash and spell out line breaks and tabs. `%` is doubled, so
/// it is never read as a field code.
#[cfg(any(target_os = "linux", test))]
fn exec_arg(arg: &str) -> String {
    let mut quoted = String::with_capacity(arg.len() + 2);
    for c in arg.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                quoted.push('\\');
                quoted.push(c);
            }
            '%' => quoted.push_str("%%"),
            _ => quoted.push(c),
        }
    }
    let mut value = String::with_capacity(quoted.len() + 2);
    value.push('"');
    for c in quoted.chars() {
        match c {
            '\\' => value.push_str("\\\\"),
            '\n' => value.push_str("\\n"),
            '\t' => value.push_str("\\t"),
            '\r' => value.push_str("\\r"),
            _ => value.push(c),
        }
    }
    value.push('"');
    value
}

#[cfg(test)]
mod tests {
    use super::exec_arg;

    #[test]
    fn an_exec_argument_is_quoted_and_escaped_twice() {
        assert_eq!(
            exec_arg("/opt/Sluice.AppImage"),
            r#""/opt/Sluice.AppImage""#
        );
        assert_eq!(exec_arg("/home/me/My Apps/s"), r#""/home/me/My Apps/s""#);
        // The specification's own examples: a dollar sign is `\\$`, a backslash `\\\\`.
        assert_eq!(exec_arg("a$b"), r#""a\\$b""#);
        assert_eq!(exec_arg(r"a\b"), r#""a\\\\b""#);
        assert_eq!(exec_arg(r#"say "hi""#), r#""say \\"hi\\"""#);
        assert_eq!(exec_arg("a`b`"), r#""a\\`b\\`""#);
        assert_eq!(exec_arg("100%u"), r#""100%%u""#);
        assert_eq!(exec_arg("a\nb"), r#""a\nb""#);
    }
}
