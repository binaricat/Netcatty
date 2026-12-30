//! Electron domain/snippetAgentOps.ts. Parse the entire draft before updating
//! either the script library or the host queues.
use super::*;
use crate::models::{next_snippet_order, ScriptLanguage};

pub fn snippet_summary(snippet: &Snippet) -> Value {
    let mut row = json!({
        "id":snippet.id, "label":snippet.label,
        "kind":snippet.kind.unwrap_or(SnippetKind::Snippet),
        "tags":snippet.tags.as_deref().unwrap_or_default(),
        "targets":snippet.targets.as_deref().unwrap_or_default(),
        "targetsAllHosts":snippet.targets_all_hosts.unwrap_or(false),
    });
    // Optional scope is significant: [] disables a script, omission means legacy unscoped.
    macro_rules! optional {
        ($key:literal,$field:ident) => {
            if let Some(value) = &snippet.$field {
                row[$key] = json!(value);
            }
        };
    }
    optional!("targetGroups", target_groups);
    optional!("package", package);
    optional!("shortkey", shortkey);
    optional!("noAutoRun", no_auto_run);
    optional!("multiLineRunMode", multi_line_run_mode);
    optional!("language", language);
    optional!("description", description);
    optional!("trigger", trigger);
    optional!("triggerPattern", trigger_pattern);
    row
}

fn flag(v: &Value) -> Option<bool> {
    match text(v).trim().to_ascii_lowercase().as_str() {
        "true" | "yes" | "1" => Some(true),
        "false" | "no" | "0" => Some(false),
        _ => None,
    }
}

fn array(args: &Value, key: &str) -> Result<Option<Vec<String>>, String> {
    if args[key].as_str().is_some_and(|v| v.trim().is_empty()) {
        return Ok(Some(vec![]));
    }
    Ok(notes::strings(args, key)?.map(|items| {
        items
            .into_iter()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
            .collect()
    }))
}

fn choice<T: serde::de::DeserializeOwned>(v: &Value, rule: &str) -> Result<Option<T>, String> {
    if v.is_null() || v == "" {
        return Ok(None);
    }
    let value = text(v);
    let value = value.trim();
    serde_json::from_value(json!(value))
        .map(Some)
        .map_err(|_| format!("{rule}, got \"{value}\"."))
}

