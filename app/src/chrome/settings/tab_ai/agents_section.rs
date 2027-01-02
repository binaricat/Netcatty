use crate::chrome::settings::sidebar_search::SearchTarget as _;
use super::*;
use crate::chrome::side_panel::ai_chat::agent_discovery;
use netcatty_domain::cli_runtime::{CodexRuntime,GrokRuntime};

const PROBE_TTL: Duration = Duration::from_secs(5 * 60);
const INCONCLUSIVE_PROBE_TTL: Duration = Duration::from_secs(30);

#[derive(Clone)]
struct CachedAgentProbe {
    custom: String,
    command: String,
    status: String,
    codex_app_server: Option<bool>,
    cursor_login: Option<bool>,
    expires_at: Instant,
}

#[derive(Default)]
struct SettingsAgentProbes(HashMap<(std::path::PathBuf, String), CachedAgentProbe>);
impl Global for SettingsAgentProbes {}

pub(super) fn restore_agent_probe(
    view: &mut SettingsWindowView,
    id: &str,
    cx: &mut Context<SettingsWindowView>,
) -> bool {
    let Some(runtime) = view.settings_runtime.as_ref() else {
        return false;
    };
    let Some(agent) = view.state.ai_external_agents.iter_mut().find(|agent| agent.id == id) else {
        return false;
    };
    let key = agent.managed_key().to_owned();
    let cache_key = (runtime.root_dir().to_path_buf(), key.clone());
    let Some(cached) = cx
        .try_global::<SettingsAgentProbes>()
        .and_then(|cache| cache.0.get(&cache_key))
        .cloned()
    else {
        return false;
    };
    let path = std::path::Path::new(&cached.command);
    let manual_approval_stale = !agent.custom_path().is_empty()
        && netcatty_domain::FileVaultStore::desktop_profile_attached(runtime.root_dir())
        && agent.source.as_ref().is_none_or(|row| {
            netcatty_domain::FileVaultStore::verified_desktop_agent_version(runtime.root_dir(), row).is_none()
        });
    if cached.custom != agent.custom_path()
        || cached.command != agent.cli_path
        || (cli_status_found(&cached.status) && (!path.is_absolute() || !path.is_file()))
        || manual_approval_stale
    {
        cx.global_mut::<SettingsAgentProbes>().0.remove(&cache_key);
        return false;
    }
    let fresh = cx.background_executor().now() < cached.expires_at;
    let found = cli_status_found(&cached.status);
    agent.detected_status = cached.status;
    if key == "codex" {
        view.state.cli_codex.found = found;
        view.state.cli_codex.app_server_available = cached.codex_app_server.unwrap_or(false);
        if fresh && cached.codex_app_server.is_some() {
            super::codex_auth::detected(view, cached.command, cx);
        }
    } else if let Some(login) = cached.cursor_login {
        super::cursor::restore_probe(view, found.then_some(cached.command), login);
    }
    fresh
}

fn cache_agent_probe(
    view: &SettingsWindowView,
    id: &str,
    ttl: Duration,
    cx: &mut Context<SettingsWindowView>,
) {
    let Some(runtime) = view.settings_runtime.as_ref() else {
        return;
    };
    let Some(agent) = view.state.ai_external_agents.iter().find(|agent| agent.id == id) else {
        return;
    };
    let key = agent.managed_key();
    let cached = CachedAgentProbe {
        custom: agent.custom_path().to_owned(),
        command: agent.cli_path.clone(),
        status: agent.detected_status.clone(),
        codex_app_server: (key == "codex" && super::codex_auth::has_path(view, &agent.cli_path))
            .then_some(view.state.cli_codex.app_server_available),
        cursor_login: if key == "cursor" {
            view.cursor_probe.as_ref().map(|(_, login)| *login)
        } else {
            None
        },
        expires_at: cx.background_executor().now() + ttl,
    };
    if !cx.has_global::<SettingsAgentProbes>() {
        cx.set_global(SettingsAgentProbes::default());
    }
    cx.global_mut::<SettingsAgentProbes>()
        .0
        .insert((runtime.root_dir().to_path_buf(), key.to_owned()), cached);
}

pub(in crate::chrome::settings) const AGENT_CARD_ORDER: [&str; 9] = [
    "codex",
    "claude",
    "copilot",
    "agy",
    "cursor",
    "opencode",
    "grok",
    "codebuddy",
    "mimo",
];

