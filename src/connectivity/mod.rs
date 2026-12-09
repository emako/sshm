use std::collections::HashMap;
use std::io::Read;
use std::net::{TcpStream, ToSocketAddrs};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::{Duration, Instant};

use crate::config::SSHHost;

/// Connectivity status of an SSH host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PingStatus {
    Unknown,
    Connecting,
    Online,
    Offline,
}

impl std::fmt::Display for PingStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PingStatus::Unknown => write!(f, "unknown"),
            PingStatus::Connecting => write!(f, "connecting"),
            PingStatus::Online => write!(f, "online"),
            PingStatus::Offline => write!(f, "offline"),
        }
    }
}

/// Result of pinging a single SSH host.
#[derive(Debug, Clone)]
pub struct HostPingResult {
    pub host_name: String,
    pub status: PingStatus,
    pub error: Option<String>,
    pub duration: Duration,
}

/// Manages asynchronous SSH connectivity checks for multiple hosts.
#[derive(Clone)]
pub struct PingManager {
    results: Arc<RwLock<HashMap<String, HostPingResult>>>,
    timeout: Duration,
    config_file: Option<String>,
}

impl PingManager {
    /// Creates a new `PingManager` with the specified timeout and optional SSH config file.
    pub fn new(timeout: Duration, config_file: Option<String>) -> Self {
        Self {
            results: Arc::new(RwLock::new(HashMap::new())),
            timeout,
            config_file,
        }
    }

    /// Returns the current connectivity status for a host.
    pub fn get_status(&self, host_name: &str) -> PingStatus {
        let map = self.results.read().unwrap_or_else(|e| e.into_inner());
        map.get(host_name)
            .map(|r| r.status)
            .unwrap_or(PingStatus::Unknown)
    }

    /// Returns the full ping result for a host, if available.
    pub fn get_result(&self, host_name: &str) -> Option<HostPingResult> {
        let map = self.results.read().unwrap_or_else(|e| e.into_inner());
        map.get(host_name).cloned()
    }

    fn update_status(
        &self,
        host_name: &str,
        status: PingStatus,
        error: Option<String>,
        duration: Duration,
    ) {
        let mut map = self.results.write().unwrap_or_else(|e| e.into_inner());
        map.insert(
            host_name.to_string(),
            HostPingResult {
                host_name: host_name.to_string(),
                status,
                error,
                duration,
            },
        );
    }

    /// Performs an SSH connectivity check for a single host.
    pub fn ping_host(&self, host: &SSHHost) -> HostPingResult {
        let start = Instant::now();
        self.update_status(&host.name, PingStatus::Connecting, None, Duration::ZERO);

        if !host.proxy_jump.is_empty() || !host.proxy_command.is_empty() {
            return self.ping_with_external_command(host, start);
        }

        let hostname = if host.hostname.is_empty() {
            &host.name
        } else {
            &host.hostname
        };
        let port = if host.port.is_empty() {
            "22"
        } else {
            &host.port
        };

        let addr_str = if hostname.contains(':') && !hostname.starts_with('[') {
            format!("[{hostname}]:{port}")
        } else {
            format!("{hostname}:{port}")
        };

        let addrs: Vec<_> = match addr_str.to_socket_addrs() {
            Ok(iter) => iter.collect(),
            Err(err) => {
                let duration = start.elapsed();
                let err_msg = err.to_string();
                self.update_status(
                    &host.name,
                    PingStatus::Offline,
                    Some(err_msg.clone()),
                    duration,
                );
                return HostPingResult {
                    host_name: host.name.clone(),
                    status: PingStatus::Offline,
                    error: Some(err_msg),
                    duration,
                };
            }
        };

        let mut last_err: Option<String> = None;
        let mut connected: Option<TcpStream> = None;

        for addr in addrs {
            match TcpStream::connect_timeout(&addr, self.timeout) {
                Ok(stream) => {
                    connected = Some(stream);
                    break;
                }
                Err(e) => {
                    last_err = Some(e.to_string());
                }
            }
        }

        let Some(mut stream) = connected else {
            let duration = start.elapsed();
            let err_msg = last_err.unwrap_or_else(|| "no addresses resolved".to_string());
            self.update_status(
                &host.name,
                PingStatus::Offline,
                Some(err_msg.clone()),
                duration,
            );
            return HostPingResult {
                host_name: host.name.clone(),
                status: PingStatus::Offline,
                error: Some(err_msg),
                duration,
            };
        };

        // Attempt a short SSH banner read (2s max) without requiring authentication.
        let banner_timeout = Duration::from_secs(2).min(self.timeout);
        let _ = stream.set_read_timeout(Some(banner_timeout));
        let mut buf = [0u8; 64];
        let banner_err = match stream.read(&mut buf) {
            Ok(_) => None,
            Err(e) => Some(e.to_string()),
        };

        let duration = start.elapsed();
        // Matching upstream behavior: once TCP succeeds, consider host online unless a
        // definitive connection-level error occurred.
        let status = match &banner_err {
            Some(msg) if is_connection_error(msg) => PingStatus::Offline,
            _ => PingStatus::Online,
        };

        self.update_status(&host.name, status, banner_err.clone(), duration);
        HostPingResult {
            host_name: host.name.clone(),
            status,
            error: banner_err,
            duration,
        }
    }

