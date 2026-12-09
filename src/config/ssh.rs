use std::collections::HashSet;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};

use crate::config::permissions::{set_secure_dir_permissions, set_secure_file_permissions};
use crate::config::tokenize::{is_verbatim_keyword, split_config_line};

static CONFIG_MUTEX: Mutex<()> = Mutex::new(());

/// Represents an SSH host configuration parsed from an OpenSSH config file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SSHHost {
    pub name: String,
    pub hostname: String,
    pub user: String,
    pub port: String,
    pub identity: String,
    /// `IdentityFile` lines after the first one, in file order.
    #[serde(default)]
    pub extra_identities: Vec<String>,
    pub proxy_jump: String,
    pub proxy_command: String,
    pub options: String,
    /// Command to execute after SSH connection (`RemoteCommand`).
    pub remote_command: String,
    /// Request TTY (`yes`, `no`, `force`, `auto`).
    pub request_tty: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Path to the config file where this host is defined.
    pub source_file: String,
    /// 1-indexed line number in the source file where this host block starts.
    pub line_number: usize,
}

/// Returns the user's home directory, checking `HOME` then `USERPROFILE`.
pub fn get_home_dir() -> Result<PathBuf> {
    if let Ok(home) = env::var("HOME") {
        if !home.is_empty() {
            return Ok(PathBuf::from(home));
        }
    }
    if let Ok(profile) = env::var("USERPROFILE") {
        if !profile.is_empty() {
            return Ok(PathBuf::from(profile));
        }
    }
    Err(anyhow!("could not determine user home directory"))
}

/// Returns the default SSH config path (`~/.ssh/config`).
pub fn get_default_ssh_config_path() -> Result<PathBuf> {
    Ok(get_home_dir()?.join(".ssh").join("config"))
}

/// Returns the SSHM configuration directory.
/// - Windows: `%APPDATA%\sshm` (fallback: `<home>\.config\sshm`)
/// - Unix/macOS: `$XDG_CONFIG_HOME/sshm` (fallback: `~/.config/sshm`)
pub fn get_sshm_config_dir() -> Result<PathBuf> {
    let home = get_home_dir()?;
    #[cfg(windows)]
    {
        if let Ok(app_data) = env::var("APPDATA") {
            if !app_data.is_empty() {
                return Ok(PathBuf::from(app_data).join("sshm"));
            }
        }
        Ok(home.join(".config").join("sshm"))
    }
    #[cfg(not(windows))]
    {
        if let Ok(xdg) = env::var("XDG_CONFIG_HOME") {
            if !xdg.is_empty() {
                return Ok(PathBuf::from(xdg).join("sshm"));
            }
        }
        Ok(home.join(".config").join("sshm"))
    }
}

/// Returns the SSHM backup directory (`<config_dir>/backups`).
pub fn get_sshm_backup_dir() -> Result<PathBuf> {
    Ok(get_sshm_config_dir()?.join("backups"))
}

/// Returns the `.ssh` directory path (`~/.ssh`).
pub fn get_ssh_directory() -> Result<PathBuf> {
    Ok(get_home_dir()?.join(".ssh"))
}

fn ensure_ssh_directory() -> Result<()> {
    let ssh_dir = get_ssh_directory()?;
    if !ssh_dir.exists() {
        fs::create_dir_all(&ssh_dir)?;
        set_secure_dir_permissions(&ssh_dir)?;
    }
    Ok(())
}

fn abs_path(path: &Path) -> Result<PathBuf> {
    if path.is_absolute() {
        Ok(normalize_path(path))
    } else {
        Ok(normalize_path(&env::current_dir()?.join(path)))
    }
}

