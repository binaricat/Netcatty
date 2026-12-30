//! Host connect-script queue (`domain/hostConnectScripts.ts`).
//!
//! Execution order is global `targetsAllHosts`, then group-inherited scripts,
//! then the host's own `connectScriptIds` queue. Identifiers are deduplicated.

mod save;
#[cfg(test)]
mod save_tests;
pub use save::QueueBaseline;

use crate::models::{Host, ScriptTrigger, Snippet, SnippetKind};

fn is_script(snippet: &Snippet) -> bool {
    snippet.kind == Some(SnippetKind::Script)
}

fn is_on_connect(snippet: &Snippet) -> bool {
    is_script(snippet) && snippet.trigger == Some(ScriptTrigger::OnConnect) && !snippet.id.is_empty()
}

fn script_by_id<'a>(snippets: &'a [Snippet], script_id: &str) -> Option<&'a Snippet> {
    snippets
        .iter()
        .find(|snippet| snippet.id == script_id && is_script(snippet))
}

fn vault_order_value(order: Option<i64>, index: usize) -> i64 {
    order.unwrap_or((index as i64 + 1) * 1000)
}

fn sort_by_vault_order(items: Vec<Snippet>) -> Vec<Snippet> {
    let mut indexed: Vec<(usize, Snippet)> = items.into_iter().enumerate().collect();
    indexed.sort_by(|left, right| {
        vault_order_value(left.1.order, left.0)
            .cmp(&vault_order_value(right.1.order, right.0))
            .then_with(|| left.1.label.cmp(&right.1.label))
            .then_with(|| left.1.id.cmp(&right.1.id))
    });
    indexed.into_iter().map(|(_, snippet)| snippet).collect()
}

fn host_matches_group(host: &Host, group_path: &str) -> bool {
    let path = group_path.trim();
    if path.is_empty() {
        return false;
    }
    let group = host.group.as_deref().unwrap_or("").trim();
    group == path || group.starts_with(&format!("{path}/"))
}

fn targets_host_explicitly(snippet: &Snippet, host_id: &str) -> bool {
    snippet
        .targets
        .as_deref()
        .is_some_and(|targets| targets.iter().any(|id| id == host_id))
}

fn targets_host_group(snippet: &Snippet, host: &Host) -> bool {
    snippet
        .target_groups
        .as_deref()
        .is_some_and(|groups| groups.iter().any(|path| host_matches_group(host, path)))
}

fn scripts_linked_to_host<'a>(snippets: &'a [Snippet], host_id: &str) -> Vec<&'a Snippet> {
    snippets
        .iter()
        .filter(|snippet| {
            is_script(snippet)
                && snippet.targets_all_hosts != Some(true)
                && targets_host_explicitly(snippet, host_id)
        })
        .collect()
}

fn prune_connect_script_ids(ids: &[String], snippets: &[Snippet], editable: bool) -> Vec<String> {
    let mut seen = std::collections::BTreeSet::new();
    let mut result = Vec::new();
    for id in ids {
        if id.is_empty() || !seen.insert(id.clone()) {
            continue;
        }
        let Some(snippet) = script_by_id(snippets, id) else {
            continue;
        };
        if !editable && !is_on_connect(snippet) {
            continue;
        }
        result.push(id.clone());
    }
    result
}

pub fn get_global_connect_scripts(snippets: &[Snippet]) -> Vec<Snippet> {
    sort_by_vault_order(
        snippets
            .iter()
            .filter(|snippet| is_on_connect(snippet) && snippet.targets_all_hosts == Some(true))
            .cloned()
            .collect(),
    )
}

pub fn migrate_host_connect_script_ids(host: &Host, snippets: &[Snippet]) -> Vec<String> {
    let mut ordered = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut push = |script_id: &str| {
        if script_id.is_empty() || !seen.insert(script_id.to_string()) {
            return;
        }
        let Some(snippet) = script_by_id(snippets, script_id) else {
            return;
        };
        if !is_on_connect(snippet) {
            seen.remove(script_id);
            return;
        }
        if !targets_host_explicitly(snippet, &host.id) && snippet.targets_all_hosts != Some(true) {
            seen.remove(script_id);
            return;
        }
        ordered.push(script_id.to_string());
    };
    if let Some(id) = host.login_script_id.as_deref() {
        push(id);
    }
    for snippet in scripts_linked_to_host(snippets, &host.id) {
        if snippet.trigger == Some(ScriptTrigger::OnConnect) {
            push(&snippet.id);
        }
    }
    for snippet in sort_by_vault_order(snippets.to_vec()) {
        if !is_on_connect(&snippet) || snippet.targets_all_hosts == Some(true) {
            continue;
        }
        if targets_host_explicitly(&snippet, &host.id) {
            push(&snippet.id);
        }
    }
    ordered
}

