//! Host and group bindings from Electron domain/snippetTargets.ts.
pub fn matches_target(id: &str, group: &str, all: bool, ids: &[String], paths: &[String]) -> bool {
    let normalize = |s: &str| crate::host_tree::normalize_group_path(&s.replace('\\', "/"));
    let group = normalize(group);
    all || ids.iter().any(|selected| selected == id)
        || paths.iter().any(|path| {
            let path = normalize(path);
            !path.is_empty()
                && (group == path
                    || group
                        .strip_prefix(&path)
                        .is_some_and(|rest| rest.starts_with('/')))
        })
}

/// An unscoped snippet is available on the current terminal. Explicitly clearing its groups
/// leaves the scope empty rather than broadening it to every open terminal.
pub fn can_run_in_terminal(
    host: Option<&str>,
    group: Option<&str>,
    all: bool,
    ids: &[String],
    groups: Option<&[String]>,
) -> bool {
    if all || (ids.is_empty() && groups.is_none()) {
        return true;
    }
    host.is_some_and(|id| {
        matches_target(
            id,
            group.unwrap_or_default(),
            false,
            ids,
            groups.unwrap_or_default(),
        )
    })
}

/// `domain/snippetTargets.ts` `snippetAppliesToOutputTrigger`: an unscoped `onOutput` script runs on every host.
pub fn snippet_applies_to_output_trigger(
    snippet: &crate::models::Snippet,
    host: Option<(&str, Option<&str>)>,
) -> bool {
    if snippet.trigger != Some(crate::models::ScriptTrigger::OnOutput) {
        return false;
    }
    let Some((host_id, group)) = host else {
        return false;
    };
    if snippet.targets_all_hosts == Some(true) {
        return true;
    }
    let scoped = snippet.targets.as_deref().is_some_and(|ids| !ids.is_empty())
        || snippet.target_groups.is_some();
    if !scoped {
        return true;
    }
    matches_target(
        host_id,
        group.unwrap_or_default(),
        false,
        snippet.targets.as_deref().unwrap_or_default(),
        snippet.target_groups.as_deref().unwrap_or_default(),
    )
}

/// Immutably delete selected snippets and prune dangling `login_script_id` and `connect_script_ids`
/// from all hosts (`domain/snippetSelection.ts:19-38`, `10a-226`).
pub fn delete_selected_snippets_from_vault(
    snippets: &[crate::models::Snippet],
    hosts: &[crate::models::Host],
    selected_ids: &std::collections::HashSet<String>,
) -> (Vec<crate::models::Snippet>, Vec<crate::models::Host>, usize) {
    let mut deleted = std::collections::HashSet::new();
    let mut next_snippets = Vec::with_capacity(snippets.len());
    for snippet in snippets {
        if !snippet.id.is_empty() && selected_ids.contains(&snippet.id) {
            deleted.insert(snippet.id.clone());
        } else {
            next_snippets.push(snippet.clone());
        }
    }
    let deleted_count = deleted.len();
    let next_hosts = if deleted.is_empty() {
        hosts.to_vec()
    } else {
        hosts
            .iter()
            .map(|h| {
                let mut next = h.clone();
                if next
                    .login_script_id
                    .as_deref()
                    .is_some_and(|id| deleted.contains(id))
                {
                    next.login_script_id = None;
                }
                if let Some(ids) = next.connect_script_ids.as_mut() {
                    ids.retain(|id| !deleted.contains(id));
                    if ids.is_empty() {
                        next.connect_script_ids = None;
                    }
                }
                next
            })
            .collect()
    };
    (next_snippets, next_hosts, deleted_count)
}

