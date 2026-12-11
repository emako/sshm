use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::widgets::TableState;

use crate::config::{
    delete_ssh_host_with_line, filter_visible_hosts, get_all_config_files,
    get_all_config_files_from_base, load_app_config, parse_ssh_config, parse_ssh_config_file,
    save_app_config, AppConfig, SSHHost,
};
use crate::connectivity::{HostPingResult, PingManager};
use crate::history::HistoryManager;
use crate::ui::add_form::{AddForm, AddFormAction};
use crate::ui::edit_form::{EditForm, EditFormAction};
use crate::ui::file_selector::{FileSelector, FileSelectorAction};
use crate::ui::help_form::{HelpForm, HelpFormAction};
use crate::ui::info_form::{InfoForm, InfoFormAction};
use crate::ui::move_form::{MoveForm, MoveFormAction};
use crate::ui::port_forward_form::{PortForwardAction, PortForwardForm};
use crate::ui::sort::{filter_hosts, sort_hosts, SortMode};
use crate::ui::text_input::TextInput;
use crate::ui::utils::copy_to_clipboard;
use crate::version::{check_for_updates, CheckOptions, UpdateError, UpdateStatus};

/// Active view mode inside the TUI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    List,
    Add,
    Edit,
    Move,
    Info,
    PortForward,
    Help,
    FileSelector,
    Update,
}

/// Control action returned after processing a key event.
#[derive(Debug)]
pub enum AppAction {
    Continue,
    Quit,
    ExecSsh(Vec<String>),
    OpenBuiltinTui {
        host: Box<SSHHost>,
        config_file: Option<String>,
    },
    ApplyVelopackUpdate(Box<velopack::UpdateInfo>),
}

/// Core TUI state machine (decoupled from terminal IO for full testability).
pub struct App {
    pub all_hosts: Vec<SSHHost>,
    pub hosts: Vec<SSHHost>,
    pub filtered_hosts: Vec<SSHHost>,
    pub table_state: TableState,
    pub search_input: TextInput,
    pub show_hidden: bool,
    pub search_mode: bool,
    pub delete_mode: bool,
    pub delete_host: Option<SSHHost>,
    pub history_manager: Option<HistoryManager>,
    pub ping_manager: PingManager,
    pub sort_mode: SortMode,
    pub config_file: Option<String>,
    pub app_config: AppConfig,
    pub current_version: String,
    pub update_status: Option<UpdateStatus>,
    pub update_notice: Option<String>,
    pub view_mode: ViewMode,
    pub add_form: Option<AddForm>,
    pub edit_form: Option<EditForm>,
    pub move_form: Option<MoveForm>,
    pub info_form: Option<InfoForm>,
    pub port_forward_form: Option<PortForwardForm>,
    pub help_form: HelpForm,
    pub file_selector: Option<FileSelector>,
    pub error_message: Option<String>,
    pub error_expires_at: Option<Instant>,
    pub info_message: Option<String>,
    pub info_expires_at: Option<Instant>,
    persist_config: bool,
    ping_rx: Option<Receiver<HostPingResult>>,
    update_rx: Option<Receiver<Result<UpdateStatus, UpdateError>>>,
}

impl App {
    /// Constructs a new TUI `App` loading app configuration and connection history.
    pub fn new(
        hosts: Vec<SSHHost>,
        config_file: Option<String>,
        search_flag: bool,
        current_version: String,
        no_update_check: bool,
        builtin_tui_override: Option<bool>,
    ) -> Self {
        let mut app_config = load_app_config().unwrap_or_default();
        if no_update_check {
            app_config.check_for_updates = Some(false);
        }
        if let Some(use_builtin) = builtin_tui_override {
            app_config.use_builtin_tui = Some(use_builtin);
        }
        let history_manager = HistoryManager::new().ok();
        let mut app = Self::new_with_deps(
            hosts,
            config_file,
            search_flag,
            current_version,
            app_config,
            history_manager,
        );
        app.persist_config = true;
        app.init_background_tasks();
        app
    }

