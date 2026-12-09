use std::collections::HashMap;

use crate::config::SSHHost;
use crate::history::HistoryManager;

/// Available sorting modes in the host table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortMode {
    ByName,
    ByLastUsed,
}

impl SortMode {
    pub fn next(self) -> Self {
        match self {
            SortMode::ByName => SortMode::ByLastUsed,
            SortMode::ByLastUsed => SortMode::ByName,
        }
    }
}

impl std::fmt::Display for SortMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SortMode::ByName => write!(f, "Name (A-Z)"),
            SortMode::ByLastUsed => write!(f, "Last Login"),
        }
    }
}

/// Sorts hosts according to the selected `SortMode`.
pub fn sort_hosts(
    hosts: &[SSHHost],
    sort_mode: SortMode,
    history_manager: Option<&HistoryManager>,
) -> Vec<SSHHost> {
    match (sort_mode, history_manager) {
        (SortMode::ByLastUsed, Some(hm)) => hm.sort_hosts_by_last_used(hosts),
        _ => sort_hosts_by_name(hosts),
    }
}

/// Sorts SSH hosts alphabetically (case-insensitive) by name.
pub fn sort_hosts_by_name(hosts: &[SSHHost]) -> Vec<SSHHost> {
    let mut sorted = hosts.to_vec();
    sorted.sort_by_key(|a| a.name.to_ascii_lowercase());
    sorted
}

/// Filters hosts using multi-word intersection matching across name, hostname, user, and tags.
pub fn filter_hosts(
    hosts: &[SSHHost],
    query: &str,
    sort_mode: SortMode,
    history_manager: Option<&HistoryManager>,
) -> Vec<SSHHost> {
    let subqueries: Vec<&str> = query.split(' ').collect();
    let subqueries_len = subqueries.len();
    let subfiltered: Vec<Vec<SSHHost>> = subqueries
        .iter()
        .map(|sub| filter_hosts_by_word(hosts, sub, sort_mode, history_manager))
        .collect();

    let mut result = Vec::new();
    let mut counts: HashMap<String, usize> = HashMap::new();

    for group in subfiltered {
        for host in group {
            let entry = counts.entry(host.name.clone()).or_insert(0);
            *entry += 1;
            if *entry == subqueries_len {
                result.push(host);
            }
        }
    }
    result
}

fn filter_hosts_by_word(
    hosts: &[SSHHost],
    word: &str,
    sort_mode: SortMode,
    history_manager: Option<&HistoryManager>,
) -> Vec<SSHHost> {
    if word.is_empty() {
        return sort_hosts(hosts, sort_mode, history_manager);
    }

    let needle = word.to_ascii_lowercase();
    let filtered: Vec<SSHHost> = hosts
        .iter()
        .filter(|host| {
            host.name.to_ascii_lowercase().contains(&needle)
                || host.hostname.to_ascii_lowercase().contains(&needle)
                || host.user.to_ascii_lowercase().contains(&needle)
                || host
                    .tags
                    .iter()
                    .any(|tag| tag.to_ascii_lowercase().contains(&needle))
        })
        .cloned()
        .collect();

    sort_hosts(&filtered, sort_mode, history_manager)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_hosts() -> Vec<SSHHost> {
        vec![
            SSHHost {
                name: "web-prod-01".into(),
                hostname: "10.0.1.10".into(),
                user: "deploy".into(),
                tags: vec!["prod".into(), "frontend".into()],
                ..Default::default()
            },
            SSHHost {
                name: "db-staging".into(),
                hostname: "staging-db.internal".into(),
                user: "postgres".into(),
                tags: vec!["staging".into(), "database".into()],
                ..Default::default()
            },
            SSHHost {
                name: "api-prod".into(),
                hostname: "10.0.1.20".into(),
                user: "app".into(),
                tags: vec!["prod".into(), "backend".into()],
                ..Default::default()
            },
        ]
    }

    #[test]
    fn test_multi_word_search_intersection() {
        let hosts = sample_hosts();
        let res = filter_hosts(&hosts, "prod frontend", SortMode::ByName, None);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].name, "web-prod-01");

        let res = filter_hosts(&hosts, "prod", SortMode::ByName, None);
        assert_eq!(res.len(), 2);
        assert_eq!(res[0].name, "api-prod");
        assert_eq!(res[1].name, "web-prod-01");

        let res = filter_hosts(&hosts, "postgres", SortMode::ByName, None);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].name, "db-staging");
    }
}
