use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::thread;

use anyhow::Result;
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use clap_complete::{generate, Shell};
use serde::Serialize;

use crate::config::{
    filter_visible_hosts, get_ssh_host, get_ssh_host_from_file, load_app_config, parse_ssh_config,
    parse_ssh_config_file, quick_host_exists, quick_host_exists_in_file, SSHHost,
};
use crate::history::HistoryManager;
use crate::sshftp::{self, HostHint, LaunchOptions};
use crate::ui;
use crate::version::{
    check_for_updates, download_and_apply_update, CheckOptions, UpdateError, APP_VERSION,
};

#[derive(Parser, Debug)]
#[command(
    name = "sshm",
    version = APP_VERSION,
    about = "SSH Manager - A modern SSH connection manager",
    long_about = "SSHM is a modern SSH manager for your terminal.\n\n\
Main usage:\n  \
Running 'sshm' (without arguments) opens the interactive TUI window to browse, search, and connect to your SSH hosts graphically.\n  \
Running 'sshm <host>' connects directly to the specified host and records the connection in your history.\n  \
Running 'sshm <host> <command>' executes the command on the remote host and returns the output.\n\n\
You can also use sshm in CLI mode for other operations like adding, editing, moving, searching, inspecting, or updating via Velopack.\n\n\
Hosts are read from your ~/.ssh/config file by default.\n\n\
Examples:\n  \
sshm                            # Open interactive TUI\n  \
sshm prod-server                # Connect to host interactively\n  \
sshm prod-server uptime         # Execute 'uptime' on remote host\n  \
sshm prod-server ls -la /var    # Execute command with arguments\n  \
sshm -t prod-server sudo reboot # Force TTY for interactive commands",
    subcommand_precedence_over_arg = true,
    disable_version_flag = true
)]
pub struct Cli {
    /// SSH config file to use (default: ~/.ssh/config)
    #[arg(short = 'c', long = "config", global = true, value_name = "FILE")]
    pub config: Option<String>,

    /// Force pseudo-TTY allocation (useful for interactive remote commands)
    #[arg(short = 't', long = "tty")]
    pub tty: bool,

    /// Focus on search input at startup (overrides focus_search_on_start=false)
    #[arg(short = 's', long = "search", global = true)]
    pub search: bool,

    /// Disable automatic update check
    #[arg(long = "no-update-check", global = true)]
    pub no_update_check: bool,

    /// Use the built-in SSH/SFTP TUI client (default: enabled, overrides config.json)
    #[arg(long = "builtin-tui", global = true, conflicts_with = "system_ssh")]
    pub builtin_tui: bool,

    /// Use the system `ssh` command instead of the built-in SSH/SFTP TUI client
    #[arg(long = "system-ssh", global = true, conflicts_with = "builtin_tui")]
    pub system_ssh: bool,

    /// Print version information
    #[arg(short = 'v', short_alias = 'V', long = "version")]
    pub version: bool,

    #[command(subcommand)]
    pub command: Option<Commands>,

    /// Target SSH host and optional remote command arguments
    #[arg(
        value_name = "HOST [COMMAND...]",
        trailing_var_arg = true,
        allow_hyphen_values = true
    )]
    pub host_and_command: Vec<String>,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Add a new SSH host configuration
    Add {
        /// Optional pre-filled host name
        hostname: Option<String>,
    },
    /// Edit an existing SSH host configuration
    Edit {
        /// Host name to edit
        hostname: String,
    },
    /// Move an existing SSH host configuration to another config file
    Move {
        /// Host name to move
        hostname: String,
    },
    /// Search SSH hosts by name, hostname, or tags
    Search {
        /// Search query (case-insensitive partial match)
        query: Option<String>,

        /// Output format (table, json, simple)
        #[arg(short = 'f', long = "format", default_value = "table", value_enum)]
        format: SearchFormat,

        /// Search only in tags
        #[arg(long = "tags")]
        tags: bool,

        /// Search only in host names
        #[arg(long = "names")]
        names: bool,
    },
    /// Print machine-readable information (JSON) about a host
    Info {
        /// Host name to inspect
        hostname: String,

        /// Pretty-print JSON output
        #[arg(long = "pretty")]
        pretty: bool,
    },
    /// Open the built-in SSH + SFTP TUI client directly
    Tui {
        /// Optional connection target to prefill: [user@]host[:port] or SSH config alias
        target: Option<String>,
    },
    /// Generate shell completion script
    Completion {
        /// Target shell
        #[arg(value_enum)]
        shell: CompletionShell,
    },
    /// Check for and apply application updates using Velopack
    Update {
        /// Only check whether a newer release is available without downloading
        #[arg(long = "check")]
        check: bool,

        /// Override Velopack update source URL or local feed directory
        #[arg(long = "source", value_name = "URL_OR_PATH")]
        source: Option<String>,

        /// Override Velopack release channel
        #[arg(long = "channel", value_name = "CHANNEL")]
        channel: Option<String>,

        /// Include pre-releases when checking GitHub releases
        #[arg(long = "prerelease")]
        prerelease: bool,

        /// Allow downgrading to an older version (e.g. when switching channels)
        #[arg(long = "allow-downgrade")]
        allow_downgrade: bool,

        /// Schedule update on exit instead of restarting immediately
        #[arg(long = "no-restart")]
        no_restart: bool,
    },
}

