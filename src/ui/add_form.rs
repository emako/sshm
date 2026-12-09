use std::env;
use std::path::Path;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Wrap};
use ratatui::Frame;

use crate::config::{
    add_ssh_host, add_ssh_host_to_file, get_home_dir, parse_ssh_options_from_command, SSHHost,
};
use crate::ui::styles::{
    centered_rect_fixed, error_text_style, focused_label_style, form_title_style, help_style,
    label_style, rounded_block, rounded_titled_block, ERROR_COLOR, PRIMARY_COLOR,
};
use crate::ui::text_input::TextInput;
use crate::validation::validate_host;

const TAB_GENERAL: usize = 0;
const TAB_ADVANCED: usize = 1;

const NAME_INPUT: usize = 0;
const HOSTNAME_INPUT: usize = 1;
const USER_INPUT: usize = 2;
const PORT_INPUT: usize = 3;
const IDENTITY_INPUT: usize = 4;
const PROXY_JUMP_INPUT: usize = 5;
const PROXY_COMMAND_INPUT: usize = 6;
const OPTIONS_INPUT: usize = 7;
const TAGS_INPUT: usize = 8;
const REMOTE_COMMAND_INPUT: usize = 9;
const REQUEST_TTY_INPUT: usize = 10;

pub enum AddFormAction {
    None,
    Submitted(String),
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct AddForm {
    inputs: Vec<TextInput>,
    focused: usize,
    current_tab: usize,
    pub error: Option<String>,
    config_file: Option<String>,
}

impl AddForm {
    pub fn new(initial_name: &str, config_file: Option<String>) -> Self {
        let default_user = env::var("USER")
            .or_else(|_| env::var("USERNAME"))
            .unwrap_or_else(|_| "root".to_string());

        let default_identity = get_home_dir()
            .ok()
            .map(|home| {
                for key_type in ["id_ed25519", "id_ecdsa", "id_rsa"] {
                    let candidate = home.join(".ssh").join(key_type);
                    if candidate.exists() {
                        return candidate.to_string_lossy().into_owned();
                    }
                }
                home.join(".ssh")
                    .join("id_rsa")
                    .to_string_lossy()
                    .into_owned()
            })
            .unwrap_or_else(|| "~/.ssh/id_rsa".to_string());

        let mut inputs = vec![
            TextInput::new()
                .with_placeholder("server-name")
                .with_char_limit(50)
                .with_value(initial_name),
            TextInput::new()
                .with_placeholder("192.168.1.100 or example.com")
                .with_char_limit(100),
            TextInput::new()
                .with_placeholder(default_user)
                .with_char_limit(50),
            TextInput::new().with_placeholder("22").with_char_limit(5),
            TextInput::new()
                .with_placeholder(default_identity)
                .with_char_limit(200),
            TextInput::new()
                .with_placeholder("user@jump-host:port or existing-host-name")
                .with_char_limit(200),
            TextInput::new()
                .with_placeholder("ssh -W %h:%p Jumphost")
                .with_char_limit(200),
            TextInput::new()
                .with_placeholder("-o Compression=yes -o ServerAliveInterval=60")
                .with_char_limit(500),
            TextInput::new()
                .with_placeholder("production, web, database")
                .with_char_limit(200),
            TextInput::new()
                .with_placeholder("ls -la, htop, bash")
                .with_char_limit(300),
            TextInput::new()
                .with_placeholder("yes, no, force, auto")
                .with_char_limit(10),
        ];
        inputs[NAME_INPUT].focus();

        Self {
            inputs,
            focused: NAME_INPUT,
            current_tab: TAB_GENERAL,
            error: None,
            config_file,
        }
    }

    fn tab_inputs(&self, tab: usize) -> &'static [usize] {
        match tab {
            TAB_ADVANCED => &[OPTIONS_INPUT, REMOTE_COMMAND_INPUT, REQUEST_TTY_INPUT],
            _ => &[
                NAME_INPUT,
                HOSTNAME_INPUT,
                USER_INPUT,
                PORT_INPUT,
                IDENTITY_INPUT,
                PROXY_JUMP_INPUT,
                PROXY_COMMAND_INPUT,
                TAGS_INPUT,
            ],
        }
    }

