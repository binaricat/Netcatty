use super::*;
use crate::chrome::plugins::contribution_hosts::render_plugin_terminal_sidebar_launcher;
use crate::runtime::plugin_host_views::terminal;

impl NetcattyShell {
    pub(super) fn plugin_toolbar(
        owner: &gpui_kit::WeakEntity<Self>,
        session: &str,
        cx: &App,
    ) -> Option<AnyElement> {
        let catalog = terminal::catalog(cx)?;
        let shell = owner.upgrade()?;
        let app = shell.read(cx);
        if app.app_locked || app.window_role != ShellWindowRole::Primary {
            return None;
        }
        let state = &app.side_panel_state;
        let active = state
            .focused_domain_tool()
            .filter(|_| state.open)
            .and_then(|tool| state.plugin_pages.iter().find(|p| p.tool == tool))
            .map(|page| page.view_id.as_str());
        let tokens = crate::ui_bridge::to_ui_tokens(&app.appearance.read(cx).tokens());
        let sid = session.to_owned();
        let owner = owner.clone();
        Some(
            render_plugin_terminal_sidebar_launcher(
                &catalog.views,
                active,
                &catalog.badges,
                &tokens,
                std::rc::Rc::new(move |id, window, cx| {
                    let _ = owner.update(cx, |shell, cx| {
                        if shell
                            .open_terminal_plugin(
                                &id,
                                Some(&sid),
                                serde_json::json!({}),
                                window,
                                cx,
                            )
                            .is_err()
                            && !shell.app_locked
                        {
                            crate::chrome::overlays::toast_info(
                                crate::chrome::i18n::Messages::current(cx)
                                    .text("plugins.sidebar.selectTerminal"),
                                None,
                            );
                        }
                    });
                }),
            )
            .into_any_element(),
        )
    }

    pub(super) fn open_terminal_plugin(
        &mut self,
        view_id: &str,
        source: Option<&str>,
        params: serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<String, &'static str> {
        let state = &self.side_panel_state;
        if self.app_locked
            || self.active_tab_id != state.active_tab_id
            || terminal::catalog(cx).is_none()
        {
            return Err("View unavailable");
        }
        let session = self
            .workspace_controller
            .focused_session_id(&self.active_tab_id, cx)
            .ok_or("Select a terminal")?;
        if source.is_some_and(|sid| sid != session) {
            return Err("Terminal no longer active");
        }
        let page = state
            .plugin_pages
            .iter()
            .find(|p| p.view_id == view_id)
            .cloned()
            .ok_or("View unavailable")?;
        let key = terminal::ensure(&page, &self.active_tab_id, &session, params, cx)
            .ok_or("View unavailable")?;
        self.handle_side_panel_action(SidePanelAction::OpenDomainTool(page.tool), window, cx);
        cx.notify();
        Ok(key)
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests;
