//! Preferences only. Provider secrets use the sealed desktop view. Launch
//! commands and network listeners are not enabled by importing chat history.
use super::{seed::Reader, DomainError, Value};
use crate::models::SettingsDiskEnvelope;
use std::{
    path::{Path, PathBuf},
    time::SystemTime,
};

pub(super) const MCP_MODE: &str = "netcatty_ai_external_mcp_mode_v1";
pub(super) const CLIENT_PROFILE: &str = "external_mcp_stdio_profile";
pub(super) const MCP_ENABLED: &str = "netcatty_ai_external_mcp_enabled_v1";
pub(super) const HTTP_ENABLED: &str = "netcatty_ai_external_mcp_http_enabled_v1";
pub(super) const HTTP_CUSTOM: &str = "netcatty_ai_external_mcp_http_allow_custom_bind_v1";
pub(super) const AGENTS: &str = "netcatty_ai_external_agents_v1";
pub(super) const MCP_SERVERS: &str = "netcatty_ai_mcp_servers_v1";
pub(super) const RESELECT: [(&str, &str); 2] = [
    ("cattyReselect", "netcatty_catty_reselect_v1"),
    ("cattyTitleReselect", "netcatty_catty_title_reselect_v1"),
];

/// Only a successful probe on this attached profile can authorize a launch.
/// No serialized "available" flag, arguments or environment grant that authority.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct AgentProbe {
    command: String,
    source: String,
    version: String,
    approved_files: Option<Vec<AgentFile>>,
}

#[derive(PartialEq, serde::Serialize, serde::Deserialize)]
struct AgentFile {
    path: PathBuf,
    size: u64,
    modified: SystemTime,
}

fn agent_files(command: &str) -> Option<Vec<AgentFile>> {
    let path = Path::new(command);
    let launch = crate::cli_runtime::paths::agent_program(path).ok()?;
    [Some(path), (launch.executable != path).then_some(launch.executable.as_path())]
        .into_iter()
        .flatten()
        .map(|path| {
            let path = path.canonicalize().ok()?;
            let metadata = path.metadata().ok()?;
            metadata.is_file().then_some(AgentFile {
                path,
                size: metadata.len(),
                modified: metadata.modified().ok()?,
            })
        })
        .collect()
}

impl AgentProbe {
    fn from_check(row: &Value) -> Option<Self> {
        let command = row["command"].as_str()?;
        (row["available"] == true && Path::new(command).is_absolute()).then_some(Self {
            command: command.to_owned(),
            source: row["commandSource"].as_str()?.to_owned(),
            version: row["cliVersion"].as_str()?.to_owned(),
            approved_files: None,
        })
    }

    fn version_for(&self, row: &Value) -> Option<String> {
        (row["available"] == true
            && row["command"] == self.command
            && row["commandSource"] == self.source
            && self.approved_files.as_ref().is_none_or(|files| {
                agent_files(&self.command).as_ref() == Some(files)
            }))
            .then(|| self.version.clone())
    }
}

fn approval_slot(id: &str) -> String {
    format!("manual-agent-approval/{id}")
}

impl super::Desktop {
    pub(super) fn record_agent_probe(&self, row: &Value) {
        let Some(id) = row["id"].as_str() else { return };
        let Ok(mut probes) = self.agent_probes.lock() else { return };
        let previous = probes.remove(id);
        if let Some(mut probe) = AgentProbe::from_check(row) {
            if let Some(previous) = previous.filter(|previous| {
                previous.command == probe.command && previous.source == probe.source
            }) {
                probe.approved_files = previous.approved_files;
            }
            probes.insert(id.into(), probe);
        }
    }

    pub(super) fn verified_agent_version(&self, row: &Value) -> Result<Option<String>, DomainError> {
        let Some(id) = row["id"].as_str() else { return Ok(None) };
        let mut probes = self.agent_probes.lock().map_err(|_| super::invalid())?;
        if let Some(probe) = probes.get(id).filter(|probe| {
            row["command"] == probe.command && row["commandSource"] == probe.source
        }) {
            return Ok(probe.version_for(row));
        }
        if manual_path(row).is_none() || row["available"] != true {
            return Ok(None);
        }
        let Some(raw) = self.other.get_secret(&approval_slot(id))? else { return Ok(None) };
        let probe: AgentProbe = serde_json::from_str::<AgentProbe>(&raw).ok()
            .filter(|probe| probe.approved_files.is_some())
            .ok_or_else(|| DomainError::SecretStore("Invalid saved Agent approval.".into()))?;
        let version = probe.version_for(row);
        if version.is_some() {
            probes.insert(id.to_owned(), probe);
        }
        Ok(version)
    }

