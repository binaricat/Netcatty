//! Permission grant rules, matching, sanitization, capability index, and disk
//! persistence ported 1:1 from `infrastructure/ai/harness/permissionGrants.ts`
//! and `application/state/useAIPermissionGrantsState.ts`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use parking_lot::RwLock;
use regex::RegexBuilder;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::shell_grant::{build_always_allow_command_patterns, extract_grantable_shell_command_segments};

pub const HIGH_RISK_REMOTE_DESKTOP_CAPABILITY_ID: &str = "harness.remote_desktop.act:high-risk";
pub(super) const SHARE_SCREENSHOT: &str = "Share screenshot with model";

pub const PERMISSION_GRANTS_FILE_NAME: &str = "ai-permission-grants.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionGrantRule {
    pub id: String,
    pub capability_id: String,
    pub session_pattern: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_pattern: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args_pattern: Option<HashMap<String, String>>,
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct PermissionGrantMatchContext<'a> {
    pub capability_id: &'a str,
    pub session_id: Option<&'a str>,
    pub host_id: Option<&'a str>,
    pub chat_session_id: Option<&'a str>,
    pub hostname: Option<&'a str>,
    pub args: Option<&'a Value>,
}

static TOOL_NAME_TO_CAPABILITY: LazyLock<HashMap<&'static str, &'static str>> =
    LazyLock::new(|| {
        HashMap::from([
            ("get_environment", "session.environment"),
            ("list_attachments", "attachment.list"),
            ("read_attachment", "attachment.read"),
            ("session_reconnect", "session.reconnect"),
            ("session_recover", "session.recover"),
            ("session_close", "session.close"),
            ("terminal_execute", "terminal.execute"),
            ("terminal_execute_bulk", "terminal.executeBulk"),
            ("terminal_start", "terminal.start"),
            ("terminal_start_bulk", "terminal.startBulk"),
            ("terminal_poll", "terminal.poll"),
            ("terminal_poll_bulk", "terminal.pollBulk"),
            ("terminal_stop", "terminal.stop"),
            ("terminal_stop_bulk", "terminal.stopBulk"),
            ("sftp_list", "sftp.list"),
            ("sftp_read_file", "sftp.read"),
            ("sftp_write_file", "sftp.write"),
            ("sftp_download", "sftp.download"),
            ("sftp_upload", "sftp.upload"),
            ("sftp_stat", "sftp.stat"),
            ("sftp_home", "sftp.home"),
            ("sftp_mkdir", "sftp.mkdir"),
            ("sftp_delete", "sftp.delete"),
            ("sftp_rename", "sftp.rename"),
            ("sftp_chmod", "sftp.chmod"),
            ("host_get", "vault.host.get"),
            ("vault_hosts_list", "vault.host.list"),
            ("host_open", "vault.host.open"),
            ("vault_hosts_create", "vault.hosts.create"),
            ("vault_hosts_update", "vault.host.update"),
            ("vault_hosts_delete", "vault.host.delete"),
            ("vault_hosts_import", "vault.host.import"),
            ("host_notes_get", "vault.host.notes.get"),
            ("host_notes_set", "vault.host.notes.set"),
            ("vault_notes_list", "vault.note.list"),
            ("vault_notes_get", "vault.note.get"),
            ("vault_notes_create", "vault.note.create"),
            ("vault_notes_update", "vault.note.update"),
            ("vault_notes_delete", "vault.note.delete"),
            ("vault_notes_import", "vault.note.import"),
            ("vault_identities_list", "vault.identity.list"),
            ("vault_proxy_profiles_list", "vault.proxyProfile.list"),
            ("vault_groups_list", "vault.group.list"),
            ("vault_groups_create", "vault.group.create"),
            ("vault_groups_update", "vault.group.update"),
            ("vault_groups_delete", "vault.group.delete"),
            ("snippets_list", "vault.snippets.list"),
            ("snippets_get", "vault.snippets.get"),
            ("snippets_run", "vault.snippets.run"),
            ("snippets_create", "vault.snippets.create"),
            ("snippets_update", "vault.snippets.update"),
            ("snippets_delete", "vault.snippets.delete"),
            ("scripts_list", "vault.scripts.list"),
            ("scripts_get", "vault.scripts.get"),
            ("scripts_create", "vault.scripts.create"),
            ("scripts_update", "vault.scripts.update"),
            ("scripts_delete", "vault.scripts.delete"),
            ("scripts_run", "vault.scripts.run"),
            ("scripts_reference", "vault.scripts.reference"),
            ("scripts_runs_list", "vault.scripts.runs.list"),
            ("scripts_run_stop", "vault.scripts.run.stop"),
            ("scripts_run_pause", "vault.scripts.run.pause"),
            ("scripts_run_resume", "vault.scripts.run.resume"),
            ("scripts_targets_set", "vault.scripts.targets.set"),
            ("host_connect_scripts_list", "vault.host.connectScripts.list"),
            ("host_connect_scripts_set", "vault.host.connectScripts.set"),
            ("portforward_rules_list", "portforward.rules.list"),
            ("portforward_tunnels_list", "portforward.tunnels.list"),
            ("portforward_rules_create", "portforward.rules.create"),
            ("portforward_rules_update", "portforward.rules.update"),
            ("portforward_rules_duplicate", "portforward.rules.duplicate"),
            ("portforward_rules_delete", "portforward.rules.delete"),
            ("portforward_start", "portforward.start"),
            ("portforward_stop", "portforward.stop"),
            ("tool_output_read", "harness.tool_output.read"),
            ("workspace_get_info", "harness.workspace.get_info"),
            ("workspace_get_session_info", "harness.workspace.get_session_info"),
            ("terminal_read_context", "harness.terminal.read_context"),
            ("remote_desktop_read_screen", "harness.remote_desktop.read_screen"),
            ("remote_desktop_act", "harness.remote_desktop.act"),
            ("web_search", "harness.web.search"),
            ("url_fetch", "harness.url.fetch"),
        ])
    });