pub fn get_host_connect_script_ids(host: &Host, snippets: &[Snippet]) -> Vec<String> {
    match host.connect_script_ids.as_deref() {
        Some(ids) => prune_connect_script_ids(ids, snippets, false),
        None => migrate_host_connect_script_ids(host, snippets),
    }
}

pub fn get_editable_host_connect_script_ids(host: &Host, snippets: &[Snippet]) -> Vec<String> {
    match host.connect_script_ids.as_deref() {
        Some(ids) => prune_connect_script_ids(ids, snippets, true),
        None => migrate_host_connect_script_ids(host, snippets),
    }
}

pub fn get_group_connect_scripts_for_host(host: &Host, snippets: &[Snippet]) -> Vec<Snippet> {
    sort_by_vault_order(
        snippets
            .iter()
            .filter(|snippet| {
                is_on_connect(snippet)
                    && snippet.targets_all_hosts != Some(true)
                    && targets_host_group(snippet, host)
            })
            .cloned()
            .collect(),
    )
}

/// Global scripts, then dynamically inherited group scripts, then the host queue.
pub fn resolve_connect_scripts_for_host(host: &Host, snippets: &[Snippet]) -> Vec<Snippet> {
    let host_ids = get_host_connect_script_ids(host, snippets);
    let host_set: std::collections::BTreeSet<&str> = host_ids.iter().map(String::as_str).collect();
    let globals: Vec<Snippet> = get_global_connect_scripts(snippets)
        .into_iter()
        .filter(|snippet| !host_set.contains(snippet.id.as_str()))
        .collect();
    let inherited: std::collections::BTreeSet<&str> = globals.iter().map(|snippet| snippet.id.as_str()).collect();
    let group_scripts: Vec<Snippet> = get_group_connect_scripts_for_host(host, snippets)
        .into_iter()
        .filter(|snippet| {
            !host_set.contains(snippet.id.as_str()) && !inherited.contains(snippet.id.as_str())
        })
        .collect();
    let host_scripts: Vec<Snippet> = host_ids
        .iter()
        .filter_map(|id| script_by_id(snippets, id).filter(|snippet| is_on_connect(snippet)).cloned())
        .collect();
    globals.into_iter().chain(group_scripts).chain(host_scripts).collect()
}

pub fn has_unresolved_connect_script_bindings(host: &Host, snippets: &[Snippet]) -> bool {
    let mut ids = Vec::new();
    if let Some(id) = host.login_script_id.as_deref().filter(|id| !id.is_empty()) {
        ids.push(id.to_string());
    }
    if let Some(queue) = host.connect_script_ids.as_deref() {
        ids.extend(queue.iter().filter(|id| !id.is_empty()).cloned());
    }
    ids.into_iter()
        .any(|id| !snippets.iter().any(|snippet| snippet.id == id))
}

pub fn has_host_connect_automation(host: &Host, snippets: &[Snippet]) -> bool {
    has_unresolved_connect_script_bindings(host, snippets)
        || !resolve_connect_scripts_for_host(host, snippets).is_empty()
}

#[derive(Debug, Clone, Copy)]
pub struct FreshSshAutomation<'a> {
    pub host: &'a Host,
    pub snippets: &'a [Snippet],
    pub vault_initialized: bool,
    pub has_pending_script: bool,
    pub connect_automation_consumed: bool,
}

pub fn should_use_fresh_ssh_connection_for_automation(options: FreshSshAutomation<'_>) -> bool {
    options.has_pending_script
        || (!options.connect_automation_consumed
            && (!options.vault_initialized
                || has_host_connect_automation(options.host, options.snippets)))
}

#[derive(Debug, Clone, Copy)]
pub struct ConnectAutomationConsumed {
    pub all_connect_scripts_done: bool,
    pub vault_initialized: bool,
    pub has_unresolved_bindings: bool,
}

pub fn should_mark_connect_automation_consumed(options: ConnectAutomationConsumed) -> bool {
    options.all_connect_scripts_done && options.vault_initialized && !options.has_unresolved_bindings
}

