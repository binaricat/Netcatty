//! A plugin page owns a Catty mount, never its own chat implementation.
use super::contribution_hosts::render_plugin_vault_ai_sidebar;
use crate::chrome::side_panel::{
    ai_chat::{self, plugin_panel},
    state::AiChatPanelState,
};
use crate::{runtime::plugin_host_views, theme::NetcattyTokens, ui_bridge::to_ui_tokens};
use gpui_kit::*;
use netcatty_transport::plugin_host::SidebarTools;
use std::{path::PathBuf, rc::Rc};

#[cfg(all(test, feature = "ui-tests"))]
use crate::tokio_bridge::TokioRuntime;
#[cfg(all(test, feature = "ui-tests"))]
use serde_json::Value as Json;

fn input_prompt(prompt: &str) -> String {
    prompt.chars().take(8192).collect()
}

pub(crate) struct Assistant {
    name: String,
    view: String,
    state: AiChatPanelState,
    pub(crate) tokens: NetcattyTokens,
}

impl Assistant {
    pub(crate) fn new(
        name: String,
        tokens: NetcattyTokens,
        tools: SidebarTools,
        settings_dir: Option<PathBuf>,
        vault_dir: Option<PathBuf>,
        prompt: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let view = tools.view_id().to_owned();
        let state = plugin_panel::state(tools, settings_dir, vault_dir);
        let owner = window.window_handle().window_id();
        cx.on_release(move |this, cx| plugin_panel::release(owner, &this.state, cx))
            .detach();
        let panel = Self {
            name,
            view,
            state,
            tokens,
        };
        panel.prefill(prompt, window, cx);
        panel
    }

    pub(crate) fn attach_shell(&mut self, owner: WeakEntity<crate::shell::NetcattyShell>) {
        self.state.workspace_owner = Some(owner);
    }

    pub(crate) fn prefill(&self, prompt: &str, window: &mut Window, cx: &mut Context<Self>) {
        plugin_panel::prefill(&self.state, &input_prompt(prompt), window, cx);
        cx.notify();
    }
}

impl Render for Assistant {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        let dispatch = Rc::new(move |action, w: &mut Window, cx: &mut App| {
            let _ = weak.update(cx, |panel, cx| {
                if matches!(
                    action,
                    crate::chrome::side_panel::state::SidePanelAction::ClosePanel
                ) {
                    plugin_host_views::set_assistant(&panel.view, None, cx);
                    return;
                }
                plugin_panel::dispatch(&mut panel.state, action, w, cx);
                cx.notify();
            });
        });
        let body = ai_chat::render_ai_chat_panel(
            &self.tokens,
            &self.state,
            &self.name,
            dispatch,
            window,
            cx,
        );
        render_plugin_vault_ai_sidebar(
            window.window_handle().window_id(),
            &to_ui_tokens(&self.tokens),
            body,
            cx,
        )
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests;