static RPC_METHOD_TO_CAPABILITY: LazyLock<HashMap<&'static str, &'static str>> =
    LazyLock::new(|| {
        HashMap::from([
            ("netcatty/getContext", "session.environment"),
            ("netcatty/listAttachments", "attachment.list"),
            ("netcatty/readAttachment", "attachment.read"),
            ("session/reconnect", "session.reconnect"),
            ("session/recover", "session.recover"),
            ("session/close", "session.close"),
            ("netcatty/exec", "terminal.execute"),
            ("netcatty/execBulk", "terminal.executeBulk"),
            ("public/terminalExecuteBulk", "terminal.executeBulk"),
            ("netcatty/jobStart", "terminal.start"),
            ("netcatty/jobStartBulk", "terminal.startBulk"),
            ("public/terminalStartBulk", "terminal.startBulk"),
            ("netcatty/jobPoll", "terminal.poll"),
            ("netcatty/jobStop", "terminal.stop"),
            ("netcatty/sftp/list", "sftp.list"),
            ("netcatty/sftp/read", "sftp.read"),
            ("netcatty/sftp/write", "sftp.write"),
            ("netcatty/sftp/download", "sftp.download"),
            ("netcatty/sftp/upload", "sftp.upload"),
            ("netcatty/sftp/stat", "sftp.stat"),
            ("netcatty/sftp/home", "sftp.home"),
            ("netcatty/sftp/mkdir", "sftp.mkdir"),
            ("netcatty/sftp/delete", "sftp.delete"),
            ("netcatty/sftp/rename", "sftp.rename"),
            ("netcatty/sftp/chmod", "sftp.chmod"),
            ("vault/host/get", "vault.host.get"),
            ("vault/hosts/list", "vault.host.list"),
            ("vault/hosts/create", "vault.hosts.create"),
            ("vault/hosts/update", "vault.host.update"),
            ("vault/hosts/delete", "vault.host.delete"),
            ("vault/hosts/import", "vault.host.import"),
            ("vault/host/notes/get", "vault.host.notes.get"),
            ("vault/host/notes/set", "vault.host.notes.set"),
            ("vault/notes/list", "vault.note.list"),
            ("vault/notes/get", "vault.note.get"),
            ("vault/notes/create", "vault.note.create"),
            ("vault/notes/update", "vault.note.update"),
            ("vault/notes/delete", "vault.note.delete"),
            ("vault/notes/import", "vault.note.import"),
            ("vault/identities/list", "vault.identity.list"),
            ("vault/proxyProfiles/list", "vault.proxyProfile.list"),
            ("vault/groups/list", "vault.group.list"),
            ("vault/groups/create", "vault.group.create"),
            ("vault/groups/update", "vault.group.update"),
            ("vault/groups/delete", "vault.group.delete"),
            ("vault/snippets/list", "vault.snippets.list"),
            ("vault/snippets/get", "vault.snippets.get"),
            ("vault/snippets/run", "vault.snippets.run"),
            ("vault/snippets/create", "vault.snippets.create"),
            ("vault/snippets/update", "vault.snippets.update"),
            ("vault/snippets/delete", "vault.snippets.delete"),
            ("vault/scripts/list", "vault.scripts.list"),
            ("vault/scripts/get", "vault.scripts.get"),
            ("vault/scripts/create", "vault.scripts.create"),
            ("vault/scripts/update", "vault.scripts.update"),
            ("vault/scripts/delete", "vault.scripts.delete"),
            ("vault/scripts/run", "vault.scripts.run"),
            ("vault/scripts/reference", "vault.scripts.reference"),
            ("vault/scripts/runs/list", "vault.scripts.runs.list"),
            ("vault/scripts/run/stop", "vault.scripts.run.stop"),
            ("vault/scripts/run/pause", "vault.scripts.run.pause"),
            ("vault/scripts/run/resume", "vault.scripts.run.resume"),
            ("vault/scripts/targets/set", "vault.scripts.targets.set"),
            ("vault/host/connectScripts/list", "vault.host.connectScripts.list"),
            ("vault/host/connectScripts/set", "vault.host.connectScripts.set"),
            ("portforward/rules/list", "portforward.rules.list"),
            ("portforward/tunnels/list", "portforward.tunnels.list"),
            ("portforward/rules/create", "portforward.rules.create"),
            ("portforward/rules/update", "portforward.rules.update"),
            ("portforward/rules/duplicate", "portforward.rules.duplicate"),
            ("portforward/rules/delete", "portforward.rules.delete"),
            ("portforward/start", "portforward.start"),
            ("portforward/stop", "portforward.stop"),
            ("netcatty/readContext", "harness.terminal.read_context"),
            ("netcatty/readRemoteScreen", "harness.remote_desktop.read_screen"),
        ])
    });