#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchFormat {
    Table,
    Json,
    Simple,
}

#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionShell {
    Bash,
    Zsh,
    Fish,
    #[value(name = "powershell")]
    PowerShell,
}

/// Entry point executing parsed CLI arguments; returns process exit code.
pub fn run() -> i32 {
    let cli = Cli::parse();
    execute_cli(cli)
}

pub fn execute_cli(cli: Cli) -> i32 {
    if cli.version {
        println!("sshm version {APP_VERSION}");
        return 0;
    }

    let config_file = cli.config.clone();
    let builtin_tui_override = if cli.builtin_tui {
        Some(true)
    } else if cli.system_ssh {
        Some(false)
    } else {
        None
    };

    match cli.command {
        Some(Commands::Add { hostname }) => {
            if let Err(err) = ui::run_add_form(hostname.as_deref().unwrap_or(""), config_file) {
                eprintln!("Error adding host: {err}");
                return 1;
            }
            0
        }
        Some(Commands::Edit { hostname }) => {
            if let Err(err) = ui::run_edit_form(&hostname, config_file.as_deref()) {
                eprintln!("Error editing host: {err}");
                return 1;
            }
            0
        }
        Some(Commands::Move { hostname }) => {
            if let Err(err) = ui::run_move_form(&hostname, config_file.as_deref()) {
                eprintln!("Error moving host: {err}");
                return 1;
            }
            0
        }
        Some(Commands::Search {
            query,
            format,
            tags,
            names,
        }) => run_search(
            &mut io::stdout(),
            &mut io::stderr(),
            query.as_deref().unwrap_or(""),
            config_file.as_deref(),
            format,
            tags,
            names,
        ),
        Some(Commands::Info { hostname, pretty }) => {
            run_info(&mut io::stdout(), &hostname, config_file.as_deref(), pretty)
        }
        Some(Commands::Tui { target }) => {
            let opts = LaunchOptions {
                target,
                config_file: config_file.filter(|s| !s.is_empty()).map(PathBuf::from),
                auto_connect: false,
                host_hint: None,
            };
            if let Err(err) = sshftp::run_blocking(opts) {
                eprintln!("Error running built-in SSH/SFTP TUI: {err}");
                return 1;
            }
            0
        }
        Some(Commands::Completion { shell }) => {
            run_completion(&mut io::stdout(), shell);
            0
        }
        Some(Commands::Update {
            check,
            source,
            channel,
            prerelease,
            allow_downgrade,
            no_restart,
        }) => run_update(
            &mut io::stdout(),
            &mut io::stderr(),
            check,
            CheckOptions {
                source_url: source,
                channel,
                prerelease,
                github_token: None,
                allow_downgrade,
            },
            !no_restart,
        ),
        None => {
            if cli.host_and_command.is_empty() {
                run_interactive_mode(
                    config_file,
                    cli.search,
                    cli.no_update_check,
                    builtin_tui_override,
                )
            } else {
                // Support `sshm my-server -c /path/to/config` in addition to `sshm -c /path my-server`
                let mut effective_config = config_file;
                let mut host_args = cli.host_and_command;
                if effective_config.is_none()
                    && host_args.len() == 3
                    && (host_args[1] == "-c" || host_args[1] == "--config")
                {
                    effective_config = Some(host_args.remove(2));
                    host_args.remove(1);
                }
                let host_name = &host_args[0];
                let remote_command = &host_args[1..];
                connect_to_host(
                    host_name,
                    remote_command,
                    effective_config.as_deref(),
                    cli.tty,
                    builtin_tui_override,
                )
            }
        }
    }
}