pub fn append_host_connect_script(host: &Host, script_id: &str, snippets: &[Snippet]) -> Host {
    if script_by_id(snippets, script_id).is_none() {
        return host.clone();
    }
    let current = get_editable_host_connect_script_ids(host, snippets);
    let mut next = host.clone();
    if current.iter().any(|id| id == script_id) {
        next.connect_script_ids = Some(current);
        return next;
    }
    let mut queued = current;
    queued.push(script_id.to_string());
    next.connect_script_ids = Some(queued);
    next
}

pub fn remove_host_connect_script(host: &Host, script_id: &str, snippets: &[Snippet]) -> Host {
    let next_ids: Vec<String> = get_editable_host_connect_script_ids(host, snippets)
        .into_iter()
        .filter(|id| id != script_id)
        .collect();
    let mut next = host.clone();
    next.connect_script_ids = Some(next_ids);
    next
}

pub fn reorder_host_connect_script(
    host: &Host,
    dragged_script_id: &str,
    target_script_id: &str,
    after: bool,
    snippets: &[Snippet],
) -> Host {
    if dragged_script_id == target_script_id {
        return host.clone();
    }
    let mut current = get_editable_host_connect_script_ids(host, snippets);
    let Some(from_index) = current.iter().position(|id| id == dragged_script_id) else {
        return host.clone();
    };
    if !current.iter().any(|id| id == target_script_id) {
        return host.clone();
    }
    current.remove(from_index);
    let Some(mut insert_index) = current.iter().position(|id| id == target_script_id) else {
        return host.clone();
    };
    if after {
        insert_index += 1;
    }
    current.insert(insert_index, dragged_script_id.to_string());
    let mut next = host.clone();
    next.connect_script_ids = Some(current);
    next
}