static FRESH_APPROVAL_ONLY_CAPABILITIES: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    HashSet::from([
        HIGH_RISK_REMOTE_DESKTOP_CAPABILITY_ID,
        SHARE_SCREENSHOT,
        "terminal.executeBulk",
        "terminal.startBulk",
        "terminal_execute_bulk",
        "terminal_start_bulk",
    ])
});

pub fn is_fresh_approval_only_capability(capability_id: Option<&str>) -> bool {
    capability_id.is_some_and(|id| {
        FRESH_APPROVAL_ONLY_CAPABILITIES.contains(id) || is_plugin_sidebar_tool(id)
    })
}

// Sidebar tool names are minted by the host. Their short prefix is suitable
// for model routing only, never a durable permission across plugin installs,
// runtime replacements or registrations. Do not catch unrelated capabilities.
pub(super) fn is_plugin_sidebar_tool(id: &str) -> bool {
    let Some((prefix, name)) = id.strip_prefix("plugin_").and_then(|s| s.split_once('_')) else {
        return false;
    };
    prefix.len() == 6
        && prefix
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

pub fn resolve_capability_id(tool_or_rpc_name: &str) -> String {
    if let Some(&cap) = TOOL_NAME_TO_CAPABILITY.get(tool_or_rpc_name) {
        return cap.to_string();
    }
    if let Some(&cap) = RPC_METHOD_TO_CAPABILITY.get(tool_or_rpc_name) {
        return cap.to_string();
    }
    tool_or_rpc_name.to_string()
}

pub fn capability_supports_command_pattern_grant(capability_id: &str) -> bool {
    matches!(capability_id, "terminal.execute" | "terminal.start")
}

pub fn pattern_matches(pattern: &str, value: &str) -> bool {
    if pattern.is_empty() {
        return false;
    }
    if pattern == "*" {
        return true;
    }
    if let Some(rest) = pattern.strip_prefix("host:") {
        return glob_or_regex_match(rest, value);
    }
    glob_or_regex_match(pattern, value)
}

fn glob_or_regex_match(pattern: &str, value: &str) -> bool {
    if let Some(rest) = pattern.strip_prefix('/') {
        if let Some(last_slash) = rest.rfind('/') {
            let body = &rest[..last_slash];
            let flags = &rest[last_slash + 1..];
            let mut builder = RegexBuilder::new(body);
            for flag in flags.chars() {
                match flag {
                    'i' => {
                        builder.case_insensitive(true);
                    }
                    'm' => {
                        builder.multi_line(true);
                    }
                    's' => {
                        builder.dot_matches_new_line(true);
                    }
                    _ => {}
                }
            }
            return builder.build().is_ok_and(|re| re.is_match(value));
        }
    }

    if !pattern.contains('*') && !pattern.contains('?') {
        return value == pattern;
    }

    // OpenCode Wildcard.match semantics (trailing " *" allows optional args).
    let mut escaped = String::with_capacity(pattern.len() * 2);
    for ch in pattern.chars() {
        match ch {
            '*' => escaped.push_str(".*"),
            '?' => escaped.push('.'),
            '.' | '+' | '^' | '$' | '{' | '}' | '(' | ')' | '|' | '[' | ']' | '\\' => {
                escaped.push('\\');
                escaped.push(ch);
            }
            _ => escaped.push(ch),
        }
    }
    if let Some(prefix) = escaped.strip_suffix(" .*") {
        escaped = format!("{prefix}( .*)?");
    }
    RegexBuilder::new(&format!("^{escaped}$"))
        .dot_matches_new_line(true)
        .build()
        .is_ok_and(|re| re.is_match(value))
}

fn rule_matches_target(rule: &PermissionGrantRule, ctx: &PermissionGrantMatchContext<'_>) -> bool {
    if let Some(host_id) = rule.session_pattern.strip_prefix("host:") {
        let opens_this_host = ctx.capability_id == "vault.host.open"
            && ctx
                .args
                .and_then(|a| a.get("hostId"))
                .and_then(Value::as_str)
                == Some(host_id);
        return !host_id.is_empty()
            && ctx.host_id == Some(host_id)
            && (ctx.session_id.is_some() || opens_this_host);
    }
    rule.capability_id != "*" && rule.session_pattern != "host:"
}

fn rule_matches_capability(
    rule: &PermissionGrantRule,
    ctx: &PermissionGrantMatchContext<'_>,
) -> bool {
    (rule.capability_id == ctx.capability_id || rule.capability_id == "*")
        && rule_matches_target(rule, ctx)
}

fn value_to_js_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

fn args_pattern_matches(
    args_pattern: Option<&HashMap<String, String>>,
    args: Option<&Value>,
) -> bool {
    let Some(pattern_map) = args_pattern else {
        return true;
    };
    let Some(obj) = args.and_then(Value::as_object) else {
        return false;
    };
    for (key, pattern) in pattern_map {
        let Some(val) = obj.get(key) else {
            return false;
        };
        if !pattern_matches(pattern, &value_to_js_string(val)) {
            return false;
        }
    }
    true
}

fn match_command_pattern_grants<'a>(
    rules: &'a [PermissionGrantRule],
    ctx: &PermissionGrantMatchContext<'_>,
    command: &str,
) -> Option<&'a PermissionGrantRule> {
    let segments = extract_grantable_shell_command_segments(command);
    if segments.is_empty() {
        return None;
    }

    let eligible: Vec<&PermissionGrantRule> = rules
        .iter()
        .filter(|rule| {
            rule_matches_capability(rule, ctx)
                && rule
                    .command_pattern
                    .as_deref()
                    .is_some_and(|p| !p.is_empty())
                && args_pattern_matches(rule.args_pattern.as_ref(), ctx.args)
        })
        .collect();
    if eligible.is_empty() {
        return None;
    }

    let mut first_match: Option<&PermissionGrantRule> = None;
    for segment in &segments {
        let matched = eligible.iter().copied().find(|rule| {
            rule.command_pattern
                .as_deref()
                .is_some_and(|p| pattern_matches(p, segment))
        })?;
        if first_match.is_none() {
            first_match = Some(matched);
        }
    }
    first_match
}

