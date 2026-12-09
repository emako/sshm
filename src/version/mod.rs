//! Application version management and Velopack-powered auto-update checking/applying.

use std::env;
use std::sync::mpsc::Sender;

use thiserror::Error;
use velopack::locator::VelopackLocatorConfig;
use velopack::sources::{AutoSource, GithubSource, UpdateSource};
use velopack::{
    UpdateCheck, UpdateInfo as VelopackUpdateInfo, UpdateManager, UpdateOptions, VelopackApp,
};

/// Default GitHub repository used as the Velopack update feed.
pub const DEFAULT_UPDATE_SOURCE: &str = "https://github.com/emako/sshm";

/// Application version from Cargo.toml.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Structured errors returned by the Velopack update subsystem.
#[derive(Debug, Error)]
pub enum UpdateError {
    #[error("application is not installed via Velopack (cannot auto-locate Velopack manifest)")]
    NotInstalled,

    #[error("Velopack update error: {0}")]
    Velopack(String),
}

/// Summary of a Velopack update check.
#[derive(Debug, Clone)]
pub struct UpdateStatus {
    pub available: bool,
    pub current_ver: String,
    pub latest_ver: String,
    pub release_notes: String,
    pub source_url: String,
    pub is_downgrade: bool,
    /// Underlying Velopack update payload, present when `available == true`.
    pub velopack_update: Option<VelopackUpdateInfo>,
}

/// Options controlling a Velopack update check or installation.
#[derive(Debug, Clone, Default)]
pub struct CheckOptions {
    /// Update feed URL or local feed directory (defaults to `SSHM_UPDATE_URL`, then config, then GitHub repo).
    pub source_url: Option<String>,
    /// Optional explicit Velopack release channel.
    pub channel: Option<String>,
    /// Include pre-releases when checking GitHub releases.
    pub prerelease: bool,
    /// Optional GitHub access token (falls back to `GITHUB_TOKEN` env var if set).
    pub github_token: Option<String>,
    /// Allow version downgrade (e.g., when switching channels).
    pub allow_downgrade: bool,
}

/// Runs the Velopack startup hooks. Must be invoked at the very beginning of `main()`.
///
/// When launched outside a Velopack lifecycle event (normal CLI/TUI execution),
/// this returns immediately without side effects.
pub fn init_velopack() {
    VelopackApp::build().run();
}

/// Resolves the effective Velopack update source URL using priority:
/// 1. Explicit option (`cli --source`)
/// 2. `SSHM_UPDATE_URL` environment variable
/// 3. `config.json` `update_url`
/// 4. `DEFAULT_UPDATE_SOURCE`
pub fn resolve_update_source(
    explicit: Option<&str>,
    config_update_url: Option<&str>,
) -> String {
    if let Some(url) = explicit.filter(|s| !s.trim().is_empty()) {
        return url.trim().to_string();
    }
    if let Ok(env_url) = env::var("SSHM_UPDATE_URL") {
        if !env_url.trim().is_empty() {
            return env_url.trim().to_string();
        }
    }
    if let Some(url) = config_update_url.filter(|s| !s.trim().is_empty()) {
        return url.trim().to_string();
    }
    DEFAULT_UPDATE_SOURCE.to_string()
}

fn build_update_options(opts: &CheckOptions) -> Option<UpdateOptions> {
    if opts.channel.is_none() && !opts.allow_downgrade {
        return None;
    }
    Some(UpdateOptions {
        AllowVersionDowngrade: opts.allow_downgrade,
        ExplicitChannel: opts.channel.clone(),
        MaximumDeltasBeforeFallback: 10,
    })
}

fn build_update_source(source_url: &str, opts: &CheckOptions) -> Box<dyn UpdateSource> {
    let token = opts
        .github_token
        .clone()
        .or_else(|| env::var("GITHUB_TOKEN").ok().filter(|s| !s.is_empty()));

    if source_url.contains("github.com") && (token.is_some() || opts.prerelease) {
        Box::new(GithubSource::new(source_url, token, opts.prerelease))
    } else {
        Box::new(AutoSource::new(source_url))
    }
}

fn map_velopack_error(err: velopack::Error) -> UpdateError {
    match err {
        velopack::Error::NotInstalled(_) => UpdateError::NotInstalled,
        other => UpdateError::Velopack(other.to_string()),
    }
}

/// Creates a Velopack `UpdateManager` using the configured source and optional custom locator.
pub fn create_update_manager(
    source_url: &str,
    opts: &CheckOptions,
    locator: Option<VelopackLocatorConfig>,
) -> Result<UpdateManager, UpdateError> {
    let source = build_update_source(source_url, opts);
    let um_opts = build_update_options(opts);
    UpdateManager::new_boxed(source, um_opts, locator).map_err(map_velopack_error)
}

/// Checks for updates using any Velopack `UpdateSource` and optional `VelopackLocatorConfig`.
/// This entry point allows deterministic testing with custom sources and temporary locators.
pub fn check_for_updates_with_source<S: UpdateSource + 'static>(
    source: S,
    source_url: &str,
    options: Option<UpdateOptions>,
    locator: Option<VelopackLocatorConfig>,
) -> Result<UpdateStatus, UpdateError> {
    let um = UpdateManager::new(source, options, locator).map_err(map_velopack_error)?;
    check_with_manager(&um, source_url)
}