fn normalize_path(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn get_main_config_abs_path() -> Option<PathBuf> {
    get_default_ssh_config_path()
        .ok()
        .and_then(|p| abs_path(&p).ok())
}

/// Creates a backup of `config_path` inside `<sshm_config_dir>/backups/<filename>.backup`.
pub fn backup_config(config_path: &Path) -> Result<()> {
    let backup_dir = get_sshm_backup_dir().context("failed to get backup directory")?;
    fs::create_dir_all(&backup_dir).context("failed to create backup directory")?;

    let filename = config_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("config");
    let backup_path = backup_dir.join(format!("{filename}.backup"));

    fs::copy(config_path, &backup_path).with_context(|| {
        format!(
            "failed to copy {} to backup {}",
            config_path.display(),
            backup_path.display()
        )
    })?;
    let _ = set_secure_file_permissions(&backup_path);
    Ok(())
}

/// Parses the default SSH config file (`~/.ssh/config`) and returns the list of hosts.
pub fn parse_ssh_config() -> Result<Vec<SSHHost>> {
    let config_path = get_default_ssh_config_path()?;
    parse_ssh_config_file(&config_path)
}

/// Parses a specific SSH config file (including its `Include` directives) and returns the list of hosts.
pub fn parse_ssh_config_file(config_path: &Path) -> Result<Vec<SSHHost>> {
    let mut processed = HashSet::new();
    let mut order = Vec::new();
    parse_ssh_config_file_recursive(config_path, &mut processed, &mut order)
}

fn parse_ssh_config_file_recursive(
    config_path: &Path,
    processed_files: &mut HashSet<PathBuf>,
    file_order: &mut Vec<PathBuf>,
) -> Result<Vec<SSHHost>> {
    let abs = abs_path(config_path)
        .with_context(|| format!("failed to resolve absolute path for {}", config_path.display()))?;

    // Prevent circular includes
    if processed_files.contains(&abs) {
        return Ok(Vec::new());
    }
    processed_files.insert(abs.clone());
    file_order.push(abs.clone());

    if !config_path.exists() {
        // Only auto-create the main default config file, not included files
        if get_main_config_abs_path().as_ref() == Some(&abs) {
            ensure_ssh_directory().context("failed to create .ssh directory")?;
            OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false)
                .open(config_path)
                .context("failed to create SSH config file")?;
            set_secure_file_permissions(config_path)
                .context("failed to set secure permissions")?;
        }
        return Ok(Vec::new());
    }

    let file = File::open(config_path)
        .with_context(|| format!("failed to open SSH config file {}", config_path.display()))?;
    let reader = BufReader::new(file);

    let mut hosts = Vec::new();
    let mut current_host: Option<(SSHHost, Vec<String>)> = None;
    let mut pending_tags: Vec<String> = Vec::new();

    for (idx, line_res) in reader.lines().enumerate() {
        let line_number = idx + 1;
        let raw_line = line_res?;
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }

        // Check for `# Tags:` comment
        if let Some(rest) = line.strip_prefix("# Tags:") {
            let tags_str = rest.trim();
            if !tags_str.is_empty() {
                for tag in tags_str.split(',') {
                    let tag = tag.trim();
                    if !tag.is_empty() {
                        pending_tags.push(tag.to_string());
                    }
                }
            }
            continue;
        }

        let Some(parsed) = split_config_line(line) else {
            continue;
        };
        if parsed.args.is_empty() {
            continue;
        }

        let key = parsed.keyword.to_ascii_lowercase();
        let raw = if is_verbatim_keyword(&key) {
            parsed.raw.as_str()
        } else {
            parsed.raw_no_comment.as_str()
        };
        let value = parsed.args.join(" ");

        match key.as_str() {
            "include" => {
                for pattern in &parsed.args {
                    if let Ok(include_hosts) = process_include_directive(
                        pattern,
                        config_path,
                        processed_files,
                        file_order,
                    ) {
                        hosts.extend(include_hosts);
                    }
                }
            }
            "match" => {
                append_host_with_aliases(&mut hosts, current_host.take());
                pending_tags.clear();
            }
            "host" => {
                append_host_with_aliases(&mut hosts, current_host.take());

                let valid_host_names: Vec<String> = parsed
                    .args
                    .into_iter()
                    .filter(|h| is_concrete_host_name(h))
                    .collect();

                if valid_host_names.is_empty() {
                    pending_tags.clear();
                    continue;
                }

                let host = SSHHost {
                    name: valid_host_names[0].clone(),
                    port: "22".to_string(),
                    tags: std::mem::take(&mut pending_tags),
                    source_file: abs.to_string_lossy().into_owned(),
                    line_number,
                    ..Default::default()
                };
                let aliases = if valid_host_names.len() > 1 {
                    valid_host_names[1..].to_vec()
                } else {
                    Vec::new()
                };
                current_host = Some((host, aliases));
            }
            "hostname" => {
                if let Some((h, _)) = current_host.as_mut() {
                    h.hostname = value;
                }
            }
            "user" => {
                if let Some((h, _)) = current_host.as_mut() {
                    h.user = value;
                }
            }
            "port" => {
                if let Some((h, _)) = current_host.as_mut() {
                    h.port = value;
                }
            }
            "identityfile" => {
                if let Some((h, _)) = current_host.as_mut() {
                    if h.identity.is_empty() {
                        h.identity = value;
                    } else {
                        h.extra_identities.push(value);
                    }
                }
            }
            "proxyjump" => {
                if let Some((h, _)) = current_host.as_mut() {
                    h.proxy_jump = raw.to_string();
                }
            }
            "proxycommand" => {
                if let Some((h, _)) = current_host.as_mut() {
                    h.proxy_command = raw.to_string();
                }
            }
            "remotecommand" => {
                if let Some((h, _)) = current_host.as_mut() {
                    h.remote_command = raw.to_string();
                }
            }
            "requesttty" => {
                if let Some((h, _)) = current_host.as_mut() {
                    h.request_tty = value;
                }
            }
            _ => {
                if let Some((h, _)) = current_host.as_mut() {
                    let entry = format!("{} {}", parsed.keyword, raw);
                    if h.options.is_empty() {
                        h.options = entry;
                    } else {
                        h.options.push('\n');
                        h.options.push_str(&entry);
                    }
                }
            }
        }
    }

    append_host_with_aliases(&mut hosts, current_host);
    Ok(hosts)
}

fn append_host_with_aliases(hosts: &mut Vec<SSHHost>, host: Option<(SSHHost, Vec<String>)>) {
    let Some((h, aliases)) = host else {
        return;
    };
    hosts.push(h.clone());
    for alias in aliases {
        let mut alias_host = h.clone();
        alias_host.name = alias;
        hosts.push(alias_host);
    }
}

fn expand_include_pattern(pattern: &str, base_config_path: &Path) -> Result<String> {
    let expanded = if let Some(rest) = pattern.strip_prefix('~') {
        let home = get_home_dir().context("failed to get home directory")?;
        let trimmed = rest.trim_start_matches(['/', '\\']);
        if trimmed.is_empty() {
            home
        } else {
            home.join(trimmed)
        }
    } else {
        let p = PathBuf::from(pattern);
        if p.is_absolute() {
            p
        } else {
            let base_dir = base_config_path.parent().unwrap_or_else(|| Path::new("."));
            base_dir.join(p)
        }
    };
    Ok(expanded.to_string_lossy().into_owned())
}

