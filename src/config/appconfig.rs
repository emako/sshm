use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::config::ssh::get_sshm_config_dir;

/// Configurable key bindings for the application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyBindings {
    /// Keys that will quit the application (default: `["q"]`).
    /// Note: `Ctrl+C` copies the selected host IP in the host list.
    #[serde(default = "default_quit_keys")]
    pub quit_keys: Vec<String>,

    /// If true, ESC key won't quit the application (useful for vim users).
    #[serde(default)]
    pub disable_esc_quit: bool,
}

fn default_quit_keys() -> Vec<String> {
    vec!["q".to_string()]
}

impl Default for KeyBindings {
    fn default() -> Self {
        get_default_key_bindings()
    }
}

impl KeyBindings {
    /// Checks if the given normalized key string should trigger quit based on configuration.
    pub fn should_quit_on_key(&self, key: &str) -> bool {
        if key == "esc" {
            return !self.disable_esc_quit;
        }
        self.quit_keys.iter().any(|k| k == key)
    }
}

/// Main application configuration (`~/.config/sshm/config.json` or `%APPDATA%\sshm\config.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct AppConfig {
    /// Enable or disable automatic Velopack update check at startup (default: `true`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check_for_updates: Option<bool>,

    /// If true, the search input has focus at startup instead of the host table (default: `false`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focus_search_on_start: Option<bool>,

    /// If false, hosts are not pinged when the TUI starts (`p` still pings them) (default: `true`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ping_on_start: Option<bool>,

    /// Optional Velopack update source URL or local feed directory.
    /// When omitted, defaults to the GitHub repository release feed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_url: Option<String>,

    /// If true, open interactive SSH connections using the built-in SSH/SFTP TUI client
    /// instead of invoking the system `ssh` command (default: `true`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_builtin_tui: Option<bool>,

    /// Configurable key bindings.
    #[serde(default)]
    pub key_bindings: KeyBindings,
}

impl AppConfig {
    /// Returns true if the search input has focus at startup (default: false).
    pub fn is_focus_search_on_start(&self) -> bool {
        self.focus_search_on_start.unwrap_or(false)
    }

    /// Returns true if hosts are pinged when the TUI starts (default: true).
    pub fn is_ping_on_start(&self) -> bool {
        self.ping_on_start.unwrap_or(true)
    }

    /// Returns true if automatic update checking is enabled (default: true).
    pub fn is_update_check_enabled(&self) -> bool {
        self.check_for_updates.unwrap_or(true)
    }

    /// Returns true if interactive SSH connections should use the built-in SSH/SFTP TUI
    /// client instead of the system `ssh` command (default: true).
    pub fn is_use_builtin_tui(&self) -> bool {
        self.use_builtin_tui.unwrap_or(true)
    }
}

/// Returns the default key bindings configuration.
pub fn get_default_key_bindings() -> KeyBindings {
    KeyBindings {
        quit_keys: default_quit_keys(),
        disable_esc_quit: false,
    }
}

/// Returns the default application configuration.
pub fn get_default_app_config() -> AppConfig {
    AppConfig {
        check_for_updates: None,
        focus_search_on_start: None,
        ping_on_start: None,
        update_url: None,
        use_builtin_tui: None,
        key_bindings: get_default_key_bindings(),
    }
}

/// Returns the path to the application config file (`config.json`).
pub fn get_app_config_path() -> Result<PathBuf> {
    let config_dir = get_sshm_config_dir()?;
    Ok(config_dir.join("config.json"))
}

/// Loads the application configuration from the default path.
/// If the file does not exist, creates it with default settings and returns defaults.
pub fn load_app_config() -> Result<AppConfig> {
    let config_path = get_app_config_path()?;
    load_app_config_from(&config_path)
}

/// Loads the application configuration from a specific path.
pub fn load_app_config_from(config_path: &Path) -> Result<AppConfig> {
    if !config_path.exists() {
        let default_config = get_default_app_config();
        if let Some(parent) = config_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        // Best-effort write: if we can't save, return defaults without failing
        let _ = save_app_config_to(&default_config, config_path);
        return Ok(default_config);
    }

    let data = fs::read_to_string(config_path)
        .with_context(|| format!("failed to read app config from {}", config_path.display()))?;
    let mut config: AppConfig = serde_json::from_str(&data)
        .with_context(|| format!("failed to parse app config at {}", config_path.display()))?;
    config = merge_with_defaults(config);
    Ok(config)
}

/// Saves the application configuration to the default path.
pub fn save_app_config(config: &AppConfig) -> Result<()> {
    let config_path = get_app_config_path()?;
    save_app_config_to(config, &config_path)
}

/// Saves the application configuration to a specific path.
pub fn save_app_config_to(config: &AppConfig, config_path: &Path) -> Result<()> {
    if let Some(parent) = config_path.parent() {
        fs::create_dir_all(parent).with_context(|| {
            format!("failed to create config directory {}", parent.display())
        })?;
    }
    let data = serde_json::to_string_pretty(config)?;
    fs::write(config_path, data)
        .with_context(|| format!("failed to write config to {}", config_path.display()))?;
    Ok(())
}

fn merge_with_defaults(mut config: AppConfig) -> AppConfig {
    if config.key_bindings.quit_keys.is_empty() {
        config.key_bindings.quit_keys = default_quit_keys();
    }
    config
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_default_config_values() {
        let cfg = get_default_app_config();
        assert!(cfg.is_update_check_enabled());
        assert!(!cfg.is_focus_search_on_start());
        assert!(cfg.is_ping_on_start());
        assert!(cfg.is_use_builtin_tui());
        assert_eq!(cfg.key_bindings.quit_keys, vec!["q"]);
        assert!(!cfg.key_bindings.disable_esc_quit);
    }

    #[test]
    fn test_key_bindings_should_quit() {
        let mut kb = get_default_key_bindings();
        assert!(kb.should_quit_on_key("q"));
        assert!(!kb.should_quit_on_key("ctrl+c"));
        assert!(kb.should_quit_on_key("esc"));
        assert!(!kb.should_quit_on_key("a"));

        kb.disable_esc_quit = true;
        assert!(!kb.should_quit_on_key("esc"));
        assert!(kb.should_quit_on_key("q"));
        assert!(!kb.should_quit_on_key("ctrl+c"));
    }

    #[test]
    fn test_load_creates_default_and_roundtrips() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        assert!(!path.exists());

        let loaded = load_app_config_from(&path).unwrap();
        assert!(path.exists());
        assert!(loaded.is_update_check_enabled());
        assert!(!loaded.is_focus_search_on_start());
        assert!(loaded.is_ping_on_start());

        fs::write(
            &path,
            r#"{
              "check_for_updates": false,
              "focus_search_on_start": false,
              "ping_on_start": false,
              "use_builtin_tui": false,
              "update_url": "https://updates.example.com",
              "key_bindings": {
                "quit_keys": [],
                "disable_esc_quit": true
              }
            }"#,
        )
        .unwrap();

        let loaded = load_app_config_from(&path).unwrap();
        assert!(!loaded.is_update_check_enabled());
        assert!(!loaded.is_focus_search_on_start());
        assert!(!loaded.is_ping_on_start());
        assert!(!loaded.is_use_builtin_tui());
        assert_eq!(
            loaded.update_url.as_deref(),
            Some("https://updates.example.com")
        );
        assert!(loaded.key_bindings.disable_esc_quit);
        // Empty quit_keys merged with defaults
        assert_eq!(loaded.key_bindings.quit_keys, vec!["q"]);
    }
}
