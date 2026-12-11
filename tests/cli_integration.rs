use std::fs;
use std::process::Command;

use clap::Parser;
use serde_json::Value;
use sshm::cli::{
    run_completion, run_info, run_search, Cli, Commands, CompletionShell, SearchFormat,
};
use tempfile::TempDir;

fn sshm_bin() -> &'static str {
    env!("CARGO_BIN_EXE_sshm")
}

fn write_sample_config(dir: &TempDir) -> String {
    let cfg = dir.path().join("config");
    let content = "\
# Tags: prod, web
Host prod-web
    HostName 10.0.0.10
    User deploy
    Port 2222
    IdentityFile ~/.ssh/id_prod
    ProxyJump bastion
    ServerAliveInterval 60

# Tags: dev, db
Host dev-db
    HostName 10.0.0.20
    User postgres

# Tags: hidden, internal
Host hidden-host
    HostName 10.0.0.99
    User root
";
    fs::write(&cfg, content).unwrap();
    cfg.to_string_lossy().into_owned()
}

#[test]
fn test_cli_parsing_host_and_remote_commands() {
    let cli = Cli::try_parse_from(["sshm", "prod-web"]).unwrap();
    assert!(cli.command.is_none());
    assert_eq!(cli.host_and_command, vec!["prod-web"]);

    let cli = Cli::try_parse_from(["sshm", "prod-web", "ls", "-la", "/var/log"]).unwrap();
    assert!(cli.command.is_none());
    assert_eq!(cli.host_and_command, vec!["prod-web", "ls", "-la", "/var/log"]);

    let cli = Cli::try_parse_from(["sshm", "-t", "prod-web", "sudo", "reboot"]).unwrap();
    assert!(cli.tty);
    assert_eq!(cli.host_and_command, vec!["prod-web", "sudo", "reboot"]);

    let cli = Cli::try_parse_from(["sshm", "-c", "/tmp/cfg", "info", "prod-web", "--pretty"]).unwrap();
    assert_eq!(cli.config.as_deref(), Some("/tmp/cfg"));
    assert!(matches!(
        cli.command,
        Some(Commands::Info { pretty: true, .. })
    ));

    let cli = Cli::try_parse_from(["sshm", "update", "--check", "--channel", "beta"]).unwrap();
    assert!(matches!(
        cli.command,
        Some(Commands::Update { check: true, .. })
    ));

    let cli = Cli::try_parse_from(["sshm", "--system-ssh", "prod-web"]).unwrap();
    assert!(cli.system_ssh);
    assert!(!cli.builtin_tui);
    assert_eq!(cli.host_and_command, vec!["prod-web"]);

    let cli = Cli::try_parse_from(["sshm", "--builtin-tui", "prod-web"]).unwrap();
    assert!(cli.builtin_tui);
    assert!(!cli.system_ssh);

    // Mutually exclusive flags
    assert!(Cli::try_parse_from(["sshm", "--builtin-tui", "--system-ssh"]).is_err());

    let cli = Cli::try_parse_from(["sshm", "tui", "deploy@10.0.0.5:2222"]).unwrap();
    assert!(matches!(
        cli.command,
        Some(Commands::Tui { target: Some(ref t) }) if t == "deploy@10.0.0.5:2222"
    ));
}

#[test]
fn test_binary_version_and_help() {
    let out = Command::new(sshm_bin())
        .arg("--version")
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.starts_with("sshm version "), "stdout={stdout:?}");

    let out = Command::new(sshm_bin())
        .arg("--help")
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("modern SSH manager"));
    for sub in ["add", "edit", "move", "search", "info", "completion", "update"] {
        assert!(stdout.contains(sub), "help missing subcommand '{sub}'");
    }
}

