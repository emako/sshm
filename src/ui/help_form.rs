use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};
use ratatui::Frame;

use crate::ui::styles::{
    centered_rect_fixed, focused_label_style, header_style, help_style, rounded_titled_block,
    PRIMARY_COLOR,
};

pub enum HelpFormAction {
    None,
    Close,
}

#[derive(Debug, Clone, Default)]
pub struct HelpForm;

impl HelpForm {
    pub fn handle_key(&self, key: KeyEvent) -> HelpFormAction {
        match (key.code, key.modifiers) {
            (KeyCode::Esc, _)
            | (KeyCode::Enter, _)
            | (KeyCode::Char('q'), KeyModifiers::NONE)
            | (KeyCode::Char('h'), KeyModifiers::NONE)
            | (KeyCode::Char('c'), KeyModifiers::CONTROL) => HelpFormAction::Close,
            _ => HelpFormAction::None,
        }
    }

    pub fn render(&self, frame: &mut Frame, area: Rect) {
        let popup_width = area.width.min(76).max(56.min(area.width));
        let popup_height = area.height.min(22);
        let popup = centered_rect_fixed(popup_width, popup_height, area);

        frame.render_widget(Clear, popup);

        let block = rounded_titled_block("SSHM - Commands", PRIMARY_COLOR);
        let inner = block.inner(popup);
        frame.render_widget(block, popup);

        let rows = Layout::vertical([
            Constraint::Length(2),
            Constraint::Min(10),
            Constraint::Length(1),
        ])
        .split(inner);

        frame.render_widget(
            Paragraph::new(Line::from(Span::styled("SSHM - Commands", header_style())))
                .alignment(Alignment::Center),
            rows[0],
        );

        let cols = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(rows[1]);

        let kv = |k: &'static str, v: &'static str| {
            Line::from(vec![
                Span::styled(format!(" {k:<5}"), focused_label_style()),
                Span::styled(v, help_style()),
            ])
        };

        let left_lines = vec![
            Line::from(Span::styled(" Navigation & Connection", focused_label_style())),
            Line::raw(""),
            kv("⏎", "connect (also from search)"),
            kv("↑↓", "select (Ctrl+P/N in search)"),
            kv("i/→", "show host information"),
            kv("^C", "copy selected Hostname/IP"),
            kv("s/", "search hosts"),
            kv("Tab", "switch search / table"),
            Line::raw(""),
            Line::from(Span::styled(" Host Management", focused_label_style())),
            Line::raw(""),
            kv("a", "add new host"),
            kv("e", "edit selected host"),
            kv("m", "move host to another config"),
            kv("d", "delete selected host"),
        ];

        let right_lines = vec![
            Line::from(Span::styled(" Advanced Features", focused_label_style())),
            Line::raw(""),
            kv("t", "toggle built-in TUI / system ssh"),
            kv("p", "ping all hosts"),
            kv("H", "toggle hidden hosts"),
            kv("f", "setup port forwarding"),
            kv("n", "sort by name"),
            kv("r", "sort by recent connection"),
            Line::raw(""),
            Line::from(Span::styled(" System", focused_label_style())),
            Line::raw(""),
            kv("U", "Velopack check / apply update"),
            kv("h", "show this help"),
            kv("q/Esc", "clear search / quit"),
        ];

        frame.render_widget(Paragraph::new(left_lines), cols[0]);
        frame.render_widget(Paragraph::new(right_lines), cols[1]);

        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "Press ESC, h, q or Enter to close",
                help_style(),
            )))
            .alignment(Alignment::Center),
            rows[2],
        );
    }
}
