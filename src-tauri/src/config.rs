//! Settings persisted as a small JSON file in the app config directory.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Public "Apple Music" Discord application (from the AMWin-RP project), so the
/// status reads "Listening to Apple Music" without a developer-portal account.
pub const DEFAULT_CLIENT_ID: &str = "1066220978406953012";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub presence_enabled: bool,
    /// The user's wish, re-applied at every start because an uninstall or a
    /// Windows clean-up can silently drop the registry entry.
    pub autostart: bool,
    pub client_id: String,
    pub first_run_done: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            presence_enabled: true,
            autostart: true,
            client_id: String::new(),
            first_run_done: false,
        }
    }
}

impl Settings {
    /// The client id to use: the user's own if it looks valid, else the shared one.
    pub fn effective_client_id(&self) -> &str {
        let id = self.client_id.trim();
        if id.len() >= 15 && id.chars().all(|c| c.is_ascii_digit()) {
            id
        } else {
            DEFAULT_CLIENT_ID
        }
    }
}

pub struct ConfigStore {
    path: PathBuf,
}

impl ConfigStore {
    pub fn new(dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&dir);
        Self {
            path: dir.join("settings.json"),
        }
    }

    pub fn load(&self) -> Settings {
        std::fs::read(&self.path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, settings: &Settings) -> std::io::Result<()> {
        let data = serde_json::to_vec_pretty(settings)?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, data)?;
        std::fs::rename(&tmp, &self.path)
    }
}
