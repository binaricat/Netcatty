//! Commands originate in the existing switcher and keyboard dispatcher. Only
//! host-derived context accompanies them. Command results are not UI trees.
use super::*;
use crate::runtime::plugin_host_views as views;
use netcatty_transport::plugin_host::{
    CommandSelection, HostCommandBinding, HostCommandContribution,
};
use serde_json::{json, Value};

impl NetcattyShell {
    fn plugin_key_context(&self, cx: &App) -> Value {
        let id = &self.active_tab_id;
        let mut context = json!({"netcatty.surface":"keybinding", "netcatty.activeTabId":id});
        if self.workspace_tab_ids.contains(id) || self.workspace_controller.pane_count(id, cx) > 1 {
            context["workspace.id"] = json!(id);
        }
        if let Some(sid) = self.workspace_controller.focused_session_id(id, cx) {
            if let Some(entity) = self.workspace_controller.sessions.get_session(&sid) {
                let session = entity.read(cx);
                context["terminal.sessionId"] = json!(sid);
                context["terminal.status"] = json!(session.status);
                context["host.protocol"] = json!(session.protocol);
                if let Some(host) = session.host_id.as_deref().filter(|host| !host.is_empty()) {
                    context["host.id"] = json!(host);
                }
            }
        }
        context
    }

    pub(super) fn plugin_binding_enabled(&self, binding: &HostCommandBinding, cx: &App) -> bool {
        binding.enabled_for(&self.plugin_key_context(cx))
    }

    pub(super) fn run_plugin_binding(
        &mut self,
        binding: HostCommandBinding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let context = self.plugin_key_context(cx);
        if views::keybindings(cx).contains(&binding) && binding.enabled_for(&context) {
            self.dispatch_plugin_command(CommandSelection::Shortcut(binding, context), window, cx);
        }
    }

    pub(super) fn run_plugin_command(
        &mut self,
        target: HostCommandContribution,
        alternate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if target.enabled && views::commands(cx).contains(&target) {
            let context = json!({"netcatty.surface":"commandPalette"});
            self.dispatch_plugin_command(
                CommandSelection::Menu(target, alternate, context),
                window,
                cx,
            );
        }
    }

    pub(crate) fn run_plugin_menu(
        &mut self,
        target: HostCommandContribution,
        alternate: bool,
        context: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if target.enabled && views::menus(cx, &context).contains(&target) {
            self.dispatch_plugin_command(
                CommandSelection::Menu(target, alternate, context),
                window,
                cx,
            );
        }
    }

    fn dispatch_plugin_command(
        &self,
        selection: CommandSelection,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_locked
            || self.window_role != ShellWindowRole::Primary
            || !self.plugin_prompts.is_empty()
        {
            return;
        }
        let Some(service) = views::command_service(cx) else {
            return;
        };
        let handle = TokioRuntime::handle(cx);
        let Ok(execute) = service.prepare_plugin_command(selection) else {
            crate::chrome::overlays::toast_error(
                crate::chrome::i18n::Messages::current(cx).text("plugins.command.failed"),
                None,
            );
            cx.notify();
            return;
        };
        let pending = handle.spawn_blocking(execute);
        cx.spawn(async move |this, cx| {
            if !matches!(pending.await, Ok(Ok(_))) {
                let _ = this.update(cx, |shell, cx| {
                    if !shell.app_locked {
                        crate::chrome::overlays::toast_error(
                            crate::chrome::i18n::Messages::current(cx)
                                .text("plugins.command.failed"),
                            None,
                        );
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
}
