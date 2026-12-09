use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Wrap};
use ratatui::Frame;

use crate::history::HistoryManager;
use crate::ui::styles::{
    centered_rect_fixed, error_text_style, focused_label_style, header_style, help_style,
    label_style, rounded_block, rounded_titled_block, ERROR_COLOR, PRIMARY_COLOR,
};
use crate::ui::text_input::TextInput;

/// Type of SSH port forwarding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortForwardType {
    Local,
    Remote,
    Dynamic,
}

impl PortForwardType {
    pub fn as_history_str(self) -> &'static str {
        match self {
            PortForwardType::Local => "local",
            PortForwardType::Remote => "remote",
            PortForwardType::Dynamic => "dynamic",
        }
    }

    pub fn from_history_str(s: &str) -> Self {
        match s {
            "remote" => PortForwardType::Remote,
            "dynamic" => PortForwardType::Dynamic,
            _ => PortForwardType::Local,
        }
    }

    pub fn next(self) -> Self {
        match self {
            PortForwardType::Local => PortForwardType::Remote,
            PortForwardType::Remote => PortForwardType::Dynamic,
            PortForwardType::Dynamic => PortForwardType::Local,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            PortForwardType::Local => PortForwardType::Dynamic,
            PortForwardType::Remote => PortForwardType::Local,
            PortForwardType::Dynamic => PortForwardType::Remote,
        }
    }
}

impl std::fmt::Display for PortForwardType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PortForwardType::Local => write!(f, "Local (-L)"),
            PortForwardType::Remote => write!(f, "Remote (-R)"),
            PortForwardType::Dynamic => write!(f, "Dynamic (-D)"),
        }
    }
}

const PF_TYPE_INPUT: usize = 0;
const PF_LOCAL_PORT_INPUT: usize = 1;
const PF_REMOTE_HOST_INPUT: usize = 2;
const PF_REMOTE_PORT_INPUT: usize = 3;
const PF_BIND_ADDRESS_INPUT: usize = 4;

pub enum PortForwardAction {
    None,
    Connect(Vec<String>),
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct PortForwardForm {
    inputs: Vec<TextInput>,
    focused: usize,
    pub forward_type: PortForwardType,
    pub host_name: String,
    pub error: Option<String>,
    config_file: Option<String>,
}

impl PortForwardForm {
    pub fn new(
        host_name: &str,
        config_file: Option<String>,
        history_manager: Option<&HistoryManager>,
    ) -> Self {
        let mut inputs = vec![
            TextInput::new()
                .with_placeholder("Use ←/→ to change forward type")
                .with_value("Local (-L)")
                .with_read_only(true),
            TextInput::new().with_placeholder("8080").with_char_limit(5),
            TextInput::new()
                .with_placeholder("localhost")
                .with_char_limit(100)
                .with_value("localhost"),
            TextInput::new().with_placeholder("80").with_char_limit(5),
            TextInput::new()
                .with_placeholder("127.0.0.1 (optional)")
                .with_char_limit(50),
        ];
        inputs[PF_TYPE_INPUT].focus();

        let mut form = Self {
            inputs,
            focused: PF_TYPE_INPUT,
            forward_type: PortForwardType::Local,
            host_name: host_name.to_string(),
            error: None,
            config_file,
        };

        if let Some(hm) = history_manager {
            if let Some(prev) = hm.get_port_forwarding_config(host_name) {
                form.forward_type = PortForwardType::from_history_str(&prev.forward_type);
                form.inputs[PF_TYPE_INPUT].set_value(form.forward_type.to_string());
                if !prev.local_port.is_empty() {
                    form.inputs[PF_LOCAL_PORT_INPUT].set_value(&prev.local_port);
                }
                if !prev.remote_host.is_empty() {
                    form.inputs[PF_REMOTE_HOST_INPUT].set_value(&prev.remote_host);
                } else if form.forward_type != PortForwardType::Dynamic {
                    form.inputs[PF_REMOTE_HOST_INPUT].set_value("localhost");
                }
                if !prev.remote_port.is_empty() {
                    form.inputs[PF_REMOTE_PORT_INPUT].set_value(&prev.remote_port);
                }
                if !prev.bind_address.is_empty() {
                    form.inputs[PF_BIND_ADDRESS_INPUT].set_value(&prev.bind_address);
                }
            }
        }

        form.update_placeholders();
        form
    }

