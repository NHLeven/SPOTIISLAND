#![cfg_attr(not(windows), allow(dead_code))]
use std::fs;
use std::path::PathBuf;

use spotiisland_core::models::AppSettings;

/// Persistent JSON settings store under `%APPDATA%\SpotiIsland\settings.json`.
#[derive(Debug, Clone)]
pub struct SettingsService {
    path: PathBuf,
}

impl Default for SettingsService {
    fn default() -> Self {
        Self::new()
    }
}

impl SettingsService {
    pub fn new() -> Self {
        Self {
            path: default_settings_path(),
        }
    }

    #[allow(dead_code)]
    pub fn with_path(path: PathBuf) -> Self {
        Self { path }
    }

    #[allow(dead_code)]
    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    pub fn load(&self) -> AppSettings {
        let Ok(contents) = fs::read_to_string(&self.path) else {
            return AppSettings::default();
        };

        // Strip UTF-8 BOM if present (e.g. files written by PowerShell/C#).
        let trimmed = contents.strip_prefix('\u{feff}').unwrap_or(&contents);
        serde_json::from_str::<AppSettings>(trimmed).unwrap_or_default()
    }

    pub fn save(&self, settings: &AppSettings) {
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = fs::create_dir_all(parent);
            }
        }

        if let Ok(json) = serde_json::to_string_pretty(settings) {
            let _ = fs::write(&self.path, json);
        }
    }
}

pub fn default_settings_path() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            if !appdata.trim().is_empty() {
                return PathBuf::from(appdata)
                    .join("SpotiIsland")
                    .join("settings.json");
            }
        }
    }

    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg)
                .join("SpotiIsland")
                .join("settings.json");
        }
    }

    if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
        if !home.trim().is_empty() {
            return PathBuf::from(home)
                .join(".config")
                .join("SpotiIsland")
                .join("settings.json");
        }
    }

    PathBuf::from("settings.json")
}

#[allow(dead_code)]
pub fn load_settings() -> AppSettings {
    SettingsService::new().load()
}

#[allow(dead_code)]
pub fn save_settings(settings: &AppSettings) {
    SettingsService::new().save(settings);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_roundtrip_and_bom_tolerance() {
        let dir = std::env::temp_dir().join(format!(
            "spotiisland_settings_test_{}",
            std::process::id()
        ));
        let path = dir.join("settings.json");
        let _ = fs::remove_dir_all(&dir);

        let svc = SettingsService::with_path(path.clone());
        assert_eq!(svc.path(), &path);

        // Missing file falls back to defaults.
        let defaults = svc.load();
        assert!(defaults.auto_follow_spotify);
        assert!(defaults.auto_repair_spicetify);
        assert_eq!(defaults.port, 29741);

        // Save and reload custom values.
        let mut custom = defaults;
        custom.translate_lyrics_vi = true;
        custom.auto_follow_spotify = false;
        custom.custom_x_px = Some(640);
        custom.custom_y_px = Some(12);
        svc.save(&custom);

        let reloaded = svc.load();
        assert_eq!(reloaded, custom);

        // UTF-8 BOM prefixed JSON is also parsed cleanly.
        let raw = fs::read_to_string(&path).unwrap();
        let mut with_bom = vec![0xEF, 0xBB, 0xBF];
        with_bom.extend_from_slice(raw.as_bytes());
        fs::write(&path, with_bom).unwrap();
        assert_eq!(svc.load(), custom);

        let _ = fs::remove_dir_all(&dir);
    }
}