pub fn match_permission_grant<'a>(
    rules: &'a [PermissionGrantRule],
    ctx: &PermissionGrantMatchContext<'_>,
) -> Option<&'a PermissionGrantRule> {
    if is_fresh_approval_only_capability(Some(ctx.capability_id)) {
        return None;
    }
    if rules.is_empty() {
        return None;
    }

    let command = ctx
        .args
        .and_then(|a| a.get("command"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if !command.is_empty() {
        if let Some(matched) = match_command_pattern_grants(rules, ctx, command) {
            return Some(matched);
        }
    }

    for rule in rules {
        if !rule_matches_capability(rule, ctx) {
            continue;
        }
        if rule
            .command_pattern
            .as_deref()
            .is_some_and(|p| !p.is_empty())
        {
            continue;
        }
        if !args_pattern_matches(rule.args_pattern.as_ref(), ctx.args) {
            continue;
        }
        return Some(rule);
    }

    None
}

pub fn list_grantable_capability_ids() -> &'static [String] {
    &crate::ai_catalog::tool_name_index().grantable_capability_ids
}

pub fn new_grant_rule(capability_id: &str, created_at: i64) -> PermissionGrantRule {
    PermissionGrantRule {
        id: create_permission_grant_id(),
        capability_id: capability_id.to_owned(),
        session_pattern: "*".to_owned(),
        command_pattern: None,
        args_pattern: None,
        created_at,
        note: None,
    }
}