fn draft(
    p: &SyncPayload,
    a: &Value,
    old: Option<&Snippet>,
    force_script: bool,
) -> Result<Snippet, String> {
    let create = old.is_none();
    let mut row=old.cloned().unwrap_or_else(||serde_json::from_value(json!({
        "id":format!("snippet-{}",new_id()),"label":"","command":"","order":next_snippet_order(&p.snippets)
    })).expect("valid blank snippet"));
    if a.get("label").is_some() {
        row.label = str_field(a, "label").unwrap_or_default().to_owned();
    }
    if row.label.is_empty() {
        return Err(if create {
            "label is required."
        } else {
            "label cannot be empty."
        }
        .into());
    }
    if let Some(command) = a
        .get("command")
        .filter(|v| !v.is_null())
        .or_else(|| a.get("content"))
    {
        row.command = command.as_str().unwrap_or_default().into();
    }
    if row.command.trim().is_empty() {
        return Err(if create {
            "command is required."
        } else {
            "command cannot be empty."
        }
        .into());
    }
    if !force_script || create {
        row.kind = choice(&a["kind"], r#"kind must be "snippet" or "script""#)?.or(row.kind);
    }
    if force_script {
        row.kind = Some(SnippetKind::Script);
    }
    let script = *row.kind.get_or_insert(SnippetKind::Snippet) == SnippetKind::Script;
    if let Some(v) = a.get("trigger") {
        row.trigger = choice(v, "trigger must be manual, onConnect, or onOutput")?;
    }
    if create && script {
        row.trigger.get_or_insert(ScriptTrigger::Manual);
    }
    if let Some(v) = a.get("language") {
        row.language = choice(v, "language must be javascript or python")?;
    }
    if script {
        row.language.get_or_insert(ScriptLanguage::Javascript);
    }
    if a.get("tags").is_some() {
        row.tags = array(a, "tags")?;
    }
    row.tags = row.tags.filter(|v| !v.is_empty());
    if ["targetsAllHosts", "targets", "targetGroups"]
        .iter()
        .any(|k| a.get(*k).is_some())
    {
        row.targets_all_hosts = flag(&a["targetsAllHosts"]).filter(|v| *v);
        if row.targets_all_hosts.is_some() {
            row.targets = None;
            row.target_groups = None;
        } else {
            if !a["targets"].is_null() {
                row.targets = array(a, "targets")?;
            }
            row.targets = row.targets.filter(|v| !v.is_empty());
            if a.get("targetGroups").is_some() && !(create && a["targetGroups"].is_null()) {
                let groups = array(a, "targetGroups")?
                    .or(row.target_groups)
                    .unwrap_or_default();
                row.target_groups = Some(netcatty_vault_core::normalize_group_target_paths(
                    groups.iter().map(String::as_str),
                ));
            }
        }
    }
    if a.get("triggerPattern").is_some() {
        row.trigger_pattern = a["triggerPattern"].as_str().map(str::to_owned);
    }
    if row.trigger == Some(ScriptTrigger::OnOutput) {
        let pattern = row
            .trigger_pattern
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .ok_or("triggerPattern is required when trigger is onOutput.")?;
        regex::Regex::new(pattern)
            .map_err(|_| format!("triggerPattern is not a valid regex: \"{pattern}\"."))?;
    }
    row.trigger_pattern = row
        .trigger_pattern
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned);
    if let Some(v) = a.get("multiLineRunMode") {
        row.multi_line_run_mode = choice(v, "multiLineRunMode must be paste or lineDelay")?;
    }
    if let Some(v) = a.get("noAutoRun") {
        row.no_auto_run = flag(v);
    }
    for (field, slot) in [
        ("package", &mut row.package),
        ("description", &mut row.description),
        ("shortkey", &mut row.shortkey),
    ] {
        if a.get(field).is_some() {
            *slot = str_field(a, field).map(str::to_owned);
        }
    }
    Ok(row)
}

fn on_connect(row: &Snippet) -> bool {
    row.kind == Some(SnippetKind::Script) && row.trigger == Some(ScriptTrigger::OnConnect)
}

fn targets(row: &Snippet, id: &str) -> bool {
    row.targets
        .as_ref()
        .is_some_and(|ids| ids.iter().any(|v| v == id))
}

fn commit(p: &mut SyncPayload, old: Option<&Snippet>, row: Snippet) {
    if old.is_some() {
        for item in p.snippets.iter_mut().filter(|s| s.id == row.id) {
            item.clone_from(&row);
        }
    } else {
        p.snippets.push(row.clone());
    }
    let remove_all = if on_connect(&row) {
        row.targets_all_hosts == Some(true)
    } else if old.is_some_and(on_connect) {
        true
    } else {
        return;
    };
    for h in &mut p.hosts {
        let before = old.is_some_and(|s| targets(s, &h.id));
        let after = targets(&row, &h.id);
        if remove_all || (before && !after) {
            *h = host_connect_scripts::remove_host_connect_script(h, &row.id, &p.snippets);
        } else if after && !before {
            *h = host_connect_scripts::append_host_connect_script(h, &row.id, &p.snippets);
        }
    }
}