    pub(super) fn remember_manual_agent_check(&self, row: &Value) -> Result<(), DomainError> {
        let Some(id) = row["id"].as_str() else { return Ok(()) };
        let mut probes = self.agent_probes.lock().map_err(|_| super::invalid())?;
        let slot = approval_slot(id);
        let Some(command) = manual_path(row) else {
            return self.other.delete_secret(&slot);
        };
        let mut probe = AgentProbe::from_check(row).ok_or_else(super::invalid)?;
        probe.approved_files = Some(agent_files(command).ok_or_else(|| {
            DomainError::Validation("The selected Agent executable could not be verified.".into())
        })?);
        let stored = serde_json::to_string(&probe).map_err(|_| super::invalid())?;
        let saved = self.other.set_secret(&slot, &stored);
        probes.insert(id.into(), probe);
        saved
    }
}

impl super::FileVaultStore {
    /// Call only with the result of a local managed CLI check, after saving it.
    pub fn record_agent_probe(root: &std::path::Path, row: &Value) {
        if let Some(data) = super::active(root) {
            data.record_agent_probe(row);
        }
    }

    /// Record a successful explicit path check on this device, or revoke it on reset.
    pub fn remember_manual_agent_check(root: &Path, row: &Value) -> Result<(), DomainError> {
        match super::active(root) {
            Some(data) => data.remember_manual_agent_check(row),
            None => Ok(()),
        }
    }

    pub fn verified_desktop_agent_version(root: &Path, row: &Value) -> Option<String> {
        // Settings loading handles protected storage. Launch only from a loaded or checked probe.
        let data = super::active(root)?;
        let probes = data.agent_probes.lock().ok()?;
        probes.get(row["id"].as_str()?)?.version_for(row)
    }
}

fn managed_agent(row: &Value) -> Option<Value> {
    let id = row["id"].as_str()?;
    let key = id.strip_prefix("discovered_")?;
    if !matches!(
        key,
        "claude"
            | "codex"
            | "copilot"
            | "agy"
            | "cursor"
            | "opencode"
            | "grok"
            | "codebuddy"
            | "mimo"
    ) || row["sdkBackend"] != key
        || !(row["commandSource"] == "auto" || manual_path(row).is_some())
        || row["apiKey"].as_str().is_some_and(|s| !s.is_empty())
        || (key == "cursor" && row["cursorAuthMode"] != "cli-login")
    {
        return None;
    }
    // A custom environment can select a different endpoint or account.
    // Only CLI path hints that the native scanner replaces may be discarded.
    let path_hint = match key {
        "claude" => "CLAUDE_CODE_EXECUTABLE",
        "codebuddy" => "CODEBUDDY_CODE_PATH",
        "opencode" => "OPENCODE_BIN",
        "mimo" => "MIMOCODE_BIN",
        _ => "",
    };
    if !row["env"].is_null() && !row["env"].as_object()?.keys().all(|k| k == path_hint) {
        return None;
    }
    let mut result = serde_json::json!({
        "id":id, "name":row["name"].as_str().unwrap_or(key),
        "sdkBackend":key, "command":if row["commandSource"] == "manual" { "" } else { key },
        "commandSource":row["commandSource"],
        "available":false, "enabled":row["enabled"].as_bool()?,
    });
    for (field, allowed) in [
        ("codexRuntime", &["sdk", "app-server"][..]),
        ("grokRuntime", &["acp", "streaming-json"][..]),
        ("cursorAuthMode", &["cli-login"][..]),
    ] {
        if let Some(value) = row[field].as_str().filter(|v| allowed.contains(v)) {
            result[field] = value.into();
        }
    }
    if matches!(key, "codex" | "opencode" | "codebuddy") {
        if let Some(allowed) = row["allowNativeUserQuestions"].as_bool() {
            result["allowNativeUserQuestions"] = allowed.into();
        }
    }
    Some(result)
}

