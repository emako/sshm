use unicode_width::UnicodeWidthStr;

use crate::config::SSHHost;
use crate::history::HistoryManager;
use crate::ui::utils::{format_tags_inline, format_time_ago};

/// Calculates optimal `(name, hostname, tags, last_login)` column widths for the host table.
pub fn calculate_dynamic_column_widths(
    hosts: &[SSHHost],
    history_manager: Option<&HistoryManager>,
    terminal_width: u16,
) -> (u16, u16, u16, u16) {
    let width = terminal_width as usize;
    if width == 0 {
        return (20, 25, 16, 14);
    }

    let mut max_name: usize = 8; // "Name ↓"
    let mut max_hostname: usize = 8; // "Hostname"
    let mut max_tags: usize = 8; // "Tags"
    let mut max_last_login: usize = 12; // "Last Login ↓"

    for host in hosts {
        // 2 cols for status emoji + 1 space + name
        let name_len = 3 + host.name.width();
        max_name = max_name.max(name_len);
        max_hostname = max_hostname.max(host.hostname.width());

        let tags_str = format_tags_inline(&host.tags);
        max_tags = max_tags.max(tags_str.width());

        if let Some(hm) = history_manager {
            if let Some(last) = hm.get_last_connection_time(&host.name) {
                let time_str = format_time_ago(last);
                max_last_login = max_last_login.max(time_str.width());
            }
        }
    }

    max_name += 2;
    max_hostname += 2;
    max_tags += 2;
    max_last_login += 2;

    // Minus outer rounded border (2) + app horizontal padding (2) + 3 column spacing gaps (3)
    let available = width.saturating_sub(7).max(40);
    let total_needed = max_name + max_hostname + max_tags + max_last_login;

    if total_needed <= available {
        // Expand gracefully so table fills available width cleanly
        let extra = available - total_needed;
        let name_add = extra / 3;
        let host_add = extra / 3;
        let tags_add = extra - name_add - host_add;
        return (
            (max_name + name_add) as u16,
            (max_hostname + host_add) as u16,
            (max_tags + tags_add) as u16,
            max_last_login as u16,
        );
    }

    let min_name = 15usize;
    let min_hostname = 15usize;
    let min_last_login = 12usize;
    let min_tags = 10usize;
    let min_sum = min_name + min_hostname + min_last_login + min_tags;

    if available <= min_sum {
        return (
            min_name as u16,
            min_hostname as u16,
            min_tags as u16,
            min_last_login as u16,
        );
    }

    let remaining = available - min_sum;
    let name_want = max_name.saturating_sub(min_name);
    let hostname_want = max_hostname.saturating_sub(min_hostname);
    let last_login_want = max_last_login.saturating_sub(min_last_login);
    let tags_want = max_tags.saturating_sub(min_tags);
    let total_want = name_want + hostname_want + last_login_want + tags_want;

    if total_want == 0 {
        return (
            min_name as u16,
            min_hostname as u16,
            min_tags as u16,
            min_last_login as u16,
        );
    }

    let name_extra = (name_want * remaining) / total_want;
    let hostname_extra = (hostname_want * remaining) / total_want;
    let last_login_extra = (last_login_want * remaining) / total_want;
    let tags_extra = remaining.saturating_sub(name_extra + hostname_extra + last_login_extra);

    (
        (min_name + name_extra) as u16,
        (min_hostname + hostname_extra) as u16,
        (min_tags + tags_extra) as u16,
        (min_last_login + last_login_extra) as u16,
    )
}
