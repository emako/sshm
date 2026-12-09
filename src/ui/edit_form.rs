use std::path::Path;

use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Wrap};
use ratatui::Frame;

use crate::config::{
    format_ssh_options_for_command, get_ssh_host, get_ssh_host_from_file,
    is_part_of_multi_host_declaration, parse_ssh_options_from_command, update_multi_host_block,
    update_ssh_host, update_ssh_host_in_file, SSHHost,
};
use crate::ui::styles::{
    centered_rect_fixed, error_text_style, focused_label_style, form_title_style, help_style,
    label_style, rounded_block, rounded_titled_block, ERROR_COLOR, PRIMARY_COLOR,
};
use crate::ui::text_input::TextInput;
use crate::ui::utils::format_config_file;
use crate::validation::validate_host;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FocusArea {
    Hosts,
    Properties,
}

const PROP_HOSTNAME: usize = 0;
const PROP_USER: usize = 1;
const PROP_PORT: usize = 2;
const PROP_IDENTITY: usize = 3;
const PROP_PROXY_JUMP: usize = 4;
const PROP_PROXY_COMMAND: usize = 5;
const PROP_OPTIONS: usize = 6;
const PROP_TAGS: usize = 7;
const PROP_REMOTE_COMMAND: usize = 8;
const PROP_REQUEST_TTY: usize = 9;

pub enum EditFormAction {
    None,
    Submitted(String),
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct EditForm {
    host_inputs: Vec<TextInput>,
    inputs: Vec<TextInput>,
    focus_area: FocusArea,
    focused: usize,
    current_tab: usize, // 0 = General, 1 = Advanced
    pub error: Option<String>,
    original_name: String,
    original_hosts: Vec<String>,
    host: SSHHost,
    actual_config_file: String,
}

impl EditForm {
    pub fn new(host_name: &str, config_file: Option<&str>) -> Result<Self> {
        let host = match config_file {
            Some(path) if !path.is_empty() => get_ssh_host_from_file(host_name, Path::new(path))?,
            _ => get_ssh_host(host_name)?,
        };

        let actual_config_file = if !host.source_file.is_empty() {
            host.source_file.clone()
        } else {
            config_file.unwrap_or_default().to_string()
        };

        let (is_multi, detected_names) = if !actual_config_file.is_empty() {
            is_part_of_multi_host_declaration(host_name, Path::new(&actual_config_file))
                .unwrap_or((false, vec![host_name.to_string()]))
        } else {
            (false, vec![host_name.to_string()])
        };

        let host_names = if is_multi && !detected_names.is_empty() {
            detected_names
        } else {
            vec![host_name.to_string()]
        };

        let mut host_inputs: Vec<TextInput> = host_names
            .iter()
            .map(|n| {
                TextInput::new()
                    .with_placeholder("host-name")
                    .with_char_limit(50)
                    .with_value(n)
            })
            .collect();
        if let Some(first) = host_inputs.first_mut() {
            first.focus();
        }

        let formatted_options = if host.options.is_empty() {
            String::new()
        } else {
            format_ssh_options_for_command(&host.options)
        };

        let inputs = vec![
            TextInput::new()
                .with_placeholder("192.168.1.100 or example.com")
                .with_char_limit(100)
                .with_value(&host.hostname),
            TextInput::new()
                .with_placeholder("root")
                .with_char_limit(50)
                .with_value(&host.user),
            TextInput::new()
                .with_placeholder("22")
                .with_char_limit(5)
                .with_value(&host.port),
            TextInput::new()
                .with_placeholder("~/.ssh/id_rsa")
                .with_char_limit(200)
                .with_value(&host.identity),
            TextInput::new()
                .with_placeholder("jump-server")
                .with_char_limit(200)
                .with_value(&host.proxy_jump),
            TextInput::new()
                .with_placeholder("ssh -W %h:%p Jumphost")
                .with_char_limit(200)
                .with_value(&host.proxy_command),
            TextInput::new()
                .with_placeholder("-o StrictHostKeyChecking=no")
                .with_char_limit(500)
                .with_value(formatted_options),
            TextInput::new()
                .with_placeholder("production, web, database")
                .with_char_limit(200)
                .with_value(host.tags.join(", ")),
            TextInput::new()
                .with_placeholder("ls -la, htop, bash")
                .with_char_limit(300)
                .with_value(&host.remote_command),
            TextInput::new()
                .with_placeholder("yes, no, force, auto")
                .with_char_limit(10)
                .with_value(&host.request_tty),
        ];

        Ok(Self {
            host_inputs,
            inputs,
            focus_area: FocusArea::Hosts,
            focused: 0,
            current_tab: 0,
            error: None,
            original_name: host_name.to_string(),
            original_hosts: host_names,
            host,
            actual_config_file,
        })
    }