fn delete(p: &mut SyncPayload, row: &Snippet) {
    for h in &mut p.hosts {
        if h.login_script_id.as_ref() == Some(&row.id) {
            h.login_script_id = None;
        }
        if h.connect_script_ids
            .as_ref()
            .is_some_and(|ids| ids.contains(&row.id))
        {
            *h = host_connect_scripts::remove_host_connect_script(h, &row.id, &p.snippets);
        }
    }
    p.snippets.retain(|s| s.id != row.id);
    if on_connect(row) {
        for h in &mut p.hosts {
            if row.targets_all_hosts == Some(true) || targets(row, &h.id) {
                *h = host_connect_scripts::remove_host_connect_script(h, &row.id, &p.snippets);
            }
        }
    }
}

pub(super) fn mutate(p: &mut SyncPayload, name: &str, args: &Value) -> Result<Value, String> {
    let scripts = name.starts_with("scripts");
    let (key, id_key, noun) = if scripts {
        ("script", "scriptId", "Script")
    } else {
        ("snippet", "snippetId", "Snippet")
    };
    let old = if name.ends_with("_create") {
        None
    } else {
        let id = str_field(args, id_key)
            .or_else(|| str_field(args, "snippetId"))
            .unwrap_or_default();
        let row = p
            .snippets
            .iter()
            .find(|s| s.id == id && (!scripts || s.kind == Some(SnippetKind::Script)))
            .ok_or_else(|| format!("{noun} \"{id}\" was not found."))?
            .clone();
        if name.ends_with("_delete") {
            delete(p, &row);
            return Ok(json!({"ok":true,(id_key):id}));
        }
        Some(row)
    };
    let mut scope = json!({});
    let patch = if name == "scripts_targets_set" {
        for key in ["targets", "targetGroups", "targetsAllHosts"] {
            if let Some(v) = args.get(key) {
                scope[key] = v.clone();
            }
        }
        &scope
    } else {
        args
    };
    let row = draft(p, patch, old.as_ref(), scripts)?;
    let mut detail = snippet_summary(&row);
    detail["command"] = json!(row.command);
    commit(p, old.as_ref(), row);
    Ok(json!({"ok":true,(key):detail}))
}