    /// Constructs a TUI `App` with explicit dependencies and without launching background threads.
    /// Useful for unit and rendering tests.
    pub fn new_with_deps(
        hosts: Vec<SSHHost>,
        config_file: Option<String>,
        search_flag: bool,
        current_version: String,
        app_config: AppConfig,
        history_manager: Option<HistoryManager>,
    ) -> Self {
        let search_mode = search_flag || app_config.is_focus_search_on_start();
        let ping_manager = PingManager::new(Duration::from_secs(5), config_file.clone());

        let visible = filter_visible_hosts(&hosts);
        let sorted = sort_hosts(&visible, SortMode::ByName, history_manager.as_ref());

        let mut search_input = TextInput::new()
            .with_placeholder("Search hosts or tags...")
            .with_char_limit(50);
        if search_mode {
            search_input.focus();
        }

        let mut table_state = TableState::default();
        if !sorted.is_empty() {
            table_state.select(Some(0));
        }

        Self {
            all_hosts: hosts,
            hosts: sorted.clone(),
            filtered_hosts: sorted,
            table_state,
            search_input,
            show_hidden: false,
            search_mode,
            delete_mode: false,
            delete_host: None,
            history_manager,
            ping_manager,
            sort_mode: SortMode::ByName,
            config_file,
            app_config,
            current_version,
            update_status: None,
            update_notice: None,
            view_mode: ViewMode::List,
            add_form: None,
            edit_form: None,
            move_form: None,
            info_form: None,
            port_forward_form: None,
            help_form: HelpForm,
            file_selector: None,
            error_message: None,
            error_expires_at: None,
            info_message: None,
            info_expires_at: None,
            persist_config: false,
            ping_rx: None,
            update_rx: None,
        }
    }

    /// Starts background ping and Velopack update checks according to `AppConfig`.
    pub fn init_background_tasks(&mut self) {
        if self.app_config.is_update_check_enabled() {
            self.start_update_check();
        }
        if self.app_config.is_ping_on_start() {
            self.start_ping_all();
        }
    }

    /// Launches concurrent background SSH pings for all currently visible hosts.
    pub fn start_ping_all(&mut self) {
        if self.hosts.is_empty() {
            return;
        }
        let rx = self.ping_manager.ping_all_hosts(self.hosts.clone());
        self.ping_rx = Some(rx);
    }

