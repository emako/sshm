use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::config::permissions::set_secure_file_permissions;
use crate::config::{get_ssh_directory, get_sshm_config_dir, SSHHost};

/// Stores port forwarding configuration for quick reuse.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortForwardConfig {
    #[serde(rename = "type")]
    pub forward_type: String, // "local", "remote", "dynamic"
    pub local_port: String,
    pub remote_host: String,
    pub remote_port: String,
    pub bind_address: String,
}

/// Information about a specific host's connection history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionInfo {
    pub host_name: String,
    pub last_connect: DateTime<Utc>,
    pub connect_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port_forwarding: Option<PortForwardConfig>,
}

/// Top-level JSON structure persisted to `sshm_history.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ConnectionHistory {
    #[serde(default)]
    pub connections: HashMap<String, ConnectionInfo>,
}

/// Manages persistent SSH connection and port forwarding history.
#[derive(Debug, Clone)]
pub struct HistoryManager {
    history_path: PathBuf,
    history: ConnectionHistory,
}

impl HistoryManager {
    /// Creates a new `HistoryManager` using the default config directory.
    pub fn new() -> Result<Self> {
        let config_dir = get_sshm_config_dir()?;
        fs::create_dir_all(&config_dir)?;
        let history_path = config_dir.join("sshm_history.json");

        // Best-effort migration from legacy ~/.ssh/sshm_history.json
        let _ = migrate_old_history_file(&history_path);

        Self::with_path(history_path)
    }

    /// Creates a `HistoryManager` backed by a specific file path (useful for testing).
    pub fn with_path(history_path: PathBuf) -> Result<Self> {
        let mut hm = Self {
            history_path,
            history: ConnectionHistory::default(),
        };
        if hm.history_path.exists() {
            hm.load_history()?;
        }
        Ok(hm)
    }

    /// Returns the path of the underlying history JSON file.
    pub fn history_path(&self) -> &Path {
        &self.history_path
    }

    fn load_history(&mut self) -> Result<()> {
        let data = fs::read_to_string(&self.history_path)?;
        self.history = serde_json::from_str(&data)?;
        Ok(())
    }

    fn save_history(&self) -> Result<()> {
        if let Some(dir) = self.history_path.parent() {
            fs::create_dir_all(dir)?;
        }
        let data = serde_json::to_string_pretty(&self.history)?;
        fs::write(&self.history_path, data)?;
        let _ = set_secure_file_permissions(&self.history_path);
        Ok(())
    }

    /// Records a new connection for `host_name`.
    pub fn record_connection(&mut self, host_name: &str) -> Result<()> {
        let now = Utc::now();
        self.history
            .connections
            .entry(host_name.to_string())
            .and_modify(|conn| {
                conn.last_connect = now;
                conn.connect_count += 1;
            })
            .or_insert_with(|| ConnectionInfo {
                host_name: host_name.to_string(),
                last_connect: now,
                connect_count: 1,
                port_forwarding: None,
            });
        self.save_history()
    }

    /// Returns the last connection timestamp for a host, if recorded.
    pub fn get_last_connection_time(&self, host_name: &str) -> Option<DateTime<Utc>> {
        self.history
            .connections
            .get(host_name)
            .map(|c| c.last_connect)
    }

    /// Returns the total number of connections recorded for a host.
    pub fn get_connection_count(&self, host_name: &str) -> usize {
        self.history
            .connections
            .get(host_name)
            .map(|c| c.connect_count)
            .unwrap_or(0)
    }

    /// Sorts hosts by most recent connection first; hosts without history follow alphabetically.
    pub fn sort_hosts_by_last_used(&self, hosts: &[SSHHost]) -> Vec<SSHHost> {
        let mut sorted = hosts.to_vec();
        sorted.sort_by(|a, b| {
            let ta = self.get_last_connection_time(&a.name);
            let tb = self.get_last_connection_time(&b.name);
            match (ta, tb) {
                (Some(ta), Some(tb)) => tb.cmp(&ta),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => a.name.cmp(&b.name),
            }
        });
        sorted
    }

    /// Sorts hosts by highest connection count first, then most recent, then alphabetically.
    pub fn sort_hosts_by_most_used(&self, hosts: &[SSHHost]) -> Vec<SSHHost> {
        let mut sorted = hosts.to_vec();
        sorted.sort_by(|a, b| {
            let ca = self.get_connection_count(&a.name);
            let cb = self.get_connection_count(&b.name);
            if ca != cb {
                return cb.cmp(&ca);
            }
            let ta = self.get_last_connection_time(&a.name);
            let tb = self.get_last_connection_time(&b.name);
            match (ta, tb) {
                (Some(ta), Some(tb)) => tb.cmp(&ta),
                _ => a.name.cmp(&b.name),
            }
        });
        sorted
    }

    /// Removes history entries for hosts that no longer exist in `current_hosts`.
    pub fn cleanup_old_entries(&mut self, current_hosts: &[SSHHost]) -> Result<()> {
        let current_names: HashSet<&str> = current_hosts.iter().map(|h| h.name.as_str()).collect();
        self.history
            .connections
            .retain(|name, _| current_names.contains(name.as_str()));
        self.save_history()
    }

