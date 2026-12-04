//! App settings, kept in `settings.json` next to the vault
//! (macOS: ~/Library/Application Support/clawlock/settings.json).
//!
//! Nothing here is secret: it has to be readable before the vault is unlocked
//! (theme, window size). A missing or unreadable file means defaults.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Auto-lock choices offered in Settings, in minutes; 0 means never.
pub const AUTO_LOCK_CHOICES: [u32; 5] = [1, 5, 15, 30, 0];
const DEFAULT_AUTO_LOCK: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    /// Follow macOS light/dark.
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Lock after this many idle minutes; 0 = never.
    pub auto_lock_minutes: u32,
    pub theme: ThemeChoice,
    /// Unlocked window size, remembered across restarts.
    pub window_width: Option<f32>,
    pub window_height: Option<f32>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            auto_lock_minutes: DEFAULT_AUTO_LOCK,
            theme: ThemeChoice::System,
            window_width: None,
            window_height: None,
        }
    }
}

impl Settings {
    /// Where settings live: beside the vault.
    pub fn default_path() -> Result<PathBuf, String> {
        let db = crate::vault::db::default_db_path()?;
        Ok(db.with_file_name("settings.json"))
    }

    /// Read settings; defaults if the file is missing or can't be parsed.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Settings>(&text).ok())
            .unwrap_or_default()
            .normalized()
    }

    /// Write settings (via a temp file, so a crash can't leave half a file).
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self).map_err(|e| format!("Failed to encode settings: {e}"))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json).map_err(|e| format!("Failed to write settings: {e}"))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("Failed to save settings: {e}"))
    }

    /// Replace values Settings can't show (a hand-edited file) with defaults.
    fn normalized(mut self) -> Self {
        if !AUTO_LOCK_CHOICES.contains(&self.auto_lock_minutes) {
            self.auto_lock_minutes = DEFAULT_AUTO_LOCK;
        }
        let sane = |v: Option<f32>| v.filter(|v| v.is_finite() && *v > 0.0 && *v < 20_000.0);
        self.window_width = sane(self.window_width);
        self.window_height = sane(self.window_height);
        if self.window_width.is_none() || self.window_height.is_none() {
            self.window_width = None;
            self.window_height = None;
        }
        self
    }

    /// Auto-lock timeout in seconds, as `Vault::set_lock_timeout` wants it.
    pub fn auto_lock_secs(&self) -> u64 {
        self.auto_lock_minutes as u64 * 60
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempFile(PathBuf);
    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    fn temp_path() -> TempFile {
        TempFile(std::env::temp_dir().join(format!("clawlock-settings-{}.json", uuid::Uuid::new_v4())))
    }

    #[test]
    fn missing_file_gives_defaults() {
        let t = temp_path();
        assert_eq!(Settings::load(&t.0), Settings::default());
        assert_eq!(Settings::default().auto_lock_minutes, 5);
        assert_eq!(Settings::default().theme, ThemeChoice::System);
    }

    #[test]
    fn save_then_load_round_trips() {
        let t = temp_path();
        let s = Settings {
            auto_lock_minutes: 15,
            theme: ThemeChoice::Dark,
            window_width: Some(1100.),
            window_height: Some(700.),
        };
        s.save(&t.0).unwrap();
        assert_eq!(Settings::load(&t.0), s);
        assert!(!t.0.with_extension("json.tmp").exists(), "temp file is renamed away");
    }

    #[test]
    fn corrupt_file_gives_defaults() {
        let t = temp_path();
        std::fs::write(&t.0, "{ not json").unwrap();
        assert_eq!(Settings::load(&t.0), Settings::default());
    }

    #[test]
    fn partial_file_fills_in_defaults() {
        let t = temp_path();
        std::fs::write(&t.0, r#"{"theme":"light"}"#).unwrap();
        let s = Settings::load(&t.0);
        assert_eq!(s.theme, ThemeChoice::Light);
        assert_eq!(s.auto_lock_minutes, 5);
        assert_eq!(s.window_width, None);
    }

    #[test]
    fn odd_values_are_reset() {
        let t = temp_path();
        std::fs::write(&t.0, r#"{"auto_lock_minutes":7,"window_width":-3,"window_height":600}"#).unwrap();
        let s = Settings::load(&t.0);
        assert_eq!(s.auto_lock_minutes, 5);
        // A size needs both sides.
        assert_eq!((s.window_width, s.window_height), (None, None));
    }

    #[test]
    fn never_is_zero_seconds() {
        let s = Settings { auto_lock_minutes: 0, ..Settings::default() };
        assert_eq!(s.auto_lock_secs(), 0);
        assert_eq!(Settings { auto_lock_minutes: 15, ..s }.auto_lock_secs(), 900);
    }
}
