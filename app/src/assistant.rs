//! Giving an AI assistant Sluice: the app ships the `sluice` command beside itself, and one button
//! adds `sluice mcp --root <folder>` to Claude Desktop's config. Other assistants get the command
//! line to paste.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Map, Value, json};

/// The `sluice` command the app ships, beside the app's own executable.
pub fn sidecar() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot find the app: {e}"))?;
    let dir = exe.parent().ok_or("the app has no folder")?;
    let path = dir.join(format!("sluice{}", std::env::consts::EXE_SUFFIX));
    if path.is_file() {
        Ok(path)
    } else {
        Err("this build of the app has no sluice command beside it".to_string())
    }
}

/// The app id when running as a Flatpak. Its `sluice` is `/app/bin/sluice`, a path only the sandbox
/// has, so an assistant outside it runs `flatpak run --command=sluice <id>` instead.
fn flatpak_id() -> Option<String> {
    std::env::var("FLATPAK_ID").ok()
}

/// Where Claude Desktop keeps its config on this system.
fn claude_desktop_config() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("Claude").join("claude_desktop_config.json"))
}

/// What the settings show: the command line for any assistant, and whether Claude Desktop has it.
#[derive(Serialize)]
pub struct Assistants {
    /// `sluice mcp --root <folder>` with the shipped command's full path, or `None` without one.
    pub command: Option<String>,
    /// `claude mcp add ...` for Claude Code.
    pub claude_code: Option<String>,
    /// Whether Claude Desktop's config already has a `sluice` server.
    pub claude_desktop: bool,
    /// Whether the app can write Claude Desktop's config: not from a Flatpak, whose config folder is
    /// its own and whose `sluice` is not a path the system can run.
    pub can_add_to_claude_desktop: bool,
}

fn quoted(path: &Path) -> String {
    format!("\"{}\"", path.display())
}

/// The command lines for `root`, and whether Claude Desktop already has Sluice.
pub fn describe(root: &Path) -> Assistants {
    let command = sidecar().ok();
    let flatpak = flatpak_id();
    let line = match (&flatpak, &command) {
        (Some(id), Some(_)) => Some(format!(
            "flatpak run --command=sluice {id} mcp --root {}",
            quoted(root)
        )),
        (None, Some(c)) => Some(format!("{} mcp --root {}", quoted(c), quoted(root))),
        (_, None) => None,
    };
    let claude_desktop = flatpak.is_none()
        && claude_desktop_config()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .is_some_and(|config| config["mcpServers"]["sluice"].is_object());
    Assistants {
        claude_code: line
            .as_ref()
            .map(|l| format!("claude mcp add sluice -- {l}")),
        command: line,
        claude_desktop,
        can_add_to_claude_desktop: flatpak.is_none(),
    }
}

/// Adds a `sluice` server to Claude Desktop's config, keeping everything else in it. The assistant
/// may send and receive inside `root` only.
pub fn add_to_claude_desktop(root: &Path) -> Result<PathBuf, String> {
    if flatpak_id().is_some() {
        return Err(
            "Claude Desktop cannot be set up from the Flatpak; copy the command instead"
                .to_string(),
        );
    }
    let command = sidecar()?;
    let path = claude_desktop_config().ok_or("this system has no config folder")?;
    add_server(&path, &command, root)?;
    Ok(path)
}

/// Writes the `sluice` server into the config at `path`, keeping every other entry.
fn add_server(path: &Path, command: &Path, root: &Path) -> Result<(), String> {
    let mut config = match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str::<Value>(&text).map_err(|e| {
            format!(
                "{} is not JSON ({e}); fix it in Claude first",
                path.display()
            )
        })?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Value::Object(Map::new()),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    let servers = config
        .as_object_mut()
        .ok_or("Claude Desktop's config is not a JSON object")?
        .entry("mcpServers")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or("mcpServers in Claude Desktop's config is not an object")?;
    // An entry that is there already keeps every key but the two this sets, such as `env`.
    let entry = servers
        .entry("sluice")
        .or_insert_with(|| Value::Object(Map::new()));
    if !entry.is_object() {
        *entry = Value::Object(Map::new());
    }
    if let Some(entry) = entry.as_object_mut() {
        entry.insert("command".to_string(), json!(command));
        entry.insert("args".to_string(), json!(["mcp", "--root", root]));
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot make {}: {e}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?;
    // The file as it was stays beside it, so a person can go back to it.
    if path.exists() {
        let backup = path.with_extension("json.bak");
        std::fs::copy(path, &backup)
            .map_err(|e| format!("cannot keep a copy at {}: {e}", backup.display()))?;
    }
    let staged = path.with_extension("json.sluice-tmp");
    crate::atomic::write(path, &staged, text.as_bytes())
        .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adding_sluice_keeps_the_other_servers_and_settings() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let path = dir.path().join("Claude").join("claude_desktop_config.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let before = r#"{"theme":"dark","future":{"a":[1,2]},"mcpServers":{"other":{"command":"x","env":{"K":"v"}},"sluice":{"command":"old","env":{"LOG":"1"}}}}"#;
        std::fs::write(&path, before).unwrap();
        add_server(&path, Path::new("/opt/sluice"), Path::new("/home/me/Inbox")).expect("adds");
        let config: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(config["theme"], "dark");
        assert_eq!(config["future"]["a"][1], 2);
        assert_eq!(config["mcpServers"]["other"]["command"], "x");
        assert_eq!(config["mcpServers"]["other"]["env"]["K"], "v");
        assert_eq!(config["mcpServers"]["sluice"]["env"]["LOG"], "1");
        let backup = path.with_extension("json.bak");
        assert_eq!(std::fs::read_to_string(backup).unwrap(), before);
        assert!(!path.with_extension("json.sluice-tmp").exists());
        assert_eq!(config["mcpServers"]["sluice"]["command"], "/opt/sluice");
        assert_eq!(config["mcpServers"]["sluice"]["args"][2], "/home/me/Inbox");
    }

    #[test]
    fn a_config_that_is_not_json_is_left_alone() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let path = dir.path().join("claude_desktop_config.json");
        std::fs::write(&path, "{ not json").unwrap();
        assert!(add_server(&path, Path::new("sluice"), Path::new("inbox")).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ not json");
    }

    #[test]
    fn a_new_config_is_written_without_a_backup() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let path = dir.path().join("Claude").join("claude_desktop_config.json");
        add_server(&path, Path::new("sluice"), Path::new("inbox")).expect("adds");
        let config: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(config["mcpServers"]["sluice"]["args"][0], "mcp");
        assert!(!path.with_extension("json.bak").exists());
    }
}