pub(super) fn agent_probe_delay_ms(id: &str) -> u64 {
    match id {
        "codex" => 160,
        "claude" => 440,
        "copilot" => 720,
        "agy" => 960,
        "cursor" => 1200,
        "opencode" => 1440,
        "grok" => 1680,
        "codebuddy" => 1920,
        "mimo" => 2160,
        _ => 2400,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CliCardStatusState {
    Detecting,
    Ready,
    Missing,
}

pub(super) fn cli_card_status_state(status: &str) -> CliCardStatusState {
    if status == "Not checked" || status == "Detecting..." {
        CliCardStatusState::Detecting
    } else if cli_status_found(status) {
        CliCardStatusState::Ready
    } else {
        CliCardStatusState::Missing
    }
}

pub(super) fn detected_cli_path(status: &str) -> Option<&str> {
    if let Some((_,path)) = status.strip_prefix("Detected").and_then(|v|v.split_once(" · ")) {
        return Some(path.trim());
    }
    status.strip_prefix("Found (")?.strip_suffix(')')
}

pub(super) fn probe_agent_command(
    view: &mut SettingsWindowView,
    id: &str,
    custom: String,
    delay_ms: u64,
    cx: &mut Context<SettingsWindowView>,
) {
    let Some(agent) = view.state.ai_external_agents.iter_mut().find(|a| a.id == id) else {
        return;
    };
    let key = agent.managed_key().to_owned();
    if delay_ms > 0 && view.settings_runtime.as_ref()
        .and_then(|sr| sr.local_ui::<Value>("electronAgentPathDrafts"))
        .is_some_and(|drafts| drafts.get(&key).is_some()) {
        if agent.detected_status == "Not checked" {
            agent.detected_status = "Check required".into();
        }
        return;
    }
    agent.probe_request += 1;
    agent.probe_running = true;
    let request = agent.probe_request;
    let id = id.to_owned();
    let paths = crate::chrome::side_panel::ai_chat::agent_discovery::SearchPaths::current(cx);
    if delay_ms == 0 {
        agent.detected_status = "Detecting...".into();
        cx.notify();
    }
    if key == "codex" && delay_ms == 0 { super::codex_auth::reset(view); }
    view.bg_tasks.push(cx.spawn(async move |this, cx| {
        if delay_ms > 0 {
            cx.background_executor().timer(Duration::from_millis(delay_ms)).await;
        }
        let Ok(Some(task)) = this.update(cx, |view, cx| {
            let agent = view.state.ai_external_agents.iter_mut().find(|a| a.id == id)?;
            if agent.probe_request != request {
                return None;
            }
            if delay_ms > 0 && (view.active_tab != crate::chrome::settings::SettingsTab::Ai || view.state.ai_sub_tab != AiSubTab::Agents) {
                agent.probe_running = false;
                return None;
            }
            if !cli_status_found(&agent.detected_status) {
                agent.detected_status = "Detecting...".into();
            }
            cx.notify();
            let typed = custom.clone();
            let manual_desktop = view.settings_runtime.as_ref()
                .filter(|sr| delay_ms > 0 && !typed.is_empty()
                    && netcatty_domain::FileVaultStore::desktop_profile_attached(sr.root_dir()))
                .map(|sr| (sr.root_dir().to_path_buf(), agent.source.clone()));
            if key == "codex" {
                view.state.cli_codex.app_server_checking = true;
            }
            Some(TokioRuntime::spawn(cx, async move {
                if key == "cursor" {
                    let (result,login)=paths.cursor_status().await;
                    return Some((result,login,false,None,false));
                }
                let (result, installed) = if let Some((root, row)) = manual_desktop {
                    let row = row.as_ref().filter(|row| row["command"] == typed)?;
                    let version = netcatty_domain::FileVaultStore::verified_desktop_agent_version(&root, row)?;
                    (Some((typed, version)), true)
                } else {
                    let Ok(result) = paths.inspect(&key, &typed).await else {
                        return Some((None, false, true, None, true));
                    };
                    result
                };
                let login=if let Some((path,_))=&result {
                    agent_discovery::signed_in(&key,path).await
                } else {None};
                let supported = match (&result, key.as_str()) {
                    (Some((path, _)), "codex") =>
                        netcatty_transport::external_agent::probe_codex_app_server(path).await,
                    _ => false,
                };
                Some((result, supported,installed,login,false))
            }))
        }) else { return };
        let result = task.await.unwrap_or(Some((None, false, true, None, true)));
        let _ = this.update(cx, |view, cx| {
            let Some(agent) = view.state.ai_external_agents.iter_mut().find(|a| a.id == id) else { return };
            if agent.probe_request != request {
                return;
            }
            agent.probe_running = false;
            let key = agent.managed_key().to_owned();
            let Some((result, supported, installed, login, timed_out)) = result else {
                agent.detected_status = "Check required".into();
                if key == "codex" {
                    view.state.cli_codex.found = false;
                    view.state.cli_codex.app_server_checking = false;
                    view.state.cli_codex.app_server_available = false;
                }
                cx.notify();
                return;
            };
            // A timeout or a miss in the search paths doesn't remove a known local executable.
            if result.is_none() && delay_ms > 0 && (timed_out || !installed)
                && cli_status_found(&agent.detected_status)
                && std::path::Path::new(&agent.cli_path).is_absolute()
                && std::path::Path::new(&agent.cli_path).is_file()
                && key != "cursor"
            {
                if key == "codex" {
                    view.state.cli_codex.found = true;
                    view.state.cli_codex.app_server_checking = false;
                }
                cache_agent_probe(view, &id, INCONCLUSIVE_PROBE_TTL, cx);
                cx.notify();
                return;
            }
            if key == "codex" {
                view.state.cli_codex.found = result.is_some();
                view.state.cli_codex.app_server_checking = false;
                view.state.cli_codex.app_server_available = supported;
            }
            if key == "cursor" {
                super::cursor::detected(view, result, supported, cx);
                cache_agent_probe(view, &id, PROBE_TTL, cx);
                return;
            }
            let manual = !custom.is_empty();
            agent.detected_status = match &result {
                Some((path, _)) => match login {
                    Some(true)=>format!("Detected signed-in · {path}"),
                    Some(false)=>format!("Detected signed-out · {path}"),
                    None=>format!("Detected · {path}"),
                },
                None if timed_out => "Timed out".into(),
                None if installed => "Unavailable".into(),
                None => "Not found".into(),
            };
            cx.notify();
            if timed_out || result.is_none() && ((manual && delay_ms == 0) || agent.source.is_none()) {
                if delay_ms > 0 || custom == agent.custom_path() {
                    let ttl = if timed_out { INCONCLUSIVE_PROBE_TTL } else { PROBE_TTL };
                    cache_agent_probe(view, &id, ttl, cx);
                }
                return;
            }
            let env_key = match key.as_str() {
                "claude" => Some("CLAUDE_CODE_EXECUTABLE"),
                "codebuddy" => Some("CODEBUDDY_CODE_PATH"),
                "opencode" => Some("OPENCODE_BIN"),
                "mimo" => Some("MIMOCODE_BIN"),
                _ => None,
            };
            let apply = |row: &mut Value| {
                row["available"] = json!(result.is_some());
                if result.is_none() && manual {
                    return;
                }
                let (path, version) = result.as_ref().map(|(p, v)| (p.as_str(), v.as_str()))
                    .unwrap_or((&key, ""));
                if key=="codebuddy" && matches!(row["name"].as_str(),Some("CodeBuddy"|"CodeBuddy Code"|"WorkBuddy (CodeBuddy CLI)")){
                    row["name"]=json!(if agent_discovery::workbuddy(path){"WorkBuddy (CodeBuddy CLI)"}else{"CodeBuddy"});
                }
                row["command"] = json!(path);
                row["commandSource"] = json!(if manual { "manual" } else { "auto" });
                row["cliVersion"] = json!(version);
                if row.get("cliPath").is_some() { row["cliPath"] = json!(path); }
                if let Some(name) = env_key {
                    if result.is_some() {
                        if !row["env"].is_object() { row["env"] = json!({}); }
                        row["env"][name] = json!(path);
                    } else if let Some(env) = row["env"].as_object_mut() {
                        env.remove(name);
                    }
                }
            };
            let mut row = agent.source.clone().unwrap_or_else(|| json!({
                "id":format!("discovered_{key}"), "name":agent.name, "args":[],
                "enabled":result.is_some(), "sdkBackend":key,
            }));
            apply(&mut row);
            if let Some(sr) = view.settings_runtime.as_mut() {
                // Rechecking a replaced binary can renew approval without changing its version.
                if Some(&row) != agent.source.as_ref() || (manual && delay_ms == 0) {
                    let result = sr.update_local_ui_and_settings("electronAgentPathDrafts", |drafts: &mut Value, env| {
                        if delay_ms == 0 {
                            if let Some(map) = drafts.as_object_mut() { map.remove(&key); }
                        } else if drafts.get(&key).is_some() {
                            return;
                        }
                        let rows = env.settings.ai.extras.entry("externalAgents".to_owned()).or_insert_with(|| json!([]));
                        if let Some(rows) = rows.as_array_mut() {
                            if let Some(current) = rows.iter_mut().find(|item| item["id"] == row["id"]) {
                                apply(current);
                                row = current.clone();
                            } else {
                                rows.push(row.clone());
                            }
                        }
                    });
                    if let Err(error) = result {
                        crate::chrome::overlays::toast_error(error.to_string(), None);
                        return;
                    }
                    netcatty_domain::FileVaultStore::record_agent_probe(sr.root_dir(), &row);
                    cx.refresh_windows();
                }
                if delay_ms == 0 {
                    if let Err(error) = netcatty_domain::FileVaultStore::remember_manual_agent_check(sr.root_dir(), &row) {
                        crate::chrome::overlays::toast_error(error.to_string(), None);
                    }
                }
            }
            if let Some(name)=row["name"].as_str(){agent.name=name.to_owned();}
            agent.enabled = row["enabled"].as_bool().unwrap_or(false);
            agent.cli_path = row["command"].as_str().unwrap_or(&key).to_owned();
            agent.cli_version = row["cliVersion"].as_str().unwrap_or_default().to_owned();
            agent.source = Some(row);
            if key == "codex" {
                if let Some((path, _)) = result { super::codex_auth::detected(view, path, cx); }
            }
            cache_agent_probe(view, &id, PROBE_TTL, cx);
        });
    }));
}

fn persist_agent_runtime(
    sr: &mut crate::runtime::settings_runtime::SettingsRuntime,
    row: &Value,
    field: &str,
    runtime: impl Into<Value>,
) -> Result<Value, String> {
    let mut updated = None;
    sr.update_local_ui_and_settings("electronAgentPathDrafts", |drafts: &mut Value, env| {
        let Some(current) = env.settings.ai.extras.get_mut("externalAgents")
            .and_then(Value::as_array_mut)
            .and_then(|rows| rows.iter_mut().find(|r| r["id"] == row["id"])) else { return };
        if current["commandSource"] != row["commandSource"] { return; }
        let matches = match current["commandSource"].as_str() {
            Some("manual") if current["command"] == "" =>
                current["sdkBackend"].as_str().is_some_and(|key| drafts[key] == row["command"]),
            Some("auto") if current["command"] == current["sdkBackend"] => true,
            _ => current["command"] == row["command"],
        };
        if !matches { return; }
        current[field] = runtime.into();
        let mut checked = current.clone();
        checked["command"] = row["command"].clone();
        updated = Some(checked);
    }).map_err(|error| error.to_string())?;
    updated.ok_or_else(|| "The CLI changed. Check the executable again.".into())
}

fn save_grok_runtime(view: &mut SettingsWindowView, checked: bool, cx: &mut Context<SettingsWindowView>) {
    let Some(agent) = view.state.ai_external_agents.iter_mut().find(|a| a.managed_key()=="grok") else {return};
    if !cli_status_found(&agent.detected_status) {return;}
    let Some(row) = agent.source.as_mut() else {return};
    let value = GrokRuntime::from_switch(checked).as_str();
    if let Some(sr) = view.settings_runtime.as_mut() {
        match persist_agent_runtime(sr, row, "grokRuntime", value) {
            Ok(saved) => *row = saved,
            Err(error) => {
                crate::chrome::overlays::toast_error(error, None);
                return;
            }
        }
    } else {
        row["grokRuntime"] = json!(value);
    }
    view.state.grok_runtime = value.into();
    cx.notify();
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn grok_runtime_round_trips_both_modes_without_touching_other_agents() {
    use crate::runtime::settings_runtime::SettingsRuntime;
    let dir = tempfile::tempdir().unwrap();
    let mut sr = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    let row = json!({"id":"discovered_grok","sdkBackend":"grok","command":"/mock","enabled":true});
    sr.update_settings(|s| {
        s.ai.extras.insert("externalAgents".into(), json!([row, {"id":"other"}]));
    }).unwrap();
    for checked in [false,true] {
        let expected=GrokRuntime::from_switch(checked);
        let saved=persist_agent_runtime(&mut sr,&row,"grokRuntime",expected.as_str()).unwrap();
        assert_eq!(saved["enabled"],true);
        let reopened=SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        let agents=&reopened.settings().ai.extras["externalAgents"];
        assert_eq!(netcatty_transport::external_agent::grok_runtime(&agents[0]), expected);
        assert_eq!(agents[1],json!({"id":"other"}));
    }
}

fn save_codex_runtime(view: &mut SettingsWindowView, checked: bool, cx: &mut Context<SettingsWindowView>) {
    if !view.state.cli_codex.runtime_switch_enabled() { return; }
    let Some(agent) = view.state.ai_external_agents.iter_mut().find(|a| a.managed_key()=="codex") else {return};
    let Some(row) = agent.source.as_mut() else {return};
    let value = if checked { "app-server" } else { "sdk" };
    if let Some(sr) = view.settings_runtime.as_mut() {
        match persist_agent_runtime(sr, row, "codexRuntime", value) {
            Ok(saved) => *row = saved,
            Err(error) => {
                crate::chrome::overlays::toast_error(error, None);
                return;
            }
        }
    } else {
        row["codexRuntime"] = json!(value);
    }
    view.state.cli_codex.runtime = if checked { CodexRuntime::AppServer } else { CodexRuntime::Sdk };
    cx.notify();
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn codex_runtime_persists_without_overwriting_agent_changes() {
    use crate::runtime::settings_runtime::SettingsRuntime;
    let dir = tempfile::tempdir().unwrap();
    let mut sr = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    let mut row = json!({"id":"discovered_codex","sdkBackend":"codex","command":"/mock","enabled":true});
    sr.update_settings(|s| {
        s.ai.extras.insert("externalAgents".into(), json!([row, {"id":"other"}]));
    }).unwrap();
    sr.update_settings(|s| {
        s.ai.extras.get_mut("externalAgents").unwrap()[0]["cliVersion"] = json!("fixture");
    }).unwrap();
    let saved = persist_agent_runtime(&mut sr, &row, "codexRuntime", "app-server").unwrap();
    assert_eq!(saved["cliVersion"], "fixture");
    let reopened = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    let agents = &reopened.settings().ai.extras["externalAgents"];
    assert_eq!(agents[0]["codexRuntime"], "app-server");
    assert_eq!(agents[1], json!({"id":"other"}));
    row["command"] = json!("/other");
    assert!(persist_agent_runtime(&mut sr, &row, "codexRuntime", "sdk").is_err());
    assert_eq!(persist_agent_runtime(&mut sr, &saved, "codexRuntime", "sdk").unwrap()["codexRuntime"], "sdk");
}

impl SettingsWindowView {
    pub(in crate::chrome::settings) fn open_agent_dialog(&mut self, key: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_select_id = None;
        self.agent_dialog = Some(key);
        window.focus(&self.agent_close, cx);
        cx.notify();
    }

    pub(in crate::chrome::settings) fn close_agent_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(key) = self.agent_dialog.take() {
            self.open_select_id = None;
            window.focus(&self.select_trigger(&format!("ai-agent-row-{key}"), cx), cx);
            cx.notify();
        }
    }
}

fn render_agent_details(
    view: &SettingsWindowView,
    idx: usize,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let agent = &view.state.ai_external_agents[idx];
    let key = agent.managed_key();
    let labels = crate::chrome::i18n::Messages::current(cx);
    let copy = |suffix: &str| labels.lookup(&format!("ai.{key}.{suffix}")).unwrap_or("");
    if key == "cursor" {
        return super::cursor::render(view, cx);
    }
    let path_key = format!("settings.ai.agent.{key}.path");
    let input_owner = window.window_handle().window_id();
    let new_input = UiInputRegistry::input(input_owner, &path_key, cx).is_none();
    // Suggestions are intentionally separate from custom_path(), which is
    // also consumed by automatic probes when the settings window opens.
    let drafts = (new_input && agent.custom_path().is_empty())
        .then(|| view.settings_runtime.as_ref()?.local_ui::<Value>("electronAgentPathDrafts"))
        .flatten();
    let suggested = drafts.as_ref().and_then(|d| d[key].as_str()).unwrap_or_else(|| agent.custom_path());
    let path_state = UiInputRegistry::ensure(
        &path_key,
        suggested,
        copy("customPathPlaceholder"),
        window,
        &mut *cx,
    );
    if new_input {
        let owner = cx.weak_entity();
        UiInputRegistry::on_input_change(&path_key, window, cx, move |_, cx| {
            let _ = owner.update(cx, |_, cx| cx.notify());
        });
    }
    let status = agent.detected_status.as_str();
    let status_state = cli_card_status_state(status);
    let detecting = status_state == CliCardStatusState::Detecting;
    let found = status_state == CliCardStatusState::Ready;
    let (status_label, status_color) = if detecting {
        (copy("detecting"), tokens.muted_foreground)
    } else if found && key == "codex" {
        super::codex_auth::status(view, cx)
    } else if status.starts_with("Detected signed-in · ") {
        (labels.text("ai.cursor.cliLoginOk"),rgb(0x10b981).into())
    } else if status.starts_with("Detected signed-out · ") {
        (labels.text("ai.cursor.cliLoginMissing"),rgb(0xf59e0b).into())
    } else if status == "Check required" {
        (labels.text("ai.agents.checkSave"), tokens.muted_foreground)
    } else if status=="Timed out" {
        (labels.text("ai.chat.titleFeedback.timedOut"),rgb(0xf59e0b).into())
    } else if status=="Unavailable" {
        (labels.text("ai.defaultAgent.unavailable"),rgb(0xf59e0b).into())
    } else if found {
        (copy("detected"), rgb(0x10b981).into())
    } else {
        (copy("notFound"), rgb(0xf59e0b).into())
    };
    let typed = UiInputRegistry::value(input_owner, &path_key, &*cx);
    let empty = typed.trim().is_empty();
    let pending = typed.trim() != agent.custom_path().trim();
    let id_check = agent.id.clone();
    let id_reset = agent.id.clone();
    let key_check = path_key.clone();
    let key_reset = path_key.clone();

    let mut card = div()
        .w_full()
        .debug_selector(|| format!("ai-agent-card-{key}"))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_start()
                .justify_between()
                .gap(px(16.0))
                .child(
                    div()
                        .min_w_0()
                        .text_size(px(12.0))
                        .line_height(px(20.0))
                        .text_color(tokens.muted_foreground)
                        .child(copy("description")),
                )
                .child(
                    div()
                    .flex_shrink_0()
                    .text_size(px(12.0))
                    .line_height(px(16.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(status_color)
                        .child(status_label),
                ),
        );
    if key == "codebuddy" && status == "Unavailable" && agent_discovery::workbuddy_installed() {
        card = card.child(div().text_size(px(12.)).text_color(tokens.muted_foreground)
            .child("WorkBuddy · CodeBuddy CLI  →  npm install -g @tencent-ai/codebuddy-code"));
    }


    if let Some(path) = detected_cli_path(status).filter(|_| found) {
        let full_path = SharedString::from(path.to_owned());
        let tooltip_path = full_path.clone();
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .min_w_0()
            .text_size(px(12.0))
            .line_height(px(16.0))
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(tokens.muted_foreground)
                    .child(copy("path")),
            )
            .child(
                div()
                    .id(SharedString::from(format!("ai-agent-path-{key}")))
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .font_family(if cfg!(target_os="macos"){"Menlo"}else{MONO_FONT_FAMILY})
                    .text_color(tokens.foreground)
                    .tooltip(move |w, cx| {
                        netcatty_ui::controls::nc_tooltip_builder(tooltip_path.clone(), ui)(w, cx)
                    })
                    .child(full_path),
            );
        if !agent.cli_version.is_empty() {
            row = row
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(tokens.muted_foreground)
                        .child("|"),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(tokens.muted_foreground)
                        .child(agent.cli_version.clone()),
                );
        }
        card = card.child(row);
    }

    if !detecting {
        let mut controls = div().flex().flex_col().gap(px(8.0));
        if !found {
            controls = controls.child(
                div()
                    .text_size(px(12.0))
                    .line_height(px(16.0))
                    .text_color(rgb(0xf59e0b))
                    .child(copy("notFoundHint")),
            );
        }
        let agent_id_check = id_check.clone();
        controls = controls.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            NcInput::new(&path_state, &ui)
                                .size(NcInputSize::Compact)
                                .font_size(px(14.))
                                .padding_x(px(2.))
                                .monospace(true),
                        ),
                )
                .child(
                    NcButton::new(
                        SharedString::from(format!("ai-agent-check-{key}")),
                        &ui,
                    )
                    .variant(NcButtonVariant::Outline)
                    .size(NcButtonSize::Sm)
                    .font_size(px(14.))
                    .gap_px(px(6.))
                    .icon(IconName::RefreshCw)
                    .icon_size(px(14.))
                    .label(if pending && !empty { labels.text("ai.agents.checkSave") } else { copy("check") })
                    .disabled(empty && pending)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let typed = UiInputRegistry::value(input_owner, &key_check, &*cx)
                            .trim()
                            .to_string();
                        probe_agent_command(this, &agent_id_check, typed, 0, cx);
                        cx.notify();
                    })),
                )
                .child(
                    NcButton::new(
                        SharedString::from(format!("ai-agent-reset-{key}")),
                        &ui,
                    )
                    .variant(NcButtonVariant::Ghost)
                    .size(NcButtonSize::Sm)
                    .font_size(px(14.))
                    .gap_px(px(6.))
                    .icon(IconName::RotateCcw)
                    .icon_size(px(14.)).label(copy("resetPath"))
                    .disabled(empty && !pending)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        UiInputRegistry::set_value(&key_reset, "", window, &mut *cx);
                        probe_agent_command(this, &id_reset, String::new(), 0, cx);
                        cx.notify();
                    })),
                ),
        );
        card = card.child(controls);
    }
    if key == "claude" {
        card = card.child(super::claude_config::render(view, window, cx));
    } else if key == "codebuddy" {
        card = card.child(super::codebuddy_config::render(view, window, cx));
    }
    if key == "grok" && found {
        let labels = crate::chrome::i18n::Messages::current(cx);
        let acp = agent.source.as_ref().map(netcatty_transport::external_agent::grok_runtime)
            .unwrap_or_else(||GrokRuntime::parse(&view.state.grok_runtime)) == GrokRuntime::Acp;
        let toggle = NcSwitch::new("ai-grok-acp", acp, &ui)
            .on_change(view_value_cb(cx, |view, checked, _, cx| save_grok_runtime(view, checked, cx)));
        card=card.child(runtime_row(&ui, labels.text("ai.grok.runtime.acp.title"),
            labels.text("ai.grok.runtime.acp.default"), ui.primary,
            labels.text("ai.grok.runtime.acp.description"),
            (!acp).then(||(labels.text("ai.grok.runtime.streamingJson.hint"),ui.muted_foreground)),toggle));
    }
    if key == "codex" && found {
        let cli = &view.state.cli_codex;
        let hint = if cli.app_server_checking {
            Some((labels.text("ai.codex.appServer.checking"),ui.muted_foreground))
        } else if cli.app_server_available {
            Some((labels.text("ai.codex.appServer.available"),rgb(0x10b981).into()))
        } else {None};
        let toggle = NcSwitch::new("ai-codex-app-server", cli.runtime == CodexRuntime::AppServer, &ui)
            .disabled(!cli.runtime_switch_enabled() || pending)
            .on_change(view_value_cb(cx, |view, checked, _, cx| save_codex_runtime(view, checked, cx)));
        card=card.child(runtime_row(&ui, labels.text("ai.codex.appServer.title"),
            labels.text("ai.codex.appServer.experimental"),rgb(0xf59e0b).into(),
            labels.text("ai.codex.appServer.description"),hint,toggle));
        card = card.child(super::codex_auth::controls(view, pending, cx));
    }

    let managed_id = format!("discovered_{key}");
    let show_questions = agent.source.as_ref().is_some_and(|row| row["id"] == managed_id)
        && match key {
            "codex" => view.state.cli_codex.show_native_questions(),
            "codebuddy" => true,
            "opencode" => netcatty_domain::cli_runtime::opencode_questions_visible(found, Some(&agent.cli_version)),
            _ => false,
        };
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(card)
        .when(show_questions, |section| {
            let labels = crate::chrome::i18n::Messages::current(cx);
            let field = "allowNativeUserQuestions";
            let enabled = agent.source.as_ref().is_some_and(|row| row[field] == true);
            let toggle = NcSwitch::new(SharedString::from(format!("ai-{key}-native-questions")), enabled, &ui)
                .size(NcSwitchSize::Compact)
                .on_change(view_value_cb(cx, move |view, checked, _, cx| {
                    if managed_id == "discovered_codex" && !view.state.cli_codex.show_native_questions() { return; }
                    let Some(row) = view.state.ai_external_agents.iter_mut()
                        .filter_map(|agent| agent.source.as_mut())
                        .find(|row| row["id"] == managed_id) else { return };
                    if let Some(sr) = view.settings_runtime.as_mut() {
                        match persist_agent_runtime(sr, row, field, checked) {
                            Ok(saved) => *row = saved,
                            Err(error) => { crate::chrome::overlays::toast_error(error, None); }
                        }
                    } else {
                        row[field] = json!(checked);
                    }
                    cx.notify();
                }));
            section.child(setting_card(&tokens, vec![setting_row(
                &tokens, labels.text("ai.agentQuestions.title"),
                Some(labels.text(if key == "codex" { "ai.agentQuestions.codexDescription" } else { "ai.agentQuestions.description" })), toggle,
            )]))
        }).into_any_element()
}

