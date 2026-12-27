//! Enumerate only identifiers and labels for the host-owned Settings window.
use super::*;

impl NetcattyShell {
    pub(crate) fn plugin_setting_hosts(&self) -> Vec<(String, String)> {
        self.vault_runtime
            .iter()
            .flat_map(|v| &v.payload().hosts)
            .map(|h| {
                let label = if h.label.is_empty() {
                    &h.hostname
                } else {
                    &h.label
                };
                (h.id.to_string(), label.clone())
            })
            .collect()
    }
}

pub(crate) fn plugin_setting_targets(
    shell: &NetcattyShell,
    cx: &App,
) -> (Vec<(String, String)>, Vec<(String, String)>) {
    let mut sessions = Vec::new();
    let mut workspaces = Vec::new();
    for tab in shell.presented_terminal_tabs(cx) {
        if let Some(workspace) = shell.workspace_controller.get_workspace(&tab.id) {
            workspaces.push((tab.id, tab.title));
            for id in workspace.read(cx).root.collect_session_ids() {
                if let Some(entry) = shell.workspace_controller.sessions.get_session(&id) {
                    sessions.push((id, entry.read(cx).display_title(cx).to_owned()));
                }
            }
        } else if shell
            .workspace_controller
            .sessions
            .get_session(&tab.id)
            .is_some()
        {
            sessions.push((tab.id, tab.title))
        }
    }
    (workspaces, sessions)
}