/// Resolve deduplicated union of explicit `targets` and dynamic `target_groups` (or all hosts if
/// `targets_all_hosts`), excluding `serial` hosts (`domain/snippetTargets.ts:53-63`, `10a-233`).
pub fn get_runnable_hosts_for_snippet<'a>(
    snippet: &crate::models::Snippet,
    hosts: &'a [crate::models::Host],
) -> Vec<&'a crate::models::Host> {
    let all = snippet.targets_all_hosts == Some(true);
    let ids = snippet.targets.as_deref().unwrap_or(&[]);
    let groups = snippet.target_groups.as_deref().unwrap_or(&[]);
    let mut seen = std::collections::HashSet::new();
    let mut runnable = Vec::new();
    for host in hosts {
        if host
            .protocol
            .as_ref()
            .is_some_and(|p| p.as_str().eq_ignore_ascii_case("serial"))
        {
            continue;
        }
        if matches_target(
            &host.id,
            host.group.as_deref().unwrap_or(""),
            all,
            ids,
            groups,
        ) && seen.insert(host.id.as_str())
        {
            runnable.push(host);
        }
    }
    runnable
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{BuiltInHostProtocol, Host, HostProtocol, Snippet};
    use std::collections::HashSet;

    #[test]
    fn delete_selected_snippets_prunes_host_login_and_connect_scripts() {
        let snippets: Vec<Snippet> = vec![
            serde_json::from_value(serde_json::json!({"id":"s1","label":"One","command":"ls"})).unwrap(),
            serde_json::from_value(serde_json::json!({"id":"s2","label":"Two","command":"pwd"})).unwrap(),
        ];
        let hosts = vec![Host {
            id: "h1".into(),
            login_script_id: Some("s1".into()),
            connect_script_ids: Some(vec!["s1".into(), "s2".into()]),
            ..Default::default()
        }];
        let (rem_snippets, rem_hosts, deleted) =
            delete_selected_snippets_from_vault(&snippets, &hosts, &HashSet::from(["s1".into()]));
        assert_eq!(deleted, 1);
        assert_eq!(rem_snippets.len(), 1);
        assert_eq!(rem_hosts[0].login_script_id, None);
        assert_eq!(
            rem_hosts[0].connect_script_ids.as_deref(),
            Some(&["s2".to_string()][..])
        );
    }

    #[test]
    fn output_trigger_applicability_follows_targets_groups_and_all_hosts() {
        let snippet = |json: serde_json::Value| -> Snippet { serde_json::from_value(json).unwrap() };
        let unscoped = snippet(serde_json::json!({"id":"a","label":"A","command":"x","trigger":"onOutput"}));
        let all = snippet(serde_json::json!({"id":"b","label":"B","command":"x","trigger":"onOutput","targetsAllHosts":true}));
        let by_host = snippet(serde_json::json!({"id":"c","label":"C","command":"x","trigger":"onOutput","targets":["h1"]}));
        let by_group = snippet(serde_json::json!({"id":"d","label":"D","command":"x","trigger":"onOutput","targetGroups":["Prod"]}));
        let empty_groups = snippet(serde_json::json!({"id":"e","label":"E","command":"x","trigger":"onOutput","targetGroups":[]}));
        let not_output = snippet(serde_json::json!({"id":"f","label":"F","command":"x","trigger":"onConnect"}));
        let h1 = Some(("h1", Some("Prod/Web")));
        let h2 = Some(("h2", Some("Prod/Web")));
        assert!(snippet_applies_to_output_trigger(&unscoped, h2));
        assert!(snippet_applies_to_output_trigger(&all, h2));
        assert!(snippet_applies_to_output_trigger(&by_host, h1));
        assert!(!snippet_applies_to_output_trigger(&by_host, h2));
        assert!(snippet_applies_to_output_trigger(&by_group, h2));
        assert!(!snippet_applies_to_output_trigger(&empty_groups, h2));
        assert!(!snippet_applies_to_output_trigger(&not_output, h1));
        assert!(!snippet_applies_to_output_trigger(&unscoped, None));
    }

    #[test]
    fn runnable_hosts_for_snippet_deduplicates_union_and_excludes_serial() {
        let hosts = vec![
            Host {
                id: "h-ssh".into(),
                group: Some("Prod/Web".into()),
                protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Ssh)),
                ..Default::default()
            },
            Host {
                id: "h-serial".into(),
                group: Some("Prod/Web".into()),
                protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Serial)),
                ..Default::default()
            },
            Host {
                id: "h-other".into(),
                group: Some("Dev".into()),
                ..Default::default()
            },
        ];
        let scoped: Snippet = serde_json::from_value(serde_json::json!({
            "id": "s1",
            "label": "Deploy",
            "command": "echo ok",
            "targets": ["h-ssh", "h-serial"],
            "targetGroups": ["Prod"]
        }))
        .unwrap();
        let runnable: Vec<&str> = get_runnable_hosts_for_snippet(&scoped, &hosts)
            .into_iter()
            .map(|h| h.id.as_str())
            .collect();
        assert_eq!(runnable, vec!["h-ssh"]);

        let all_hosts: Snippet = serde_json::from_value(serde_json::json!({
            "id": "s2",
            "label": "All",
            "command": "uname",
            "targetsAllHosts": true
        }))
        .unwrap();
        let runnable_all: Vec<&str> = get_runnable_hosts_for_snippet(&all_hosts, &hosts)
            .into_iter()
            .map(|h| h.id.as_str())
            .collect();
        assert_eq!(runnable_all, vec!["h-ssh", "h-other"]);
    }
}