pub(super) fn render_agents_subtab(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let tokens = view.tokens(cx);

    use crate::chrome::settings::sections::{render_settings_select, SelectLayout};
    use netcatty_domain::models::settings::AiSettings;
    let mut options = vec![NcSelectOption::new("catty", messages.text("ai.defaultAgent.catty"))];
    for agent in &view.state.ai_external_agents {
        let Some(row) = agent.to_stored() else { continue };
        let available = AiSettings::agent_available(&row);
        let Some(id) = row["id"].as_str() else { continue };
        if !available && id != view.state.ai_default_agent {
            continue;
        }
        let label = if available {
            agent.name.clone()
        } else {
            format!("{} ({})", agent.name, messages.text("ai.defaultAgent.unavailable"))
        };
        options.push(NcSelectOption::new(id.to_owned(), label).disabled(!available));
    }
    let selected = options.iter().find(|option| option.value.as_ref() == view.state.ai_default_agent)
        .unwrap_or(&options[0]).clone();

    let disabled = options.len() == 1;
    let ui = to_ui_tokens(&tokens);
    let mut rows = Vec::new();
    let mut dialog = None;
    for key in AGENT_CARD_ORDER {
        let Some((idx, agent)) = view.state.ai_external_agents.iter().enumerate()
            .find(|(_, agent)| agent.managed_key() == key) else { continue };
        let title = match key {
            "codex" => messages.text("ai.codex"),
            "codebuddy" if agent_discovery::workbuddy(&agent.cli_path) => "WorkBuddy (CodeBuddy CLI)",
            "codebuddy" => "CodeBuddy / WorkBuddy",
            _ => messages.lookup(&format!("ai.{key}.title")).unwrap_or(key),
        };
        let icon = || netcatty_ui::agent_icon::plain(
            netcatty_domain::agent_icon::resolve(key, &agent.name, &agent.cli_path, "", false),
            18., tokens.muted_foreground,
        );
        let state = cli_card_status_state(&agent.detected_status);
        let available = state == CliCardStatusState::Ready && agent.source.as_ref().is_some_and(AiSettings::agent_available);
        let status = match state {
            CliCardStatusState::Detecting => messages.text("ai.codex.detecting"),
            CliCardStatusState::Ready if available => messages.text("ai.cursor.detected"),
            CliCardStatusState::Missing if agent.detected_status == "Not found" => messages.text("ai.codex.notFound"),
            CliCardStatusState::Missing if agent.detected_status == "Check required" => messages.text("ai.agents.checkSave"),
            _ => messages.text("ai.defaultAgent.unavailable"),
        };
        let id = format!("ai-agent-row-{key}");
        let focus = view.select_trigger(&id, cx);
        let row = div().id(SharedString::from(id)).debug_selector(move || format!("ai-agent-row-{key}"))
            .track_focus(&focus).role(Role::Button).aria_label(format!("{title}, {status}"))
            .w_full().min_h(px(42.)).flex().items_center().gap(px(10.)).cursor_pointer()
            .hover(move |s| s.bg(ui.subtle_hover())).focus_visible(move |s| s.bg(ui.muted))
            .child(icon())
            .child(div().flex_1().min_w_0().text_size(px(14.)).child(title))
            .when(available, |row| row.child(div().size(px(6.)).rounded_full().bg(ui.green())))
            .child(div().text_size(px(12.)).text_color(tokens.muted_foreground).child(status))
            .child(Icon::new(IconName::ChevronRight).size(px(14.)).text_color(tokens.muted_foreground))
            .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space") && !e.is_held {
                    w.prevent_default();
                    cx.stop_propagation();
                    v.open_agent_dialog(key, w, cx);
                }
            }))
            .on_click(cx.listener(move |v, _, w, cx| v.open_agent_dialog(key, w, cx)));
        rows.push(match view.settings_focus.active {
            Some(anchor) if anchor.strip_prefix("ai-") == Some(key) => row.at_setting(anchor, view, cx),
            _ => row.into_any_element(),
        });
        if view.agent_dialog == Some(key) {
            let body = window.use_keyed_state("agent-dialog-body", cx, |_, cx| cx.focus_handle()).read(cx).clone();
            // A non-tabbable boundary lets GPUI find the last enabled control even as sections expand.
            let end = window.use_keyed_state("agent-dialog-end", cx, |_, cx| cx.focus_handle()).read(cx).clone();
            dialog = Some(NcDialog::new(SharedString::from(format!("ai-agent-dialog-{key}")), title, &ui)
                .width(640.).title_prefix(icon()).scroll_within_viewport(32.)
                .content_padding(4., 20., 20., 20.)
                .dismiss_on_escape(false)
                .confirm_keyboard(&view.agent_close, cx.listener({
                    let body = body.clone();
                    let end = end.clone();
                    move |v, e: &KeyDownEvent, w, cx| {
                        if v.open_select_id.is_some() { return; }
                        if e.keystroke.key == "tab" {
                            if e.keystroke.modifiers.shift {
                                if v.agent_close.is_focused(w) { w.focus(&end, cx); }
                                w.focus_prev(cx);
                            } else {
                                w.focus_next(cx);
                            }
                            if !body.contains_focused(w, cx) { w.focus(&v.agent_close, cx); }
                        } else if v.agent_close.is_focused(w) && matches!(e.keystroke.key.as_str(), "enter" | "space") && !e.is_held {
                            v.close_agent_dialog(w, cx);
                        } else { return; }
                        w.prevent_default();
                        cx.stop_propagation();
                    }
                }))
                .on_close(cx.listener(|v, _, w, cx| v.close_agent_dialog(w, cx)))
                .child(div().debug_selector(|| "ai-agent-details".into()).track_focus(&body)
                    .child(render_agent_details(view, idx, window, cx))
                    .child(div().track_focus(&end).h(px(0.)))));
        }
    }

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(setting_card(
                &tokens,
                vec![setting_row(
                    &tokens,
                    messages.text("ai.defaultAgent"),
                    None,
                    render_settings_select(
                        "ai-default-agent",
                        view,
                        &tokens,
                        selected.value,
                        selected.label,
                        options,
                        SelectLayout::Fixed { width: 224., disabled },
                        None,
                        |this, chosen, _, cx| {
                            this.state.ai_default_agent = chosen.to_string();
                            this.persist_settings(&*cx);
                        },
                        cx,
                    ),
                ).at_setting("ai-default-agent", view, cx)],
            ))
        .child(section_block(&tokens, messages.text("ai.agents.external"), setting_card(&tokens, rows)))
        .children(dialog)
}