pub fn export_permission_grants(rules: &[PermissionGrantRule]) -> String {
    serde_json::to_string_pretty(rules).unwrap_or_else(|_| "[]".to_owned())
}

pub fn create_permission_grant_id() -> String {
    let now = chrono::Utc::now().timestamp_millis();
    let suffix = &uuid::Uuid::new_v4().simple().to_string()[..6];
    format!("grant_{now}_{suffix}")
}

pub fn sanitize_permission_grants(raw: &Value) -> Vec<PermissionGrantRule> {
    let Some(items) = raw.as_array() else {
        return Vec::new();
    };
    let mut result = Vec::new();
    for entry in items {
        let Some(obj) = entry.as_object() else {
            continue;
        };
        let capability_id = obj
            .get("capabilityId")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if capability_id.is_empty() || is_fresh_approval_only_capability(Some(capability_id)) {
            continue;
        }
        let id = obj
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(64).collect::<String>())
            .unwrap_or_else(create_permission_grant_id);
        let session_pattern = obj
            .get("sessionPattern")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("*")
            .to_string();
        let created_at = obj
            .get("createdAt")
            .and_then(Value::as_i64)
            .unwrap_or_else(|| chrono::Utc::now().timestamp_millis());
        let command_pattern = obj
            .get("commandPattern")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let args_pattern = obj
            .get("argsPattern")
            .and_then(Value::as_object)
            .map(|map| {
                let mut out = HashMap::new();
                for (k, v) in map {
                    if let Some(s) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        out.insert(k.clone(), s.to_string());
                    }
                }
                out
            })
            .filter(|m| !m.is_empty());
        let note = obj
            .get("note")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(240).collect::<String>());

        result.push(PermissionGrantRule {
            id,
            capability_id: capability_id.to_string(),
            session_pattern,
            command_pattern,
            args_pattern,
            created_at,
            note,
        });
    }
    result
}

pub fn build_grants_from_approval(
    capability_id: &str,
    args: &Value,
    _chat_session_id: Option<&str>,
) -> Vec<PermissionGrantRule> {
    if is_fresh_approval_only_capability(Some(capability_id)) {
        return Vec::new();
    }
    let session_pattern = "*".to_string();
    let created_at = chrono::Utc::now().timestamp_millis();

    if capability_supports_command_pattern_grant(capability_id) {
        let command = args
            .get("command")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if !command.is_empty() {
            let patterns = build_always_allow_command_patterns(command);
            if patterns.is_empty() {
                return Vec::new();
            }
            return patterns
                .into_iter()
                .map(|command_pattern| PermissionGrantRule {
                    id: create_permission_grant_id(),
                    capability_id: capability_id.to_string(),
                    session_pattern: session_pattern.clone(),
                    command_pattern: Some(command_pattern),
                    args_pattern: None,
                    created_at,
                    note: None,
                })
                .collect();
        }
    }

    vec![PermissionGrantRule {
        id: create_permission_grant_id(),
        capability_id: capability_id.to_string(),
        session_pattern,
        command_pattern: None,
        args_pattern: None,
        created_at,
        note: None,
    }]
}

