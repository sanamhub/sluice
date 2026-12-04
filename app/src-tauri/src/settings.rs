//! The app's settings, kept as JSON in its config folder.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

/// How the app reaches peers and where it saves.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// `n0` for the public relays run by n0, `none` for direct connections only, or a relay URL.
    pub relay: String,
    /// The folder received files go into. Empty is `Downloads/Sluice`.
    pub inbox: String,
    /// How many people one send serves before it stops. `None` stops after the first download.
    pub keep: Option<u32>,
}

impl Default for Settings {
    fn default() -> Self {
        // A first run has to work between two homes, which needs a relay to meet through, and
        // a beginner has none of their own.
        Self {
            relay: "n0".to_string(),
            inbox: String::new(),
            keep: None,
        }
    }
}

impl Settings {
    fn path(app: &AppHandle) -> Option<PathBuf> {
        app.path()
            .app_config_dir()
            .ok()
            .map(|d| d.join("settings.json"))
    }

    /// The saved settings, or the defaults when there are none or they cannot be read.
    pub fn load(app: &AppHandle) -> Self {
        Self::path(app)
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Writes the settings to the app's config folder.
    pub fn save(&self, app: &AppHandle) -> std::io::Result<()> {
        let path = Self::path(app).ok_or_else(|| std::io::Error::other("no config folder"))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(path, text)
    }

    /// Refuses a relay setting that is neither a known word nor an http or https URL.
    pub fn check(&self) -> Result<(), sluice_embed::Error> {
        match self.relay.as_str() {
            "n0" | "none" => Ok(()),
            url if url.starts_with("https://") || url.starts_with("http://") => Ok(()),
            _ => Err(sluice_embed::Error::Policy(
                "the relay is n0, none, or a URL that starts with https://".to_string(),
            )),
        }
    }

    /// The relay URL to use, if the setting names one.
    pub fn relay_url(&self) -> Option<String> {
        self.relay.starts_with("http").then(|| self.relay.clone())
    }

    /// Whether the public n0 relays are used.
    pub fn uses_n0(&self) -> bool {
        self.relay == "n0"
    }

    /// The folder received files go into.
    pub fn inbox(&self) -> PathBuf {
        if !self.inbox.is_empty() {
            return PathBuf::from(&self.inbox);
        }
        dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir)
            .join("Sluice")
    }
}
