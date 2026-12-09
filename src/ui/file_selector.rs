use std::path::{Path, PathBuf};

use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Wrap};
use ratatui::Frame;

use crate::config::{
    get_all_config_files, get_all_config_files_from_base, get_default_ssh_config_path,
    get_ssh_directory,
};
use crate::ui::styles::{
    centered_rect_fixed, error_text_style, help_style, rounded_titled_block, selected_style,
    PRIMARY_COLOR,
};

pub enum FileSelectorAction {
    None,
    Selected(String),
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct FileSelector {
    pub files: Vec<String>,
    pub display_names: Vec<String>,
    pub selected: usize,
    pub title: String,
}

impl FileSelector {
    pub fn from_base(title: impl Into<String>, base_config_file: Option<&str>) -> Result<Self> {
        let files = match base_config_file {
            Some(base) if !base.is_empty() => {
                get_all_config_files_from_base(Some(Path::new(base)))?
            }
            _ => get_all_config_files()?,
        };
        Ok(Self::from_files(title, files))
    }

    pub fn from_files(title: impl Into<String>, files: Vec<PathBuf>) -> Self {
        let ssh_dir = get_ssh_directory().ok();
        let main_config = get_default_ssh_config_path().ok();

        let mut raw_paths = Vec::with_capacity(files.len());
        let mut display_names = Vec::with_capacity(files.len());

        for file in files {
            let file_str = file.to_string_lossy().into_owned();
            let display = if main_config.as_ref().is_some_and(|m| m == &file) {
                "Main SSH Config (~/.ssh/config)".to_string()
            } else if let Some(ref ssh) = ssh_dir {
                if let Ok(rel) = file.strip_prefix(ssh) {
                    format!("~/.ssh/{}", rel.display())
                } else {
                    file_str.clone()
                }
            } else {
                file_str.clone()
            };
            raw_paths.push(file_str);
            display_names.push(display);
        }

        Self {
            files: raw_paths,
            display_names,
            selected: 0,
            title: title.into(),
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> FileSelectorAction {
        match (key.code, key.modifiers) {
            (KeyCode::Esc, _) | (KeyCode::Char('c'), KeyModifiers::CONTROL) => {
                FileSelectorAction::Cancelled
            }
            (KeyCode::Enter, _) => {
                let chosen = self
                    .files
                    .get(self.selected)
                    .cloned()
                    .unwrap_or_default();
                FileSelectorAction::Selected(chosen)
            }
            (KeyCode::Up, _) | (KeyCode::Char('k'), KeyModifiers::NONE) => {
                self.selected = self.selected.saturating_sub(1);
                FileSelectorAction::None
            }
            (KeyCode::Down, _) | (KeyCode::Char('j'), KeyModifiers::NONE) => {
                if self.selected + 1 < self.files.len() {
                    self.selected += 1;
                }
                FileSelectorAction::None
            }
            _ => FileSelectorAction::None,
        }
    }

    pub fn render(&self, frame: &mut Frame, area: Rect) {
        let mut lines: Vec<Line<'static>> = Vec::new();
        lines.push(Line::raw(""));

        if self.files.is_empty() {
            lines.push(Line::from(Span::styled(
                "No SSH config files found.",
                error_text_style(),
            )));
            lines.push(Line::raw(""));
            lines.push(Line::from(Span::styled("Esc: cancel", help_style())));
        } else {
            for (i, display) in self.display_names.iter().enumerate() {
                if i == self.selected {
                    lines.push(Line::from(Span::styled(
                        format!("▶ {display}"),
                        selected_style(),
                    )));
                } else {
                    lines.push(Line::raw(format!("  {display}")));
                }
            }
            lines.push(Line::raw(""));
            lines.push(Line::from(Span::styled(
                "↑/↓: navigate • Enter: select • Esc: cancel",
                help_style(),
            )));
        }

        let popup_width = area.width.min(72).max(46.min(area.width));
        let popup_height = (lines.len() as u16 + 3).min(area.height);
        let popup = centered_rect_fixed(popup_width, popup_height, area);

        frame.render_widget(Clear, popup);
        let widget = Paragraph::new(lines)
            .block(rounded_titled_block(&self.title, PRIMARY_COLOR))
            .wrap(Wrap { trim: false });
        frame.render_widget(widget, popup);
    }
}