    fn valid_fields(&self) -> &'static [usize] {
        match self.forward_type {
            PortForwardType::Dynamic => &[PF_TYPE_INPUT, PF_LOCAL_PORT_INPUT, PF_BIND_ADDRESS_INPUT],
            PortForwardType::Local | PortForwardType::Remote => &[
                PF_TYPE_INPUT,
                PF_LOCAL_PORT_INPUT,
                PF_REMOTE_HOST_INPUT,
                PF_REMOTE_PORT_INPUT,
                PF_BIND_ADDRESS_INPUT,
            ],
        }
    }

    fn update_placeholders(&mut self) {
        match self.forward_type {
            PortForwardType::Local => {
                self.inputs[PF_LOCAL_PORT_INPUT].set_placeholder("Local port (e.g., 8080)");
                self.inputs[PF_REMOTE_HOST_INPUT].set_placeholder("Remote host (e.g., localhost)");
                self.inputs[PF_REMOTE_PORT_INPUT].set_placeholder("Remote port (e.g., 80)");
                self.inputs[PF_BIND_ADDRESS_INPUT]
                    .set_placeholder("Bind address (optional, default: 127.0.0.1)");
            }
            PortForwardType::Remote => {
                self.inputs[PF_LOCAL_PORT_INPUT].set_placeholder("Remote port (e.g., 8080)");
                self.inputs[PF_REMOTE_HOST_INPUT].set_placeholder("Local host (e.g., localhost)");
                self.inputs[PF_REMOTE_PORT_INPUT].set_placeholder("Local port (e.g., 80)");
                self.inputs[PF_BIND_ADDRESS_INPUT].set_placeholder("Bind address (optional)");
            }
            PortForwardType::Dynamic => {
                self.inputs[PF_LOCAL_PORT_INPUT].set_placeholder("SOCKS port (e.g., 1080)");
                self.inputs[PF_REMOTE_HOST_INPUT].set_placeholder("");
                self.inputs[PF_REMOTE_PORT_INPUT].set_placeholder("");
                self.inputs[PF_BIND_ADDRESS_INPUT]
                    .set_placeholder("Bind address (optional, default: 127.0.0.1)");
            }
        }
    }

    fn set_focus(&mut self, next: usize) {
        for (idx, inp) in self.inputs.iter_mut().enumerate() {
            if idx == next {
                inp.focus();
            } else {
                inp.blur();
            }
        }
        self.focused = next;
    }

    pub fn handle_key(
        &mut self,
        key: KeyEvent,
        history_manager: Option<&mut HistoryManager>,
    ) -> PortForwardAction {
        let valid = self.valid_fields();
        let pos = valid.iter().position(|&f| f == self.focused).unwrap_or(0);

        match (key.code, key.modifiers) {
            (KeyCode::Esc, _) | (KeyCode::Char('c'), KeyModifiers::CONTROL) => {
                return PortForwardAction::Cancelled;
            }
            (KeyCode::Enter, _) => {
                if pos + 1 < valid.len() {
                    self.set_focus(valid[pos + 1]);
                    return PortForwardAction::None;
                }
                return self.submit(history_manager);
            }
            (KeyCode::Tab, _) | (KeyCode::Down, _) => {
                if pos + 1 < valid.len() {
                    self.set_focus(valid[pos + 1]);
                }
                return PortForwardAction::None;
            }
            (KeyCode::BackTab, _) | (KeyCode::Up, _) => {
                if pos > 0 {
                    self.set_focus(valid[pos - 1]);
                }
                return PortForwardAction::None;
            }
            (KeyCode::Left, _) | (KeyCode::Right, _) if self.focused == PF_TYPE_INPUT => {
                self.forward_type = if key.code == KeyCode::Left {
                    self.forward_type.prev()
                } else {
                    self.forward_type.next()
                };
                self.inputs[PF_TYPE_INPUT].set_value(self.forward_type.to_string());
                self.update_placeholders();
                let new_valid = self.valid_fields();
                if !new_valid.contains(&self.focused) {
                    self.set_focus(new_valid[0]);
                }
                return PortForwardAction::None;
            }
            _ => {}
        }

        if let Some(inp) = self.inputs.get_mut(self.focused) {
            inp.handle_key(key);
        }
        PortForwardAction::None
    }

