//! Validate the same public parameters as the Electron host capabilities for
//! `terminal.session-control`, `terminal.selection-sharing`, `terminal.input-drafts`,
//! and `workspace.tabs`. The application owns the live sessions and tabs; the
//! worker only forwards bounded requests.
pub mod events;
pub mod selection;

use super::Json;
use crate::plugin_host::{DefaultPluginHostService, package::validator};
use std::sync::{Arc, LazyLock};

static READ_SCREEN: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| validator("TerminalReadScreenParams"));
static SEND_INPUT: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| validator("TerminalSendInputParams"));
static FOCUS_TAB: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| validator("WorkspaceFocusTabParams"));

/// Host capabilities Electron exposes for terminals and workspace tabs.
pub(super) const METHODS: [&str; 9] = [
    "terminals.listSessions",
    "terminals.readScreen",
    "terminals.sendInput",
    "terminals.openLocal",
    "terminals.shareSelection",
    "terminals.readSelection",
    "terminals.proposeInput",
    "workspace.listTabs",
    "workspace.focusTab",
];

pub(super) fn handles(method: &str) -> bool {
    METHODS.contains(&method)
}

fn valid_title(text: &str) -> bool {
    (1..=256).contains(&text.chars().count()) && !text.chars().any(|c| c.is_ascii_control())
}

fn valid_handle(text: &str) -> bool {
    (64..=256).contains(&text.len()) && !text.chars().any(|c| c.is_ascii_control())
}

pub(super) fn validate(method: &str, args: &mut Json) -> bool {
    let Some(values) = args.as_array_mut() else {
        return false;
    };
    match method {
        // Electron registers these three without parameter validation and
        // ignores whatever the plugin passes. Keep the same contract.
        "terminals.listSessions" | "terminals.openLocal" | "workspace.listTabs" => {
            values.clear();
            true
        }
        "terminals.readScreen" => {
            values.truncate(1);
            values.first().is_some_and(|v| READ_SCREEN.is_valid(v))
        }
        "terminals.sendInput" => {
            values.truncate(1);
            values.first().is_some_and(|v| SEND_INPUT.is_valid(v))
        }
        "workspace.focusTab" => {
            values.truncate(1);
            values.first().is_some_and(|v| FOCUS_TAB.is_valid(v))
        }
        "terminals.shareSelection" | "terminals.readSelection" => {
            values.truncate(1);
            let title = match values.first() {
                None | Some(Json::Null) => "Share terminal selection".to_owned(),
                Some(Json::String(s)) if valid_title(s) => s.clone(),
                Some(Json::Object(obj)) if obj.keys().all(|k| k == "title") => match obj.get("title") {
                    None | Some(Json::Null) => "Share terminal selection".to_owned(),
                    Some(Json::String(s)) if valid_title(s) => s.clone(),
                    _ => return false,
                },
                _ => return false,
            };
            *values = vec![serde_json::json!({ "title": title })];
            true
        }
        "terminals.proposeInput" => {
            // Support both Electron SDK positional `(handle, text, title?)`
            // and object form `({ handle, text, title? })`.
            let normalized = if values.len() == 1 && values[0].is_object() {
                let Some(obj) = values[0].as_object() else {
                    return false;
                };
                if obj
                    .keys()
                    .any(|k| !matches!(k.as_str(), "handle" | "text" | "title"))
                {
                    return false;
                }
                let Some(handle) = obj.get("handle").and_then(Json::as_str).filter(|h| valid_handle(h)) else {
                    return false;
                };
                let Some(text) = obj
                    .get("text")
                    .and_then(Json::as_str)
                    .filter(|t| selection::TerminalSelectionAuthority::validate_draft_text(t).is_ok())
                else {
                    return false;
                };
                let title = match obj.get("title") {
                    None | Some(Json::Null) => "Review terminal input draft".to_owned(),
                    Some(Json::String(s)) if valid_title(s) => s.clone(),
                    _ => return false,
                };
                serde_json::json!({ "handle": handle, "text": text, "title": title })
            } else if (2..=3).contains(&values.len()) {
                let Some(handle) = values[0].as_str().filter(|h| valid_handle(h)) else {
                    return false;
                };
                let Some(text) = values[1]
                    .as_str()
                    .filter(|t| selection::TerminalSelectionAuthority::validate_draft_text(t).is_ok())
                else {
                    return false;
                };
                let title = match values.get(2) {
                    None | Some(Json::Null) => "Review terminal input draft".to_owned(),
                    Some(Json::String(s)) if valid_title(s) => s.clone(),
                    _ => return false,
                };
                serde_json::json!({ "handle": handle, "text": text, "title": title })
            } else {
                return false;
            };
            *values = vec![normalized];
            true
        }
        _ => false,
    }
}

impl DefaultPluginHostService {
    /// Host-owned terminal selection & draft handle authority.
    pub fn terminal_selection(&self) -> Arc<selection::TerminalSelectionAuthority> {
        Arc::clone(&self.workers.terminal_selection)
    }

    /// Host-owned selected context authority (`context.selected-read`).
    pub fn selected_context(&self) -> Arc<super::selected_context::SelectedContextAuthority> {
        Arc::clone(&self.workers.selected_context)
    }

    /// Broadcast a bounded terminal lifecycle snapshot to subscribed plugins (`api.terminals.onDidChange`).
    /// Raw command text and terminal output are stripped by `normalize_terminal_event`.
    pub fn publish_terminal_event(&self, event: Json) -> Result<(), &'static str> {
        self.workers.publish_terminal_event(event)
    }
}

#[cfg(test)]
mod tests;