#[test]
fn test_cli_info_json_success_pretty_and_not_found() {
    let dir = TempDir::new().unwrap();
    let cfg = write_sample_config(&dir);

    // Success via binary
    let out = Command::new(sshm_bin())
        .args(["-c", &cfg, "info", "prod-web"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["schema"], "sshm.info.v1");
    assert_eq!(v["ok"], true);
    assert_eq!(v["hostname"], "prod-web");
    assert_eq!(v["result"]["canonical_name"], "prod-web");
    assert_eq!(v["result"]["target"]["hostname"], "10.0.0.10");
    assert_eq!(v["result"]["target"]["user"], "deploy");
    assert_eq!(v["result"]["target"]["port"], 2222);
    assert_eq!(v["result"]["identity_file"], "~/.ssh/id_prod");
    assert_eq!(v["result"]["proxy_jump"], "bastion");
    assert_eq!(v["result"]["options"], "ServerAliveInterval 60");
    assert_eq!(v["result"]["source"]["line"], 2);
    assert!(v["error"].is_null());

    // Pretty output via run_info
    let mut buf = Vec::new();
    let code = run_info(&mut buf, "prod-web", Some(&cfg), true);
    assert_eq!(code, 0);
    let pretty = String::from_utf8(buf).unwrap();
    assert!(pretty.contains("\n  \"schema\": \"sshm.info.v1\""));

    // Not found returns exit code 2 + NOT_FOUND
    let out = Command::new(sshm_bin())
        .args(["-c", &cfg, "info", "does-not-exist"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["code"], "NOT_FOUND");
}

#[test]
fn test_cli_search_formats_and_filters() {
    let dir = TempDir::new().unwrap();
    let cfg = write_sample_config(&dir);

    // Table format (hidden host excluded)
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_search(&mut out, &mut err, "", Some(&cfg), SearchFormat::Table, false, false);
    assert_eq!(code, 0);
    let table_str = String::from_utf8(out).unwrap();
    assert!(table_str.contains("prod-web"));
    assert!(table_str.contains("dev-db"));
    assert!(!table_str.contains("hidden-host"));
    assert!(table_str.contains("Found 2 host(s)"));

    // JSON format via binary with --tags filter
    let cmd_out = Command::new(sshm_bin())
        .args(["search", "db", "--tags", "--format", "json", "-c", &cfg])
        .output()
        .unwrap();
    assert!(cmd_out.status.success());
    let arr: Value = serde_json::from_slice(&cmd_out.stdout).unwrap();
    assert_eq!(arr.as_array().unwrap().len(), 1);
    assert_eq!(arr[0]["name"], "dev-db");

    // Simple format with --names
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_search(&mut out, &mut err, "prod", Some(&cfg), SearchFormat::Simple, false, true);
    assert_eq!(code, 0);
    assert_eq!(String::from_utf8(out).unwrap().trim(), "prod-web");
}

#[test]
fn test_cli_completion_generation_all_shells() {
    for shell in [
        CompletionShell::Bash,
        CompletionShell::Zsh,
        CompletionShell::Fish,
        CompletionShell::PowerShell,
    ] {
        let mut buf = Vec::new();
        run_completion(&mut buf, shell);
        let script = String::from_utf8(buf).unwrap();
        assert!(
            script.contains("sshm"),
            "completion script for {shell:?} missing 'sshm'"
        );
    }
}

#[test]
fn test_cli_connect_missing_host_reports_error() {
    let dir = TempDir::new().unwrap();
    let cfg = write_sample_config(&dir);
    let out = Command::new(sshm_bin())
        .args(["-c", &cfg, "nonexistent-server"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("not found in SSH configuration"));
}

#[test]
fn test_cli_update_check_outside_velopack() {
    let out = Command::new(sshm_bin())
        .args(["update", "--check"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("Velopack"), "stderr={stderr:?}");
}

#[test]
fn test_hidden_host_accessible_via_info_but_excluded_from_search() {
    let dir = TempDir::new().unwrap();
    let cfg = write_sample_config(&dir);

    let mut info_out = Vec::new();
    let code = run_info(&mut info_out, "hidden-host", Some(&cfg), false);
    assert_eq!(code, 0);
    let v: Value = serde_json::from_slice(&info_out).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["result"]["target"]["hostname"], "10.0.0.99");

    let mut search_out = Vec::new();
    let mut search_err = Vec::new();
    let code = run_search(
        &mut search_out,
        &mut search_err,
        "hidden",
        Some(&cfg),
        SearchFormat::Simple,
        false,
        false,
    );
    assert_eq!(code, 0);
    assert!(String::from_utf8(search_out)
        .unwrap()
        .contains("No hosts found matching 'hidden'"));
}