fn process_include_directive(
    pattern: &str,
    base_config_path: &Path,
    processed_files: &mut HashSet<PathBuf>,
    file_order: &mut Vec<PathBuf>,
) -> Result<Vec<SSHHost>> {
    let glob_pattern = expand_include_pattern(pattern, base_config_path)?;
    let entries = glob::glob(&glob_pattern)
        .with_context(|| format!("failed to glob pattern {glob_pattern}"))?;

    let mut all_hosts = Vec::new();
    for entry in entries.flatten() {
        if entry.is_dir() {
            continue;
        }
        let path_str = entry.to_string_lossy();
        if path_str.ends_with(".backup") || path_str.ends_with(".md") {
            continue;
        }
        if is_non_ssh_config_file(&entry) {
            continue;
        }
        if let Ok(hosts) = parse_ssh_config_file_recursive(&entry, processed_files, file_order) {
            all_hosts.extend(hosts);
        }
    }
    Ok(all_hosts)
}

fn is_non_ssh_config_file(file_path: &Path) -> bool {
    let Some(file_name) = file_path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let lower = file_name.to_ascii_lowercase();

    if lower == "readme" || lower == "readme.txt" {
        return true;
    }

    const EXCLUDED_EXTS: &[&str] = &[
        ".txt", ".md", ".rst", ".doc", ".docx", ".pdf", ".log", ".tmp", ".bak", ".old", ".orig",
        ".json", ".xml", ".yaml", ".yml", ".toml", ".sh", ".bash", ".zsh", ".fish", ".ps1",
        ".bat", ".cmd", ".py", ".pl", ".rb", ".js", ".php", ".go", ".c", ".cpp", ".jpg", ".jpeg",
        ".png", ".gif", ".bmp", ".svg", ".zip", ".tar", ".gz", ".bz2", ".xz",
    ];
    if EXCLUDED_EXTS.iter().any(|ext| lower.ends_with(ext)) {
        return true;
    }

    if lower.starts_with('.') {
        return true;
    }

    has_non_ssh_content(file_path)
}

fn has_non_ssh_content(file_path: &Path) -> bool {
    let Ok(mut file) = File::open(file_path) else {
        return false;
    };
    let mut buffer = [0u8; 2048];
    let Ok(n) = file.read(&mut buffer) else {
        return false;
    };
    let content = String::from_utf8_lossy(&buffer[..n]).to_ascii_lowercase();
    const INDICATORS: &[&str] = &[
        "<!doctype",
        "<html>",
        "<xml>",
        "<?xml",
        "#!/bin/",
        "#!/usr/bin/",
        "# readme",
        "# documentation",
        "# license",
        "package main",
        "function ",
        "class ",
        "def ",
        "import ",
        "require ",
        "#include",
        "select ",
        "insert ",
        "update ",
        "delete ",
    ];
    INDICATORS.iter().any(|ind| content.contains(ind))
}