pub(super) fn queue(p: &mut SyncPayload, name: &str, a: &Value) -> Result<Value, String> {
    let id = a["hostId"].as_str().unwrap_or_default();
    let host = p
        .hosts
        .iter_mut()
        .find(|h| h.id == id)
        .ok_or_else(|| format!("Host \"{id}\" was not found."))?;
    if name == "host_connect_scripts_list" {
        return Ok(json!({"ok":true,"hostId":id,
        "connectScriptIds":host_connect_scripts::get_host_connect_script_ids(host,&p.snippets),
        "resolvedScripts":resolve_connect_scripts_for_host(host,&p.snippets).iter().map(snippet_summary).collect::<Vec<_>>()}));
    }
    let mut ids = Vec::new();
    for raw in notes::strings(a, "scriptIds")?.ok_or("scriptIds is required.")? {
        let key = raw.trim();
        if key.is_empty() || ids.iter().any(|v| v == key) {
            continue;
        }
        if !p.snippets.iter().any(|s| s.id == key && on_connect(s)) {
            return Err(format!(
                "Script \"{key}\" is not an onConnect automation script."
            ));
        }
        ids.push(key.to_owned());
    }
    host.connect_script_ids = Some(ids);
    Ok(json!({"ok":true,"hostId":id,"connectScriptIds":host.connect_script_ids}))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn call(p: &mut SyncPayload, tool: &str, a: Value) -> Value {
        apply_catalog_tool(p, tool, &a).unwrap()
    }

    #[test]
    fn malformed_or_wrong_kind_requests_leave_both_collections_unchanged() {
        let mut p = SyncPayload::default();
        p.hosts.push(Host {
            id: "h".into(),
            ..Default::default()
        });
        let created = call(
            &mut p,
            "snippets_create",
            json!({"label":" Demo ","command":" echo ok ","multiLineRunMode":"lineDelay","noAutoRun":"yes"}),
        );
        let row = &created["snippet"];
        assert_eq!(row["command"], " echo ok ");
        assert_eq!(row["multiLineRunMode"], "lineDelay");
        assert_eq!(row["noAutoRun"], true);
        let before = p.clone();
        for (name, args, reason) in [
            (
                "scripts_create",
                json!({"command":"ok"}),
                "label is required.",
            ),
            (
                "scripts_create",
                json!({"label":"x","command":" "}),
                "command is required.",
            ),
            (
                "scripts_create",
                json!({"label":"x","content":"a","trigger":"onOutput"}),
                "triggerPattern is required",
            ),
            (
                "scripts_create",
                json!({"label":"x","content":"a","trigger":"onOutput","triggerPattern":"["}),
                "triggerPattern is not a valid regex",
            ),
            (
                "snippets_update",
                json!({"snippetId":row["id"],"label":"new","tags":"[invalid"}),
                "tags must be valid JSON array.",
            ),
            (
                "scripts_delete",
                json!({"scriptId":row["id"]}),
                "was not found",
            ),
            (
                "scripts_update",
                json!({"scriptId":row["id"],"command":"bad"}),
                "was not found",
            ),
            (
                "host_connect_scripts_set",
                json!({"hostId":"h","scriptIds":[row["id"]]}),
                "is not an onConnect",
            ),
        ] {
            let result = call(&mut p, name, args);
            assert!(
                result["error"].as_str().unwrap().contains(reason),
                "{result}"
            );
            assert!(p == before);
        }
    }
    #[test]
    fn scopes_and_ordered_queues_follow_script_edits() {
        let mut p = SyncPayload::default();
        for id in ["h", "b"] {
            p.hosts.push(Host {
                id: id.into(),
                ..Default::default()
            });
        }
        let a = call(
            &mut p,
            "scripts_create",
            json!({"label":"a","content":"source","trigger":"onConnect","targetsAllHosts":"yes","targets":42}),
        );
        let id = &a["script"]["id"];
        assert_eq!(a["script"]["language"], "javascript");
        assert!(a["script"].get("targetGroups").is_none());
        let b = call(
            &mut p,
            "scripts_targets_set",
            json!({"scriptId":id,"targetGroups":["/a/b","a//b"],"targets":"h"}),
        );
        assert_eq!(b["script"]["targetsAllHosts"], false);
        assert_eq!(b["script"]["targetGroups"], json!(["a/b"]));
        assert_eq!(json!(p.hosts[0].connect_script_ids), json!([id]));
        let c = call(
            &mut p,
            "scripts_update",
            json!({"scriptId":id,"targets":"[\"b\"]","targetGroups":""}),
        );
        assert_eq!(c["script"]["targetGroups"], json!([]));
        assert_eq!(p.hosts[0].connect_script_ids, Some(vec![]));
        assert_eq!(json!(p.hosts[1].connect_script_ids), json!([id]));
        let q = call(
            &mut p,
            "host_connect_scripts_set",
            json!({"hostId":"h","scriptIds":[id,id]}),
        );
        assert_eq!(q["connectScriptIds"], json!([id]));
        call(
            &mut p,
            "scripts_update",
            json!({"scriptId":id,"trigger":"manual"}),
        );
        assert!(p.hosts.iter().all(|h| h.connect_script_ids == Some(vec![])));
        p.hosts[0].login_script_id = Some(id.as_str().unwrap().into());
        assert_eq!(
            call(&mut p, "snippets_delete", json!({"snippetId":id}))["snippetId"],
            *id
        );
        assert!(p.hosts[0].login_script_id.is_none());
        assert!(p.snippets.is_empty());
        let guide = script_reference();
        for term in [
            "await main()",
            "nct.screen.waitForRegex",
            "nct.dialog.form",
            "nct.progress",
            "host_connect_scripts_set",
            "## Minimal template",
        ] {
            assert!(guide["reference"].as_str().unwrap().contains(term));
        }
    }
}