#[cfg(test)]
impl SettingsWindowView {
    pub(crate) fn capture_agents(&mut self, page: &str) {
        self.ai_agent_probe_seen = 1;
        self.state.ai_agent_probe_generation = 1;
        for agent in &mut self.state.ai_external_agents {
            agent.probe_request = 1;
            agent.detected_status = "Not found".into();
            agent.enabled = false;
            agent.source = None;
            agent.cli_path = agent.id.clone();
            if page == "agents-list" && matches!(agent.managed_key(), "codex" | "claude") {
                let key = agent.managed_key().to_owned();
                agent.enabled = true;
                agent.cli_path = format!("/opt/fixture/{key}");
                agent.detected_status = format!("Detected · {}", agent.cli_path);
                agent.source = Some(json!({"id":format!("discovered_{key}"), "enabled":true,
                    "sdkBackend":key, "command":agent.cli_path, "commandSource":"auto"}));
            }
            if agent.managed_key()=="cursor"{
                agent.source=Some(json!({"id":"discovered_cursor","cursorAuthMode":if page=="agents-cli"{"cli-login"}else{"api-key"}}));
            }
        }
        if page.starts_with("codex") {
            super::codex_auth::capture(self, page == "codex-questions");
        }
        self.agent_dialog = match page {
            "agents-claude" => { self.capture_claude(); Some("claude") }
            "agents-cursor" | "agents-cli" => Some("cursor"),
            "codex" | "codex-questions" => Some("codex"),
            _ => None,
        };
    }
}

