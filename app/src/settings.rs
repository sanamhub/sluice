//! The app's settings, kept as JSON in `<config>/dev.sluice.app/settings.json`.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// The app's folder under the system's config folder, named for its bundle identifier.
const IDENTIFIER: &str = "dev.sluice.app";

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
    fn path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join(IDENTIFIER).join("settings.json"))
    }

    /// The saved settings, or the defaults when there are none or they cannot be read.
    pub fn load() -> Self {
        Self::path().map_or_else(Self::default, |path| Self::load_from(&path))
    }

    fn load_from(path: &std::path::Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Writes the settings to the app's config folder.
    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::path().ok_or_else(|| std::io::Error::other("no config folder"))?;
        self.save_to(&path)
    }

    fn save_to(&self, path: &std::path::Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        // Written beside it and renamed over, so a failed write never leaves half a file.
        let staged = path.with_extension("json.tmp");
        std::fs::write(&staged, text)?;
        std::fs::rename(staged, path)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_a_missing_file_is_the_defaults() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let path = dir.path().join("app").join("settings.json");
        assert_eq!(Settings::load_from(&path).relay, "n0");
        let saved = Settings {
            relay: "https://relay.example.com".to_string(),
            inbox: "D:/inbox".to_string(),
            keep: Some(0),
        };
        saved.save_to(&path).expect("saves");
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.relay, saved.relay);
        assert_eq!(loaded.inbox, saved.inbox);
        assert_eq!(loaded.keep, Some(0));
        assert_eq!(
            loaded.relay_url().as_deref(),
            Some("https://relay.example.com")
        );
        assert!(!loaded.uses_n0());
    }

    #[test]
    fn a_relay_is_a_known_word_or_a_url() {
        for relay in ["n0", "none", "https://r.example", "http://10.0.0.2:3340"] {
            let settings = Settings {
                relay: relay.to_string(),
                ..Settings::default()
            };
            assert!(settings.check().is_ok(), "{relay}");
        }
        let settings = Settings {
            relay: "relay.example".to_string(),
            ..Settings::default()
        };
        assert!(settings.check().is_err());
    }
}