    /// Returns all connection entries sorted by most recent connection first.
    pub fn get_all_connections_info(&self) -> Vec<ConnectionInfo> {
        let mut list: Vec<ConnectionInfo> = self.history.connections.values().cloned().collect();
        list.sort_by_key(|a| std::cmp::Reverse(a.last_connect));
        list
    }

    /// Saves a port forwarding configuration and increments connection stats for `host_name`.
    pub fn record_port_forwarding(
        &mut self,
        host_name: &str,
        forward_type: &str,
        local_port: &str,
        remote_host: &str,
        remote_port: &str,
        bind_address: &str,
    ) -> Result<()> {
        let now = Utc::now();
        let pf = PortForwardConfig {
            forward_type: forward_type.to_string(),
            local_port: local_port.to_string(),
            remote_host: remote_host.to_string(),
            remote_port: remote_port.to_string(),
            bind_address: bind_address.to_string(),
        };

        self.history
            .connections
            .entry(host_name.to_string())
            .and_modify(|conn| {
                conn.last_connect = now;
                conn.connect_count += 1;
                conn.port_forwarding = Some(pf.clone());
            })
            .or_insert_with(|| ConnectionInfo {
                host_name: host_name.to_string(),
                last_connect: now,
                connect_count: 1,
                port_forwarding: Some(pf),
            });

        self.save_history()
    }

    /// Retrieves the last used port forwarding configuration for `host_name`.
    pub fn get_port_forwarding_config(&self, host_name: &str) -> Option<&PortForwardConfig> {
        self.history
            .connections
            .get(host_name)
            .and_then(|c| c.port_forwarding.as_ref())
    }
}

/// Migrates legacy `~/.ssh/sshm_history.json` to `new_history_path` if `new_history_path` does not exist.
pub fn migrate_old_history_file(new_history_path: &Path) -> Result<()> {
    if new_history_path.exists() {
        return Ok(());
    }
    let ssh_dir = get_ssh_directory()?;
    let old_path = ssh_dir.join("sshm_history.json");
    if !old_path.exists() {
        return Ok(());
    }
    let data = fs::read(&old_path)?;
    if let Some(parent) = new_history_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(new_history_path, data)?;
    let _ = fs::remove_file(&old_path);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::Duration;
    use tempfile::TempDir;

    fn make_manager() -> (TempDir, HistoryManager) {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("sshm_history.json");
        let hm = HistoryManager::with_path(path).unwrap();
        (dir, hm)
    }

    #[test]
    fn test_record_and_query_connection() {
        let (_dir, mut hm) = make_manager();
        assert!(hm.get_last_connection_time("missing").is_none());
        assert_eq!(hm.get_connection_count("missing"), 0);

        hm.record_connection("web-01").unwrap();
        hm.record_connection("web-01").unwrap();
        hm.record_connection("web-01").unwrap();

        assert!(hm.get_last_connection_time("web-01").is_some());
        assert_eq!(hm.get_connection_count("web-01"), 3);

        // Persists across reloads
        let reloaded = HistoryManager::with_path(hm.history_path().to_path_buf()).unwrap();
        assert_eq!(reloaded.get_connection_count("web-01"), 3);
    }

    #[test]
    fn test_port_forwarding_history() {
        let (_dir, mut hm) = make_manager();
        assert!(hm.get_port_forwarding_config("db").is_none());

        hm.record_port_forwarding("db", "local", "15432", "localhost", "5432", "127.0.0.1")
            .unwrap();
        let cfg = hm.get_port_forwarding_config("db").unwrap();
        assert_eq!(cfg.forward_type, "local");
        assert_eq!(cfg.local_port, "15432");
        assert_eq!(cfg.remote_host, "localhost");
        assert_eq!(cfg.remote_port, "5432");
        assert_eq!(cfg.bind_address, "127.0.0.1");

        // Reload and verify persistence
        let reloaded = HistoryManager::with_path(hm.history_path().to_path_buf()).unwrap();
        assert_eq!(reloaded.get_port_forwarding_config("db"), Some(cfg));
    }

    #[test]
    fn test_sorting_and_cleanup() {
        let (_dir, mut hm) = make_manager();
        hm.record_connection("alpha").unwrap();
        thread::sleep(Duration::from_millis(10));
        hm.record_connection("beta").unwrap();

        let hosts = vec![
            SSHHost {
                name: "gamma".into(),
                ..Default::default()
            },
            SSHHost {
                name: "alpha".into(),
                ..Default::default()
            },
            SSHHost {
                name: "beta".into(),
                ..Default::default()
            },
        ];

        let by_last = hm.sort_hosts_by_last_used(&hosts);
        assert_eq!(by_last[0].name, "beta");
        assert_eq!(by_last[1].name, "alpha");
        assert_eq!(by_last[2].name, "gamma");

        hm.cleanup_old_entries(&hosts[..2]).unwrap();
        assert_eq!(hm.get_connection_count("beta"), 0);
        assert_eq!(hm.get_connection_count("alpha"), 1);
    }
}
