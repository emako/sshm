use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Clear, Paragraph, Row, Table, Wrap};
use ratatui::Frame;

use crate::ui::app::{App, ViewMode};
use crate::ui::sort::SortMode;
use crate::ui::styles::{
    centered_rect_fixed, error_text_style, focused_label_style, header_style, help_style,
    rounded_block, rounded_titled_block, selected_style, ASCII_TITLE, ERROR_COLOR,
    ERROR_SOFT_COLOR, MUTED_COLOR, PRIMARY_COLOR, SECONDARY_COLOR, SUCCESS_COLOR, WARNING_COLOR,
};
use crate::ui::table::calculate_dynamic_column_widths;
use crate::ui::utils::{format_tags_inline, format_time_ago, get_ping_status_indicator};

/// Renders the entire TUI frame. Every bordered container uses `BorderType::Rounded`.
pub fn render(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    let padded = shrink_rect(area, 1, 1);

    // Always render the main list view as the base layer
    render_list_view(frame, app, padded);

    // Overlay active modal/form views
    match app.view_mode {
        ViewMode::List => {
            if app.delete_mode {
                render_delete_confirmation(frame, app, area);
            }
        }
        ViewMode::Add => {
            if let Some(ref form) = app.add_form {
                form.render(frame, area);
            }
        }
        ViewMode::Edit => {
            if let Some(ref form) = app.edit_form {
                form.render(frame, area);
            }
        }
        ViewMode::Move => {
            if let Some(ref form) = app.move_form {
                form.render(frame, area);
            }
        }
        ViewMode::Info => {
            if let Some(ref form) = app.info_form {
                form.render(frame, area);
            }
        }
        ViewMode::PortForward => {
            if let Some(ref form) = app.port_forward_form {
                form.render(frame, area);
            }
        }
        ViewMode::Help => {
            app.help_form.render(frame, area);
        }
        ViewMode::FileSelector => {
            if let Some(ref sel) = app.file_selector {
                sel.render(frame, area);
            }
        }
        ViewMode::Update => {
            render_update_modal(frame, app, area);
        }
    }
}

