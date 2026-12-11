//! Built-in cross-platform TUI SSH + SFTP client (based on `sshftp-tui`).
//!
//! Task layout:
//! * the UI task renders with ratatui and reads crossterm events
//! * [`network`] owns the SSH session and all remote I/O
//! * the two talk over MPSC channels only

pub mod app;
pub mod event;
pub mod form;
pub mod hostkey;
pub mod keys;
pub mod network;
pub mod saved;
pub mod sftp;
pub mod sshconfig;
pub mod ui;

use std::io::{self, Stdout};
use std::path::PathBuf;
use std::sync::Once;
use std::time::Duration;

use anyhow::Result;
use crossterm::cursor::SetCursorStyle;
use crossterm::event::{Event, EventStream};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use futures::StreamExt;
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use tokio::sync::mpsc;

use crate::config::SSHHost;
use app::App;
use event::{Cmd, Evt};

static PANIC_HOOK: Once = Once::new();

/// Fallback host details parsed by `sshm` when launching the built-in TUI.
#[derive(Debug, Clone)]
pub struct HostHint {
    pub alias: String,
    pub hostname: String,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub identity_file: Option<String>,
    pub proxy: Option<String>,
    pub source: String,
}

impl HostHint {
    pub fn from_ssh_host(host: &SSHHost) -> Self {
        let proxy = if !host.proxy_jump.trim().is_empty() {
            Some(format!("ProxyJump {}", host.proxy_jump.trim()))
        } else if !host.proxy_command.trim().is_empty() {
            Some(format!("ProxyCommand {}", host.proxy_command.trim()))
        } else {
            None
        };
        let port = host
            .port
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|p| *p > 0);
        let user = {
            let u = host.user.trim();
            if u.is_empty() {
                None
            } else {
                Some(u.to_string())
            }
        };
        let identity_file = {
            let id = host.identity.trim();
            if id.is_empty() {
                None
            } else {
                Some(id.to_string())
            }
        };
        let hostname = if host.hostname.trim().is_empty() {
            host.name.clone()
        } else {
            host.hostname.trim().to_string()
        };
        let source = if host.source_file.trim().is_empty() {
            "~/.ssh/config".to_string()
        } else {
            host.source_file.clone()
        };

        Self {
            alias: host.name.clone(),
            hostname,
            user,
            port,
            identity_file,
            proxy,
            source,
        }
    }
}

/// Launch parameters for the built-in SSH/SFTP TUI client.
#[derive(Debug, Clone, Default)]
pub struct LaunchOptions {
    /// Optional target prefill: host alias or `[user@]host[:port]`.
    pub target: Option<String>,
    /// Optional SSH config file path (overrides `~/.ssh/config`).
    pub config_file: Option<PathBuf>,
    /// If true and credentials can authenticate without interactive input
    /// (unencrypted private key), initiate the connection immediately.
    pub auto_connect: bool,
    /// Optional fallback host metadata from `sshm`'s SSH config parser.
    pub host_hint: Option<HostHint>,
}

/// Runs the built-in SSH + SFTP TUI client on a dedicated Tokio runtime.
pub fn run_blocking(opts: LaunchOptions) -> Result<()> {
    install_panic_hook();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(run(opts))
}

async fn run(opts: LaunchOptions) -> Result<()> {
    let guard = TerminalGuard::init()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    // UI -> network and network -> UI.
    let (tx_cmd, rx_cmd) = mpsc::channel(512);
    let (tx_evt, rx_evt) = mpsc::channel(4096);

    let network_task = tokio::spawn(network::run(rx_cmd, tx_evt));

    // `~/.ssh/config` (or the custom `-c` config) and the app-owned
    // saved-connections file are parsed once, before the event loop.
    let ssh_config = match opts.config_file.as_deref() {
        Some(path) if !path.as_os_str().is_empty() => sshconfig::SshConfig::load_at(path),
        _ => sshconfig::SshConfig::load(),
    };
    let (saved_config, saved_path) = saved::load();
    let mut app = App::new(tx_cmd.clone(), opts.target);
    app.set_configs(ssh_config, saved_config, saved_path);
    if let Some(hint) = opts.host_hint.as_ref() {
        app.apply_host_hint(hint);
    }
    if let Ok(size) = terminal.size() {
        app.on_resize(size.width, size.height);
    }
    app.prepare_initial_launch(opts.auto_connect).await;

    // Populate the local pane straight away.
    let path = app.local.cwd.clone();
    let _ = tx_cmd.send(Cmd::LocalList { path }).await;

    let mut events = EventStream::new();
    let result = ui_loop(&mut terminal, &mut app, &mut events, rx_evt).await;

    // Graceful shutdown: close the SSH session, drop the command channel so the
    // network task leaves its loop, and give it a moment to say goodbye.
    drop(events);
    let _ = tx_cmd.send(Cmd::Disconnect).await;
    drop(app);
    drop(tx_cmd);
    let _ = tokio::time::timeout(Duration::from_secs(2), network_task).await;
    drop(guard);
    result
}

async fn ui_loop(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    app: &mut App,
    events: &mut EventStream,
    mut rx_evt: mpsc::Receiver<Evt>,
) -> Result<()> {
    // Drives the SSH caret blink: two redraws per second are enough, and
    // `tick` is cancel-safe so it can sit in the same `select!`.
    let mut blink = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_millis(500),
        Duration::from_millis(500),
    );
    blink.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        terminal.draw(|frame| ui::draw(frame, app))?;

        tokio::select! {
            maybe_event = events.next() => match maybe_event {
                Some(Ok(Event::Key(key))) => app.on_key(key).await,
                Some(Ok(Event::Resize(width, height))) => app.on_resize(width, height),
                Some(Ok(_)) => {}
                Some(Err(_)) | None => break,
            },
            Some(event) = rx_evt.recv() => app.on_event(event).await,
            _ = blink.tick() => app.blink_tick(),
        }

        if app.should_quit {
            break;
        }
    }
    Ok(())
}

/// Puts the terminal into raw mode + alternate screen and restores it on drop,
/// which covers both the normal exit path and an early `?` return.
struct TerminalGuard;

impl TerminalGuard {
    fn init() -> Result<Self> {
        enable_raw_mode()?;
        execute!(
            io::stdout(),
            EnterAlternateScreen,
            SetCursorStyle::BlinkingBlock
        )?;
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(
            io::stdout(),
            SetCursorStyle::DefaultUserShape,
            LeaveAlternateScreen
        );
    }
}

/// A panic would otherwise leave the user in raw mode with no echo.
fn install_panic_hook() {
    PANIC_HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let _ = disable_raw_mode();
            let _ = execute!(
                io::stdout(),
                SetCursorStyle::DefaultUserShape,
                LeaveAlternateScreen
            );
            previous(info);
        }));
    });
}
