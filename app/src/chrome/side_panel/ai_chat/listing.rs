use super::*;
use crate::chrome::overlays::{toast_error, toast_success, toast_warning};
use serde_json::Value;

#[derive(Clone)]
pub(super) struct Entry {
    id: String,
    text: String,
    title: String,
    dangling: bool,
}

fn listing_title(title: &str, untitled: &str) -> String {
    let value = if title.is_empty() { untitled } else { title };
    let value =
        value.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}');
    if value.encode_utf16().count() <= 42 {
        return value.to_owned();
    }
    let prefix = value.encode_utf16().take(41).collect::<Vec<_>>();
    format!("{}…", String::from_utf16_lossy(&prefix))
}

fn live_target<'a>(state: &'a AiChatPanelState, scope: &Value) -> Option<&'a global_rows::Target> {
    let id = scope["targetId"].as_str()?;
    state.locations.targets.iter().find(|t| {
        t.kind() == scope["type"].as_str().unwrap_or_default()
            && (t.id == id || !t.workspace && t.tab == id)
    })
}

fn format(entries: &[Entry], labels: netcatty_ui::i18n::Messages) -> String {
    if entries.is_empty() {
        return labels.text("ai.chat.chatsEmpty").into();
    }
    let mut lines = vec![labels.text("ai.chat.chatsHeader").to_owned()];
    let mut index = 0;
    for e in entries {
        let mut text = e.text.clone();
        if e.dangling {
            index += 1;
            text.push_str(&format!(" · /rebind {index}"));
        }
        lines.push(text);
    }
    if index > 0 {
        lines.push(labels.text("ai.chat.chatsRebindHint").into());
    }
    lines.join("\n")
}

pub(super) fn list(input_owner: gpui_kit::WindowId, state: &AiChatPanelState, cx: &mut App) {
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let (rt, _) = ensure_ai_runtime(input_owner, state, cx);
    let (sessions, scope, active) = {
        let mut rt = rt.lock();
        rt.hydrate();
        (
            rt.sessions.clone(),
            rt.scope.clone(),
            rt.active_session_id.clone(),
        )
    };
    let mut visible = history_scope::ordered(&sessions, state, &scope, false, cx);
    let mut seen: std::collections::HashSet<&str> = visible.iter().map(|s| s.id.as_str()).collect();
    for s in sessions.iter() {
        if s.source
            .as_ref()
            .is_some_and(|v| v["scopeDangling"] == true)
            && seen.insert(&s.id)
        {
            visible.push(s);
        }
    }
    let entries = visible
        .into_iter()
        .map(|s| {
            let row = s.source.as_deref().unwrap_or(&Value::Null);
            let scope = &row["scope"];
            let current = active.as_ref() == Some(&s.id);
            let target = live_target(state, scope);
            let (kind, dangling) = match scope["type"].as_str() {
                Some("workspace") => {
                    if let Some(name) = target.map(|t| t.label.as_str()).or_else(|| {
                        (current
                            && scope["targetId"].as_str() == state.chat_scope.target.as_deref())
                        .then(|| state.chat_scope.workspace_title.as_deref())
                        .flatten()
                    }) {
                        (
                            format!("{}: {name}", labels.text("ai.chat.chatsScopeWorkspace")),
                            false,
                        )
                    } else {
                        (labels.text("ai.chat.chatsScopeDangling").into(), true)
                    }
                }
                Some("terminal") => {
                    if target.is_some() {
                        (labels.text("ai.chat.chatsScopeTerminal").into(), false)
                    } else {
                        (labels.text("ai.chat.chatsScopeDangling").into(), true)
                    }
                }
                _ => (labels.text("ai.chat.chatsScopeGlobal").into(), false),
            };
            let title = listing_title(&s.title, labels.text("ai.chat.untitled"));
            let agent = state
                .locations
                .agent_label(row["agentId"].as_str().unwrap_or(s.agent.id()));
            Entry {
                id: s.id.clone(),
                text: format!(
                    "{} {title} — {agent} · {kind} · {}",
                    if current { "•" } else { " " },
                    s.relative_time(labels)
                ),
                title,
                dangling,
            }
        })
        .collect::<Vec<_>>();
    let mut panel = rt.lock();
    panel.panel_command_note = Some(format(&entries, labels));
    panel.last_listing = entries;
    panel.close_popovers();
    drop(panel);
    cx.refresh_windows();
}

pub(super) fn rebind(input_owner: gpui_kit::WindowId, arg: &str, state: &AiChatPanelState, cx: &mut App) {
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let (rt, _) = ensure_ai_runtime(input_owner, state, cx);
    let destination = &state.chat_scope;
    let Some(id) = destination.target.as_deref() else {
        toast_warning(labels.text("ai.chat.rebindUnavailable"), None);
        return;
    };
    let Some(target) = state
        .locations
        .targets
        .iter()
        .find(|t| t.id == id && t.kind() == destination.kind())
    else {
        toast_warning(labels.text("ai.chat.rebindUnavailable"), None);
        return;
    };
    let selection = arg
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| arg.parse::<usize>().ok())
        .flatten()
        .and_then(|i| i.checked_sub(1));
    let entry = selection.and_then(|n| {
        rt.lock()
            .last_listing
            .iter()
            .filter(|s| s.dangling)
            .nth(n)
            .cloned()
    });
    let Some(entry) = entry else {
        toast_warning(labels.text("ai.chat.rebindUsage"), None);
        return;
    };
    let Some(store) = rt.lock().history_store.clone() else {
        return;
    };
    let eligible = |row: &Value| {
        row["scopeDangling"] == true
            || row["scope"]["targetId"].as_str().is_none_or(|id| {
                id.is_empty()
                    || !state
                        .locations
                        .targets
                        .iter()
                        .any(|t| t.id == id || t.tab == id)
            })
    };
    match store.read() {
        Ok(rows)
            if rows
                .iter()
                .any(|row| row["id"] == entry.id && eligible(row)) => {}
        Ok(_) => {
            toast_warning(labels.text("ai.chat.rebindUsage"), None);
            return;
        }
        Err(err) => {
            toast_error(err.to_string(), None);
            return;
        }
    }
    global_manager::stop_by_id(state, &entry.id, cx);
    let result = store.rebind_if(&entry.id, target.record(), Some(&target.label), eligible);
    match result {
        Ok(true) => {
            global_manager::forget(state, std::slice::from_ref(&entry.id), cx);
            global_manager::move_to(input_owner, state, target, &entry.id, cx);
            toast_success(
                labels.format("ai.chat.rebindDone", &[("title", &entry.title)]),
                None,
            );
        }
        Ok(false) => {
            toast_warning(labels.text("ai.chat.rebindUsage"), None);
            return;
        }
        Err(err) => {
            toast_error(err.to_string(), None);
            return;
        }
    }
    let mut panel = rt.lock();
    panel.last_listing.retain(|e| e.id != entry.id);
    panel.panel_command_note = Some(format(&panel.last_listing, labels));
    panel.hydrate();
    drop(panel);
    cx.refresh_windows();
}