pub fn set_host_connect_script_ids(host: &Host, ids: &[String], snippets: &[Snippet]) -> Host {
    let mut next = host.clone();
    next.connect_script_ids = Some(prune_connect_script_ids(ids, snippets, true));
    next
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn host() -> Host {
        Host {
            id: "host-a".into(),
            label: "A".into(),
            hostname: "a.example".into(),
            username: "root".into(),
            ..Host::default()
        }
    }

    fn script(extra: serde_json::Value) -> Snippet {
        let mut value = json!({
            "id": "s-default",
            "label": "default",
            "command": "nct.log(\"x\");",
            "kind": "script",
            "trigger": "onConnect"
        });
        if let (Some(base), Some(over)) = (value.as_object_mut(), extra.as_object()) {
            for (key, item) in over {
                base.insert(key.clone(), item.clone());
            }
        }
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn migrate_prefers_login_script_then_linked_on_connect_scripts() {
        let snippets = vec![
            script(json!({"id":"login","targets":["host-a"],"order":1000})),
            script(json!({"id":"linked","targets":["host-a"],"order":2000})),
            script(json!({"id":"other","targets":["host-a"],"order":3000})),
        ];
        let mut saved = host();
        saved.login_script_id = Some("login".into());
        assert_eq!(
            migrate_host_connect_script_ids(&saved, &snippets),
            vec!["login".to_string(), "linked".into(), "other".into()]
        );
    }

    #[test]
    fn resolve_runs_globals_then_group_then_host_queue_without_duplicates() {
        let snippets = vec![
            script(json!({"id":"global","targetsAllHosts":true,"order":1000,"label":"Global"})),
            script(json!({"id":"host-only","targets":["host-a"],"order":2000,"label":"Host"})),
            script(json!({"id":"both","targetsAllHosts":true,"targets":["host-a"],"order":3000,"label":"Both"})),
        ];
        let mut saved = host();
        saved.connect_script_ids = Some(vec!["both".into(), "host-only".into()]);
        let ids: Vec<_> = resolve_connect_scripts_for_host(&saved, &snippets)
            .into_iter()
            .map(|snippet| snippet.id)
            .collect();
        assert_eq!(ids, vec!["global".to_string(), "both".into(), "host-only".into()]);

        let grouped = vec![
            script(json!({"id":"global","targetsAllHosts":true,"order":1000})),
            script(json!({"id":"group","targetGroups":["Production"],"order":2000})),
            script(json!({"id":"host-only","targets":["host-a"],"order":3000})),
        ];
        saved.group = Some("Production/Web".into());
        saved.connect_script_ids = Some(vec!["host-only".into()]);
        let ids: Vec<_> = resolve_connect_scripts_for_host(&saved, &grouped)
            .into_iter()
            .map(|snippet| snippet.id)
            .collect();
        assert_eq!(ids, vec!["global".to_string(), "group".into(), "host-only".into()]);
        saved.group = Some("Staging".into());
        let ids: Vec<_> = resolve_connect_scripts_for_host(&saved, &grouped)
            .into_iter()
            .map(|snippet| snippet.id)
            .collect();
        assert_eq!(ids, vec!["global".to_string(), "host-only".into()]);
    }

    #[test]
    fn group_scripts_stay_dynamic_and_automation_flags_follow_the_original_rules() {
        let snippets = vec![script(json!({"id":"group","targetGroups":["Production"]}))];
        let mut saved = host();
        saved.group = Some("Production".into());
        assert!(migrate_host_connect_script_ids(&saved, &snippets).is_empty());
        assert_eq!(resolve_connect_scripts_for_host(&saved, &snippets)[0].id, "group");

        saved.connect_script_ids = Some(vec!["host-script".into()]);
        assert!(has_host_connect_automation(
            &saved,
            &[script(json!({"id":"host-script","targets":["host-a"]}))]
        ));
        assert!(has_host_connect_automation(
            &host(),
            &[script(json!({"id":"global","targetsAllHosts":true}))]
        ));
        let mut missing = host();
        missing.login_script_id = Some("not-loaded-yet".into());
        assert!(has_unresolved_connect_script_bindings(&missing, &[]));
        assert!(has_host_connect_automation(&missing, &[]));
        assert!(!has_host_connect_automation(&host(), &[]));
    }

    #[test]
    fn fresh_ssh_policy_and_consumed_marker_match_official_cases() {
        let plain = host();
        assert!(should_use_fresh_ssh_connection_for_automation(FreshSshAutomation {
            host: &plain,
            snippets: &[],
            vault_initialized: false,
            has_pending_script: false,
            connect_automation_consumed: false,
        }));
        assert!(should_use_fresh_ssh_connection_for_automation(FreshSshAutomation {
            host: &plain,
            snippets: &[],
            vault_initialized: true,
            has_pending_script: true,
            connect_automation_consumed: false,
        }));
        assert!(!should_use_fresh_ssh_connection_for_automation(FreshSshAutomation {
            host: &plain,
            snippets: &[],
            vault_initialized: true,
            has_pending_script: false,
            connect_automation_consumed: false,
        }));
        let global = [script(json!({"id":"global","targetsAllHosts":true}))];
        assert!(!should_use_fresh_ssh_connection_for_automation(FreshSshAutomation {
            host: &plain,
            snippets: &global,
            vault_initialized: true,
            has_pending_script: false,
            connect_automation_consumed: true,
        }));
        assert!(should_use_fresh_ssh_connection_for_automation(FreshSshAutomation {
            host: &plain,
            snippets: &global,
            vault_initialized: true,
            has_pending_script: true,
            connect_automation_consumed: true,
        }));
        assert!(should_mark_connect_automation_consumed(ConnectAutomationConsumed {
            all_connect_scripts_done: true,
            vault_initialized: true,
            has_unresolved_bindings: false,
        }));
        assert!(!should_mark_connect_automation_consumed(ConnectAutomationConsumed {
            all_connect_scripts_done: true,
            vault_initialized: false,
            has_unresolved_bindings: false,
        }));
    }

    #[test]
    fn append_reorder_and_remove_edit_the_host_queue() {
        let snippets = vec![
            script(json!({"id":"a","targets":["host-a"]})),
            script(json!({"id":"b","targets":["host-a"]})),
            script(json!({"id":"c","trigger":"manual","targets":["host-a"]})),
        ];
        let saved = host();
        let with_a = append_host_connect_script(&saved, "a", &snippets);
        let with_b = append_host_connect_script(&with_a, "b", &snippets);
        assert_eq!(
            with_b.connect_script_ids.as_deref(),
            Some(&["a".to_string(), "b".into()][..])
        );
        let moved = reorder_host_connect_script(&with_b, "b", "a", false, &snippets);
        assert_eq!(
            moved.connect_script_ids.as_deref(),
            Some(&["b".to_string(), "a".into()][..])
        );
        let kept = append_host_connect_script(&moved, "c", &snippets);
        assert!(get_editable_host_connect_script_ids(&kept, &snippets).iter().any(|id| id == "c"));
        assert!(!get_host_connect_script_ids(&kept, &snippets).iter().any(|id| id == "c"));
        let cleared = remove_host_connect_script(&kept, "a", &snippets);
        assert!(!cleared
            .connect_script_ids
            .as_deref()
            .unwrap()
            .iter()
            .any(|id| id == "a"));
    }
}
