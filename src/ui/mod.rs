pub mod add_form;
pub mod app;
pub mod edit_form;
pub mod file_selector;
pub mod help_form;
pub mod info_form;
pub mod move_form;
pub mod port_forward_form;
pub mod sort;
pub mod styles;
pub mod table;
pub mod text_input;
pub mod utils;
pub mod view;

use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use anyhow::Result;
use crossterm::event::{self, Event, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

use crate::config::{load_app_config, SSHHost};
use crate::sshftp::{self, HostHint, LaunchOptions};
use crate::ui::add_form::{AddForm, AddFormAction};
use crate::ui::app::{App, AppAction};
use crate::ui::edit_form::{EditForm, EditFormAction};
use crate::ui::move_form::{MoveForm, MoveFormAction};
use crate::version::{download_and_apply_update, CheckOptions};

struct TerminalGuard {
    terminal: Terminal<CrosstermBackend<io::Stdout>>,
}

impl TerminalGuard {
    fn enter() -> Result<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen)?;
        let backend = CrosstermBackend::new(stdout);
        let terminal = Terminal::new(backend)?;
        Ok(Self { terminal })
    }

    fn restore(&mut self) -> Result<()> {
        disable_raw_mode()?;
        execute!(self.terminal.backend_mut(), LeaveAlternateScreen)?;
        self.terminal.show_cursor()?;
        Ok(())
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(self.terminal.backend_mut(), LeaveAlternateScreen);
        let _ = self.terminal.show_cursor();
    }
}

/// Runs the main interactive SSHM TUI.
pub fn run_interactive_mode(
    hosts: Vec<SSHHost>,
    config_file: Option<String>,
    search_flag: bool,
    current_version: String,
    no_update_check: bool,
    builtin_tui_override: Option<bool>,
) -> Result<()> {
    let mut app = App::new(
        hosts,
        config_file,
        search_flag,
        current_version,
        no_update_check,
        builtin_tui_override,
    );

    loop {
        let mut guard = TerminalGuard::enter()?;
        let pending_action = loop {
            app.poll_background();
            guard.terminal.draw(|frame| view::render(frame, &mut app))?;

            if event::poll(Duration::from_millis(80))? {
                if let Event::Key(key) = event::read()? {
                    if key.kind != KeyEventKind::Press {
                        continue;
                    }
                    match app.handle_key(key) {
                        AppAction::Continue => {}
                        other => break other,
                    }
                }
            }
        };

        guard.restore()?;
        drop(guard);

        match pending_action {
            AppAction::OpenBuiltinTui { host, config_file } => {
                let opts = LaunchOptions {
                    target: Some(host.name.clone()),
                    config_file: config_file.filter(|s| !s.is_empty()).map(PathBuf::from),
                    auto_connect: true,
                    host_hint: Some(HostHint::from_ssh_host(&host)),
                };
                if let Err(err) = sshftp::run_blocking(opts) {
                    app.set_timed_error(format!("Built-in TUI error: {err}"));
                }
                app.refresh_filtered_hosts(false);
                continue;
            }
            AppAction::ExecSsh(args) => {
                let status = Command::new("ssh").args(&args).status()?;
                if let Some(code) = status.code() {
                    if code != 0 {
                        std::process::exit(code);
                    }
                }
                break;
            }
            AppAction::ApplyVelopackUpdate(update_info) => {
                println!(
                    "Downloading and applying Velopack update {}...",
                    update_info.TargetFullRelease.Version
                );
                let app_cfg = load_app_config().unwrap_or_default();
                download_and_apply_update(
                    &CheckOptions::default(),
                    app_cfg.update_url.as_deref(),
                    &update_info,
                    None,
                    true,
                    None,
                )?;
                break;
            }
            AppAction::Quit | AppAction::Continue => break,
        }
    }

    Ok(())
}

/// Runs the standalone Add Host form (`sshm add [hostname]`).
pub fn run_add_form(initial_name: &str, config_file: Option<String>) -> Result<()> {
    let mut form = AddForm::new(initial_name, config_file);
    let mut guard = TerminalGuard::enter()?;

    loop {
        guard
            .terminal
            .draw(|frame| form.render(frame, frame.area()))?;

        if event::poll(Duration::from_millis(80))? {
            if let Event::Key(key) = event::read()? {
                if key.kind != KeyEventKind::Press {
                    continue;
                }
                match form.handle_key(key) {
                    AddFormAction::None => {}
                    AddFormAction::Submitted(_) | AddFormAction::Cancelled => break,
                }
            }
        }
    }

    guard.restore()?;
    Ok(())
}

/// Runs the standalone Edit Host form (`sshm edit <hostname>`).
pub fn run_edit_form(host_name: &str, config_file: Option<&str>) -> Result<()> {
    let mut form = EditForm::new(host_name, config_file)?;
    let mut guard = TerminalGuard::enter()?;

    loop {
        guard
            .terminal
            .draw(|frame| form.render(frame, frame.area()))?;

        if event::poll(Duration::from_millis(80))? {
            if let Event::Key(key) = event::read()? {
                if key.kind != KeyEventKind::Press {
                    continue;
                }
                match form.handle_key(key) {
                    EditFormAction::None => {}
                    EditFormAction::Submitted(_) | EditFormAction::Cancelled => break,
                }
            }
        }
    }

    guard.restore()?;
    Ok(())
}

/// Runs the standalone Move Host form (`sshm move <hostname>`).
pub fn run_move_form(host_name: &str, config_file: Option<&str>) -> Result<()> {
    let mut form = MoveForm::new(host_name, config_file)?;
    let mut guard = TerminalGuard::enter()?;

    let mut final_err: Option<String> = None;
    loop {
        guard
            .terminal
            .draw(|frame| form.render(frame, frame.area()))?;

        if event::poll(Duration::from_millis(80))? {
            if let Event::Key(key) = event::read()? {
                if key.kind != KeyEventKind::Press {
                    continue;
                }
                match form.handle_key(key) {
                    MoveFormAction::None => {}
                    MoveFormAction::Moved(_) | MoveFormAction::Cancelled => break,
                    MoveFormAction::Failed(err) => {
                        final_err = Some(err);
                        break;
                    }
                }
            }
        }
    }

    guard.restore()?;
    if let Some(err) = final_err {
        anyhow::bail!("{err}");
    }
    Ok(())
}
