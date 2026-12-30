use super::*;

impl NetcattyShell {
    // The browser belongs to a terminal pane. A workspace's owning tab may
    // still name the first host even when another pane matches this request.
    fn browser_session_for_host(&self, host_id: &str, cx: &App) -> Option<(String, String)> {
        self.tabs.iter().find_map(|tab| {
            if self.catty_opened_sessions.is_silent(&tab.id)
                || self.terminal_popups.is_moved_tab(&tab.id)
            {
                return None;
            }
            let workspace = self.workspace_controller.get_workspace(&tab.id)?;
            let session = workspace
                .read(cx)
                .root
                .collect_session_ids()
                .into_iter()
                .find(|id| {
                    self.workspace_controller
                        .sessions
                        .get_session(id)
                        .is_some_and(|entity| {
                            let session = entity.read(cx);
                            session.host_id.as_deref() == Some(host_id)
                                && matches!(session.protocol.as_str(), "ssh" | "mosh" | "local")
                        })
                })?;
            Some((tab.id.clone(), session))
        })
    }

    pub(in crate::shell) fn open_vault_browser(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_locked {
            return;
        }
        let messages = crate::chrome::i18n::Messages::current(cx);
        let Some((host, _)) = self.find_host_with_group(id) else {
            crate::chrome::overlays::toast_error(messages.text("pf.error.hostNotFound"), None);
            return;
        };
        let protocol = host.protocol;
        if !matches!(
            protocol,
            HostProtocol::Ssh | HostProtocol::Mosh | HostProtocol::Local
        ) {
            return;
        }

        self.release_forwarded_browser();
        if let Some((tab, session)) = self.browser_session_for_host(id, cx) {
            if let Some(workspace) = self.workspace_controller.get_workspace(&tab) {
                workspace.update(cx, |ws, cx| ws.set_focused(session, cx));
            }
            self.select_tab(tab, window, cx);
        } else {
            // Connect to the terminal itself, even for a host that defaults
            // to an attached desktop or has an interactive protocol picker.
            let next = self.tabs.len();
            self.activate_vault_host_protocol(id.to_owned(), protocol, cx);
            if self
                .tabs
                .get(next)
                .is_none_or(|tab| tab.id != self.active_tab_id)
                || self
                    .workspace_controller
                    .focused_session_id(&self.active_tab_id, cx)
                    .is_none()
            {
                crate::chrome::overlays::toast_error(
                    messages.text("terminal.connectionErrorTitle"),
                    None,
                );
                return;
            }
        }
        self.side_panel_state.open_tool(SidePanelTool::HostBrowser);
        self.select_browser_session(window, cx);
        cx.notify();
    }
}
