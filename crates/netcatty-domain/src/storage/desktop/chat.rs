//! Preferences only. Provider secrets use the sealed desktop view. Launch
//! commands and network listeners are not enabled by importing chat history.
use super::{seed::Reader, DomainError, Value};
use crate::models::SettingsDiskEnvelope;

pub(super) const MCP_MODE: &str = "netcatty_ai_external_mcp_mode_v1";
pub(super) const CLIENT_PROFILE: &str = "external_mcp_stdio_profile";
pub(super) const MCP_ENABLED: &str = "netcatty_ai_external_mcp_enabled_v1";
pub(super) const HTTP_ENABLED: &str = "netcatty_ai_external_mcp_http_enabled_v1";
pub(super) const HTTP_CUSTOM: &str = "netcatty_ai_external_mcp_http_allow_custom_bind_v1";
pub(super) const AGENTS: &str = "netcatty_ai_external_agents_v1";
pub(super) const RESELECT: [(&str, &str); 2] = [
    ("cattyReselect", "netcatty_catty_reselect_v1"),
    ("cattyTitleReselect", "netcatty_catty_title_reselect_v1"),
];

/// Import references to known managed CLIs without shell arguments, environment
/// or credentials. Executable paths require local verification in the mounted
/// profile before the composer can use them.
fn managed_agent(row: &Value, verified: bool) -> Option<Value> {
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
    if verified {
        result["command"] = row["command"].clone();
        result["available"] = true.into();
        if let Some(version) = row["cliVersion"].as_str() {
            result["cliVersion"] = version.into();
        }
    }
    Some(result)
}

// These paths are local input drafts only. Never insert them as executable
// commands or supply them to discovery, even when Electron marked them enabled.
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
    #[cfg(unix)]
    if let Some(id) = db.read(CLIENT_PROFILE)? {
        initial.local_ui.insert(CLIENT_PROFILE.into(), id.into());
    }
    let ai = &mut initial.settings.ai;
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
            let verified = db.agent_verified(row)?;
            let Some(agent) = managed_agent(row, verified) else { continue };
            if !seen.insert(agent["id"].clone()) { continue; }
            if let Some(path) = manual_path(row).filter(|_| !verified) {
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

impl super::FileVaultStore {
    /// Retain a successful local probe only for this mounted profile and exact
    /// command. Imported availability flags never populate this in-memory grant.
    pub fn remember_verified_desktop_agent(root: &std::path::Path, id: &str, command: &str) -> Result<(), DomainError> {
        let Some(data) = super::active(root) else { return Ok(()) };
        data.remember_verified_agent(id, command)
    }
}

impl super::Desktop {
    fn remember_verified_agent(&self, id: &str, command: &str) -> Result<(), DomainError> {
        let rows: Vec<Value> = self.db.read(AGENTS)?.map(|raw| serde_json::from_str(&raw))
            .transpose().map_err(|_| super::invalid())?.unwrap_or_default();
        if rows.iter().any(|row| row["id"] == id && row["command"] == command
            && row["enabled"] == true && row["available"] == true
            && managed_agent(row, false).is_some()) {
            self.verified_agents.lock().map_err(|_| super::invalid())?
                .insert(id.to_owned(), command.to_owned());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::seed_tests::SeedFixture;
    use serde_json::json;

    #[test]
    fn desktop_agent_import_requires_local_verification_for_manual_and_auto_commands() {
        for source in ["manual", "auto"] {
            let path = std::env::temp_dir().join("codex-fixture");
            let row = json!({"id":"discovered_codex", "sdkBackend":"codex",
                "commandSource":source, "command":path, "enabled":true, "available":true});
            let fixture = SeedFixture::new(&[(AGENTS, &json!([row]).to_string())]);
            let store = fixture.store();
            let data = store.desktop.as_ref().unwrap();
            let read = || {
                let mut env = SettingsDiskEnvelope::default();
                seed(data.as_ref(), &mut env).unwrap();
                env
            };
            let imported = read();
            assert_eq!(imported.settings.ai.extras["externalAgents"][0]["available"], false);
            data.remember_verified_agent("discovered_codex", path.to_str().unwrap()).unwrap();
            for _ in 0..2 {
                let verified = read();
                assert_eq!(verified.settings.ai.extras["externalAgents"][0]["command"], json!(path));
                assert_eq!(verified.settings.ai.extras["externalAgents"][0]["available"], true);
                assert!(!verified.local_ui.contains_key("electronAgentPathDrafts"));
            }
        }
    }

    #[test]
    fn desktop_agent_path_changes_and_disabling_revoke_local_verification() {
        let path = std::env::temp_dir().join("codex-fixture");
        let original = json!({"id":"discovered_codex", "sdkBackend":"codex",
            "commandSource":"manual", "command":path, "enabled":true, "available":true});
        let fixture = SeedFixture::new(&[(AGENTS, &json!([original]).to_string())]);
        let store = fixture.store();
        let data = store.desktop.as_ref().unwrap();
        for field in ["command", "enabled", "available"] {
            data.remember_verified_agent("discovered_codex", path.to_str().unwrap()).unwrap();
            let mut changed = original.clone();
            changed[field] = if field == "command" { json!(path.with_file_name("changed-codex")) } else { json!(false) };
            assert!(!data.agent_verified(&changed).unwrap());
            assert!(!data.agent_verified(&original).unwrap(), "{field} restored an old grant");
        }
    }
}