/// Formats a value for an SSH config file, adding quotes and minimal escaping when needed.
pub fn format_ssh_config_value(value: &str) -> String {
    if value.is_empty() || !needs_quoting(value) {
        return value.to_string();
    }

    let bytes = value.as_bytes();
    let mut out = String::with_capacity(value.len() + 4);
    out.push('"');
    let mut i = 0;
    while i < bytes.len() {
        let ch = value[i..].chars().next().unwrap();
        let ch_len = ch.len_utf8();
        match ch {
            '"' => out.push_str(r#"\""#),
            '\\' => {
                let next_is_escapable = if i + 1 == bytes.len() {
                    true
                } else {
                    matches!(bytes[i + 1], b'"' | b'\'' | b'\\')
                };
                if next_is_escapable {
                    out.push_str(r#"\\"#);
                } else {
                    out.push('\\');
                }
            }
            _ => out.push(ch),
        }
        i += ch_len;
    }
    out.push('"');
    out
}

fn needs_quoting(value: &str) -> bool {
    if value.contains([' ', '\t', '"', '\''])
        || value.starts_with('#')
        || value.starts_with('=')
    {
        return true;
    }
    value.contains(r"\\")
}

fn format_host_names(names: &[String]) -> String {
    names
        .iter()
        .map(|n| format_ssh_config_value(n))
        .collect::<Vec<_>>()
        .join(" ")
}

fn host_directive_lines(host: &SSHHost) -> Vec<String> {
    let mut lines = vec![format!("    HostName {}", format_ssh_config_value(&host.hostname))];
    if !host.user.is_empty() {
        lines.push(format!("    User {}", format_ssh_config_value(&host.user)));
    }
    if !host.port.is_empty() && host.port != "22" {
        lines.push(format!("    Port {}", host.port));
    }
    if !host.identity.is_empty() {
        lines.push(format!(
            "    IdentityFile {}",
            format_ssh_config_value(&host.identity)
        ));
    }
    for identity in &host.extra_identities {
        lines.push(format!(
            "    IdentityFile {}",
            format_ssh_config_value(identity)
        ));
    }
    if !host.proxy_jump.is_empty() {
        lines.push(format!("    ProxyJump {}", host.proxy_jump));
    }
    if !host.proxy_command.is_empty() {
        lines.push(format!("    ProxyCommand={}", host.proxy_command));
    }
    if !host.remote_command.is_empty() {
        lines.push(format!("    RemoteCommand {}", host.remote_command));
    }
    if !host.request_tty.is_empty() {
        lines.push(format!("    RequestTTY {}", host.request_tty));
    }
    for option in host.options.split('\n') {
        let trimmed = option.trim();
        if !trimmed.is_empty() {
            lines.push(format!("    {trimmed}"));
        }
    }
    lines
}

/// Adds a new SSH host to the default SSH config file.
pub fn add_ssh_host(host: &SSHHost) -> Result<()> {
    let config_path = get_default_ssh_config_path()?;
    add_ssh_host_to_file(host, &config_path)
}

/// Adds a new SSH host to a specific SSH config file.
pub fn add_ssh_host_to_file(host: &SSHHost, config_path: &Path) -> Result<()> {
    let _guard = CONFIG_MUTEX.lock().unwrap_or_else(|e| e.into_inner());

    if config_path.exists() {
        backup_config(config_path).context("failed to create backup")?;
    } else if let Some(parent) = config_path.parent() {
        fs::create_dir_all(parent)?;
    }

    if host_exists_in_file(&host.name, config_path)? {
        return Err(anyhow!("host '{}' already exists", host.name));
    }

    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(config_path)?;
    let _ = set_secure_file_permissions(config_path);

    writeln!(file)?;
    if !host.tags.is_empty() {
        writeln!(file, "# Tags: {}", host.tags.join(", "))?;
    }
    writeln!(
        file,
        "Host {}",
        format_host_names(std::slice::from_ref(&host.name))
    )?;
    for line in host_directive_lines(host) {
        writeln!(file, "{line}")?;
    }
    Ok(())
}

/// Adds a new SSH host to `target_file` (or default config if `target_file` is empty).
pub fn add_ssh_host_with_file_selection(host: &SSHHost, target_file: Option<&Path>) -> Result<()> {
    match target_file {
        Some(p) if !p.as_os_str().is_empty() => add_ssh_host_to_file(host, p),
        _ => add_ssh_host(host),
    }
}

/// Converts SSH command-line options (`-o Key=Val ...`) or config-format options
/// into normalized config format (`Key Val\n...`).
pub fn parse_ssh_options_from_command(options: &str) -> String {
    let options = options.trim();
    if options.is_empty() {
        return String::new();
    }

    let words = split_config_line(&format!("options {options}"))
        .map(|l| l.args)
        .unwrap_or_default();

    if !words.iter().any(|w| is_ssh_option_flag(w)) {
        let mut result = Vec::new();
        for line in options.split('\n') {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let parts: Vec<&str> = trimmed.split_whitespace().collect();
            if !parts.is_empty() {
                result.push(parts.join(" "));
            }
        }
        return result.join("\n");
    }

    let mut result: Vec<String> = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let word = &words[i];
        let mut option = if word == "-o" && i + 1 < words.len() {
            i += 1;
            words[i].clone()
        } else if is_ssh_option_flag(word) && word != "-o" {
            word[2..].to_string()
        } else if let Some(last) = result.last_mut() {
            last.push(' ');
            last.push_str(word);
            i += 1;
            continue;
        } else {
            word.clone()
        };

        if let Some((key, value)) = option.split_once('=') {
            option = format!("{key} {value}");
        }
        result.push(option);
        i += 1;
    }

    result.join("\n")
}

fn is_ssh_option_flag(word: &str) -> bool {
    word == "-o" || (word.starts_with("-o") && word.contains('='))
}

/// Converts SSH config-format options (`Key Val\n...`) into command-line format
/// (`-o Key=Val ...`), quoting values when required for round-trip symmetry.
pub fn format_ssh_options_for_command(options: &str) -> String {
    if options.is_empty() {
        return String::new();
    }
    let trimmed = options.trim();
    if trimmed.starts_with("-o ") {
        return trimmed.to_string();
    }

    let mut result = Vec::new();
    for line in options.split('\n') {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let formatted = if let Some((key, value)) = line.split_once(' ') {
            format!("{key}={value}")
        } else {
            line.to_string()
        };
        result.push(format!("-o {}", format_ssh_config_value(&formatted)));
    }
    result.join(" ")
}

fn is_concrete_host_name(name: &str) -> bool {
    !name.contains(['*', '?']) && !is_negated_pattern(name)
}

fn is_negated_pattern(pattern: &str) -> bool {
    pattern.starts_with('!')
}

fn negated_patterns(patterns: &[String]) -> Vec<String> {
    patterns
        .iter()
        .filter(|p| is_negated_pattern(p))
        .cloned()
        .collect()
}

fn host_line_keeping_negations(names: &[String], replaced_patterns: &[String]) -> String {
    let mut patterns = names.to_vec();
    patterns.extend(negated_patterns(replaced_patterns));
    format!("Host {}", format_host_names(&patterns))
}

pub(crate) fn host_line_names(line: &str) -> Option<Vec<String>> {
    let parsed = split_config_line(line)?;
    if !parsed.keyword.eq_ignore_ascii_case("host") {
        return None;
    }
    Some(parsed.args)
}

fn is_block_start(line: &str) -> bool {
    let Some(parsed) = split_config_line(line) else {
        return false;
    };
    parsed.keyword.eq_ignore_ascii_case("host") || parsed.keyword.eq_ignore_ascii_case("match")
}

fn block_end(lines: &[String], start: usize) -> usize {
    let mut end = start;
    while end < lines.len() && !lines[end].trim().is_empty() && !is_block_start(&lines[end]) {
        end += 1;
    }
    end
}

/// Checks if a host exists in the default SSH config (including includes).
pub fn host_exists(host_name: &str) -> Result<bool> {
    let hosts = parse_ssh_config()?;
    Ok(hosts.iter().any(|h| h.name == host_name))
}

/// Checks if a host exists in a specific config file (does not follow includes).
pub fn host_exists_in_file(host_name: &str, config_path: &Path) -> Result<bool> {
    host_exists_in_specific_file(host_name, config_path)
}

/// Checks if a host exists in a specific file only (no includes).
pub fn host_exists_in_specific_file(host_name: &str, config_path: &Path) -> Result<bool> {
    if !config_path.exists() {
        return Ok(false);
    }
    let file = File::open(config_path)?;
    let reader = BufReader::new(file);
    for line_res in reader.lines() {
        let line = line_res?;
        if let Some(names) = host_line_names(line.trim()) {
            if names.iter().any(|n| n == host_name) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Retrieves a specific host configuration by name from the default config.
pub fn get_ssh_host(host_name: &str) -> Result<SSHHost> {
    let hosts = parse_ssh_config()?;
    hosts
        .into_iter()
        .find(|h| h.name == host_name)
        .ok_or_else(|| anyhow!("host '{host_name}' not found"))
}

/// Retrieves a specific host configuration by name from a specific config file (and its includes).
pub fn get_ssh_host_from_file(host_name: &str, config_path: &Path) -> Result<SSHHost> {
    let hosts = parse_ssh_config_file(config_path)?;
    hosts
        .into_iter()
        .find(|h| h.name == host_name)
        .ok_or_else(|| anyhow!("host '{host_name}' not found"))
}

/// Performs a fast check whether a host exists in the default SSH config (with early termination).
pub fn quick_host_exists(host_name: &str) -> Result<bool> {
    let config_path = get_default_ssh_config_path()?;
    quick_host_exists_in_file(host_name, &config_path)
}

/// Performs a fast check whether a host exists in `config_path` or its includes.
pub fn quick_host_exists_in_file(host_name: &str, config_path: &Path) -> Result<bool> {
    let mut processed = HashSet::new();
    quick_host_search_in_file(host_name, config_path, &mut processed)
}

fn quick_host_search_in_file(
    host_name: &str,
    config_path: &Path,
    processed_files: &mut HashSet<PathBuf>,
) -> Result<bool> {
    let abs = abs_path(config_path)?;
    if processed_files.contains(&abs) {
        return Ok(false);
    }
    processed_files.insert(abs);

    if !config_path.exists() {
        return Ok(false);
    }

    let file = File::open(config_path)?;
    let reader = BufReader::new(file);
    for line_res in reader.lines() {
        let line = line_res?;
        let Some(parsed) = split_config_line(&line) else {
            continue;
        };
        if parsed.args.is_empty() {
            continue;
        }
        let key = parsed.keyword.to_ascii_lowercase();
        match key.as_str() {
            "include" => {
                for pattern in &parsed.args {
                    if let Ok(true) =
                        quick_search_include(host_name, pattern, config_path, processed_files)
                    {
                        return Ok(true);
                    }
                }
            }
            "host" => {
                for candidate in &parsed.args {
                    if is_concrete_host_name(candidate) && candidate == host_name {
                        return Ok(true);
                    }
                }
            }
            _ => {}
        }
    }
    Ok(false)
}

fn quick_search_include(
    host_name: &str,
    pattern: &str,
    base_config_path: &Path,
    processed_files: &mut HashSet<PathBuf>,
) -> Result<bool> {
    let glob_pattern = expand_include_pattern(pattern, base_config_path)?;
    let entries = glob::glob(&glob_pattern)?;
    for entry in entries.flatten() {
        if entry.is_dir() || is_non_ssh_config_file(&entry) {
            continue;
        }
        if let Ok(true) = quick_host_search_in_file(host_name, &entry, processed_files) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Checks if a host is part of a multi-host `Host` declaration in `config_path`.
/// Negated patterns (`!name`) are not counted as hosts.
pub fn is_part_of_multi_host_declaration(
    host_name: &str,
    config_path: &Path,
) -> Result<(bool, Vec<String>)> {
    let content = fs::read_to_string(config_path)?;
    for line in content.lines() {
        if let Some(patterns) = host_line_names(line.trim()) {
            let host_names: Vec<String> = patterns
                .into_iter()
                .filter(|p| !is_negated_pattern(p))
                .collect();
            if host_names.iter().any(|n| n == host_name) {
                return Ok((host_names.len() > 1, host_names));
            }
        }
    }
    Ok((false, Vec::new()))
}

/// Updates an existing SSH host configuration, searching across all config files.
pub fn update_ssh_host(old_name: &str, new_host: &SSHHost) -> Result<()> {
    let existing = find_host_in_all_configs(old_name)?;
    let mut updated = new_host.clone();
    updated.source_file = existing.source_file.clone();
    update_ssh_host_in_file(old_name, &updated, Path::new(&existing.source_file))
}

/// Updates an existing SSH host configuration in a specific file.
pub fn update_ssh_host_in_file(
    old_name: &str,
    new_host: &SSHHost,
    config_path: &Path,
) -> Result<()> {
    let _guard = CONFIG_MUTEX.lock().unwrap_or_else(|e| e.into_inner());

    backup_config(config_path).context("failed to create backup")?;

    let (is_multi_host, host_names) = is_part_of_multi_host_declaration(old_name, config_path)
        .context("failed to check multi-host declaration")?;

    let content = fs::read_to_string(config_path)?.replace("\r\n", "\n");
    let lines: Vec<String> = content.split('\n').map(|s| s.to_string()).collect();
    let mut new_lines: Vec<String> = Vec::with_capacity(lines.len() + 8);
    let mut i = 0;
    let mut host_found = false;

    while i < lines.len() {
        let line = lines[i].trim();

        // Check for `# Tags:` followed by `Host`
        if line.starts_with("# Tags:") && i + 1 < lines.len() {
            let next_line = lines[i + 1].trim();
            if let Some(found_host_names) = host_line_names(next_line) {
                if let Some(target_idx) = found_host_names.iter().position(|n| n == old_name) {
                    host_found = true;

                    if is_multi_host && host_names.len() > 1 {
                        let remaining: Vec<String> = found_host_names
                            .iter()
                            .enumerate()
                            .filter(|(idx, _)| *idx != target_idx)
                            .map(|(_, h)| h.clone())
                            .collect();

                        new_lines.push(lines[i].clone());
                        if !remaining.is_empty() {
                            new_lines.push(format!("Host {}", format_host_names(&remaining)));
                            i += 2;
                            let end = block_end(&lines, i);
                            new_lines.extend_from_slice(&lines[i..end]);
                            i = end;
                        } else {
                            i += 2;
                            i = block_end(&lines, i);
                        }

                        new_lines.push(String::new());
                        if !new_host.tags.is_empty() {
                            new_lines.push(format!("# Tags: {}", new_host.tags.join(", ")));
                        }
                        new_lines.push(format!(
                            "Host {}",
                            format_host_names(std::slice::from_ref(&new_host.name))
                        ));
                        new_lines.extend(host_directive_lines(new_host));
                        new_lines.push(String::new());
                        continue;
                    } else {
                        i += 2;
                        i = block_end(&lines, i);
                        while i < lines.len() && lines[i].trim().is_empty() {
                            i += 1;
                        }

                        if new_lines
                            .last()
                            .is_some_and(|last| !last.trim().is_empty())
                        {
                            new_lines.push(String::new());
                        }
                        if !new_host.tags.is_empty() {
                            new_lines.push(format!("# Tags: {}", new_host.tags.join(", ")));
                        }
                        new_lines.push(host_line_keeping_negations(
                            std::slice::from_ref(&new_host.name),
                            &found_host_names,
                        ));
                        new_lines.extend(host_directive_lines(new_host));
                        new_lines.push(String::new());
                        continue;
                    }
                }
            }
        }

        // Check for `Host` line without tags
        if let Some(found_host_names) = host_line_names(line) {
            if let Some(target_idx) = found_host_names.iter().position(|n| n == old_name) {
                host_found = true;

                if is_multi_host && host_names.len() > 1 {
                    let remaining: Vec<String> = found_host_names
                        .iter()
                        .enumerate()
                        .filter(|(idx, _)| *idx != target_idx)
                        .map(|(_, h)| h.clone())
                        .collect();

                    if !remaining.is_empty() {
                        new_lines.push(format!("Host {}", format_host_names(&remaining)));
                        i += 1;
                        let end = block_end(&lines, i);
                        new_lines.extend_from_slice(&lines[i..end]);
                        i = end;
                    } else {
                        i += 1;
                        i = block_end(&lines, i);
                    }

                    new_lines.push(String::new());
                    if !new_host.tags.is_empty() {
                        new_lines.push(format!("# Tags: {}", new_host.tags.join(", ")));
                    }
                    new_lines.push(format!(
                        "Host {}",
                        format_host_names(std::slice::from_ref(&new_host.name))
                    ));
                    new_lines.extend(host_directive_lines(new_host));
                    new_lines.push(String::new());
                    continue;
                } else {
                    i += 1;
                    i = block_end(&lines, i);
                    while i < lines.len() && lines[i].trim().is_empty() {
                        i += 1;
                    }

                    if new_lines
                        .last()
                        .is_some_and(|last| !last.trim().is_empty())
                    {
                        new_lines.push(String::new());
                    }
                    if !new_host.tags.is_empty() {
                        new_lines.push(format!("# Tags: {}", new_host.tags.join(", ")));
                    }
                    new_lines.push(host_line_keeping_negations(
                        std::slice::from_ref(&new_host.name),
                        &found_host_names,
                    ));
                    new_lines.extend(host_directive_lines(new_host));
                    new_lines.push(String::new());
                    continue;
                }
            }
        }

        new_lines.push(lines[i].clone());
        i += 1;
    }

    if !host_found {
        return Err(anyhow!("host '{old_name}' not found"));
    }

    let new_content = new_lines.join("\n");
    fs::write(config_path, new_content)?;
    let _ = set_secure_file_permissions(config_path);
    Ok(())
}

/// Deletes an SSH host configuration, searching across all config files.
pub fn delete_ssh_host(host_name: &str) -> Result<()> {
    let existing = find_host_in_all_configs(host_name)?;
    delete_ssh_host_from_file_with_line(host_name, Path::new(&existing.source_file), 0)
}

/// Deletes a specific SSH host by name, source file, and line number.
pub fn delete_ssh_host_with_line(host: &SSHHost) -> Result<()> {
    delete_ssh_host_from_file_with_line(&host.name, Path::new(&host.source_file), host.line_number)
}

/// Deletes an SSH host from a specific config file (first occurrence).
pub fn delete_ssh_host_from_file(host_name: &str, config_path: &Path) -> Result<()> {
    delete_ssh_host_from_file_with_line(host_name, config_path, 0)
}

/// Deletes an SSH host from a specific config file at a specific 1-indexed line number
/// (`target_line_number == 0` matches the first occurrence).
pub fn delete_ssh_host_from_file_with_line(
    host_name: &str,
    config_path: &Path,
    target_line_number: usize,
) -> Result<()> {
    let _guard = CONFIG_MUTEX.lock().unwrap_or_else(|e| e.into_inner());

    backup_config(config_path).context("failed to create backup")?;

    let (is_multi_host, host_names) = is_part_of_multi_host_declaration(host_name, config_path)
        .context("failed to check multi-host declaration")?;

    let content = fs::read_to_string(config_path)?.replace("\r\n", "\n");
    let lines: Vec<String> = content.split('\n').map(|s| s.to_string()).collect();
    let mut new_lines: Vec<String> = Vec::with_capacity(lines.len());
    let mut i = 0;
    let mut host_found = false;

    while i < lines.len() {
        let current_line_number = i + 1;
        let line = lines[i].trim();

        // Check for `# Tags:` followed by `Host`
        if line.starts_with("# Tags:") && i + 1 < lines.len() {
            let next_line = lines[i + 1].trim();
            let next_line_number = i + 2;
            if let Some(found_host_names) = host_line_names(next_line) {
                if let Some(target_idx) = found_host_names.iter().position(|n| n == host_name) {
                    if target_line_number == 0 || next_line_number == target_line_number {
                        host_found = true;

                        if is_multi_host && host_names.len() > 1 {
                            let remaining: Vec<String> = found_host_names
                                .iter()
                                .enumerate()
                                .filter(|(idx, _)| *idx != target_idx)
                                .map(|(_, h)| h.clone())
                                .collect();

                            new_lines.push(lines[i].clone());
                            if !remaining.is_empty() {
                                new_lines.push(format!("Host {}", format_host_names(&remaining)));
                                i += 2;
                                let end = block_end(&lines, i);
                                new_lines.extend_from_slice(&lines[i..end]);
                                i = end;
                            } else {
                                i += 2;
                                i = block_end(&lines, i);
                            }
                        } else {
                            i += 2;
                            i = block_end(&lines, i);
                        }

                        while i < lines.len() && lines[i].trim().is_empty() {
                            i += 1;
                        }
                        new_lines.extend_from_slice(&lines[i..]);
                        break;
                    }
                }
            }
        }

        // Check for `Host` line without tags
        if let Some(found_host_names) = host_line_names(line) {
            if let Some(target_idx) = found_host_names.iter().position(|n| n == host_name) {
                if target_line_number == 0 || current_line_number == target_line_number {
                    host_found = true;

                    if is_multi_host && host_names.len() > 1 {
                        let remaining: Vec<String> = found_host_names
                            .iter()
                            .enumerate()
                            .filter(|(idx, _)| *idx != target_idx)
                            .map(|(_, h)| h.clone())
                            .collect();

                        if !remaining.is_empty() {
                            new_lines.push(format!("Host {}", format_host_names(&remaining)));
                            i += 1;
                            let end = block_end(&lines, i);
                            new_lines.extend_from_slice(&lines[i..end]);
                            i = end;
                        } else {
                            i += 1;
                            i = block_end(&lines, i);
                        }
                    } else {
                        i += 1;
                        i = block_end(&lines, i);
                    }

                    while i < lines.len() && lines[i].trim().is_empty() {
                        i += 1;
                    }
                    new_lines.extend_from_slice(&lines[i..]);
                    break;
                }
            }
        }

        new_lines.push(lines[i].clone());
        i += 1;
    }

    if !host_found {
        return Err(anyhow!("host '{host_name}' not found"));
    }

    let new_content = new_lines.join("\n");
    fs::write(config_path, new_content)?;
    let _ = set_secure_file_permissions(config_path);
    Ok(())
}

/// Finds a host across all configuration files starting from the default SSH config.
pub fn find_host_in_all_configs(host_name: &str) -> Result<SSHHost> {
    let hosts = parse_ssh_config()?;
    hosts
        .into_iter()
        .find(|h| h.name == host_name)
        .ok_or_else(|| anyhow!("host '{host_name}' not found in any configuration file"))
}

/// Returns all SSH config files (main + included files) in deterministic traversal order.
pub fn get_all_config_files() -> Result<Vec<PathBuf>> {
    let config_path = get_default_ssh_config_path()?;
    get_all_config_files_from_base(Some(&config_path))
}

/// Returns all SSH config files starting from `base_config_path` (or default when `None`).
pub fn get_all_config_files_from_base(base_config_path: Option<&Path>) -> Result<Vec<PathBuf>> {
    let start = match base_config_path {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => get_default_ssh_config_path()?,
    };
    let mut processed = HashSet::new();
    let mut order = Vec::new();
    let _ = parse_ssh_config_file_recursive(&start, &mut processed, &mut order);
    Ok(order)
}

/// Returns only hosts that do not have the `"hidden"` tag (case-insensitive).
pub fn filter_visible_hosts(hosts: &[SSHHost]) -> Vec<SSHHost> {
    hosts
        .iter()
        .filter(|h| !host_has_tag(&h.tags, "hidden"))
        .cloned()
        .collect()
}

fn host_has_tag(tags: &[String], target: &str) -> bool {
    tags.iter().any(|t| t.eq_ignore_ascii_case(target))
}

/// Returns a list of writable config files (main + included files).
pub fn get_included_config_files() -> Result<Vec<PathBuf>> {
    let all_files = get_all_config_files()?;
    let main_config = get_default_ssh_config_path()
        .ok()
        .and_then(|p| abs_path(&p).ok());

    let mut writable = Vec::new();
    if let Some(ref main) = main_config {
        writable.push(main.clone());
    }
    for file in all_files {
        if main_config.as_ref() == Some(&file) {
            continue;
        }
        if file.is_file() {
            writable.push(file);
        }
    }
    Ok(writable)
}

/// Moves an SSH host from its current config file to `target_config_file`.
pub fn move_host_to_file(host_name: &str, target_config_file: &Path) -> Result<()> {
    move_host_to_file_from_base(host_name, target_config_file, None)
}

/// Moves an SSH host (resolved from `base_config_file` or default) to `target_config_file`.
pub fn move_host_to_file_from_base(
    host_name: &str,
    target_config_file: &Path,
    base_config_file: Option<&Path>,
) -> Result<()> {
    let host = match base_config_file {
        Some(base) if !base.as_os_str().is_empty() => get_ssh_host_from_file(host_name, base)?,
        _ => find_host_in_all_configs(host_name)?,
    };

    let target_abs = abs_path(target_config_file)?;
    let source_abs = abs_path(Path::new(&host.source_file))?;
    if source_abs == target_abs {
        return Err(anyhow!(
            "host '{}' is already in the target config file '{}'",
            host_name,
            target_config_file.display()
        ));
    }

    add_ssh_host_to_file(&host, target_config_file)
        .context("failed to add host to target file")?;

    delete_ssh_host_from_file(host_name, Path::new(&host.source_file))
        .context("failed to remove host from source file")?;

    Ok(())
}

/// Returns all config files except the one containing `host_name`.
pub fn get_config_files_excluding_current(
    host_name: &str,
    base_config_file: Option<&Path>,
) -> Result<Vec<PathBuf>> {
    let all_files = get_all_config_files_from_base(base_config_file)?;
    let host = match base_config_file {
        Some(base) if !base.as_os_str().is_empty() => get_ssh_host_from_file(host_name, base)?,
        _ => find_host_in_all_configs(host_name)?,
    };
    let host_source = abs_path(Path::new(&host.source_file))?;

    Ok(all_files
        .into_iter()
        .filter(|f| abs_path(f).map(|a| a != host_source).unwrap_or(true))
        .collect())
}

/// Updates a multi-host block configuration in `config_path`.
pub fn update_multi_host_block(
    original_hosts: &[String],
    new_hosts: &[String],
    common_properties: &SSHHost,
    config_path: &Path,
) -> Result<()> {
    let _guard = CONFIG_MUTEX.lock().unwrap_or_else(|e| e.into_inner());

    backup_config(config_path).context("failed to create backup")?;

    let content = fs::read_to_string(config_path)?.replace("\r\n", "\n");
    let lines: Vec<String> = content.split('\n').map(|s| s.to_string()).collect();
    let mut new_lines: Vec<String> = Vec::with_capacity(lines.len() + 8);
    let mut i = 0;
    let mut block_found = false;

    while i < lines.len() {
        let line = lines[i].trim();

        // Check for `# Tags:` followed by `Host`
        if line.starts_with("# Tags:") && i + 1 < lines.len() {
            let next_line = lines[i + 1].trim();
            if let Some(found_host_names) = host_line_names(next_line) {
                let has_orig = original_hosts
                    .iter()
                    .any(|o| found_host_names.iter().any(|f| f == o));
                if has_orig {
                    block_found = true;
                    i += 2;
                    i = block_end(&lines, i);
                    while i < lines.len() && lines[i].trim().is_empty() {
                        i += 1;
                    }

                    if new_lines
                        .last()
                        .is_some_and(|last| !last.trim().is_empty())
                    {
                        new_lines.push(String::new());
                    }
                    if !common_properties.tags.is_empty() {
                        new_lines.push(format!("# Tags: {}", common_properties.tags.join(", ")));
                    }
                    new_lines.push(host_line_keeping_negations(new_hosts, &found_host_names));
                    new_lines.extend(host_directive_lines(common_properties));
                    new_lines.push(String::new());
                    continue;
                }
            }
        }

        // Check for `Host` line without tags
        if let Some(found_host_names) = host_line_names(line) {
            let has_orig = original_hosts
                .iter()
                .any(|o| found_host_names.iter().any(|f| f == o));
            if has_orig {
                block_found = true;
                i += 1;
                i = block_end(&lines, i);
                while i < lines.len() && lines[i].trim().is_empty() {
                    i += 1;
                }

                if new_lines
                    .last()
                    .is_some_and(|last| !last.trim().is_empty())
                {
                    new_lines.push(String::new());
                }
                if !common_properties.tags.is_empty() {
                    new_lines.push(format!("# Tags: {}", common_properties.tags.join(", ")));
                }
                new_lines.push(host_line_keeping_negations(new_hosts, &found_host_names));
                new_lines.extend(host_directive_lines(common_properties));
                new_lines.push(String::new());
                continue;
            }
        }

        new_lines.push(lines[i].clone());
        i += 1;
    }

    if !block_found {
        return Err(anyhow!("multi-host block not found"));
    }

    let new_content = new_lines.join("\n");
    fs::write(config_path, new_content)?;
    let _ = set_secure_file_permissions(config_path);
    Ok(())
}