fn run_interactive_mode(
    config_file: Option<String>,
    search_mode: bool,
    no_update_check: bool,
    builtin_tui_override: Option<bool>,
) -> i32 {
    let parse_hosts = |cfg: Option<&str>| match cfg {
        Some(path) if !path.is_empty() => parse_ssh_config_file(Path::new(path)),
        _ => parse_ssh_config(),
    };

    let mut hosts = match parse_hosts(config_file.as_deref()) {
        Ok(h) => h,
        Err(err) => {
            eprintln!("Error reading SSH config file: {err}");
            return 1;
        }
    };

    if hosts.is_empty() {
        println!("No SSH hosts found in your ~/.ssh/config file.");
        print!("Would you like to add a new host now? [y/N]: ");
        let _ = io::stdout().flush();
        let mut response = String::new();
        if io::stdin().read_line(&mut response).is_ok()
            && matches!(response.trim(), "y" | "Y")
        {
            if let Err(err) = ui::run_add_form("", config_file.clone()) {
                eprintln!("Error adding host: {err}");
            }
            hosts = parse_hosts(config_file.as_deref()).unwrap_or_default();
            if hosts.is_empty() {
                println!("No hosts available, exiting.");
                return 1;
            }
        } else {
            println!("No hosts available, exiting.");
            return 1;
        }
    }

    if let Err(err) = ui::run_interactive_mode(
        hosts,
        config_file,
        search_mode,
        APP_VERSION.to_string(),
        no_update_check,
        builtin_tui_override,
    ) {
        eprintln!("Error running interactive mode: {err}");
        return 1;
    }
    0
}

fn connect_to_host(
    host_name: &str,
    remote_command: &[String],
    config_file: Option<&str>,
    force_tty: bool,
    builtin_tui_override: Option<bool>,
) -> i32 {
    let host_found = match config_file {
        Some(path) if !path.is_empty() => quick_host_exists_in_file(host_name, Path::new(path)),
        _ => quick_host_exists(host_name),
    };

    match host_found {
        Ok(true) => {}
        Ok(false) => {
            println!("Error: Host '{host_name}' not found in SSH configuration.");
            println!("Use 'sshm' to see available hosts.");
            return 1;
        }
        Err(err) => {
            eprintln!("Error checking SSH config: {err}");
            return 1;
        }
    }

    match HistoryManager::new() {
        Ok(mut hm) => {
            if let Err(err) = hm.record_connection(host_name) {
                eprintln!("Warning: Could not record connection history: {err}");
            }
        }
        Err(err) => {
            eprintln!("Warning: Could not initialize connection history: {err}");
        }
    }

    let use_builtin_tui = builtin_tui_override
        .unwrap_or_else(|| load_app_config().unwrap_or_default().is_use_builtin_tui());

    if use_builtin_tui && remote_command.is_empty() {
        let host_hint = match config_file {
            Some(path) if !path.is_empty() => get_ssh_host_from_file(host_name, Path::new(path)),
            _ => get_ssh_host(host_name),
        }
        .ok()
        .map(|h| HostHint::from_ssh_host(&h));

        let opts = LaunchOptions {
            target: Some(host_name.to_string()),
            config_file: config_file
                .filter(|s| !s.is_empty())
                .map(PathBuf::from),
            auto_connect: true,
            host_hint,
        };
        if let Err(err) = sshftp::run_blocking(opts) {
            eprintln!("Error running built-in SSH/SFTP TUI: {err}");
            return 1;
        }
        return 0;
    }

    let mut args: Vec<String> = Vec::new();
    if let Some(cfg) = config_file {
        if !cfg.is_empty() {
            args.push("-F".to_string());
            args.push(cfg.to_string());
        }
    }
    if force_tty {
        args.push("-t".to_string());
    }
    args.push(host_name.to_string());

    if !remote_command.is_empty() {
        args.extend(remote_command.iter().cloned());
    } else {
        println!("Connecting to {host_name}...");
    }

    // On Unix, replace the process via exec() just like upstream syscall.Exec
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let err = Command::new("ssh").args(&args).exec();
        eprintln!("Error executing SSH command: {err}");
        return 1;
    }

    #[cfg(not(unix))]
    {
        match Command::new("ssh").args(&args).status() {
            Ok(status) => status.code().unwrap_or(0),
            Err(err) => {
                eprintln!("Error executing SSH command: {err}");
                1
            }
        }
    }
}