    fn ping_with_external_command(&self, host: &SSHHost, start: Instant) -> HostPingResult {
        let timeout_sec = self.timeout.as_secs().max(1);
        let mut args = vec![
            "-q".to_string(),
            "-o".to_string(),
            "BatchMode=yes".to_string(),
            "-o".to_string(),
            "StrictHostKeyChecking=no".to_string(),
            "-o".to_string(),
            format!("ConnectTimeout={timeout_sec}"),
        ];
        if let Some(ref cfg) = self.config_file {
            if !cfg.is_empty() {
                args.push("-F".to_string());
                args.push(cfg.clone());
            }
        }
        args.push(host.name.clone());
        args.push("exit".to_string());

        let output = Command::new("ssh")
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();

        let duration = start.elapsed();
        let (status, error) = match output {
            Ok(exit) if exit.success() => (PingStatus::Online, None),
            Ok(exit) => (
                PingStatus::Offline,
                Some(format!("ssh exited with status {exit}")),
            ),
            Err(err) => (PingStatus::Offline, Some(err.to_string())),
        };

        self.update_status(&host.name, status, error.clone(), duration);
        HostPingResult {
            host_name: host.name.clone(),
            status,
            error,
            duration,
        }
    }

    /// Pings all provided hosts concurrently and returns a receiver streaming results.
    pub fn ping_all_hosts(&self, hosts: Vec<SSHHost>) -> Receiver<HostPingResult> {
        let (tx, rx) = mpsc::channel();
        for host in hosts {
            let pm = self.clone();
            let tx = tx.clone();
            thread::spawn(move || {
                let result = pm.ping_host(&host);
                let _ = tx.send(result);
            });
        }
        rx
    }
}

/// Reports whether an error message represents a connection failure.
pub fn is_connection_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    const PATTERNS: &[&str] = &[
        "connection refused",
        "no route to host",
        "network is unreachable",
        "connection timed out",
        "connection reset",
    ];
    PATTERNS.iter().any(|p| lower.contains(p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    #[test]
    fn test_ping_status_display() {
        assert_eq!(PingStatus::Unknown.to_string(), "unknown");
        assert_eq!(PingStatus::Connecting.to_string(), "connecting");
        assert_eq!(PingStatus::Online.to_string(), "online");
        assert_eq!(PingStatus::Offline.to_string(), "offline");
    }

    #[test]
    fn test_ping_online_local_ssh_banner() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let _ = stream.write_all(b"SSH-2.0-OpenSSH_9.9\r\n");
            }
        });

        let pm = PingManager::new(Duration::from_secs(2), None);
        let host = SSHHost {
            name: "local-test".into(),
            hostname: "127.0.0.1".into(),
            port: port.to_string(),
            ..Default::default()
        };

        let result = pm.ping_host(&host);
        assert_eq!(result.status, PingStatus::Online);
        assert_eq!(pm.get_status("local-test"), PingStatus::Online);
        let _ = handle.join();
    }

    #[test]
    fn test_ping_offline_closed_port() {
        // Bind and drop to obtain a likely-closed ephemeral port
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);

        let pm = PingManager::new(Duration::from_millis(500), None);
        let host = SSHHost {
            name: "closed-port".into(),
            hostname: "127.0.0.1".into(),
            port: port.to_string(),
            ..Default::default()
        };

        let result = pm.ping_host(&host);
        assert_eq!(result.status, PingStatus::Offline);
        assert_eq!(pm.get_status("closed-port"), PingStatus::Offline);
    }

    #[test]
    fn test_ping_all_hosts_concurrent() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let _ = stream.write_all(b"SSH-2.0-Test\r\n");
            }
        });

        let closed_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let closed_port = closed_listener.local_addr().unwrap().port();
        drop(closed_listener);

        let pm = PingManager::new(Duration::from_millis(800), None);
        let hosts = vec![
            SSHHost {
                name: "up".into(),
                hostname: "127.0.0.1".into(),
                port: port.to_string(),
                ..Default::default()
            },
            SSHHost {
                name: "bad".into(),
                hostname: "127.0.0.1".into(),
                port: closed_port.to_string(),
                ..Default::default()
            },
        ];

        let rx = pm.ping_all_hosts(hosts);
        let results: Vec<_> = rx.into_iter().collect();
        assert_eq!(results.len(), 2);
        assert_eq!(pm.get_status("up"), PingStatus::Online);
        assert_eq!(pm.get_status("bad"), PingStatus::Offline);
        let _ = handle.join();
    }
}
