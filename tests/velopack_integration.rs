use std::fs;

use sshm::version::{
    check_for_updates, check_for_updates_with_source, CheckOptions, UpdateError,
};
use tempfile::TempDir;
use velopack::locator::VelopackLocatorConfig;
use velopack::sources::{AutoSource, FileSource};
use velopack::UpdateOptions;

/// Sets up a valid minimal Velopack installation directory and `VelopackLocatorConfig`
/// backed by a temporary directory (including `sq.version` manifest XML).
fn create_mock_velopack_locator(version: &str, channel: &str) -> (TempDir, VelopackLocatorConfig) {
    let dir = TempDir::new().unwrap();
    let root = dir.path().to_path_buf();
    let current = root.join("current");
    let packages = root.join("packages");
    fs::create_dir_all(&current).unwrap();
    fs::create_dir_all(&packages).unwrap();

    let manifest_path = current.join("sq.version");
    let nuspec = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://schemas.microsoft.com/packaging/2010/07/nuspec.xsd">
  <metadata>
    <id>sshm</id>
    <version>{version}</version>
    <title>SSHM</title>
    <authors>emako</authors>
    <channel>{channel}</channel>
    <mainExe>sshm.exe</mainExe>
  </metadata>
</package>"#
    );
    fs::write(&manifest_path, nuspec).unwrap();

    let update_exe = root.join("Update.exe");
    fs::write(&update_exe, b"").unwrap();

    let locator = VelopackLocatorConfig {
        RootAppDir: root,
        UpdateExePath: update_exe,
        PackagesDir: packages,
        ManifestPath: manifest_path,
        CurrentBinaryDir: current,
        IsPortable: true,
    };

    (dir, locator)
}

fn write_releases_feed(dir: &TempDir, channel: &str, assets_json: &str) -> String {
    let feed_file = dir.path().join(format!("releases.{channel}.json"));
    let body = format!(r#"{{"Assets": [{assets_json}]}}"#);
    fs::write(&feed_file, body).unwrap();
    dir.path().to_string_lossy().into_owned()
}

fn asset_json(version: &str, notes: &str) -> String {
    serde_json::json!({
        "PackageId": "sshm",
        "Version": version,
        "Type": "Full",
        "FileName": format!("sshm-{version}-full.nupkg"),
        "SHA1": "1111111111111111111111111111111111111111",
        "SHA256": "",
        "Size": 4096,
        "NotesMarkdown": notes,
        "NotesHtml": ""
    })
    .to_string()
}

#[test]
fn test_velopack_detects_newer_release_via_file_source() {
    let (_app_dir, locator) = create_mock_velopack_locator("1.0.0", "win");
    let feed_dir = TempDir::new().unwrap();
    let assets = format!(
        "{}, {}",
        asset_json("1.0.0", "Initial"),
        asset_json("1.2.0", "- Rounded TUI borders\n- Velopack updater")
    );
    let feed_path = write_releases_feed(&feed_dir, "win", &assets);

    let source = FileSource::new(&feed_path);
    let status =
        check_for_updates_with_source(source, &feed_path, None, Some(locator)).unwrap();
    assert!(status.available);
    assert_eq!(status.current_ver, "1.0.0");
    assert_eq!(status.latest_ver, "1.2.0");
    assert!(status.release_notes.contains("Velopack updater"));
    assert!(status.velopack_update.is_some());
    assert!(!status.is_downgrade);
}

#[test]
fn test_velopack_detects_newer_release_via_auto_source_and_check_for_updates() {
    let (_app_dir, locator) = create_mock_velopack_locator("0.1.0", "win");
    let feed_dir = TempDir::new().unwrap();
    let feed_path = write_releases_feed(
        &feed_dir,
        "win",
        &asset_json("0.5.0", "Velopack AutoSource release 0.5.0"),
    );

    let opts = CheckOptions {
        source_url: Some(feed_path.clone()),
        ..Default::default()
    };
    let status = check_for_updates(&opts, None, Some(locator)).unwrap();
    assert!(status.available);
    assert_eq!(status.current_ver, "0.1.0");
    assert_eq!(status.latest_ver, "0.5.0");
    assert_eq!(status.release_notes, "Velopack AutoSource release 0.5.0");
}

#[test]
fn test_velopack_reports_up_to_date() {
    let (_app_dir, locator) = create_mock_velopack_locator("1.2.0", "win");
    let feed_dir = TempDir::new().unwrap();
    let feed_path = write_releases_feed(&feed_dir, "win", &asset_json("1.2.0", "Current"));

    let source = AutoSource::new(&feed_path);
    let status =
        check_for_updates_with_source(source, &feed_path, None, Some(locator)).unwrap();
    assert!(!status.available);
    assert_eq!(status.current_ver, "1.2.0");
    assert_eq!(status.latest_ver, "1.2.0");
    assert!(status.velopack_update.is_none());
}

#[test]
fn test_velopack_handles_empty_feed() {
    let (_app_dir, locator) = create_mock_velopack_locator("1.0.0", "win");
    let feed_dir = TempDir::new().unwrap();
    let feed_path = write_releases_feed(&feed_dir, "win", "");

    let source = FileSource::new(&feed_path);
    let status =
        check_for_updates_with_source(source, &feed_path, None, Some(locator)).unwrap();
    assert!(!status.available);
    assert!(status.velopack_update.is_none());
}

#[test]
fn test_velopack_allow_version_downgrade() {
    let (_app_dir, locator) = create_mock_velopack_locator("2.0.0", "beta");
    let feed_dir = TempDir::new().unwrap();
    let feed_path = write_releases_feed(&feed_dir, "win", &asset_json("1.5.0", "Stable release"));

    let opts = UpdateOptions {
        AllowVersionDowngrade: true,
        ExplicitChannel: Some("win".to_string()),
        MaximumDeltasBeforeFallback: 10,
    };

    let source = FileSource::new(&feed_path);
    let status =
        check_for_updates_with_source(source, &feed_path, Some(opts), Some(locator)).unwrap();
    assert!(status.available);
    assert!(status.is_downgrade);
    assert_eq!(status.latest_ver, "1.5.0");
}

#[test]
fn test_velopack_returns_not_installed_outside_velopack_env() {
    let err = check_for_updates(&CheckOptions::default(), None, None).unwrap_err();
    assert!(
        matches!(err, UpdateError::NotInstalled),
        "expected NotInstalled error, got {err:?}"
    );
}