// ============================================================================
// `sshm info <hostname>` (JSON schema `sshm.info.v1`)
// ============================================================================

#[derive(Serialize)]
struct InfoResponse {
    schema: &'static str,
    ok: bool,
    hostname: String,
    result: Option<InfoResult>,
    error: Option<InfoError>,
}

#[derive(Serialize)]
struct InfoResult {
    canonical_name: String,
    target: InfoTarget,
    identity_file: Option<String>,
    proxy_jump: Option<String>,
    proxy_command: Option<String>,
    options: Option<String>,
    tags: Vec<String>,
    remote_command: Option<String>,
    request_tty: Option<String>,
    source: InfoSource,
}

#[derive(Serialize)]
struct InfoTarget {
    host: String,
    hostname: Option<String>,
    user: Option<String>,
    port: Option<u16>,
}

#[derive(Serialize)]
struct InfoSource {
    file: String,
    line: usize,
}

#[derive(Serialize)]
struct InfoError {
    code: &'static str,
    message: String,
    details: Option<serde_json::Value>,
}

fn maybe_string(v: &str) -> Option<String> {
    let trimmed = v.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn maybe_port(v: &str) -> Result<Option<u16>, ()> {
    let trimmed = v.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    trimmed.parse::<u16>().map(Some).map_err(|_| ())
}

fn write_info_json(out: &mut dyn Write, pretty: bool, resp: &InfoResponse) {
    let encoded = if pretty {
        serde_json::to_string_pretty(resp)
    } else {
        serde_json::to_string(resp)
    };
    match encoded {
        Ok(json) => {
            let _ = writeln!(out, "{json}");
        }
        Err(_) => {
            let _ = writeln!(
                out,
                r#"{{"schema":"sshm.info.v1","ok":false,"hostname":"","result":null,"error":{{"code":"INTERNAL","message":"failed to marshal JSON","details":null}}}}"#
            );
        }
    }
}

/// Runs `sshm info <hostname>` writing a single JSON object to `out`.
/// Returns exit code: 0 (ok), 2 (NOT_FOUND), or 1 (CONFIG_ERROR).
pub fn run_info(
    out: &mut dyn Write,
    hostname_arg: &str,
    config_file: Option<&str>,
    pretty: bool,
) -> i32 {
    let host_res = match config_file {
        Some(path) if !path.is_empty() => get_ssh_host_from_file(hostname_arg, Path::new(path)),
        _ => get_ssh_host(hostname_arg),
    };

    let host = match host_res {
        Ok(h) => h,
        Err(err) => {
            let msg = err.to_string();
            let (exit_code, err_code) = if msg.contains("not found") {
                (2, "NOT_FOUND")
            } else {
                (1, "CONFIG_ERROR")
            };
            let resp = InfoResponse {
                schema: "sshm.info.v1",
                ok: false,
                hostname: hostname_arg.to_string(),
                result: None,
                error: Some(InfoError {
                    code: err_code,
                    message: msg,
                    details: None,
                }),
            };
            write_info_json(out, pretty, &resp);
            return exit_code;
        }
    };

    let port = match maybe_port(&host.port) {
        Ok(p) => p,
        Err(()) => {
            let resp = InfoResponse {
                schema: "sshm.info.v1",
                ok: false,
                hostname: hostname_arg.to_string(),
                result: None,
                error: Some(InfoError {
                    code: "CONFIG_ERROR",
                    message: "invalid port in host configuration".to_string(),
                    details: None,
                }),
            };
            write_info_json(out, pretty, &resp);
            return 1;
        }
    };

    let resp = InfoResponse {
        schema: "sshm.info.v1",
        ok: true,
        hostname: hostname_arg.to_string(),
        result: Some(InfoResult {
            canonical_name: host.name,
            target: InfoTarget {
                host: hostname_arg.to_string(),
                hostname: maybe_string(&host.hostname),
                user: maybe_string(&host.user),
                port,
            },
            identity_file: maybe_string(&host.identity),
            proxy_jump: maybe_string(&host.proxy_jump),
            proxy_command: maybe_string(&host.proxy_command),
            options: maybe_string(&host.options),
            tags: host.tags,
            remote_command: maybe_string(&host.remote_command),
            request_tty: maybe_string(&host.request_tty),
            source: InfoSource {
                file: host.source_file,
                line: host.line_number,
            },
        }),
        error: None,
    };
    write_info_json(out, pretty, &resp);
    0
}

// ============================================================================
// `sshm search [query]`
// ============================================================================

#[derive(Serialize)]
struct SearchHostJson<'a> {
    name: &'a str,
    hostname: &'a str,
    user: &'a str,
    port: &'a str,
    identity: &'a str,
    proxy_jump: &'a str,
    proxy_command: &'a str,
    options: &'a str,
    tags: &'a [String],
}