    /// Launches a background Velopack update check.
    pub fn start_update_check(&mut self) {
        let update_url = self.app_config.update_url.clone();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let opts = CheckOptions::default();
            let res = check_for_updates(&opts, update_url.as_deref(), None);
            let _ = tx.send(res);
        });
        self.update_rx = Some(rx);
    }

    /// Drains any completed background ping or Velopack update results and expires timed banners.
    pub fn poll_background(&mut self) {
        if let Some(expires) = self.error_expires_at {
            if Instant::now() >= expires {
                self.error_message = None;
                self.error_expires_at = None;
            }
        }
        if let Some(expires) = self.info_expires_at {
            if Instant::now() >= expires {
                self.info_message = None;
                self.info_expires_at = None;
            }
        }

        if let Some(ref rx) = self.ping_rx {
            while rx.try_recv().is_ok() {
                // PingManager already updated its internal map; UI reads live status on redraw.
            }
        }

        if let Some(ref rx) = self.update_rx {
            if let Ok(result) = rx.try_recv() {
                match result {
                    Ok(status) => {
                        if status.available {
                            self.update_status = Some(status);
                            self.update_notice = None;
                        } else if self.view_mode == ViewMode::Update {
                            self.update_notice = Some(format!(
                                "You are already on the latest version ({}).",
                                status.current_ver
                            ));
                        }
                    }
                    Err(err) => {
                        // Silent during passive startup check; show message only if user explicitly opened Update view
                        if self.view_mode == ViewMode::Update {
                            self.update_notice = Some(err.to_string());
                        }
                    }
                }
                self.update_rx = None;
            }
        }
    }

    pub fn set_timed_error(&mut self, msg: impl Into<String>) {
        self.info_message = None;
        self.info_expires_at = None;
        self.error_message = Some(msg.into());
        self.error_expires_at = Some(Instant::now() + Duration::from_secs(3));
    }

    pub fn set_timed_info(&mut self, msg: impl Into<String>) {
        self.error_message = None;
        self.error_expires_at = None;
        self.info_message = Some(msg.into());
        self.info_expires_at = Some(Instant::now() + Duration::from_secs(2));
    }

    /// Opens the edit form for the currently selected host.
    fn open_edit_selected(&mut self) {
        if let Some(host) = self.selected_host().cloned() {
            match EditForm::new(&host.name, self.config_file.as_deref()) {
                Ok(form) => {
                    self.edit_form = Some(form);
                    self.view_mode = ViewMode::Edit;
                }
                Err(err) => self.set_timed_error(err.to_string()),
            }
        }
    }

    fn open_info_selected(&mut self) {
        if let Some(host) = self.selected_host().cloned() {
            match InfoForm::new(&host.name, self.config_file.as_deref()) {
                Ok(form) => {
                    self.info_form = Some(form);
                    self.view_mode = ViewMode::Info;
                }
                Err(err) => self.set_timed_error(err.to_string()),
            }
        }
    }

    /// Copies the selected host's Hostname/IP to the system clipboard.
    fn copy_selected_ip(&mut self) {
        let Some(host) = self.selected_host() else {
            self.set_timed_error("No host selected".to_string());
            return;
        };
        let ip = if host.hostname.trim().is_empty() {
            host.name.clone()
        } else {
            host.hostname.clone()
        };
        match copy_to_clipboard(&ip) {
            Ok(()) => self.set_timed_info(format!("Copied IP: {ip}")),
            Err(err) => self.set_timed_error(err.to_string()),
        }
    }

    pub fn selected_host(&self) -> Option<&SSHHost> {
        let idx = self.table_state.selected()?;
        self.filtered_hosts.get(idx)
    }

    pub fn cursor(&self) -> usize {
        self.table_state.selected().unwrap_or(0)
    }

    pub fn move_up(&mut self) {
        if self.filtered_hosts.is_empty() {
            self.table_state.select(None);
            return;
        }
        let current = self.table_state.selected().unwrap_or(0);
        let next = current.saturating_sub(1);
        self.table_state.select(Some(next));
    }

    pub fn move_down(&mut self) {
        if self.filtered_hosts.is_empty() {
            self.table_state.select(None);
            return;
        }
        let current = self.table_state.selected().unwrap_or(0);
        let next = (current + 1).min(self.filtered_hosts.len() - 1);
        self.table_state.select(Some(next));
    }

    fn apply_visibility_filter(&self, hosts: &[SSHHost]) -> Vec<SSHHost> {
        if self.show_hidden {
            hosts.to_vec()
        } else {
            filter_visible_hosts(hosts)
        }
    }

    pub fn refresh_filtered_hosts(&mut self, reset_cursor: bool) {
        let query = self.search_input.value();
        if !query.is_empty() {
            self.filtered_hosts = filter_hosts(
                &self.hosts,
                query,
                self.sort_mode,
                self.history_manager.as_ref(),
            );
        } else {
            self.filtered_hosts =
                sort_hosts(&self.hosts, self.sort_mode, self.history_manager.as_ref());
        }

        if self.filtered_hosts.is_empty() {
            self.table_state.select(None);
        } else if reset_cursor {
            self.table_state.select(Some(0));
        } else {
            let cur = self.table_state.selected().unwrap_or(0);
            self.table_state
                .select(Some(cur.min(self.filtered_hosts.len() - 1)));
        }
    }

    fn reload_hosts_from_disk(&mut self) -> bool {
        let parsed = match self.config_file.as_deref() {
            Some(path) if !path.is_empty() => parse_ssh_config_file(Path::new(path)),
            _ => parse_ssh_config(),
        };
        match parsed {
            Ok(hosts) => {
                self.all_hosts = hosts;
                let visible = self.apply_visibility_filter(&self.all_hosts);
                self.hosts = sort_hosts(&visible, self.sort_mode, self.history_manager.as_ref());
                self.refresh_filtered_hosts(false);
                true
            }
            Err(err) => {
                self.set_timed_error(format!("Error reloading SSH config: {err}"));
                false
            }
        }
    }

    pub fn focus_search(&mut self) {
        self.search_mode = true;
        self.search_input.focus();
    }

    pub fn focus_table(&mut self) {
        self.search_mode = false;
        self.search_input.blur();
    }

    fn connect_to_selected_host(&mut self) -> AppAction {
        let Some(host) = self.selected_host().cloned() else {
            return AppAction::Continue;
        };
        if let Some(ref mut hm) = self.history_manager {
            let _ = hm.record_connection(&host.name);
        }
        if self.app_config.is_use_builtin_tui() {
            return AppAction::OpenBuiltinTui {
                host: Box::new(host),
                config_file: self.config_file.clone(),
            };
        }
        let mut args = Vec::new();
        if let Some(ref cfg) = self.config_file {
            if !cfg.is_empty() {
                args.push("-F".to_string());
                args.push(cfg.clone());
            }
        }
        args.push(host.name);
        AppAction::ExecSsh(args)
    }

    /// Processes a single keyboard event and updates state.
    pub fn handle_key(&mut self, key: KeyEvent) -> AppAction {
        match self.view_mode {
            ViewMode::Add => {
                if let Some(ref mut form) = self.add_form {
                    match form.handle_key(key) {
                        AddFormAction::None => {}
                        AddFormAction::Submitted(_) => {
                            self.add_form = None;
                            self.view_mode = ViewMode::List;
                            self.reload_hosts_from_disk();
                        }
                        AddFormAction::Cancelled => {
                            self.add_form = None;
                            self.view_mode = ViewMode::List;
                        }
                    }
                }
                AppAction::Continue
            }
            ViewMode::Edit => {
                if let Some(ref mut form) = self.edit_form {
                    match form.handle_key(key) {
                        EditFormAction::None => {}
                        EditFormAction::Submitted(_) => {
                            self.edit_form = None;
                            self.view_mode = ViewMode::List;
                            self.reload_hosts_from_disk();
                        }
                        EditFormAction::Cancelled => {
                            self.edit_form = None;
                            self.view_mode = ViewMode::List;
                        }
                    }
                }
                AppAction::Continue
            }
            ViewMode::Move => {
                if let Some(ref mut form) = self.move_form {
                    match form.handle_key(key) {
                        MoveFormAction::None => {}
                        MoveFormAction::Moved(_) => {
                            self.move_form = None;
                            self.view_mode = ViewMode::List;
                            self.reload_hosts_from_disk();
                        }
                        MoveFormAction::Failed(err) => {
                            self.move_form = None;
                            self.view_mode = ViewMode::List;
                            self.set_timed_error(err);
                        }
                        MoveFormAction::Cancelled => {
                            self.move_form = None;
                            self.view_mode = ViewMode::List;
                        }
                    }
                }
                AppAction::Continue
            }
            ViewMode::Info => {
                if let Some(ref form) = self.info_form {
                    match form.handle_key(key) {
                        InfoFormAction::None => {}
                        InfoFormAction::Close => {
                            self.info_form = None;
                            self.view_mode = ViewMode::List;
                        }
                        InfoFormAction::Edit(host_name) => {
                            self.info_form = None;
                            match EditForm::new(&host_name, self.config_file.as_deref()) {
                                Ok(edit_form) => {
                                    self.edit_form = Some(edit_form);
                                    self.view_mode = ViewMode::Edit;
                                }
                                Err(err) => {
                                    self.view_mode = ViewMode::List;
                                    self.set_timed_error(err.to_string());
                                }
                            }
                        }
                    }
                }
                AppAction::Continue
            }
            ViewMode::PortForward => {
                if let Some(ref mut form) = self.port_forward_form {
                    match form.handle_key(key, self.history_manager.as_mut()) {
                        PortForwardAction::None => {}
                        PortForwardAction::Connect(args) => {
                            self.port_forward_form = None;
                            self.view_mode = ViewMode::List;
                            return AppAction::ExecSsh(args);
                        }
                        PortForwardAction::Cancelled => {
                            self.port_forward_form = None;
                            self.view_mode = ViewMode::List;
                        }
                    }
                }
                AppAction::Continue
            }
            ViewMode::Help => {
                if matches!(self.help_form.handle_key(key), HelpFormAction::Close) {
                    self.view_mode = ViewMode::List;
                }
                AppAction::Continue
            }
            ViewMode::FileSelector => {
                if let Some(ref mut selector) = self.file_selector {
                    match selector.handle_key(key) {
                        FileSelectorAction::None => {}
                        FileSelectorAction::Cancelled => {
                            self.file_selector = None;
                            self.view_mode = ViewMode::List;
                        }
                        FileSelectorAction::Selected(file) => {
                            self.file_selector = None;
                            self.add_form = Some(AddForm::new("", Some(file)));
                            self.view_mode = ViewMode::Add;
                        }
                    }
                }
                AppAction::Continue
            }
            ViewMode::Update => self.handle_update_modal_key(key),
            ViewMode::List => self.handle_list_key(key),
        }
    }

    fn handle_update_modal_key(&mut self, key: KeyEvent) -> AppAction {
        match (key.code, key.modifiers) {
            (KeyCode::Esc, _)
            | (KeyCode::Char('q'), KeyModifiers::NONE)
            | (KeyCode::Char('c'), KeyModifiers::CONTROL) => {
                self.view_mode = ViewMode::List;
                AppAction::Continue
            }
            (KeyCode::Enter, _) => {
                if let Some(ref status) = self.update_status {
                    if let Some(ref v_info) = status.velopack_update {
                        return AppAction::ApplyVelopackUpdate(Box::new(v_info.clone()));
                    }
                }
                self.view_mode = ViewMode::List;
                AppAction::Continue
            }
            (KeyCode::Char('r'), KeyModifiers::NONE) => {
                self.update_notice = Some("Checking for updates via Velopack...".to_string());
                self.start_update_check();
                AppAction::Continue
            }
            _ => AppAction::Continue,
        }
    }

    fn handle_list_key(&mut self, key: KeyEvent) -> AppAction {
        let key_str = normalize_key_string(key);

        match (key.code, key.modifiers) {
            (KeyCode::Esc, _) => {
                if self.delete_mode {
                    self.delete_mode = false;
                    self.delete_host = None;
                    return AppAction::Continue;
                }
                if self.search_mode && !self.search_input.value().is_empty() {
                    self.search_input.clear();
                    self.refresh_filtered_hosts(true);
                    return AppAction::Continue;
                }
                if self.app_config.key_bindings.should_quit_on_key(&key_str) {
                    return AppAction::Quit;
                }
                return AppAction::Continue;
            }
            (KeyCode::Char('c'), KeyModifiers::CONTROL) => {
                if self.delete_mode {
                    self.delete_mode = false;
                    self.delete_host = None;
                    return AppAction::Continue;
                }
                self.copy_selected_ip();
                return AppAction::Continue;
            }
            (KeyCode::Char('q'), KeyModifiers::NONE) if !self.search_mode && !self.delete_mode => {
                if self.app_config.key_bindings.should_quit_on_key("q") {
                    return AppAction::Quit;
                }
                return AppAction::Continue;
            }
            (KeyCode::Char('/'), KeyModifiers::NONE)
            | (KeyCode::Char('s'), KeyModifiers::NONE)
            | (KeyCode::Char('f'), KeyModifiers::CONTROL)
                if !self.search_mode && !self.delete_mode =>
            {
                self.focus_search();
                return AppAction::Continue;
            }
            (KeyCode::Up, _) | (KeyCode::Char('p'), KeyModifiers::CONTROL) if self.search_mode => {
                self.move_up();
                return AppAction::Continue;
            }
            (KeyCode::Down, _) | (KeyCode::Char('n'), KeyModifiers::CONTROL)
                if self.search_mode =>
            {
                self.move_down();
                return AppAction::Continue;
            }
            (KeyCode::Char('e'), KeyModifiers::NONE) if self.search_mode && !self.delete_mode => {
                self.open_edit_selected();
                return AppAction::Continue;
            }
            (KeyCode::Tab, _) if !self.delete_mode => {
                if self.search_mode {
                    self.focus_table();
                } else {
                    self.focus_search();
                }
                return AppAction::Continue;
            }
            (KeyCode::Enter, _) => {
                if self.delete_mode {
                    if let Some(target) = self.delete_host.take() {
                        if let Err(err) = delete_ssh_host_with_line(&target) {
                            self.set_timed_error(err.to_string());
                        } else {
                            self.reload_hosts_from_disk();
                        }
                    }
                    self.delete_mode = false;
                    return AppAction::Continue;
                }
                return self.connect_to_selected_host();
            }
            _ => {}
        }

        if self.delete_mode {
            return AppAction::Continue;
        }

        if self.search_mode {
            if self.search_input.handle_key(key) {
                self.refresh_filtered_hosts(true);
            }
            return AppAction::Continue;
        }

        // Table-focused shortcuts
        match (key.code, key.modifiers) {
            (KeyCode::Up, _) | (KeyCode::Char('k'), KeyModifiers::NONE) => {
                self.move_up();
            }
            (KeyCode::Down, _) | (KeyCode::Char('j'), KeyModifiers::NONE) => {
                self.move_down();
            }
            (KeyCode::Char('a'), KeyModifiers::NONE) => {
                let config_files = match self.config_file.as_deref() {
                    Some(base) if !base.is_empty() => {
                        get_all_config_files_from_base(Some(Path::new(base))).unwrap_or_default()
                    }
                    _ => get_all_config_files().unwrap_or_default(),
                };
                if config_files.len() <= 1 {
                    let target = config_files
                        .first()
                        .map(|p| p.to_string_lossy().into_owned())
                        .or_else(|| self.config_file.clone());
                    self.add_form = Some(AddForm::new("", target));
                    self.view_mode = ViewMode::Add;
                } else {
                    match FileSelector::from_base(
                        "Select config file to add host to:",
                        self.config_file.as_deref(),
                    ) {
                        Ok(sel) => {
                            self.file_selector = Some(sel);
                            self.view_mode = ViewMode::FileSelector;
                        }
                        Err(_) => {
                            self.add_form = Some(AddForm::new("", self.config_file.clone()));
                            self.view_mode = ViewMode::Add;
                        }
                    }
                }
            }
            (KeyCode::Char('e'), KeyModifiers::NONE) => {
                self.open_edit_selected();
            }
            (KeyCode::Char('m'), KeyModifiers::NONE) => {
                if let Some(host) = self.selected_host().cloned() {
                    match MoveForm::new(&host.name, self.config_file.as_deref()) {
                        Ok(form) => {
                            self.move_form = Some(form);
                            self.view_mode = ViewMode::Move;
                        }
                        Err(err) => self.set_timed_error(err.to_string()),
                    }
                }
            }
            (KeyCode::Char('i'), KeyModifiers::NONE) | (KeyCode::Right, _) => {
                self.open_info_selected();
            }
            (KeyCode::Char('d'), KeyModifiers::NONE) => {
                if let Some(host) = self.selected_host().cloned() {
                    self.delete_host = Some(host);
                    self.delete_mode = true;
                }
            }
            (KeyCode::Char('p'), KeyModifiers::NONE) => {
                self.start_ping_all();
            }
            (KeyCode::Char('f'), KeyModifiers::NONE) => {
                if let Some(host) = self.selected_host().cloned() {
                    self.port_forward_form = Some(PortForwardForm::new(
                        &host.name,
                        self.config_file.clone(),
                        self.history_manager.as_ref(),
                    ));
                    self.view_mode = ViewMode::PortForward;
                }
            }
            (KeyCode::Char('h'), KeyModifiers::NONE) => {
                self.view_mode = ViewMode::Help;
            }
            (KeyCode::Char('H'), KeyModifiers::SHIFT) | (KeyCode::Char('H'), KeyModifiers::NONE) => {
                self.show_hidden = !self.show_hidden;
                let visible = self.apply_visibility_filter(&self.all_hosts);
                self.hosts = sort_hosts(&visible, self.sort_mode, self.history_manager.as_ref());
                self.refresh_filtered_hosts(false);
            }
            (KeyCode::Char('n'), KeyModifiers::NONE) => {
                self.sort_mode = SortMode::ByName;
                self.refresh_filtered_hosts(false);
            }
            (KeyCode::Char('r'), KeyModifiers::NONE) => {
                self.sort_mode = SortMode::ByLastUsed;
                self.refresh_filtered_hosts(false);
            }
            (KeyCode::Char('t'), KeyModifiers::NONE) => {
                let next = !self.app_config.is_use_builtin_tui();
                self.app_config.use_builtin_tui = Some(next);
                if self.persist_config {
                    let _ = save_app_config(&self.app_config);
                }
            }
            (KeyCode::Char('U'), KeyModifiers::SHIFT) | (KeyCode::Char('U'), KeyModifiers::NONE) => {
                self.view_mode = ViewMode::Update;
                if self.update_status.is_none() {
                    self.update_notice = Some("Checking for updates via Velopack...".to_string());
                    self.start_update_check();
                }
            }
            _ => {
                // Support custom quit_keys configured in config.json
                if !key_str.is_empty() && self.app_config.key_bindings.should_quit_on_key(&key_str)
                {
                    return AppAction::Quit;
                }
            }
        }

        AppAction::Continue
    }
}