    pub fn submit(&mut self, history_manager: Option<&mut HistoryManager>) -> PortForwardAction {
        let local_port = self.inputs[PF_LOCAL_PORT_INPUT].value().trim().to_string();
        if local_port.is_empty() {
            self.error = Some("port is required".to_string());
            return PortForwardAction::None;
        }
        if !crate::validation::validate_port(&local_port) {
            self.error = Some("invalid port number".to_string());
            return PortForwardAction::None;
        }

        let mut remote_host = self.inputs[PF_REMOTE_HOST_INPUT].value().trim().to_string();
        let remote_port = self.inputs[PF_REMOTE_PORT_INPUT].value().trim().to_string();
        let bind_address = self.inputs[PF_BIND_ADDRESS_INPUT].value().trim().to_string();

        let mut ssh_args: Vec<String> = Vec::new();
        if let Some(ref cfg) = self.config_file {
            if !cfg.is_empty() {
                ssh_args.push("-F".to_string());
                ssh_args.push(cfg.clone());
            }
        }

        match self.forward_type {
            PortForwardType::Local => {
                if remote_host.is_empty() {
                    remote_host = "localhost".to_string();
                }
                if remote_port.is_empty() {
                    self.error = Some("remote port is required for local forwarding".to_string());
                    return PortForwardAction::None;
                }
                if !crate::validation::validate_port(&remote_port) {
                    self.error = Some("invalid remote port number".to_string());
                    return PortForwardAction::None;
                }
                let spec = if !bind_address.is_empty() {
                    format!("{bind_address}:{local_port}:{remote_host}:{remote_port}")
                } else {
                    format!("{local_port}:{remote_host}:{remote_port}")
                };
                ssh_args.push("-L".to_string());
                ssh_args.push(spec);
            }
            PortForwardType::Remote => {
                if remote_host.is_empty() {
                    remote_host = "localhost".to_string();
                }
                if remote_port.is_empty() {
                    self.error = Some("local port is required for remote forwarding".to_string());
                    return PortForwardAction::None;
                }
                if !crate::validation::validate_port(&remote_port) {
                    self.error = Some("invalid local port number".to_string());
                    return PortForwardAction::None;
                }
                let spec = if !bind_address.is_empty() {
                    format!("{bind_address}:{local_port}:{remote_host}:{remote_port}")
                } else {
                    format!("{local_port}:{remote_host}:{remote_port}")
                };
                ssh_args.push("-R".to_string());
                ssh_args.push(spec);
            }
            PortForwardType::Dynamic => {
                let spec = if !bind_address.is_empty() {
                    format!("{bind_address}:{local_port}")
                } else {
                    local_port.clone()
                };
                ssh_args.push("-D".to_string());
                ssh_args.push(spec);
            }
        }

        if let Some(hm) = history_manager {
            let _ = hm.record_port_forwarding(
                &self.host_name,
                self.forward_type.as_history_str(),
                &local_port,
                &remote_host,
                &remote_port,
                &bind_address,
            );
        }

        ssh_args.push(self.host_name.clone());
        self.error = None;
        PortForwardAction::Connect(ssh_args)
    }