/// Runs `sshm search [query]` against visible hosts.
pub fn run_search(
    out: &mut dyn Write,
    err_out: &mut dyn Write,
    query: &str,
    config_file: Option<&str>,
    format: SearchFormat,
    tags_only: bool,
    names_only: bool,
) -> i32 {
    let hosts_res = match config_file {
        Some(path) if !path.is_empty() => parse_ssh_config_file(Path::new(path)),
        _ => parse_ssh_config(),
    };

    let hosts = match hosts_res {
        Ok(h) => h,
        Err(err) => {
            let _ = writeln!(err_out, "Error reading SSH config file: {err}");
            return 1;
        }
    };

    if hosts.is_empty() {
        let _ = writeln!(out, "No SSH hosts found in your configuration file.");
        return 1;
    }

    let visible = filter_visible_hosts(&hosts);
    let filtered = filter_cli_hosts(&visible, query, tags_only, names_only);

    if filtered.is_empty() {
        if query.is_empty() {
            let _ = writeln!(out, "No hosts found.");
        } else {
            let _ = writeln!(out, "No hosts found matching '{query}'.");
        }
        return 0;
    }

    match format {
        SearchFormat::Json => output_search_json(out, &filtered),
        SearchFormat::Simple => output_search_simple(out, &filtered),
        SearchFormat::Table => output_search_table(out, &filtered),
    }
    0
}

pub fn filter_cli_hosts(
    hosts: &[SSHHost],
    query: &str,
    tags_only: bool,
    names_only: bool,
) -> Vec<SSHHost> {
    if query.is_empty() {
        return hosts.to_vec();
    }
    let needle = query.to_ascii_lowercase();
    hosts
        .iter()
        .filter(|host| {
            let mut matched = false;
            if !tags_only {
                if host.name.to_ascii_lowercase().contains(&needle) {
                    matched = true;
                }
                if !names_only && !matched && host.hostname.to_ascii_lowercase().contains(&needle) {
                    matched = true;
                }
            }
            if !names_only
                && !matched
                && host
                    .tags
                    .iter()
                    .any(|t| t.to_ascii_lowercase().contains(&needle))
            {
                matched = true;
            }
            matched
        })
        .cloned()
        .collect()
}

fn output_search_table(out: &mut dyn Write, hosts: &[SSHHost]) {
    let mut name_w = 4usize; // "Name"
    let mut host_w = 8usize; // "Hostname"
    let mut user_w = 4usize; // "User"
    let mut tags_w = 4usize; // "Tags"

    for h in hosts {
        name_w = name_w.max(h.name.len());
        host_w = host_w.max(h.hostname.len());
        user_w = user_w.max(h.user.len());
        let tags_str = h.tags.join(", ");
        tags_w = tags_w.max(tags_str.len());
    }
    name_w += 2;
    host_w += 2;
    user_w += 2;
    tags_w += 2;

    let _ = writeln!(
        out,
        "{:<name_w$} {:<host_w$} {:<user_w$} {:<tags_w$}",
        "Name", "Hostname", "User", "Tags"
    );
    let _ = writeln!(
        out,
        "{} {} {} {}",
        "-".repeat(name_w),
        "-".repeat(host_w),
        "-".repeat(user_w),
        "-".repeat(tags_w)
    );

    for h in hosts {
        let user = if h.user.is_empty() { "-" } else { &h.user };
        let tags = if h.tags.is_empty() {
            "-".to_string()
        } else {
            h.tags.join(", ")
        };
        let _ = writeln!(
            out,
            "{:<name_w$} {:<host_w$} {:<user_w$} {:<tags_w$}",
            h.name, h.hostname, user, tags
        );
    }

    let _ = writeln!(out, "\nFound {} host(s)", hosts.len());
}