pub fn build_grant_from_approval(
    capability_id: &str,
    args: &Value,
    chat_session_id: Option<&str>,
) -> Option<PermissionGrantRule> {
    build_grants_from_approval(capability_id, args, chat_session_id)
        .into_iter()
        .next()
}

// ---------------------------------------------------------------------------
// Active in-memory grants + profile disk storage (`ai-permission-grants.json`)
// ---------------------------------------------------------------------------

static ACTIVE_RULES: LazyLock<RwLock<Vec<PermissionGrantRule>>> =
    LazyLock::new(|| RwLock::new(Vec::new()));

// Hold through publication so a refresh cannot publish a pre-commit snapshot.
static STORAGE_PATH: parking_lot::Mutex<Option<PathBuf>> = parking_lot::Mutex::new(None);

pub fn set_active_permission_grants(rules: Vec<PermissionGrantRule>) {
    *ACTIVE_RULES.write() = rules;
}

pub fn get_active_permission_grants() -> Vec<PermissionGrantRule> {
    ACTIVE_RULES.read().clone()
}

pub fn configure_permission_grants_dir(settings_dir: Option<PathBuf>) {
    let path = settings_dir.map(|d| d.join(PERMISSION_GRANTS_FILE_NAME));
    let mut storage = STORAGE_PATH.lock();
    *storage = path;
    let rules = storage.as_deref().map(read_permission_grants_file).unwrap_or_default();
    set_active_permission_grants(rules);
}

pub fn permission_grants_file_path(settings_dir: &Path) -> PathBuf {
    settings_dir.join(PERMISSION_GRANTS_FILE_NAME)
}

pub fn read_permission_grants_file(path: &Path) -> Vec<PermissionGrantRule> {
    load_grants(path).unwrap_or_default()
}

fn load_grants(path: &Path) -> std::io::Result<Vec<PermissionGrantRule>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    Ok(sanitize_permission_grants(&serde_json::from_slice(&bytes)?))
}

// Lock a stable sibling: replacing the JSON changes its inode.
fn lock_grants(path: &Path) -> std::io::Result<std::fs::File> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let lock = std::fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path.with_extension("json.lock"))?;
    lock.lock()?;
    Ok(lock)
}

/// A deleted grants file must not bring back a previously migrated legacy list.
pub fn migrate_legacy_grants(path: &Path, rules: &[PermissionGrantRule]) -> std::io::Result<()> {
    let lock = lock_grants(path)?;
    if lock.metadata()?.len() == 0 {
        if !path.try_exists()? {
            replace_grants(path, rules)?;
        }
        lock.set_len(1)?;
    }
    Ok(())
}

pub fn write_permission_grants_file(
    path: &Path,
    rules: &[PermissionGrantRule],
) -> std::io::Result<()> {
    let _lock = lock_grants(path)?;
    replace_grants(path, rules)
}

pub fn save_permission_grants_if_unchanged(
    path: &Path,
    expected: &[PermissionGrantRule],
    rules: &[PermissionGrantRule],
) -> std::io::Result<()> {
    let storage = STORAGE_PATH.lock();
    let _lock = lock_grants(path)?;
    if load_grants(path)? != expected {
        return Err(std::io::ErrorKind::WouldBlock.into());
    }
    replace_grants(path, rules)?;
    if storage.as_deref() == Some(path) {
        set_active_permission_grants(rules.to_vec());
    }
    Ok(())
}

fn replace_grants(path: &Path, rules: &[PermissionGrantRule]) -> std::io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_vec_pretty(rules)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    std::fs::write(&tmp, data)?;
    std::fs::rename(tmp, path)?;
    Ok(())
}

/// Reload active permission grants from the configured profile storage file if set.
pub fn refresh_permission_grants_from_storage() {
    let storage = STORAGE_PATH.lock();
    if let Some(p) = storage.as_deref() {
        set_active_permission_grants(read_permission_grants_file(p));
    }
}