    fn update_focus(&mut self) {
        for (idx, input) in self.inputs.iter_mut().enumerate() {
            if idx == self.focused {
                input.focus();
            } else {
                input.blur();
            }
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> AddFormAction {
        match (key.code, key.modifiers) {
            (KeyCode::Esc, _) | (KeyCode::Char('c'), KeyModifiers::CONTROL) => {
                return AddFormAction::Cancelled;
            }
            (KeyCode::Char('s'), KeyModifiers::CONTROL) => {
                return self.submit();
            }
            (KeyCode::Char('j'), KeyModifiers::CONTROL) => {
                self.current_tab = (self.current_tab + 1) % 2;
                self.focused = self.tab_inputs(self.current_tab)[0];
                self.update_focus();
                return AddFormAction::None;
            }
            (KeyCode::Char('k'), KeyModifiers::CONTROL) => {
                self.current_tab = (self.current_tab + 1) % 2;
                self.focused = self.tab_inputs(self.current_tab)[0];
                self.update_focus();
                return AddFormAction::None;
            }
            (KeyCode::Tab, _) | (KeyCode::Down, _) => {
                self.navigate(true, false);
                return AddFormAction::None;
            }
            (KeyCode::BackTab, _) | (KeyCode::Up, _) => {
                self.navigate(false, false);
                return AddFormAction::None;
            }
            (KeyCode::Enter, _) => {
                if self.navigate(true, true) {
                    return self.submit();
                }
                return AddFormAction::None;
            }
            _ => {}
        }

        if let Some(input) = self.inputs.get_mut(self.focused) {
            input.handle_key(key);
        }
        AddFormAction::None
    }

    /// Returns `true` if Enter was pressed on the final field of Advanced tab.
    fn navigate(&mut self, forward: bool, is_enter: bool) -> bool {
        let fields = self.tab_inputs(self.current_tab);
        let pos = fields
            .iter()
            .position(|&idx| idx == self.focused)
            .unwrap_or(0);

        if is_enter && self.current_tab == TAB_ADVANCED && pos == fields.len() - 1 {
            return true;
        }

        if forward {
            if pos + 1 >= fields.len() {
                if self.current_tab == TAB_GENERAL {
                    self.current_tab = TAB_ADVANCED;
                    self.focused = self.tab_inputs(TAB_ADVANCED)[0];
                } else {
                    self.focused = fields[0];
                }
            } else {
                self.focused = fields[pos + 1];
            }
        } else if pos == 0 {
            if self.current_tab == TAB_ADVANCED {
                self.current_tab = TAB_GENERAL;
                let prev_fields = self.tab_inputs(TAB_GENERAL);
                self.focused = prev_fields[prev_fields.len() - 1];
            } else {
                self.focused = fields[fields.len() - 1];
            }
        } else {
            self.focused = fields[pos - 1];
        }

        self.update_focus();
        false
    }

    pub fn submit(&mut self) -> AddFormAction {
        let name = self.inputs[NAME_INPUT].value().trim().to_string();
        let hostname = self.inputs[HOSTNAME_INPUT].value().trim().to_string();
        let mut user = self.inputs[USER_INPUT].value().trim().to_string();
        let mut port = self.inputs[PORT_INPUT].value().trim().to_string();
        let identity = self.inputs[IDENTITY_INPUT].value().trim().to_string();
        let proxy_jump = self.inputs[PROXY_JUMP_INPUT].value().trim().to_string();
        let proxy_command = self.inputs[PROXY_COMMAND_INPUT].value().trim().to_string();
        let options_raw = self.inputs[OPTIONS_INPUT].value().trim().to_string();
        let remote_command = self.inputs[REMOTE_COMMAND_INPUT].value().trim().to_string();
        let request_tty = self.inputs[REQUEST_TTY_INPUT].value().trim().to_string();

        if user.is_empty() {
            user = self.inputs[USER_INPUT].placeholder().to_string();
        }
        if port.is_empty() {
            port = "22".to_string();
        }

        if let Err(err) = validate_host(&name, &hostname, &port, &identity) {
            self.error = Some(err.to_string());
            return AddFormAction::None;
        }

        let tags: Vec<String> = self.inputs[TAGS_INPUT]
            .value()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        let host = SSHHost {
            name: name.clone(),
            hostname,
            user,
            port,
            identity,
            extra_identities: Vec::new(),
            proxy_jump,
            proxy_command,
            options: parse_ssh_options_from_command(&options_raw),
            remote_command,
            request_tty,
            tags,
            ..Default::default()
        };

        let result = match self.config_file.as_deref() {
            Some(path) if !path.is_empty() => add_ssh_host_to_file(&host, Path::new(path)),
            _ => add_ssh_host(&host),
        };

        match result {
            Ok(()) => {
                self.error = None;
                AddFormAction::Submitted(name)
            }
            Err(err) => {
                self.error = Some(err.to_string());
                AddFormAction::None
            }
        }
    }

    pub fn render(&self, frame: &mut Frame, area: Rect) {
        let popup_width = area.width.min(82).max(50.min(area.width));
        let popup_height = area.height.min(34);
        let popup = centered_rect_fixed(popup_width, popup_height, area);

        frame.render_widget(Clear, popup);

        let block = rounded_titled_block("Add SSH Host Configuration", PRIMARY_COLOR);
        let inner = block.inner(popup);
        frame.render_widget(block, popup);

        let mut lines: Vec<Line<'static>> = Vec::new();

        // Tab header
        let (gen_span, adv_span) = if self.current_tab == TAB_GENERAL {
            (
                Span::styled("[ General ]", form_title_style()),
                Span::styled("   Advanced  ", label_style()),
            )
        } else {
            (
                Span::styled("  General   ", label_style()),
                Span::styled("[ Advanced ]", form_title_style()),
            )
        };
        lines.push(Line::from(vec![gen_span, Span::raw("  "), adv_span]));
        lines.push(Line::raw(""));

        let field_defs: &[(usize, &str)] = if self.current_tab == TAB_GENERAL {
            &[
                (NAME_INPUT, "Host Name *"),
                (HOSTNAME_INPUT, "Hostname/IP *"),
                (USER_INPUT, "User"),
                (PORT_INPUT, "Port"),
                (IDENTITY_INPUT, "Identity File"),
                (PROXY_JUMP_INPUT, "ProxyJump"),
                (PROXY_COMMAND_INPUT, "ProxyCommand"),
                (TAGS_INPUT, "Tags (comma-separated)"),
            ]
        } else {
            &[
                (OPTIONS_INPUT, "SSH Options"),
                (REMOTE_COMMAND_INPUT, "Remote Command"),
                (REQUEST_TTY_INPUT, "Request TTY"),
            ]
        };

        let mut focused_line_end: usize = 0;
        for &(idx, label) in field_defs {
            let lstyle = if self.focused == idx {
                focused_label_style()
            } else {
                label_style()
            };
            lines.push(Line::from(Span::styled(label.to_string(), lstyle)));
            lines.push(self.inputs[idx].render_line("> "));
            if idx == TAGS_INPUT && self.focused == TAGS_INPUT {
                lines.push(Line::from(Span::styled(
                    r#"  tip: use "hidden" to hide this host from the list"#,
                    help_style(),
                )));
            }
            if self.focused == idx {
                focused_line_end = lines.len();
            }
            lines.push(Line::raw(""));
        }

        // Split inner area for form content, optional error box, separator, and footer help
        let error_height = if self.error.is_some() { 3 } else { 0 };
        let chunks = Layout::vertical([
            Constraint::Min(4),
            Constraint::Length(error_height),
            Constraint::Length(1),
            Constraint::Length(3),
        ])
        .split(inner);

        let visible_h = chunks[0].height as usize;
        let scroll_y = if focused_line_end > visible_h {
            (focused_line_end - visible_h) as u16
        } else {
            0
        };

        frame.render_widget(
            Paragraph::new(lines)
                .scroll((scroll_y, 0))
                .wrap(Wrap { trim: false }),
            chunks[0],
        );

        if let Some(ref err) = self.error {
            let err_widget = Paragraph::new(Line::from(Span::styled(
                format!("Error: {err}"),
                error_text_style(),
            )))
            .block(rounded_block(ERROR_COLOR))
            .wrap(Wrap { trim: true });
            frame.render_widget(err_widget, chunks[1]);
        }

        let sep = Line::from(Span::styled(
            "─".repeat(chunks[2].width as usize),
            help_style(),
        ));
        frame.render_widget(Paragraph::new(sep), chunks[2]);

        let help_lines = vec![
            Line::from(Span::styled(
                "Tab/Shift+Tab: navigate • Ctrl+J/K: switch tabs",
                help_style(),
            )),
            Line::from(Span::styled(
                "Enter on last field: submit • Ctrl+S: save • Ctrl+C/Esc: cancel",
                help_style(),
            )),
            Line::from(Span::styled(
                "* Required fields",
                Style::default().fg(PRIMARY_COLOR),
            )),
        ];
        frame.render_widget(Paragraph::new(help_lines), chunks[3]);
    }
}
