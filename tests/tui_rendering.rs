use std::fs;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::Terminal;
use sshm::config::{AppConfig, SSHHost};
use sshm::history::HistoryManager;
use sshm::ui::add_form::AddForm;
use sshm::ui::app::{App, AppAction, ViewMode};
use sshm::ui::edit_form::{EditForm, EditFormAction};
use sshm::ui::file_selector::FileSelector;
use sshm::ui::info_form::InfoForm;
use sshm::ui::port_forward_form::{PortForwardForm, PortForwardType};
use sshm::ui::sort::SortMode;
use sshm::ui::view;
use sshm::version::UpdateStatus;
use tempfile::TempDir;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn ctrl(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
}

fn render_to_string(app: &mut App, width: u16, height: u16) -> String {
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal
        .draw(|frame| view::render(frame, app))
        .unwrap();
    let buf = terminal.backend().buffer();
    let mut out = String::new();
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

/// Verifies that the rendered TUI uses rounded corners (`╭╮╰╯`)
/// and NEVER uses sharp right-angle box corners (`┌┐└┘`).
fn assert_rounded_borders_only(rendered: &str, view_name: &str) {
    for rounded in ['╭', '╮', '╰', '╯'] {
        assert!(
            rendered.contains(rounded),
            "view '{view_name}' is missing rounded corner '{rounded}':\n{rendered}"
        );
    }
    for sharp in ['┌', '┐', '└', '┘'] {
        assert!(
            !rendered.contains(sharp),
            "view '{view_name}' must not contain sharp corner '{sharp}':\n{rendered}"
        );
    }
}

fn sample_hosts() -> Vec<SSHHost> {
    vec![
        SSHHost {
            name: "alpha-server".into(),
            hostname: "10.0.0.1".into(),
            user: "admin".into(),
            port: "22".into(),
            tags: vec!["prod".into(), "web".into()],
            ..Default::default()
        },
        SSHHost {
            name: "beta-server".into(),
            hostname: "10.0.0.2".into(),
            user: "deploy".into(),
            port: "2222".into(),
            tags: vec!["staging".into()],
            ..Default::default()
        },
        SSHHost {
            name: "db-server".into(),
            hostname: "10.0.0.3".into(),
            user: "postgres".into(),
            port: "5432".into(),
            tags: vec!["prod".into(), "db".into()],
            ..Default::default()
        },
        SSHHost {
            name: "secret-server".into(),
            hostname: "10.0.0.99".into(),
            user: "root".into(),
            port: "22".into(),
            tags: vec!["hidden".into()],
            ..Default::default()
        },
    ]
}

fn make_app(cfg: AppConfig) -> App {
    App::new_with_deps(
        sample_hosts(),
        None,
        false,
        "0.1.0".into(),
        cfg,
        None,
    )
}

#[test]
fn test_all_tui_views_render_with_rounded_borders_only() {
    let dir = TempDir::new().unwrap();
    let main_cfg = dir.path().join("config");
    let extra_cfg = dir.path().join("work.conf");
    fs::write(
        &extra_cfg,
        "Host work-box\n    HostName 10.1.1.1\n    User worker\n",
    )
    .unwrap();
    fs::write(
        &main_cfg,
        "Include work.conf\n\n# Tags: prod\nHost web-01\n    HostName 192.168.1.10\n    User deploy\n",
    )
    .unwrap();
    let cfg_str = main_cfg.to_string_lossy().into_owned();

    let hosts = sshm::config::parse_ssh_config_file(&main_cfg).unwrap();
    let mut app = App::new_with_deps(
        hosts,
        Some(cfg_str.clone()),
        false,
        "0.1.0".into(),
        AppConfig::default(),
        None,
    );

    // 1. Main list view (search focused)
    app.focus_search();
    let out = render_to_string(&mut app, 100, 32);
    assert_rounded_borders_only(&out, "list-search-focused");
    assert!(out.contains("web-01"));
    assert!(out.contains("Search:"));

    // 2. Main list view (table focused + update banner + error banner + hidden banner)
    app.focus_table();
    app.show_hidden = true;
    app.error_message = Some("Sample warning".into());
    app.update_status = Some(UpdateStatus {
        available: true,
        current_ver: "0.1.0".into(),
        latest_ver: "0.2.0".into(),
        release_notes: "- Added Velopack updates".into(),
        source_url: "https://github.com/emako/sshm".into(),
        is_downgrade: false,
        velopack_update: None,
    });
    let out = render_to_string(&mut app, 100, 36);
    assert_rounded_borders_only(&out, "list-with-banners");
    assert!(out.contains("Velopack"));
    assert!(out.contains("0.2.0"));
    assert!(out.contains("showing hidden hosts"));

    // 3. Delete confirmation modal
    app.delete_mode = true;
    app.delete_host = app.selected_host().cloned();
    let out = render_to_string(&mut app, 100, 32);
    assert_rounded_borders_only(&out, "delete-confirmation");
    assert!(out.contains("DELETE SSH HOST"));
    app.delete_mode = false;
    app.delete_host = None;

    // 4. Help modal
    app.view_mode = ViewMode::Help;
    let out = render_to_string(&mut app, 100, 32);
    assert_rounded_borders_only(&out, "help-modal");
    assert!(out.contains("SSHM - Commands"));
    assert!(out.contains("Velopack"));

    // 5. Info modal
    app.info_form = Some(InfoForm::new("web-01", Some(&cfg_str)).unwrap());
    app.view_mode = ViewMode::Info;
    let out = render_to_string(&mut app, 100, 32);
    assert_rounded_borders_only(&out, "info-modal");
    assert!(out.contains("SSH Host Information: web-01"));

    // 6. Add form (General & Advanced)
    app.add_form = Some(AddForm::new("new-srv", Some(cfg_str.clone())));
    app.view_mode = ViewMode::Add;
    let out = render_to_string(&mut app, 100, 36);
    assert_rounded_borders_only(&out, "add-form-general");
    assert!(out.contains("Add SSH Host Configuration"));
    app.add_form.as_mut().unwrap().handle_key(ctrl('j'));
    let out = render_to_string(&mut app, 100, 36);
    assert_rounded_borders_only(&out, "add-form-advanced");
    assert!(out.contains("SSH Options"));

    // 7. Edit form
    app.edit_form = Some(EditForm::new("web-01", Some(&cfg_str)).unwrap());
    app.view_mode = ViewMode::Edit;
    let out = render_to_string(&mut app, 100, 38);
    assert_rounded_borders_only(&out, "edit-form");
    assert!(out.contains("Edit SSH Host"));

    // 8. Port forward modal (Local, Remote, Dynamic)
    app.port_forward_form = Some(PortForwardForm::new("web-01", Some(cfg_str.clone()), None));
    app.view_mode = ViewMode::PortForward;
    let out = render_to_string(&mut app, 100, 32);
    assert_rounded_borders_only(&out, "port-forward-local");
    assert!(out.contains("Local (-L)"));
    app.port_forward_form
        .as_mut()
        .unwrap()
        .handle_key(key(KeyCode::Right), None);
    let out = render_to_string(&mut app, 100, 32);
    assert_rounded_borders_only(&out, "port-forward-remote");
    assert!(out.contains("Remote (-R)"));
    app.port_forward_form
        .as_mut()
        .unwrap()
        .handle_key(key(KeyCode::Right), None);
    let out = render_to_string(&mut app, 100, 32);
    assert_rounded_borders_only(&out, "port-forward-dynamic");
    assert!(out.contains("Dynamic (-D)"));

    // 9. File selector modal
    app.file_selector = Some(
        FileSelector::from_base("Select config file:", Some(&cfg_str)).unwrap(),
    );
    app.view_mode = ViewMode::FileSelector;
    let out = render_to_string(&mut app, 100, 32);
    assert_rounded_borders_only(&out, "file-selector");

    // 10. Velopack Update modal
    app.view_mode = ViewMode::Update;
    let out = render_to_string(&mut app, 100, 32);
    assert_rounded_borders_only(&out, "update-modal");
    assert!(out.contains("Velopack Updater"));
}

#[test]
fn test_search_first_navigation_connect_and_esc_behavior() {
    let dir = TempDir::new().unwrap();
    let hm = HistoryManager::with_path(dir.path().join("history.json")).unwrap();
    let mut app = App::new_with_deps(
        sample_hosts(),
        None,
        false,
        "0.1.0".into(),
        AppConfig::default(),
        Some(hm),
    );

    // Table focused by default; S focuses search. Hidden host is excluded initially
    assert!(!app.search_mode);
    assert_eq!(app.filtered_hosts.len(), 3);
    app.handle_key(key(KeyCode::Char('s')));
    assert!(app.search_mode);

    // Type "server" and navigate with Down / Ctrl+N / Up / Ctrl+P without leaving search
    for ch in "server".chars() {
        app.handle_key(key(KeyCode::Char(ch)));
    }
    assert_eq!(app.filtered_hosts.len(), 3);
    assert_eq!(app.cursor(), 0);

    app.handle_key(key(KeyCode::Down));
    assert_eq!(app.cursor(), 1);
    assert!(app.search_mode);

    app.handle_key(ctrl('n'));
    assert_eq!(app.cursor(), 2);

    app.handle_key(key(KeyCode::Up));
    assert_eq!(app.cursor(), 1);

    app.handle_key(ctrl('p'));
    assert_eq!(app.cursor(), 0);

    // Changing filter resets cursor to 0
    app.handle_key(key(KeyCode::Down));
    app.handle_key(key(KeyCode::Down));
    assert_eq!(app.cursor(), 2);
    app.handle_key(key(KeyCode::Backspace));
    assert_eq!(app.cursor(), 0);

    // First Esc clears text without quitting
    let act = app.handle_key(key(KeyCode::Esc));
    assert!(matches!(act, AppAction::Continue));
    assert_eq!(app.search_input.value(), "");
    assert!(app.search_mode);

    // Filter to "db" and press Enter -> connects via built-in TUI by default and records history
    for ch in "db".chars() {
        app.handle_key(key(KeyCode::Char(ch)));
    }
    let act = app.handle_key(key(KeyCode::Enter));
    match act {
        AppAction::OpenBuiltinTui { host, config_file } => {
            assert_eq!(host.name, "db-server");
            assert!(config_file.is_none());
        }
        other => panic!("expected OpenBuiltinTui, got {other:?}"),
    }
    assert_eq!(
        app.history_manager
            .as_ref()
            .unwrap()
            .get_connection_count("db-server"),
        1
    );

    // Switching to system ssh (via config/toggle) executes system `ssh`
    app.app_config.use_builtin_tui = Some(false);
    let act = app.handle_key(key(KeyCode::Enter));
    match act {
        AppAction::ExecSsh(args) => assert_eq!(args, vec!["db-server"]),
        other => panic!("expected ExecSsh, got {other:?}"),
    }
    app.app_config.use_builtin_tui = Some(true);

    // Second Esc on empty search quits when disable_esc_quit is false
    app.handle_key(key(KeyCode::Esc)); // clears "db"
    let act = app.handle_key(key(KeyCode::Esc));
    assert!(matches!(act, AppAction::Quit));
}

#[test]
fn test_disable_esc_quit_and_table_shortcuts() {
    let mut cfg = AppConfig::default();
    cfg.key_bindings.disable_esc_quit = true;
    cfg.focus_search_on_start = Some(false);

    let mut app = make_app(cfg);
    assert!(!app.search_mode);

    // Esc does not quit
    assert!(matches!(app.handle_key(key(KeyCode::Esc)), AppAction::Continue));

    // Toggle hidden hosts with 'H'
    assert_eq!(app.filtered_hosts.len(), 3);
    app.handle_key(KeyEvent::new(KeyCode::Char('H'), KeyModifiers::SHIFT));
    assert!(app.show_hidden);
    assert_eq!(app.filtered_hosts.len(), 4);

    // Sort mode switches; S focuses search instead of cycling sort
    assert_eq!(app.sort_mode, SortMode::ByName);
    app.handle_key(key(KeyCode::Char('n')));
    assert_eq!(app.sort_mode, SortMode::ByName);
    app.handle_key(key(KeyCode::Char('r')));
    assert_eq!(app.sort_mode, SortMode::ByLastUsed);
    app.handle_key(key(KeyCode::Char('s')));
    assert!(app.search_mode);
    app.focus_table();
    assert!(!app.search_mode);

    // Toggle built-in TUI / system ssh with 't'
    assert!(app.app_config.is_use_builtin_tui());
    app.handle_key(key(KeyCode::Char('t')));
    assert!(!app.app_config.is_use_builtin_tui());
    let rendered_sys = render_to_string(&mut app, 100, 32);
    assert!(rendered_sys.contains("System ssh"));
    app.handle_key(key(KeyCode::Char('t')));
    assert!(app.app_config.is_use_builtin_tui());
    let rendered_tui = render_to_string(&mut app, 100, 32);
    assert!(rendered_tui.contains("Built-in TUI"));

    // 'q' quits from table
    assert!(matches!(app.handle_key(key(KeyCode::Char('q'))), AppAction::Quit));
}

#[test]
fn test_edit_form_preserves_setenv_and_extra_identities() {
    let dir = TempDir::new().unwrap();
    let cfg = dir.path().join("config");
    let key_a = dir.path().join("id_a");
    let key_b = dir.path().join("id_b");
    fs::write(&key_a, "dummy-key-a").unwrap();
    fs::write(&key_b, "dummy-key-b").unwrap();
    let key_a_str = key_a.to_string_lossy().replace('\\', "/");
    let key_b_str = key_b.to_string_lossy().replace('\\', "/");

    fs::write(
        &cfg,
        format!(
            "Host h\n    HostName h.example.com\n    IdentityFile {key_a_str}\n    IdentityFile {key_b_str}\n    SetEnv TERM=xterm-256color\n    SendEnv LANG LC_*\n"
        ),
    )
    .unwrap();
    let cfg_str = cfg.to_string_lossy().into_owned();

    let mut form = EditForm::new("h", Some(&cfg_str)).unwrap();
    let action = form.submit();
    assert!(
        matches!(action, EditFormAction::Submitted(_)),
        "submit failed with error: {:?}",
        form.error
    );

    let saved = fs::read_to_string(&cfg).unwrap();
    assert!(saved.contains("    SetEnv TERM=xterm-256color\n"));
    assert!(saved.contains("    SendEnv LANG LC_*\n"));
    assert!(saved.contains(&format!("    IdentityFile {key_a_str}\n")));
    assert!(saved.contains(&format!("    IdentityFile {key_b_str}\n")));
}

#[test]
fn test_port_forward_form_loads_history_and_builds_args() {
    let dir = TempDir::new().unwrap();
    let mut hm = HistoryManager::with_path(dir.path().join("history.json")).unwrap();
    hm.record_port_forwarding("db", "dynamic", "1080", "", "", "127.0.0.1")
        .unwrap();

    let mut pf = PortForwardForm::new("db", Some("/tmp/ssh_cfg".into()), Some(&hm));
    assert_eq!(pf.forward_type, PortForwardType::Dynamic);

    match pf.submit(Some(&mut hm)) {
        sshm::ui::port_forward_form::PortForwardAction::Connect(args) => {
            assert_eq!(args, vec!["-F", "/tmp/ssh_cfg", "-D", "127.0.0.1:1080", "db"]);
        }
        _ => panic!("expected Connect action"),
    }
}

#[test]
fn test_tui_interactive_add_info_to_edit_multi_host_move_and_delete() {
    let dir = TempDir::new().unwrap();
    let main_cfg = dir.path().join("config");
    let extra_cfg = dir.path().join("extra.conf");
    fs::write(&extra_cfg, "Host existing\n    HostName 10.0.0.5\n").unwrap();
    fs::write(&main_cfg, "Include extra.conf\n\nHost srv1\n    HostName 10.0.0.1\n    User ubuntu\n").unwrap();
    let cfg_str = main_cfg.to_string_lossy().into_owned();

    let cfg = AppConfig {
        focus_search_on_start: Some(false),
        ..Default::default()
    };

    let hosts = sshm::config::parse_ssh_config_file(&main_cfg).unwrap();
    let mut app = App::new_with_deps(hosts, Some(cfg_str.clone()), false, "0.1.0".into(), cfg, None);

    // Compact 80x24 terminal renders cleanly with rounded borders
    let compact = render_to_string(&mut app, 80, 24);
    assert_rounded_borders_only(&compact, "compact-80x24");

    // 1. Add a new host via 'a' -> FileSelector -> Enter (select main config) -> fill -> Ctrl+S
    app.handle_key(key(KeyCode::Char('a')));
    assert_eq!(app.view_mode, ViewMode::FileSelector);
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(app.view_mode, ViewMode::Add);
    for ch in "newbox".chars() {
        app.handle_key(key(KeyCode::Char(ch)));
    }
    app.handle_key(key(KeyCode::Tab)); // hostname
    for ch in "10.0.0.42".chars() {
        app.handle_key(key(KeyCode::Char(ch)));
    }
    app.handle_key(ctrl('s'));
    assert_eq!(app.view_mode, ViewMode::List);
    assert!(app.filtered_hosts.iter().any(|h| h.name == "newbox"));

    // 2. Open Info ('i') -> switch to Edit ('e') -> add second alias (Ctrl+A) -> save (Ctrl+S)
    let newbox_idx = app
        .filtered_hosts
        .iter()
        .position(|h| h.name == "newbox")
        .unwrap();
    app.table_state.select(Some(newbox_idx));
    app.handle_key(key(KeyCode::Char('i')));
    assert_eq!(app.view_mode, ViewMode::Info);
    app.handle_key(key(KeyCode::Char('e')));
    assert_eq!(app.view_mode, ViewMode::Edit);
    app.handle_key(ctrl('a'));
    for ch in "newbox-alias".chars() {
        app.handle_key(key(KeyCode::Char(ch)));
    }
    app.handle_key(ctrl('s'));
    assert_eq!(app.view_mode, ViewMode::List);
    assert!(app.filtered_hosts.iter().any(|h| h.name == "newbox-alias"));

    // 3. Move srv1 from main_cfg to extra_cfg via 'm' -> Enter
    let srv1_idx = app
        .filtered_hosts
        .iter()
        .position(|h| h.name == "srv1")
        .unwrap();
    app.table_state.select(Some(srv1_idx));
    app.handle_key(key(KeyCode::Char('m')));
    assert_eq!(app.view_mode, ViewMode::Move);
    let move_render = render_to_string(&mut app, 80, 24);
    assert_rounded_borders_only(&move_render, "move-form");
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(app.view_mode, ViewMode::List);
    assert!(fs::read_to_string(&extra_cfg).unwrap().contains("Host srv1"));

    // 4. Delete 'existing' via 'd' -> Enter
    let existing_idx = app
        .filtered_hosts
        .iter()
        .position(|h| h.name == "existing")
        .unwrap();
    app.table_state.select(Some(existing_idx));
    app.handle_key(key(KeyCode::Char('d')));
    assert!(app.delete_mode);
    app.handle_key(key(KeyCode::Enter));
    assert!(!app.delete_mode);
    assert!(!app.filtered_hosts.iter().any(|h| h.name == "existing"));
}