fn runtime_row(
    ui: &netcatty_ui::tokens::UiTokens,
    title: &'static str,
    badge: &'static str,
    accent: Hsla,
    description: &'static str,
    hint: Option<(&'static str,Hsla)>,
    toggle: NcSwitch,
)->Div {
    let title=div().flex().items_center().gap(px(8.)).font_weight(FontWeight::MEDIUM)
        .text_size(px(14.)).line_height(px(20.)).child(title)
        .child(div().text_size(px(10.)).line_height(px(15.)).rounded(px(4.))
            .border_1().border_color(accent.alpha(0.3)).bg(accent.alpha(0.1)).text_color(accent)
            .px(px(6.)).py(px(2.)).child(badge));
    let body=div().flex_1().min_w_0().flex().flex_col().gap(px(4.)).child(title)
        .child(div().text_color(ui.muted_foreground).text_size(px(12.)).line_height(px(20.)).child(description))
        .when_some(hint,|s,(label,color)|s.child(div().text_size(px(12.)).line_height(px(16.)).text_color(color).child(label)));
    div().w_full().flex().items_start().gap(px(16.)).border_t_1().border_color(ui.border.alpha(0.4))
        .pt(px(12.)).child(body).child(toggle)
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn copilot_cli_card_three_state_status_and_path_parsing() {
    assert_eq!(cli_card_status_state("Not checked"), CliCardStatusState::Detecting);
    assert_eq!(cli_card_status_state("Detecting..."), CliCardStatusState::Detecting);
    assert_eq!(
        cli_card_status_state("Detected · /usr/local/bin/copilot"),
        CliCardStatusState::Ready
    );
    assert_eq!(
        cli_card_status_state("Detected signed-in · /usr/local/bin/codex"),
        CliCardStatusState::Ready
    );
    assert_eq!(cli_card_status_state("Not found"), CliCardStatusState::Missing);
    assert_eq!(cli_card_status_state("Unavailable"), CliCardStatusState::Missing);
    assert_eq!(
        detected_cli_path("Detected · /usr/local/bin/copilot"),
        Some("/usr/local/bin/copilot")
    );
    assert_eq!(
        detected_cli_path("Found (/opt/homebrew/bin/copilot)"),
        Some("/opt/homebrew/bin/copilot")
    );
    assert_eq!(detected_cli_path("Not found"), None);
}
