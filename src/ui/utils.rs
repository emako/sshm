use std::path::Path;

use anyhow::{anyhow, Result};
use chrono::{DateTime, Utc};

use crate::connectivity::{PingManager, PingStatus};

/// Copies plain text to the system clipboard.
pub fn copy_to_clipboard(text: &str) -> Result<()> {
    let mut clipboard =
        arboard::Clipboard::new().map_err(|err| anyhow!("clipboard unavailable: {err}"))?;
    clipboard
        .set_text(text.to_owned())
        .map_err(|err| anyhow!("failed to set clipboard: {err}"))?;
    Ok(())
}

/// Formats a timestamp into a human-readable `"X time ago"` string.
pub fn format_time_ago(t: DateTime<Utc>) -> String {
    let duration = Utc::now().signed_duration_since(t);
    let secs = duration.num_seconds().max(0);

    if secs < 60 {
        if secs <= 1 {
            "1 second ago".to_string()
        } else {
            format!("{secs} seconds ago")
        }
    } else if secs < 3600 {
        let mins = secs / 60;
        if mins == 1 {
            "1 minute ago".to_string()
        } else {
            format!("{mins} minutes ago")
        }
    } else if secs < 86_400 {
        let hours = secs / 3600;
        if hours == 1 {
            "1 hour ago".to_string()
        } else {
            format!("{hours} hours ago")
        }
    } else if secs < 7 * 86_400 {
        let days = secs / 86_400;
        if days == 1 {
            "1 day ago".to_string()
        } else {
            format!("{days} days ago")
        }
    } else if secs < 30 * 86_400 {
        let weeks = secs / (7 * 86_400);
        if weeks == 1 {
            "1 week ago".to_string()
        } else {
            format!("{weeks} weeks ago")
        }
    } else if secs < 365 * 86_400 {
        let months = secs / (30 * 86_400);
        if months == 1 {
            "1 month ago".to_string()
        } else {
            format!("{months} months ago")
        }
    } else {
        let years = secs / (365 * 86_400);
        if years == 1 {
            "1 year ago".to_string()
        } else {
            format!("{years} years ago")
        }
    }
}

/// Formats a config file path for compact UI display (`.../<parent>/<file>`).
pub fn format_config_file(file_path: &str) -> String {
    if file_path.is_empty() {
        return "Unknown".to_string();
    }
    let path = Path::new(file_path);
    let parts: Vec<String> = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    if parts.len() >= 2 {
        format!(".../{}/{}", parts[parts.len() - 2], parts[parts.len() - 1])
    } else {
        file_path.to_string()
    }
}

/// Returns the emoji circle indicator matching a host's ping status.
pub fn get_ping_status_indicator(ping_manager: Option<&PingManager>, host_name: &str) -> &'static str {
    let Some(pm) = ping_manager else {
        return "⚫";
    };
    match pm.get_status(host_name) {
        PingStatus::Online => "🟢",
        PingStatus::Offline => "🔴",
        PingStatus::Connecting => "🟡",
        PingStatus::Unknown => "⚫",
    }
}

/// Formats tags as `#tag1 #tag2`.
pub fn format_tags_inline(tags: &[String]) -> String {
    tags.iter()
        .map(|t| format!("#{t}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn test_format_time_ago() {
        assert_eq!(format_time_ago(Utc::now()), "1 second ago");
        assert_eq!(
            format_time_ago(Utc::now() - Duration::seconds(45)),
            "45 seconds ago"
        );
        assert_eq!(
            format_time_ago(Utc::now() - Duration::minutes(1)),
            "1 minute ago"
        );
        assert_eq!(
            format_time_ago(Utc::now() - Duration::hours(3)),
            "3 hours ago"
        );
        assert_eq!(
            format_time_ago(Utc::now() - Duration::days(2)),
            "2 days ago"
        );
    }

    #[test]
    fn test_format_config_file() {
        assert_eq!(format_config_file(""), "Unknown");
        assert_eq!(
            format_config_file("/home/user/.ssh/config"),
            ".../.ssh/config"
        );
    }
}
