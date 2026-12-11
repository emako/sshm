use std::path::Path;

use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Wrap};
use ratatui::Frame;

use crate::config::{get_ssh_host, get_ssh_host_from_file, SSHHost};
use crate::ui::styles::{
    centered_rect_fixed, form_title_style, rounded_block, ACTION_COLOR, INFO_COLOR, MUTED_COLOR,
};
use crate::ui::utils::format_config_file;

pub enum InfoFormAction {
    None,
    Edit(String),
    Close,
}

#[derive(Debug, Clone)]
pub struct InfoForm {
    pub host: SSHHost,
    pub host_name: String,
}

impl InfoForm {
    pub fn new(host_name: &str, config_file: Option<&str>) -> Result<Self> {
        let host = match config_file {
            Some(path) if !path.is_empty() => get_ssh_host_from_file(host_name, Path::new(path))?,
            _ => get_ssh_host(host_name)?,
        };
        Ok(Self {
            host,
            host_name: host_name.to_string(),
        })
    }

    pub fn handle_key(&self, key: KeyEvent) -> InfoFormAction {
        match (key.code, key.modifiers) {
            (KeyCode::Esc, _)
            | (KeyCode::Left, _)
            | (KeyCode::Char('q'), KeyModifiers::NONE)
            | (KeyCode::Char('c'), KeyModifiers::CONTROL) => InfoFormAction::Close,
            (KeyCode::Enter, _) | (KeyCode::Char('e'), KeyModifiers::NONE) => {
                InfoFormAction::Edit(self.host_name.clone())
            }
            _ => InfoFormAction::None,
        }
    }

    pub fn render(&self, frame: &mut Frame, area: Rect) {
        let mut lines: Vec<Line<'static>> = Vec::new();
        lines.push(Line::from(Span::styled(
            format!(" SSH Host Information: {} ", self.host.name),
            form_title_style(),
        )));
        lines.push(Line::raw(""));

        let identities = if self.host.extra_identities.is_empty() {
            format_optional(&self.host.identity)
        } else {
            let mut all = vec![format_optional(&self.host.identity)];
            all.extend(self.host.extra_identities.iter().cloned());
            all.join("\n")
        };

        let tags = if self.host.tags.is_empty() {
            "Not set".to_string()
        } else {
            self.host.tags.join(", ")
        };

        let mut sections: Vec<(&str, String)> = vec![
            ("Host Name", self.host.name.clone()),
            ("Config File", format_config_file(&self.host.source_file)),
            ("Hostname/IP", format_optional(&self.host.hostname)),
            ("User", format_optional(&self.host.user)),
            ("Port", format_optional(&self.host.port)),
            ("Identity File", identities),
            ("ProxyJump", format_optional(&self.host.proxy_jump)),
            ("ProxyCommand", format_optional(&self.host.proxy_command)),
            ("SSH Options", format_optional(&self.host.options)),
            ("Tags", tags),
        ];

        if !self.host.remote_command.is_empty() {
            sections.push(("Remote Command", self.host.remote_command.clone()));
        }
        if !self.host.request_tty.is_empty() {
            sections.push(("Request TTY", self.host.request_tty.clone()));
        }

        let label_style = Style::default()
            .fg(INFO_COLOR)
            .add_modifier(Modifier::BOLD);

        for (label, value) in sections {
            let is_muted = value == "Not set" || (label == "Port" && value == "22");
            let val_style = if is_muted {
                Style::default().fg(MUTED_COLOR)
            } else {
                Style::default().fg(Color::Indexed(255))
            };

            for (idx, val_line) in value.split('\n').enumerate() {
                let prefix = if idx == 0 {
                    format!("{:>15}: ", label)
                } else {
                    format!("{:>15}  ", "")
                };
                lines.push(Line::from(vec![
                    Span::styled(prefix, label_style),
                    Span::styled(val_line.to_string(), val_style),
                ]));
            }
        }

        lines.push(Line::raw(""));
        let help_style = Style::default()
            .fg(MUTED_COLOR)
            .add_modifier(Modifier::ITALIC);
        let action_style = Style::default()
            .fg(ACTION_COLOR)
            .add_modifier(Modifier::BOLD);

        lines.push(Line::from(Span::styled("Actions:", help_style)));
        lines.push(Line::from(vec![
            Span::raw("  "),
            Span::styled("e/Enter", action_style),
            Span::styled(" - Switch to edit mode", help_style),
        ]));
        lines.push(Line::from(vec![
            Span::raw("  "),
            Span::styled("q/Esc/←", action_style),
            Span::styled(" - Return to host list", help_style),
        ]));

        let content_height = (lines.len() as u16 + 4).min(area.height);
        let popup_width = area.width.min(72).max(48.min(area.width));
        let popup = centered_rect_fixed(popup_width, content_height, area);

        frame.render_widget(Clear, popup);
        let widget = Paragraph::new(lines)
            .block(rounded_block(INFO_COLOR))
            .wrap(Wrap { trim: false });
        frame.render_widget(widget, popup);
    }
}

fn format_optional(v: &str) -> String {
    if v.is_empty() {
        "Not set".to_string()
    } else {
        v.to_string()
    }
}