fn output_search_simple(out: &mut dyn Write, hosts: &[SSHHost]) {
    for h in hosts {
        let _ = writeln!(out, "{}", h.name);
    }
}

fn output_search_json(out: &mut dyn Write, hosts: &[SSHHost]) {
    let items: Vec<SearchHostJson<'_>> = hosts
        .iter()
        .map(|h| SearchHostJson {
            name: &h.name,
            hostname: &h.hostname,
            user: &h.user,
            port: &h.port,
            identity: &h.identity,
            proxy_jump: &h.proxy_jump,
            proxy_command: &h.proxy_command,
            options: &h.options,
            tags: &h.tags,
        })
        .collect();
    if let Ok(json) = serde_json::to_string_pretty(&items) {
        let _ = writeln!(out, "{json}");
    }
}

// ============================================================================
// `sshm completion <shell>`
// ============================================================================

pub fn run_completion(out: &mut dyn Write, shell: CompletionShell) {
    let mut cmd = Cli::command();
    let target = match shell {
        CompletionShell::Bash => Shell::Bash,
        CompletionShell::Zsh => Shell::Zsh,
        CompletionShell::Fish => Shell::Fish,
        CompletionShell::PowerShell => Shell::PowerShell,
    };
    generate(target, &mut cmd, "sshm", out);
}

// ============================================================================
// `sshm update` (Velopack)
// ============================================================================

pub fn run_update(
    out: &mut dyn Write,
    err_out: &mut dyn Write,
    check_only: bool,
    opts: CheckOptions,
    restart: bool,
) -> i32 {
    let app_cfg = load_app_config().unwrap_or_default();
    let config_url = app_cfg.update_url.as_deref();

    match check_for_updates(&opts, config_url, None) {
        Ok(status) => {
            if !status.available {
                let _ = writeln!(
                    out,
                    "sshm is already up to date (version {}).",
                    status.current_ver
                );
                return 0;
            }
            let _ = writeln!(
                out,
                "Update available via Velopack: {} → {} (source: {})",
                status.current_ver, status.latest_ver, status.source_url
            );
            if !status.release_notes.trim().is_empty() {
                let _ = writeln!(out, "\nRelease notes:\n{}", status.release_notes.trim());
            }
            if check_only {
                return 0;
            }
            let Some(velopack_info) = status.velopack_update else {
                return 0;
            };

            let (tx, rx) = mpsc::channel::<i16>();
            let progress_thread = thread::spawn(move || {
                let mut last_printed = -1i16;
                while let Ok(pct) = rx.recv() {
                    if pct != last_printed && (pct % 10 == 0 || pct == 100) {
                        eprintln!("Downloading update... {pct}%");
                        last_printed = pct;
                    }
                }
            });

            let res = download_and_apply_update(
                &opts,
                config_url,
                &velopack_info,
                Some(tx),
                restart,
                None,
            );
            let _ = progress_thread.join();

            match res {
                Ok(()) => {
                    let _ = writeln!(
                        out,
                        "Update {} downloaded and scheduled to apply on exit.",
                        status.latest_ver
                    );
                    0
                }
                Err(err) => {
                    let _ = writeln!(err_out, "Failed to apply update: {err}");
                    1
                }
            }
        }
        Err(UpdateError::NotInstalled) => {
            let _ = writeln!(
                err_out,
                "Velopack update check skipped: this binary is not installed via a Velopack package (current version: {APP_VERSION})."
            );
            let _ = writeln!(
                err_out,
                "Install a Velopack release package to enable automatic updates."
            );
            1
        }
        Err(err) => {
            let _ = writeln!(err_out, "Update check failed: {err}");
            1
        }
    }
}
