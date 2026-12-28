//! Only sessions created by the external AI scope belong to it.
use super::*;
use netcatty_transport::external_mcp_loopback::{
    http_security::EXTERNAL_MCP_CHAT_SESSION_ID as EXTERNAL, shared,
};
struct Owner(WeakEntity<NetcattyShell>);
impl Global for Owner {}
pub(super) fn install(cx: &mut Context<NetcattyShell>) {
    let owner = Owner(cx.weak_entity());
    cx.set_global(owner);
}
/// Derive the chat/workspace key for one external MCP client.
/// Empty `mcp_session_id` keeps the legacy shared scope.
pub(super) fn chat_id(mcp_session_id: &str) -> String {
    if mcp_session_id.is_empty() {
        EXTERNAL.to_owned()
    } else {
        format!("{EXTERNAL}:{mcp_session_id}")
    }
}
pub(super) fn is_external_chat(chat: &str) -> bool {
    chat == EXTERNAL
        || chat
            .strip_prefix(EXTERNAL)
            .is_some_and(|rest| rest.starts_with(':') && rest.len() > 1)
}
pub(crate) fn count(cx: &App) -> usize {
    cx.try_global::<Owner>()
        .and_then(|o| o.0.upgrade())
        .map_or(0, |s| s.read(cx).all_external_ids(cx).len())
}
pub(super) fn live(workspace: &str) -> bool {
    is_external_chat(workspace) && shared().is_running()
}
impl NetcattyShell {
    pub(super) fn external_ids(&self, workspace: &str, cx: &App) -> Vec<String> {
        if self.app_locked || !shared().is_running() || !is_external_chat(workspace) {
            return Vec::new();
        }
        self.tabs
            .iter()
            .filter_map(|tab| self.workspace_controller.get_workspace(&tab.id))
            .flat_map(|w| w.read(cx).root.collect_session_ids())
            .filter(|id| self.catty_opened_sessions.validate(workspace, id).is_ok())
            .collect()
    }
    pub(super) fn all_external_ids(&self, cx: &App) -> Vec<String> {
        if self.app_locked || !shared().is_running() {
            return Vec::new();
        }
        self.tabs
            .iter()
            .filter_map(|tab| self.workspace_controller.get_workspace(&tab.id))
            .flat_map(|w| w.read(cx).root.collect_session_ids())
            .filter(|id| self.catty_opened_sessions.is_external_owned(id))
            .collect()
    }
    pub(super) fn session_tab(&self, session: &str, cx: &App) -> Option<String> {
        self.tabs
            .iter()
            .find(|t| {
                self.workspace_controller
                    .get_workspace(&t.id)
                    .is_some_and(|w| {
                        w.read(cx)
                            .root
                            .collect_session_ids()
                            .iter()
                            .any(|id| id == session)
                    })
            })
            .map(|t| t.id.clone())
    }
}

impl NetcattyShell {
    pub(super) fn mcp_prefs(&self) -> Option<SettingsRuntime> {
        SettingsRuntime::open_in_dir(self.settings_runtime.as_ref()?.root_dir().to_owned()).ok()
    }

    pub(super) fn focus_external_host(&self, cx: &mut Context<Self>) {
        if !self.mcp_prefs().is_some_and(|p| p.mcp_focus()) {
            return;
        }
        let owner = self.input_owner;
        cx.defer(move |cx| {
            if let Some(window) = cx.windows().into_iter().find(|w| w.window_id() == owner) {
                let _ = window.update(cx, |_, w, cx| {
                    cx.activate(true);
                    w.activate_window();
                });
            }
        });
    }

    pub(super) fn notify_external_approval(&self, tool: &str, cx: &mut Context<Self>) {
        let Some(prefs) = self.mcp_prefs() else {
            return;
        };
        match prefs.mcp_alert() {
            "off" => return,
            "unfocused" if cx.active_window().is_some() => return,
            _ => {}
        }
        let labels = netcatty_ui::i18n::Messages::current(cx);
        cx.show_system_notification(gpui_kit::SystemNotification {
            tag: uuid::Uuid::new_v4().to_string().into(),
            title: labels
                .text("ai.externalMcp.approvalAlert.notificationTitle")
                .into(),
            body: labels
                .text("ai.externalMcp.approvalAlert.notificationBody")
                .replace("{tool}", tool)
                .into(),
            actions: Vec::new(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn chat_id_isolates_non_empty_mcp_sessions_and_falls_back_when_empty() {
        assert_eq!(chat_id(""), EXTERNAL);
        assert_eq!(chat_id("client-a"), format!("{EXTERNAL}:client-a"));
        assert_ne!(chat_id("client-a"), chat_id("client-b"));
        assert!(is_external_chat(EXTERNAL));
        assert!(is_external_chat(&chat_id("client-a")));
        assert!(!is_external_chat("vault"));
        assert!(!is_external_chat(&format!("{EXTERNAL}:")));
    }
}