/// Append a grant rule, updating both active in-memory rules and disk persistence if configured.
pub fn add_permission_grant_to_dir(
    settings_dir: Option<&Path>,
    rule: PermissionGrantRule,
) -> Vec<PermissionGrantRule> {
    if is_fresh_approval_only_capability(Some(&rule.capability_id)) {
        return get_active_permission_grants();
    }
    let storage = STORAGE_PATH.lock();
    let path = settings_dir
        .map(permission_grants_file_path)
        .or_else(|| storage.clone());
    let Ok(_lock) = path.as_deref().map(lock_grants).transpose() else {
        return get_active_permission_grants();
    };
    let mut rules = match &path {
        Some(p) => match load_grants(p) {
            Ok(rules) => rules,
            Err(_) => return get_active_permission_grants(),
        },
        None => get_active_permission_grants(),
    };
    let duplicate = rules.iter().any(|existing| {
        existing.capability_id == rule.capability_id
            && existing.session_pattern == rule.session_pattern
            && existing.command_pattern == rule.command_pattern
            && existing.args_pattern == rule.args_pattern
    });
    if !duplicate {
        rules.push(rule);
    }
    if let Some(p) = &path {
        if replace_grants(p, &rules).is_err() {
            return get_active_permission_grants();
        }
    }
    if storage.is_none() || *storage == path {
        set_active_permission_grants(rules.clone());
    }
    rules
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn resolves_tool_and_rpc_names_and_blocks_fresh_approval_only() {
        assert_eq!(resolve_capability_id("terminal_execute"), "terminal.execute");
        assert_eq!(resolve_capability_id("netcatty/exec"), "terminal.execute");
        assert_eq!(
            resolve_capability_id("terminal_execute_bulk"),
            "terminal.executeBulk"
        );
        assert_eq!(
            resolve_capability_id("terminal_start_bulk"),
            "terminal.startBulk"
        );
        assert!(is_fresh_approval_only_capability(Some(
            "terminal.executeBulk"
        )));
        assert!(is_fresh_approval_only_capability(Some(
            "terminal.startBulk"
        )));
        assert!(is_fresh_approval_only_capability(Some(
            HIGH_RISK_REMOTE_DESKTOP_CAPABILITY_ID
        )));
        assert!(!is_fresh_approval_only_capability(Some("terminal.execute")));
    }

    #[test]
    fn scoped_plugin_tools_cannot_persist_or_reuse_grants() {
        let name = crate::plugin_host::ai_broker::sidebar::build_qualified_tool_name(
            "org.example.notebook",
            "find_Section-2",
        );
        assert!(is_fresh_approval_only_capability(Some(&name)));
        assert!(build_grants_from_approval(&name, &json!({}), None).is_empty());
        let mut grants = build_grants_from_approval("sftp.write", &json!({}), None);
        let ctx = PermissionGrantMatchContext {
            capability_id: &name,
            ..Default::default()
        };
        for saved in ["*", &name] {
            grants[0].capability_id = saved.to_owned();
            assert!(match_permission_grant(&grants, &ctx).is_none());
        }
        assert!(is_fresh_approval_only_capability(Some(&format!(
            "plugin_abcdef_{}",
            "n".repeat(64)
        ))));
        for unrelated in [
            "plugin_tool",
            "plugin_A12345_a",
            "plugin_12345_a",
            "plugin_1234567_a",
            "plugin_abcdeg_test",
            "plugin_123456_",
            "plugin_123456_a.b",
            "other_plugin_123456_a",
            &format!("plugin_123456_{}", "n".repeat(65)),
        ] {
            assert!(
                !is_fresh_approval_only_capability(Some(unrelated)),
                "{unrelated}"
            );
        }
    }

    #[test]
    fn builds_and_matches_command_prefix_and_host_scoped_grants() {
        let grants = build_grants_from_approval(
            "terminal.execute",
            &json!({ "command": "git status -s && ls -la" }),
            Some("chat-1"),
        );
        assert_eq!(grants.len(), 2);
        assert_eq!(grants[0].command_pattern.as_deref(), Some("git status *"));
        assert_eq!(grants[1].command_pattern.as_deref(), Some("ls *"));

        // Both segments covered -> matches
        assert!(match_permission_grant(
            &grants,
            &PermissionGrantMatchContext {
                capability_id: "terminal.execute",
                session_id: Some("sess-1"),
                args: Some(&json!({ "command": "git status && ls /tmp" })),
                ..Default::default()
            }
        )
        .is_some());

        // Second segment NOT covered -> rejected
        assert!(match_permission_grant(
            &grants,
            &PermissionGrantMatchContext {
                capability_id: "terminal.execute",
                session_id: Some("sess-1"),
                args: Some(&json!({ "command": "git status && rm foo" })),
                ..Default::default()
            }
        )
        .is_none());

        // Host-scoped grant matches only the matching hostId
        let host_rule = PermissionGrantRule {
            id: "g-host".into(),
            capability_id: "sftp.write".into(),
            session_pattern: "host:prod-1".into(),
            command_pattern: None,
            args_pattern: None,
            created_at: 1,
            note: None,
        };
        assert!(match_permission_grant(
            &[host_rule.clone()],
            &PermissionGrantMatchContext {
                capability_id: "sftp.write",
                session_id: Some("sess-1"),
                host_id: Some("prod-1"),
                ..Default::default()
            }
        )
        .is_some());
        assert!(match_permission_grant(
            &[host_rule],
            &PermissionGrantMatchContext {
                capability_id: "sftp.write",
                session_id: Some("sess-1"),
                host_id: Some("staging-2"),
                ..Default::default()
            }
        )
        .is_none());
    }

    #[test]
    fn bulk_and_high_risk_never_build_or_match_remembered_grants() {
        assert!(build_grants_from_approval(
            "terminal.executeBulk",
            &json!({ "command": "uptime" }),
            None
        )
        .is_empty());

        let sanitized = sanitize_permission_grants(&json!([
            { "capabilityId": "terminal.executeBulk", "sessionPattern": "*" },
            { "capabilityId": "terminal.startBulk", "sessionPattern": "*" },
            { "capabilityId": "harness.remote_desktop.act:high-risk", "sessionPattern": "*" },
            { "capabilityId": "sftp.write", "sessionPattern": "*" }
        ]));
        assert_eq!(sanitized.len(), 1);
        assert_eq!(sanitized[0].capability_id, "sftp.write");

        let wildcard = PermissionGrantRule {
            id: "g-all".into(),
            capability_id: "*".into(),
            session_pattern: "host:h1".into(),
            command_pattern: None,
            args_pattern: None,
            created_at: 1,
            note: None,
        };
        assert!(match_permission_grant(
            &[wildcard],
            &PermissionGrantMatchContext {
                capability_id: "terminal.executeBulk",
                session_id: Some("s1"),
                host_id: Some("h1"),
                ..Default::default()
            }
        )
        .is_none());
    }

    #[test]
    fn settings_grants_follow_electron_import_export_and_catalog_rules() {
        let grantable = list_grantable_capability_ids();
        assert_eq!(grantable.len(), 43);
        assert_eq!(grantable[0], "harness.remote_desktop.act");
        assert!(sanitize_permission_grants(&json!({ "grants": [] })).is_empty());
        let rules = sanitize_permission_grants(&json!([
            {"id":" g1 ","capabilityId":"terminal.execute","sessionPattern":" ","commandPattern":"ls *","note":" list ","createdAt":5},
            {"capabilityId":"terminal.executeBulk"},
            {"id":"x","capabilityId":"  "}
        ]));
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].id, "g1");
        assert_eq!(rules[0].session_pattern, "*");
        assert_eq!(rules[0].command_pattern.as_deref(), Some("ls *"));
        assert_eq!(rules[0].note.as_deref(), Some("list"));
        let exported = export_permission_grants(&rules);
        assert!(exported.starts_with("[\n  {"));
        assert_eq!(sanitize_permission_grants(&serde_json::from_str(&exported).unwrap()), rules);
        let manual = new_grant_rule("terminal.execute", 7);
        assert!(manual.id.starts_with("grant_"));
        assert_eq!(manual.session_pattern, "*");
        assert_eq!(manual.created_at, 7);
    }

    #[test]
    fn disk_persistence_round_trips_and_sanitizes() {
        let dir = tempfile::tempdir().unwrap();
        let rule = build_grant_from_approval(
            "terminal.execute",
            &json!({ "command": "cargo test -p netcatty-ui" }),
            None,
        )
        .unwrap();
        let saved = add_permission_grant_to_dir(Some(dir.path()), rule.clone());
        assert_eq!(saved.len(), 1);
        let reloaded = read_permission_grants_file(&permission_grants_file_path(dir.path()));
        assert_eq!(reloaded.len(), 1);
        assert_eq!(reloaded[0].command_pattern.as_deref(), Some("cargo test *"));
    }
}