/// Checks for updates using an already-constructed `UpdateManager`.
pub fn check_with_manager(
    um: &UpdateManager,
    source_url: &str,
) -> Result<UpdateStatus, UpdateError> {
    let current_ver = um.get_current_version_as_string();
    match um.check_for_updates().map_err(map_velopack_error)? {
        UpdateCheck::UpdateAvailable(info) => {
            let target = &info.TargetFullRelease;
            Ok(UpdateStatus {
                available: true,
                current_ver,
                latest_ver: target.Version.clone(),
                release_notes: target.NotesMarkdown.clone(),
                source_url: source_url.to_string(),
                is_downgrade: info.IsDowngrade,
                velopack_update: Some(*info),
            })
        }
        UpdateCheck::NoUpdateAvailable | UpdateCheck::RemoteIsEmpty => Ok(UpdateStatus {
            available: false,
            current_ver: current_ver.clone(),
            latest_ver: current_ver,
            release_notes: String::new(),
            source_url: source_url.to_string(),
            is_downgrade: false,
            velopack_update: None,
        }),
    }
}

/// Checks for updates against the resolved Velopack source.
pub fn check_for_updates(
    opts: &CheckOptions,
    config_update_url: Option<&str>,
    locator: Option<VelopackLocatorConfig>,
) -> Result<UpdateStatus, UpdateError> {
    let source_url = resolve_update_source(opts.source_url.as_deref(), config_update_url);
    let um = create_update_manager(&source_url, opts, locator)?;
    check_with_manager(&um, &source_url)
}

/// Downloads and schedules application of a Velopack update.
///
/// When `restart` is true, invokes `apply_updates_and_restart` (exiting current process).
/// When `restart` is false, invokes `wait_exit_then_apply_updates` so the update installs on exit.
pub fn download_and_apply_update(
    opts: &CheckOptions,
    config_update_url: Option<&str>,
    update: &VelopackUpdateInfo,
    progress: Option<Sender<i16>>,
    restart: bool,
    locator: Option<VelopackLocatorConfig>,
) -> Result<(), UpdateError> {
    let source_url = resolve_update_source(opts.source_url.as_deref(), config_update_url);
    let um = create_update_manager(&source_url, opts, locator)?;
    um.download_updates(update, progress)
        .map_err(map_velopack_error)?;

    if restart {
        um.apply_updates_and_restart(update)
            .map_err(map_velopack_error)?;
    } else {
        um.wait_exit_then_apply_updates(update, false, false, Vec::<String>::new())
            .map_err(map_velopack_error)?;
    }
    Ok(())
}

/// Parses numeric version segments from a version string (e.g., `"v1.2.3-beta"` -> `[1, 2, 3]`).
pub fn parse_version(version: &str) -> Vec<u64> {
    let stripped = version.strip_prefix('v').unwrap_or(version);
    stripped
        .split('.')
        .map(|part| {
            let num_part = part
                .split(['-', '+', '_'])
                .next()
                .unwrap_or("");
            num_part.parse::<u64>().unwrap_or(0)
        })
        .collect()
}

/// Compares two version strings numerically.
/// Returns `-1` if `v1 < v2`, `0` if equal, `1` if `v1 > v2`.
pub fn compare_versions(v1: &str, v2: &str) -> i32 {
    let mut n1 = parse_version(v1);
    let mut n2 = parse_version(v2);
    let max_len = n1.len().max(n2.len());
    n1.resize(max_len, 0);
    n2.resize(max_len, 0);

    for (a, b) in n1.iter().zip(n2.iter()) {
        if a < b {
            return -1;
        }
        if a > b {
            return 1;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_version() {
        assert_eq!(parse_version("v1.2.3"), vec![1, 2, 3]);
        assert_eq!(parse_version("1.2.3-beta"), vec![1, 2, 3]);
        assert_eq!(parse_version("2.0"), vec![2, 0]);
        assert_eq!(parse_version("0.1.0+build42"), vec![0, 1, 0]);
    }

    #[test]
    fn test_compare_versions() {
        assert_eq!(compare_versions("v1.0.0", "v1.0.1"), -1);
        assert_eq!(compare_versions("1.2.0", "v1.2"), 0);
        assert_eq!(compare_versions("v2.0.0", "v1.9.9"), 1);
        assert_eq!(compare_versions("v1.2.3", "1.2.3"), 0);
    }

    #[test]
    fn test_resolve_update_source_priority() {
        assert_eq!(
            resolve_update_source(Some("https://custom.example/feed"), Some("https://cfg.example")),
            "https://custom.example/feed"
        );
        assert_eq!(
            resolve_update_source(None, Some("https://cfg.example")),
            "https://cfg.example"
        );
        assert_eq!(
            resolve_update_source(None, None),
            DEFAULT_UPDATE_SOURCE
        );
    }
}