fn shrink_rect(area: Rect, pad_x: u16, pad_y: u16) -> Rect {
    let x = area.x.saturating_add(pad_x);
    let y = area.y.saturating_add(pad_y);
    let width = area.width.saturating_sub(pad_x * 2);
    let height = area.height.saturating_sub(pad_y * 2);
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn render_list_view(frame: &mut Frame, app: &mut App, area: Rect) {
    let has_update = app
        .update_status
        .as_ref()
        .is_some_and(|u| u.available);
    let has_error = app.error_message.is_some();
    let has_info = app.info_message.is_some();
    let has_hidden_banner = app.show_hidden;

    let mut constraints: Vec<Constraint> = vec![
        Constraint::Length(5), // ASCII title
    ];
    if has_update {
        constraints.push(Constraint::Length(3)); // Rounded update banner
    }
    if has_error {
        constraints.push(Constraint::Length(3)); // Rounded error banner
    }
    if has_info {
        constraints.push(Constraint::Length(3)); // Rounded info banner
    }
    if has_hidden_banner {
        constraints.push(Constraint::Length(1)); // Hidden hosts indicator
    }
    constraints.push(Constraint::Length(3)); // Rounded search bar
    constraints.push(Constraint::Min(5)); // Rounded host table
    constraints.push(Constraint::Length(1)); // Footer help

    let chunks = Layout::vertical(constraints).split(area);
    let mut idx = 0;

    // 1. ASCII Header
    let header = Paragraph::new(ASCII_TITLE)
        .style(header_style())
        .alignment(Alignment::Center);
    frame.render_widget(header, chunks[idx]);
    idx += 1;

    // 2. Velopack Update Notification Banner (rounded)
    if has_update {
        if let Some(ref u) = app.update_status {
            let text = format!(
                "Update available via Velopack: {} → {}  (press U to install)",
                u.current_ver, u.latest_ver
            );
            let banner = Paragraph::new(Line::from(Span::styled(
                text,
                Style::default()
                    .fg(SUCCESS_COLOR)
                    .add_modifier(Modifier::BOLD),
            )))
            .alignment(Alignment::Center)
            .block(rounded_block(SUCCESS_COLOR));
            frame.render_widget(banner, chunks[idx]);
        }
        idx += 1;
    }

    // 3. Error Notification Banner (rounded)
    if has_error {
        if let Some(ref msg) = app.error_message {
            let banner = Paragraph::new(Line::from(Span::styled(
                format!("Error: {msg}"),
                error_text_style(),
            )))
            .alignment(Alignment::Center)
            .block(rounded_block(ERROR_COLOR));
            frame.render_widget(banner, chunks[idx]);
        }
        idx += 1;
    }

    // 3b. Info Notification Banner (rounded)
    if has_info {
        if let Some(ref msg) = app.info_message {
            let banner = Paragraph::new(Line::from(Span::styled(
                msg.clone(),
                Style::default()
                    .fg(SUCCESS_COLOR)
                    .add_modifier(Modifier::BOLD),
            )))
            .alignment(Alignment::Center)
            .block(rounded_block(SUCCESS_COLOR));
            frame.render_widget(banner, chunks[idx]);
        }
        idx += 1;
    }

    // 4. Hidden Hosts Banner
    if has_hidden_banner {
        let hidden_line = Paragraph::new(Line::from(Span::styled(
            "  [showing hidden hosts — press H to hide]",
            Style::default()
                .fg(WARNING_COLOR)
                .add_modifier(Modifier::BOLD),
        )));
        frame.render_widget(hidden_line, chunks[idx]);
        idx += 1;
    }

    // 5. Rounded Search Bar
    let search_border_color = if app.search_mode {
        PRIMARY_COLOR
    } else {
        SECONDARY_COLOR
    };
    let search_prefix = if app.search_mode {
        "Search: "
    } else {
        "Search (S/Tab to focus): "
    };
    let search_widget = Paragraph::new(app.search_input.render_line(search_prefix))
        .block(rounded_block(search_border_color));
    frame.render_widget(search_widget, chunks[idx]);
    idx += 1;

    // 6. Rounded Host Table
    let table_border_color = if app.search_mode {
        SECONDARY_COLOR
    } else {
        PRIMARY_COLOR
    };

    let (name_w, host_w, tags_w, login_w) = calculate_dynamic_column_widths(
        &app.filtered_hosts,
        app.history_manager.as_ref(),
        chunks[idx].width,
    );

    let name_title = match app.sort_mode {
        SortMode::ByName => "Name ↓",
        SortMode::ByLastUsed => "Name",
    };
    let last_login_title = match app.sort_mode {
        SortMode::ByLastUsed => "Last Login ↓",
        SortMode::ByName => "Last Login",
    };

    let header_row = Row::new(vec![
        Cell::from(name_title),
        Cell::from("Hostname"),
        Cell::from("Tags"),
        Cell::from(last_login_title),
    ])
    .style(
        Style::default()
            .fg(table_border_color)
            .add_modifier(Modifier::BOLD),
    )
    .bottom_margin(1);

    let rows: Vec<Row> = app
        .filtered_hosts
        .iter()
        .map(|host| {
            let status_icon = get_ping_status_indicator(Some(&app.ping_manager), &host.name);
            let tags_str = format_tags_inline(&host.tags);
            let last_login = app
                .history_manager
                .as_ref()
                .and_then(|hm| hm.get_last_connection_time(&host.name))
                .map(format_time_ago)
                .unwrap_or_default();

            Row::new(vec![
                Cell::from(format!("{status_icon} {}", host.name)),
                Cell::from(host.hostname.clone()),
                Cell::from(tags_str),
                Cell::from(last_login),
            ])
        })
        .collect();

    let client_mode = if app.app_config.is_use_builtin_tui() {
        "Built-in TUI"
    } else {
        "System ssh"
    };
    let table_title = format!("Hosts • {client_mode} (t: switch)");

    let table = Table::new(
        rows,
        [
            Constraint::Length(name_w),
            Constraint::Length(host_w),
            Constraint::Length(tags_w),
            Constraint::Length(login_w),
        ],
    )
    .header(header_row)
    .block(rounded_titled_block(table_title, table_border_color))
    .row_highlight_style(selected_style())
    .column_spacing(1);

    frame.render_stateful_widget(table, chunks[idx], &mut app.table_state);
    idx += 1;

    // 7. Footer Help Line
    let help_text = if app.search_mode {
        " ↑/↓: select • Enter: connect • e: edit • Ctrl+C: copy IP • Tab: table • Esc: clear/quit"
    } else if has_update {
        " ↑/↓ • Enter: connect • e: edit • Ctrl+C: copy IP • S/Tab • U: update • h: help • q: quit"
    } else {
        " ↑/↓: navigate • Enter: connect • e: edit • Ctrl+C: copy IP • S/Tab: search • h: help • q: quit"
    };
    frame.render_widget(Paragraph::new(help_text).style(help_style()), chunks[idx]);
}

fn render_delete_confirmation(frame: &mut Frame, app: &App, area: Rect) {
    let host_name = app
        .delete_host
        .as_ref()
        .map(|h| h.name.as_str())
        .unwrap_or("");

    let lines = vec![
        Line::from(Span::styled("DELETE SSH HOST", error_text_style())),
        Line::raw(""),
        Line::raw(format!("Are you sure you want to delete host '{host_name}'?")),
        Line::raw(""),
        Line::from(Span::styled(
            "This action cannot be undone.",
            Style::default().fg(ERROR_SOFT_COLOR),
        )),
        Line::raw(""),
        Line::from(Span::styled(
            "Enter: confirm • Esc: cancel",
            Style::default().fg(MUTED_COLOR),
        )),
    ];

    let max_width = lines
        .iter()
        .map(|l| l.width() as u16)
        .max()
        .unwrap_or(40)
        .max(44);
    let popup_width = (max_width + 6).min(area.width);
    let popup_height = (lines.len() as u16 + 4).min(area.height);
    let popup = centered_rect_fixed(popup_width, popup_height, area);

    frame.render_widget(Clear, popup);
    let widget = Paragraph::new(lines)
        .alignment(Alignment::Center)
        .block(rounded_block(ERROR_COLOR));
    frame.render_widget(widget, popup);
}

fn render_update_modal(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines: Vec<Line<'static>> = Vec::new();
    lines.push(Line::raw(""));

    if let Some(ref status) = app.update_status {
        if status.available {
            lines.push(Line::from(Span::styled(
                format!(
                    "New release ready: {} → {}",
                    status.current_ver, status.latest_ver
                ),
                Style::default()
                    .fg(SUCCESS_COLOR)
                    .add_modifier(Modifier::BOLD),
            )));
            lines.push(Line::from(vec![
                Span::styled("Feed: ", focused_label_style()),
                Span::raw(status.source_url.clone()),
            ]));
            if !status.release_notes.trim().is_empty() {
                lines.push(Line::raw(""));
                for note_line in status.release_notes.lines().take(6) {
                    lines.push(Line::raw(note_line.to_string()));
                }
            }
            lines.push(Line::raw(""));
            lines.push(Line::from(Span::styled(
                "Enter: download & apply via Velopack • r: re-check • Esc: close",
                help_style(),
            )));
        } else {
            lines.push(Line::raw(format!(
                "Current version {} is up to date.",
                status.current_ver
            )));
            lines.push(Line::raw(""));
            lines.push(Line::from(Span::styled(
                "r: re-check • Esc: close",
                help_style(),
            )));
        }
    } else if let Some(ref notice) = app.update_notice {
        lines.push(Line::raw(notice.clone()));
        lines.push(Line::raw(""));
        lines.push(Line::from(Span::styled(
            "r: retry check • Esc: close",
            help_style(),
        )));
    } else {
        lines.push(Line::raw("Checking for updates via Velopack..."));
        lines.push(Line::raw(""));
        lines.push(Line::from(Span::styled("Esc: close", help_style())));
    }

    let popup_width = area.width.min(72).max(48.min(area.width));
    let popup_height = (lines.len() as u16 + 4).min(area.height);
    let popup = centered_rect_fixed(popup_width, popup_height, area);

    frame.render_widget(Clear, popup);
    let widget = Paragraph::new(lines)
        .alignment(Alignment::Center)
        .block(rounded_titled_block("Velopack Updater", SUCCESS_COLOR))
        .wrap(Wrap { trim: true });
    frame.render_widget(widget, popup);
}
