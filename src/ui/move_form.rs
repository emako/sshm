use std::path::Path;

use anyhow::{anyhow, Result};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::Frame;

use crate::config::{get_config_files_excluding_current, move_host_to_file_from_base};
use crate::ui::file_selector::{FileSelector, FileSelectorAction};

pub enum MoveFormAction {
    None,
    Moved(String),
    Failed(String),
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct MoveForm {
    selector: FileSelector,
    host_name: String,
    base_config_file: Option<String>,
}

impl MoveForm {
    pub fn new(host_name: &str, base_config_file: Option<&str>) -> Result<Self> {
        let files = get_config_files_excluding_current(
            host_name,
            base_config_file.map(Path::new),
        )?;

        if files.is_empty() {
            return Err(anyhow!(
                "no includes found in SSH config file - move operation requires multiple config files"
            ));
        }

        let selector = FileSelector::from_files(
            format!("Select destination config file for host '{host_name}':"),
            files,
        );

        Ok(Self {
            selector,
            host_name: host_name.to_string(),
            base_config_file: base_config_file.map(|s| s.to_string()),
        })
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> MoveFormAction {
        if matches!(
            (key.code, key.modifiers),
            (KeyCode::Char('q'), KeyModifiers::NONE)
        ) {
            return MoveFormAction::Cancelled;
        }

        match self.selector.handle_key(key) {
            FileSelectorAction::Cancelled => MoveFormAction::Cancelled,
            FileSelectorAction::Selected(target) => {
                match move_host_to_file_from_base(
                    &self.host_name,
                    Path::new(&target),
                    self.base_config_file.as_deref().map(Path::new),
                ) {
                    Ok(()) => MoveFormAction::Moved(target),
                    Err(err) => MoveFormAction::Failed(err.to_string()),
                }
            }
            FileSelectorAction::None => MoveFormAction::None,
        }
    }

    pub fn render(&self, frame: &mut Frame, area: Rect) {
        self.selector.render(frame, area);
    }
}
