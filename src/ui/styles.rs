use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, BorderType, Borders};

/// Official SSHM primary color (`#00ADD8`).
pub const PRIMARY_COLOR: Color = Color::Rgb(0, 173, 216);
/// Secondary / muted gray (`ANSI 240`).
pub const SECONDARY_COLOR: Color = Color::Indexed(240);
/// Dimmed gray (`ANSI 243`).
pub const MUTED_COLOR: Color = Color::Indexed(243);
/// Error red (`ANSI 196` / bright red).
pub const ERROR_COLOR: Color = Color::Indexed(196);
/// Soft warning red (`ANSI 203`).
pub const ERROR_SOFT_COLOR: Color = Color::Indexed(203);
/// Success / update green (`ANSI 10`).
pub const SUCCESS_COLOR: Color = Color::Indexed(10);
/// Bright info blue (`ANSI 39`).
pub const INFO_COLOR: Color = Color::Indexed(39);
/// Action highlight green (`ANSI 120`).
pub const ACTION_COLOR: Color = Color::Indexed(120);
/// Warning yellow (`ANSI 11`).
pub const WARNING_COLOR: Color = Color::Indexed(11);
/// Selected row foreground (`ANSI 229`).
pub const SELECTED_FG: Color = Color::Indexed(229);

/// Application ASCII banner (1:1 with upstream SSHM).
pub const ASCII_TITLE: &str = "\
 _____ _____ __ __ _____\n\
|   __|   __|  |  |     |\n\
|__   |__   |     | | | |\n\
|_____|_____|__|__|_|_|_|";

/// Creates a rounded-corner `Block` (`╭╮╰╯`). All bordered widgets in the TUI
/// MUST use rounded corners rather than sharp right-angle borders.
pub fn rounded_block<'a>(border_color: Color) -> Block<'a> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
}

/// Creates a titled rounded-corner `Block`.
pub fn rounded_titled_block<'a>(title: impl Into<String>, border_color: Color) -> Block<'a> {
    rounded_block(border_color).title(format!(" {} ", title.into()))
}

/// Style for the primary ASCII header.
pub fn header_style() -> Style {
    Style::default()
        .fg(PRIMARY_COLOR)
        .add_modifier(Modifier::BOLD)
}

/// Style for selected rows in tables and selectors.
pub fn selected_style() -> Style {
    Style::default().fg(SELECTED_FG).bg(PRIMARY_COLOR)
}

/// Style for form section titles (badge style).
pub fn form_title_style() -> Style {
    Style::default()
        .fg(Color::Rgb(255, 253, 245))
        .bg(PRIMARY_COLOR)
        .add_modifier(Modifier::BOLD)
}

/// Style for focused form labels.
pub fn focused_label_style() -> Style {
    Style::default()
        .fg(PRIMARY_COLOR)
        .add_modifier(Modifier::BOLD)
}

/// Style for unfocused form labels.
pub fn label_style() -> Style {
    Style::default().fg(SECONDARY_COLOR)
}

/// Style for help/footer hints.
pub fn help_style() -> Style {
    Style::default().fg(SECONDARY_COLOR)
}

/// Style for error text.
pub fn error_text_style() -> Style {
    Style::default()
        .fg(ERROR_COLOR)
        .add_modifier(Modifier::BOLD)
}

/// Computes a centered rectangle of exact `width x height` clamped to `area`.
pub fn centered_rect_fixed(width: u16, height: u16, area: Rect) -> Rect {
    let w = width.min(area.width);
    let h = height.min(area.height);
    let [vertical] = Layout::vertical([Constraint::Length(h)])
        .flex(Flex::Center)
        .areas(area);
    let [centered] = Layout::horizontal([Constraint::Length(w)])
        .flex(Flex::Center)
        .areas(vertical);
    centered
}