    pub fn render(&self, frame: &mut Frame, area: Rect) {
        let popup_width = area.width.min(78).max(52.min(area.width));
        let popup_height = area.height.min(28);
        let popup = centered_rect_fixed(popup_width, popup_height, area);

        frame.render_widget(Clear, popup);

        let block = rounded_titled_block("Port Forwarding Setup", PRIMARY_COLOR);
        let inner = block.inner(popup);
        frame.render_widget(block, popup);

        let mut lines: Vec<Line<'static>> = Vec::new();
        lines.push(Line::from(Span::styled(
            format!("Host: {}", self.host_name),
            header_style(),
        )));
        lines.push(Line::raw(""));

        let render_label = |idx: usize, text: &str| {
            Line::from(Span::styled(
                text.to_string(),
                if self.focused == idx {
                    focused_label_style()
                } else {
                    label_style()
                },
            ))
        };

        lines.push(render_label(PF_TYPE_INPUT, "Forward Type:"));
        lines.push(self.inputs[PF_TYPE_INPUT].render_line("◀ ▶ "));
        lines.push(Line::from(Span::styled(
            "Use ←/→ to change type",
            help_style(),
        )));
        lines.push(Line::raw(""));

        match self.forward_type {
            PortForwardType::Local => {
                lines.push(Line::from(Span::styled(
                    "Local forwarding: ssh -L [bind_address:]local_port:remote_host:remote_port",
                    help_style(),
                )));
                lines.push(Line::raw(""));
                lines.push(render_label(PF_LOCAL_PORT_INPUT, "Local Port:"));
                lines.push(self.inputs[PF_LOCAL_PORT_INPUT].render_line("> "));
                lines.push(render_label(PF_REMOTE_HOST_INPUT, "Remote Host:"));
                lines.push(self.inputs[PF_REMOTE_HOST_INPUT].render_line("> "));
                lines.push(render_label(PF_REMOTE_PORT_INPUT, "Remote Port:"));
                lines.push(self.inputs[PF_REMOTE_PORT_INPUT].render_line("> "));
            }
            PortForwardType::Remote => {
                lines.push(Line::from(Span::styled(
                    "Remote forwarding: ssh -R [bind_address:]remote_port:local_host:local_port",
                    help_style(),
                )));
                lines.push(Line::raw(""));
                lines.push(render_label(PF_LOCAL_PORT_INPUT, "Remote Port:"));
                lines.push(self.inputs[PF_LOCAL_PORT_INPUT].render_line("> "));
                lines.push(render_label(PF_REMOTE_HOST_INPUT, "Local Host:"));
                lines.push(self.inputs[PF_REMOTE_HOST_INPUT].render_line("> "));
                lines.push(render_label(PF_REMOTE_PORT_INPUT, "Local Port:"));
                lines.push(self.inputs[PF_REMOTE_PORT_INPUT].render_line("> "));
            }
            PortForwardType::Dynamic => {
                lines.push(Line::from(Span::styled(
                    "Dynamic forwarding (SOCKS proxy): ssh -D [bind_address:]port",
                    help_style(),
                )));
                lines.push(Line::raw(""));
                lines.push(render_label(PF_LOCAL_PORT_INPUT, "SOCKS Port:"));
                lines.push(self.inputs[PF_LOCAL_PORT_INPUT].render_line("> "));
            }
        }

        lines.push(Line::raw(""));
        lines.push(render_label(
            PF_BIND_ADDRESS_INPUT,
            "Bind Address (optional):",
        ));
        lines.push(self.inputs[PF_BIND_ADDRESS_INPUT].render_line("> "));

        let error_height = if self.error.is_some() { 3 } else { 0 };
        let chunks = Layout::vertical([
            Constraint::Min(4),
            Constraint::Length(error_height),
            Constraint::Length(1),
        ])
        .split(inner);

        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), chunks[0]);

        if let Some(ref err) = self.error {
            let err_widget = Paragraph::new(Line::from(Span::styled(
                format!("Error: {err}"),
                error_text_style(),
            )))
            .block(rounded_block(ERROR_COLOR));
            frame.render_widget(err_widget, chunks[1]);
        }

        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "Tab/↓: next • Shift+Tab/↑: prev • Enter: connect • Esc: cancel",
                help_style(),
            ))),
            chunks[2],
        );
    }
}