fn normalize_key_string(key: KeyEvent) -> String {
    match (key.code, key.modifiers) {
        (KeyCode::Esc, _) => "esc".to_string(),
        (KeyCode::Char(c), mods) if mods.contains(KeyModifiers::CONTROL) => {
            format!("ctrl+{}", c.to_ascii_lowercase())
        }
        (KeyCode::Char(c), _) => c.to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;

    fn sample_host(name: &str, hostname: &str) -> SSHHost {
        SSHHost {
            name: name.to_string(),
            hostname: hostname.to_string(),
            ..SSHHost::default()
        }
    }

    fn test_app(hosts: Vec<SSHHost>, search_mode: bool) -> App {
        let mut app = App::new_with_deps(
            hosts,
            None,
            search_mode,
            "test".to_string(),
            AppConfig::default(),
            None,
        );
        app.search_mode = search_mode;
        if search_mode {
            app.search_input.focus();
        } else {
            app.focus_table();
        }
        app
    }

    #[test]
    fn e_opens_edit_from_host_table() {
        let mut app = test_app(vec![sample_host("web", "10.0.0.1")], false);
        // EditForm needs a real config file on disk; without one it errors — we
        // only assert the intent path reaches open_edit_selected via the key.
        // Use a host that will fail EditForm::new and surface a timed error,
        // proving `e` was handled as edit (not typed into search / ignored).
        let _ = app.handle_key(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE));
        assert!(
            app.view_mode == ViewMode::Edit || app.error_message.is_some(),
            "e should open edit or report a load error"
        );
    }

    #[test]
    fn e_opens_edit_while_search_is_focused() {
        let mut app = test_app(vec![sample_host("web", "10.0.0.1")], true);
        assert!(app.search_mode);
        let _ = app.handle_key(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE));
        assert!(
            app.view_mode == ViewMode::Edit || app.error_message.is_some(),
            "e should edit even when search is focused"
        );
        assert!(
            app.search_input.value().is_empty(),
            "e must not be typed into the search box"
        );
    }

    #[test]
    fn ctrl_c_copies_hostname_ip_instead_of_quitting() {
        let mut app = test_app(vec![sample_host("web", "10.0.70.62")], false);
        let action = app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(matches!(action, AppAction::Continue));
        assert!(
            app.info_message
                .as_deref()
                .is_some_and(|m| m.contains("10.0.70.62"))
                || app.error_message.is_some(),
            "ctrl+c should copy IP (or report clipboard error), not quit"
        );
    }

    #[test]
    fn i_and_right_both_open_info() {
        for code in [KeyCode::Char('i'), KeyCode::Right] {
            let mut app = test_app(vec![sample_host("web", "10.0.0.1")], false);
            let _ = app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
            assert!(
                app.view_mode == ViewMode::Info || app.error_message.is_some(),
                "{code:?} should open info or report a load error"
            );
        }
    }
}
