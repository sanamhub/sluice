//! The app's settings, kept as JSON in `<config>/dev.sluice.app/settings.json`.

use std::path::{Path, PathBuf};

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

/// The settings read at launch, and what went wrong reading them.
pub struct Loaded {
    pub settings: Settings,
    pub problem: Option<String>,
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

    /// The saved settings, or the defaults when there are none. A file that cannot be read is set
    /// aside as `settings.json.bad`, so a save does not destroy it, and `problem` says so.
    pub fn load() -> Loaded {
        Self::path().map_or_else(
            || Loaded {
                settings: Self::default(),
                problem: None,
            },
            |path| Self::load_from(&path),
        )
    }

    fn load_from(path: &Path) -> Loaded {
        let why = match std::fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str(&text) {
                Ok(settings) => {
                    return Loaded {
                        settings,
                        problem: None,
                    };
                }
                Err(error) => error.to_string(),
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Loaded {
                    settings: Self::default(),
                    problem: None,
                };
            }
            Err(error) => error.to_string(),
        };
        let bad = path.with_extension("json.bad");
        let problem = match std::fs::rename(path, &bad) {
            Ok(()) => format!(
                "Sluice could not read its settings ({why}), so it uses the defaults. The old \
                 file is kept as {}.",
                bad.display()
            ),
            Err(error) => format!(
                "Sluice could not read its settings ({why}) or set them aside ({error}), so it \
                 uses the defaults. Saving settings replaces {}.",
                path.display()
            ),
        };
        eprintln!("sluice: {problem}");
        Loaded {
            settings: Self::default(),
            problem: Some(problem),
        }
    }

    /// Writes the settings to the app's config folder.
    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::path().ok_or_else(|| std::io::Error::other("no config folder"))?;
        self.save_to(&path)
    }

    fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        crate::atomic::write(path, &path.with_extension("json.tmp"), text.as_bytes())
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
        let fresh = Settings::load_from(&path);
        assert_eq!(fresh.settings.relay, "n0");
        assert!(fresh.problem.is_none());
        let saved = Settings {
            relay: "https://relay.example.com".to_string(),
            inbox: "D:/inbox".to_string(),
            keep: Some(0),
        };
        saved.save_to(&path).expect("saves");
        let loaded = Settings::load_from(&path).settings;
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
    fn a_settings_file_that_is_not_json_is_kept_aside_and_not_overwritten() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let path = dir.path().join("settings.json");
        std::fs::write(&path, "{ not json").expect("writes");
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.settings.relay, "n0");
        let problem = loaded.problem.expect("the problem is reported");
        assert!(problem.contains("settings.json.bad"), "{problem}");
        let bad = dir.path().join("settings.json.bad");
        assert_eq!(std::fs::read_to_string(bad).expect("kept"), "{ not json");
        loaded.settings.save_to(&path).expect("saves");
        assert!(Settings::load_from(&path).problem.is_none());
        assert!(!dir.path().join("settings.json.tmp").exists());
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