// A manual path starts as an input draft. A check on this device can authorize
// it even if the path originated in a shared desktop record.
fn manual_path(row: &Value) -> Option<&str> {
    if row["commandSource"] != "manual" || row["sdkBackend"] == "cursor" {
        return None;
    }
    let path = row["command"].as_str().or_else(|| row["cliPath"].as_str())?;
    if path.len() > 4096 || path.trim() != path || path.chars().any(char::is_control)
        || !std::path::Path::new(path).is_absolute() {
        return None;
    }
    Some(path)
}

pub(super) fn seed(db: &dyn Reader, initial: &mut SettingsDiskEnvelope) -> Result<(), DomainError> {
    if let Some(id) = db.read(CLIENT_PROFILE)? {
        initial.local_ui.insert(CLIENT_PROFILE.into(), id.into());
    }
    let ai = &mut initial.settings.ai;
    if let Some(rows) = db.json::<Vec<Value>>(MCP_SERVERS)? {
        ai.extras.insert("mcpServers".into(), Value::Array(rows));
    }
    for (field, key) in RESELECT {
        if db.flag(key)? == Some(true) {
            initial.local_ui.insert(field.into(), true.into());
        }
    }
    if let Some(rows) = db.json::<Vec<Value>>(AGENTS)? {
        let mut drafts = serde_json::Map::new();
        let mut seen = std::collections::HashSet::new();
        let mut agents = Vec::new();
        for row in &rows {
            let Some(mut agent) = managed_agent(row) else { continue };
            if !seen.insert(agent["id"].clone()) { continue; }
            if let Some(version) = db.verified_version(row)? {
                agent["command"] = row["command"].clone();
                agent["available"] = true.into();
                agent["cliVersion"] = version.into();
            } else if let Some(path) = manual_path(row) {
                drafts.insert(agent["sdkBackend"].as_str().unwrap().to_owned(), path.into());
            }
            agents.push(agent);
        }
        if !drafts.is_empty() {
            initial.local_ui.insert("electronAgentPathDrafts".into(),Value::Object(drafts));
        }
        if !agents.is_empty() {
            ai.extras
                .insert("externalAgents".into(), Value::Array(agents));
        }
    }
    if let Some(id) = db
        .read("netcatty_ai_default_agent_v1")?
        .filter(|id| !id.trim().is_empty())
    {
        ai.extras.insert("defaultAgentId".into(), id.into());
    }
    if let Some(mode) = db
        .read("netcatty_ai_permission_mode_v1")?
        .filter(|v| matches!(v.as_str(), "observer" | "confirm" | "auto"))
    {
        ai.global_permission_mode = mode;
    }
    if let Some(mode) = db
        .read("netcatty_ai_tool_integration_mode_v1")?
        .filter(|v| matches!(v.as_str(), "skills" | "mcp" | "disabled"))
    {
        ai.tool_integration_mode = mode;
    }
    if let Some(value) = db.flag("netcatty_ai_show_terminal_selection_action_v1")? {
        ai.show_terminal_selection_action = value;
    }
    if let Some(raw) = db.read("netcatty_ai_command_blocklist_v1")? {
        if let Ok(rules) = serde_json::from_str::<Vec<String>>(&raw) {
            ai.command_blocklist = Some(rules);
        } else if db.recovering() {
            // Do not grant automatic execution against a truncated deny list.
            db.malformed();
            ai.global_permission_mode = "observer".into();
            if let Ok(rules) = serde_json::from_str::<Vec<Value>>(&raw) {
                ai.command_blocklist = Some(rules.into_iter().filter_map(|rule| match rule {
                    Value::String(s) => Some(s),
                    _ => None,
                }).collect());
            }
        }
    }
    let limit = |key| {
        db.read(key).map(|raw| {
            raw?.parse::<f64>()
                .ok()
                .filter(|n| n.is_finite() && *n > 0.)
                .map(|n| n.round() as u32)
        })
    };
    if let Some(value) = limit("netcatty_ai_command_timeout_v1")? {
        ai.command_timeout = value.clamp(1, 86_400);
    }
    if let Some(value) = limit("netcatty_ai_max_iterations_v1")? {
        ai.max_iterations = value.clamp(1, 1000);
    }
    if let Some(value) = limit("netcatty_ai_tool_output_max_chars_v1")? {
        ai.extras.insert(
            "toolOutputMaxChars".into(),
            value.clamp(2000, 200_000).into(),
        );
    }
    // Keep the original privacy payload even on a parse failure. A corrupt
    // policy must be reported before sending, never treated as an absent one.
    let key = "netcatty_ai_privacy_v1";
    if let Some(raw) = db.read(key)? {
        initial.local_ui.insert(key.into(), Value::String(raw));
    }
    // These grants belong to the mounted device, not to portable AI settings.
    initial.settings.external_mcp_enabled = db.flag(MCP_ENABLED)?.unwrap_or(false);
    for key in [
        "netcatty_ai_external_mcp_idle_timeout_minutes_v1",
        "netcatty_ai_session_idle_timeout_minutes_v1",
    ] {
        if let Some(value) = db
            .read(key)?
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|n| n.is_finite())
        {
            initial
                .local_ui
                .insert(key.into(), (value.round().clamp(1., 1440.) as u32).into());
        }
    }
    for key in [
        "netcatty_ai_external_mcp_silent_sessions_v1",
        "netcatty_ai_external_mcp_focus_on_host_open_v1",
    ] {
        if let Some(value) = db.flag(key)? {
            initial.local_ui.insert(key.into(), value.into());
        }
    }
    for (key, allowed) in [
        (MCP_MODE, &["temporary", "persistent"][..]),
        (
            "netcatty_ai_external_mcp_approval_alert_v1",
            &["off", "always", "unfocused"][..],
        ),
    ] {
        if let Some(value) = db.read(key)?.filter(|s| allowed.contains(&s.as_str())) {
            initial.local_ui.insert(key.into(), value.into());
        }
    }
    let enabled = db.flag(HTTP_ENABLED)?;
    let custom = db.flag(HTTP_CUSTOM)?;
    let raw_port = db.read("netcatty_ai_external_mcp_http_port_v1")?;
    let port = raw_port.as_deref().and_then(|s| s.trim().parse::<u16>().ok()).filter(|p| *p >= 1024);
    let listen = db.read("netcatty_ai_external_mcp_http_listen_address_v1")?
        .map(|s| s.trim().to_owned()).filter(|s| crate::external_mcp_http::literal(s).is_some());
    let client = db.read("netcatty_ai_external_mcp_http_client_host_v1")?
        .map(|s| s.trim().to_owned()).filter(|s| crate::external_mcp_http::client_literal(s).is_some());
    if enabled.is_some() || custom.is_some() || port.is_some() || listen.is_some() || client.is_some() {
        let invalid_bind = custom == Some(true) && listen.is_none();
        let mut http = serde_json::json!({
            "enabled": enabled == Some(true) && !invalid_bind && (raw_port.is_none() || port.is_some()),
            "allowCustomBind": custom == Some(true) && !invalid_bind,
        });
        if let Some(port) = port { http["port"] = port.into(); }
        if let Some(addr) = listen { http["listenAddress"] = addr.into(); }
        if let Some(host) = client { http["clientHost"] = host.into(); }
        initial.local_ui.insert("netcatty_ai_external_mcp_http".into(), http);
    }
    // Manual title regeneration has a local-only template. Match the Electron
    // UTF-16 bound and discard an incomplete surrogate pair at the boundary.
    let key = "netcatty_ai_title_naming_preference_v1";
    if let Some(raw) = db.read(key)? {
        let mut units = 0;
        let bounded: String = raw
            .chars()
            .take_while(|ch| {
                units += ch.len_utf16();
                units <= 480
            })
            .collect();
        initial
            .local_ui
            .insert(key.into(), Value::String(bounded.trim().into()));
    }
    // The settings runtime normalizes aliases, including message length,
    // shortcut slug deduplication and per-agent provider/model bindings.
    for key in [
        "netcatty_ai_session_message_cap_v1",
        "netcatty_ai_auto_llm_title_v1",
        "netcatty_ai_title_model_v1",
        "netcatty_ai_quick_messages_v1",
        "netcatty_ai_response_idle_timeout_v1",
        "netcatty_ai_agent_provider_map_v1",
        "netcatty_ai_agent_model_map_v1",
        "netcatty_ai_agent_thinking_map_v1",
        "netcatty_ai_composer_model_prefs_v1",
        "netcatty_ai_active_session_map_v1",
    ] {
        if let Some(value) = db
            .read(key)?
            .and_then(|v| serde_json::from_str::<Value>(&v).ok())
            .filter(|v| !v.is_string() && !v.is_null())
        {
            initial.local_ui.insert(key.into(), value);
        }
    }
    Ok(())
}