    fn properties_for_tab(&self, tab: usize) -> &'static [usize] {
        match tab {
            1 => &[PROP_OPTIONS, PROP_REMOTE_COMMAND, PROP_REQUEST_TTY],
            _ => &[
                PROP_HOSTNAME,
                PROP_USER,
                PROP_PORT,
                PROP_IDENTITY,
                PROP_PROXY_JUMP,
                PROP_PROXY_COMMAND,
                PROP_TAGS,
            ],
        }
    }

    fn update_focus(&mut self) {
        for input in &mut self.host_inputs {
            input.blur();
        }
        for input in &mut self.inputs {
            input.blur();
        }
        match self.focus_area {
            FocusArea::Hosts => {
                if let Some(inp) = self.host_inputs.get_mut(self.focused) {
                    inp.focus();
                }
            }
            FocusArea::Properties => {
                if let Some(inp) = self.inputs.get_mut(self.focused) {
                    inp.focus();
                }
            }
        }
    }

    fn add_host_input(&mut self) {
        self.host_inputs.push(
            TextInput::new()
                .with_placeholder("host-name")
                .with_char_limit(50),
        );
        self.focus_area = FocusArea::Hosts;
        self.focused = self.host_inputs.len() - 1;
        self.update_focus();
    }

    fn delete_host_input(&mut self) {
        if self.focus_area != FocusArea::Hosts || self.host_inputs.len() <= 1 {
            return;
        }
        self.host_inputs.remove(self.focused);
        if self.focused >= self.host_inputs.len() {
            self.focused = self.host_inputs.len() - 1;
        }
        self.update_focus();
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> EditFormAction {
        match (key.code, key.modifiers) {
            (KeyCode::Esc, _) | (KeyCode::Char('c'), KeyModifiers::CONTROL) => {
                self.error = None;
                return EditFormAction::Cancelled;
            }
            (KeyCode::Char('s'), KeyModifiers::CONTROL) => {
                return self.submit();
            }
            (KeyCode::Char('j'), KeyModifiers::CONTROL)
            | (KeyCode::Char('k'), KeyModifiers::CONTROL) => {
                self.current_tab = (self.current_tab + 1) % 2;
                if self.focus_area == FocusArea::Properties {
                    self.focused = self.properties_for_tab(self.current_tab)[0];
                }
                self.update_focus();
                return EditFormAction::None;
            }
            (KeyCode::Char('a'), KeyModifiers::CONTROL) => {
                self.add_host_input();
                return EditFormAction::None;
            }
            (KeyCode::Char('d'), KeyModifiers::CONTROL) => {
                self.delete_host_input();
                return EditFormAction::None;
            }
            (KeyCode::Tab, _) | (KeyCode::Down, _) => {
                self.navigate(true, false);
                return EditFormAction::None;
            }
            (KeyCode::BackTab, _) | (KeyCode::Up, _) => {
                self.navigate(false, false);
                return EditFormAction::None;
            }
            (KeyCode::Enter, _) => {
                if self.navigate(true, true) {
                    return self.submit();
                }
                return EditFormAction::None;
            }
            _ => {}
        }

        match self.focus_area {
            FocusArea::Hosts => {
                if let Some(inp) = self.host_inputs.get_mut(self.focused) {
                    inp.handle_key(key);
                }
            }
            FocusArea::Properties => {
                if let Some(inp) = self.inputs.get_mut(self.focused) {
                    inp.handle_key(key);
                }
            }
        }
        EditFormAction::None
    }

    fn navigate(&mut self, forward: bool, is_enter: bool) -> bool {
        match self.focus_area {
            FocusArea::Hosts => {
                if forward {
                    if self.focused + 1 >= self.host_inputs.len() {
                        self.focus_area = FocusArea::Properties;
                        self.focused = self.properties_for_tab(self.current_tab)[0];
                    } else {
                        self.focused += 1;
                    }
                } else if self.focused == 0 {
                    self.focused = self.host_inputs.len() - 1;
                } else {
                    self.focused -= 1;
                }
            }
            FocusArea::Properties => {
                let props = self.properties_for_tab(self.current_tab);
                let pos = props.iter().position(|&p| p == self.focused).unwrap_or(0);

                if is_enter && self.current_tab == 1 && pos == props.len() - 1 {
                    return true;
                }

                if forward {
                    if pos + 1 >= props.len() {
                        if self.current_tab == 0 {
                            self.current_tab = 1;
                            self.focused = self.properties_for_tab(1)[0];
                        } else {
                            self.focus_area = FocusArea::Hosts;
                            self.focused = 0;
                        }
                    } else {
                        self.focused = props[pos + 1];
                    }
                } else if pos == 0 {
                    if self.current_tab == 1 {
                        self.current_tab = 0;
                        let gen = self.properties_for_tab(0);
                        self.focused = gen[gen.len() - 1];
                    } else {
                        self.focus_area = FocusArea::Hosts;
                        self.focused = self.host_inputs.len() - 1;
                    }
                } else {
                    self.focused = props[pos - 1];
                }
            }
        }
        self.update_focus();
        false
    }

    pub fn submit(&mut self) -> EditFormAction {
        let host_names: Vec<String> = self
            .host_inputs
            .iter()
            .map(|inp| inp.value().trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        if host_names.is_empty() {
            self.error = Some("at least one host name is required".to_string());
            return EditFormAction::None;
        }

        let hostname = self.inputs[PROP_HOSTNAME].value().trim().to_string();
        let user = self.inputs[PROP_USER].value().trim().to_string();
        let mut port = self.inputs[PROP_PORT].value().trim().to_string();
        let identity = self.inputs[PROP_IDENTITY].value().trim().to_string();
        let proxy_jump = self.inputs[PROP_PROXY_JUMP].value().trim().to_string();
        let proxy_command = self.inputs[PROP_PROXY_COMMAND].value().trim().to_string();
        let options = parse_ssh_options_from_command(self.inputs[PROP_OPTIONS].value().trim());
        let remote_command = self.inputs[PROP_REMOTE_COMMAND].value().trim().to_string();
        let request_tty = self.inputs[PROP_REQUEST_TTY].value().trim().to_string();

        if port.is_empty() {
            port = "22".to_string();
        }
        if hostname.is_empty() {
            self.error = Some("hostname is required".to_string());
            return EditFormAction::None;
        }

        for name in &host_names {
            if let Err(err) = validate_host(name, &hostname, &port, &identity) {
                self.error = Some(err.to_string());
                return EditFormAction::None;
            }
        }

        let tags: Vec<String> = self.inputs[PROP_TAGS]
            .value()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        let mut common_host = SSHHost {
            name: host_names[0].clone(),
            hostname,
            user,
            port,
            identity,
            extra_identities: self.host.extra_identities.clone(),
            proxy_jump,
            proxy_command,
            options,
            remote_command,
            request_tty,
            tags,
            ..Default::default()
        };

        let res = if host_names.len() == 1 && self.original_hosts.len() == 1 {
            common_host.name = host_names[0].clone();
            if !self.actual_config_file.is_empty() {
                update_ssh_host_in_file(
                    &self.original_name,
                    &common_host,
                    Path::new(&self.actual_config_file),
                )
            } else {
                update_ssh_host(&self.original_name, &common_host)
            }
        } else {
            update_multi_host_block(
                &self.original_hosts,
                &host_names,
                &common_host,
                Path::new(&self.actual_config_file),
            )
        };

        match res {
            Ok(()) => {
                self.error = None;
                EditFormAction::Submitted(host_names[0].clone())
            }
            Err(err) => {
                self.error = Some(err.to_string());
                EditFormAction::None
            }
        }
    }

    pub fn render(&self, frame: &mut Frame, area: Rect) {
        let popup_width = area.width.min(86).max(52.min(area.width));
        let popup_height = area.height.min(38);
        let popup = centered_rect_fixed(popup_width, popup_height, area);

        frame.render_widget(Clear, popup);

        let block = rounded_titled_block("Edit SSH Host", PRIMARY_COLOR);
        let inner = block.inner(popup);
        frame.render_widget(block, popup);

        let mut lines: Vec<Line<'static>> = Vec::new();

        if !self.host.source_file.is_empty() {
            lines.push(Line::from(vec![
                Span::styled("Config file: ", label_style()),
                Span::styled(
                    format_config_file(&self.host.source_file),
                    focused_label_style(),
                ),
            ]));
            lines.push(Line::raw(""));
        }

        let mut focused_line_end: usize = 0;

        // Host Names section
        lines.push(Line::from(Span::styled(" Host Names ", form_title_style())));
        for (i, inp) in self.host_inputs.iter().enumerate() {
            let is_focused = self.focus_area == FocusArea::Hosts && self.focused == i;
            let lstyle = if is_focused {
                focused_label_style()
            } else {
                label_style()
            };
            lines.push(Line::from(Span::styled(
                format!("Host Name {} *", i + 1),
                lstyle,
            )));
            lines.push(inp.render_line("> "));
            if is_focused {
                focused_line_end = lines.len();
            }
        }
        lines.push(Line::raw(""));

        // Properties section + Tabs
        let (gen_span, adv_span) = if self.current_tab == 0 {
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
        lines.push(Line::from(vec![
            Span::styled(" Common Properties ", form_title_style()),
            Span::raw("   "),
            gen_span,
            Span::raw("  "),
            adv_span,
        ]));
        lines.push(Line::raw(""));

        let field_defs: &[(usize, &str)] = if self.current_tab == 0 {
            &[
                (PROP_HOSTNAME, "Hostname/IP *"),
                (PROP_USER, "User"),
                (PROP_PORT, "Port"),
                (PROP_IDENTITY, "Identity File"),
                (PROP_PROXY_JUMP, "Proxy Jump"),
                (PROP_PROXY_COMMAND, "Proxy Command"),
                (PROP_TAGS, "Tags (comma-separated)"),
            ]
        } else {
            &[
                (PROP_OPTIONS, "SSH Options"),
                (PROP_REMOTE_COMMAND, "Remote Command"),
                (PROP_REQUEST_TTY, "Request TTY"),
            ]
        };

        for &(idx, label) in field_defs {
            let is_focused = self.focus_area == FocusArea::Properties && self.focused == idx;
            let lstyle = if is_focused {
                focused_label_style()
            } else {
                label_style()
            };
            lines.push(Line::from(Span::styled(label.to_string(), lstyle)));
            lines.push(self.inputs[idx].render_line("> "));
            if idx == PROP_IDENTITY {
                for extra in &self.host.extra_identities {
                    lines.push(Line::from(Span::styled(
                        format!("  also: {extra} (read-only, kept on save)"),
                        help_style(),
                    )));
                }
            }
            if idx == PROP_TAGS && is_focused {
                lines.push(Line::from(Span::styled(
                    r#"  tip: use "hidden" to hide this host from the list"#,
                    help_style(),
                )));
            }
            if is_focused {
                focused_line_end = lines.len();
            }
        }

        let error_height = if self.error.is_some() { 3 } else { 0 };
        let chunks = Layout::vertical([
            Constraint::Min(4),
            Constraint::Length(error_height),
            Constraint::Length(1),
            Constraint::Length(2),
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

        let nav_help = if self.host_inputs.len() > 1 {
            "Tab/↑↓/Enter: navigate • Ctrl+J/K: tabs • Ctrl+A: add host • Ctrl+D: delete host"
        } else {
            "Tab/↑↓/Enter: navigate • Ctrl+J/K: switch tabs • Ctrl+A: add host"
        };
        let help_lines = vec![
            Line::from(Span::styled(nav_help, help_style())),
            Line::from(Span::styled(
                "Ctrl+S: save • Ctrl+C/Esc: cancel • * Required fields",
                help_style(),
            )),
        ];
        frame.render_widget(Paragraph::new(help_lines), chunks[3]);
    }
}
