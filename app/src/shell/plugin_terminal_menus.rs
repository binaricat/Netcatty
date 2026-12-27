//! Plugin commands share the real terminal toolbar and canvas menu. Resolve
//! against the pane that rendered them, not the last focused split.
use super::*;
use crate::runtime::plugin_host_views as views;
use gpui_kit::base::A11yDisabledExt as _;
use netcatty_terminal::chrome::{CanvasMenuAction, CanvasMenuState};
use netcatty_transport::plugin_host::HostCommandContribution;
use serde_json::{json, Value};

impl NetcattyShell {
    fn terminal_menu_context(
        &self,
        sid: &str,
        surface: &str,
        state: Option<CanvasMenuState>,
        cx: &App,
    ) -> Option<Value> {
        if self.app_locked || self.window_role != ShellWindowRole::Primary {
            return None;
        }
        let workspace = self.workspace_controller.workspace_for_session(sid, cx)?;
        if workspace != self.active_tab_id {
            return None;
        }
        let entity = self.workspace_controller.sessions.get_session(sid)?;
        let session = entity.read(cx);
        let mut context = json!({
            "netcatty.surface": surface,
            "terminal.sessionId": sid,
            "terminal.status": session.status,
            "host.protocol": session.protocol,
        });
        if let Some(host) = session.host_id.as_deref().filter(|s| !s.is_empty()) {
            context["host.id"] = json!(host);
        }
        if self.workspace_tab_ids.contains(workspace)
            || self.workspace_controller.pane_count(workspace, cx) > 1
        {
            context["workspace.id"] = json!(workspace);
        }
        if let Some(state) = state {
            context["terminal.hasSelection"] = json!(state.has_selection);
            context["terminal.alternateScreen"] = json!(state.alternate_screen);
            context["terminal.reconnectable"] = json!(state.reconnectable);
        }
        Some(context)
    }

    fn terminal_menu_dispatch(
        owner: &WeakEntity<Self>,
        target: HostCommandContribution,
        context: Value,
        state: Option<CanvasMenuState>,
    ) -> impl Fn(bool, &mut Window, &mut App) + 'static {
        let owner = owner.clone();
        move |alternate, window, cx| {
            let _ = owner.update(cx, |shell, cx| {
                let Some(sid) = context["terminal.sessionId"].as_str() else {
                    return;
                };
                if shell
                    .terminal_menu_context(sid, &target.location, state, cx)
                    .as_ref()
                    == Some(&context)
                {
                    shell.run_plugin_menu(target.clone(), alternate, context.clone(), window, cx);
                }
            });
        }
    }

    pub(super) fn terminal_context_contributions(
        owner: &WeakEntity<Self>,
        sid: &str,
        state: CanvasMenuState,
        color: Hsla,
        cx: &App,
    ) -> Vec<CanvasMenuAction> {
        if !views::has_terminal_menus(cx) {
            return Vec::new();
        }
        let Some(context) = owner.upgrade().and_then(|shell| {
            shell
                .read(cx)
                .terminal_menu_context(sid, "terminal/context", Some(state), cx)
        }) else {
            return Vec::new();
        };
        views::menus(cx, &context)
            .into_iter()
            .map(|item| {
                let dispatch =
                    Self::terminal_menu_dispatch(owner, item.clone(), context.clone(), Some(state));
                CanvasMenuAction {
                    id: format!("plugin-terminal-{}", item.menu_id),
                    icon: views::menu_icon(cx, &item, 14., color),
                    label: item.title,
                    shortcut: item.shortcut,
                    enabled: item.enabled,
                    checked: item.checked == Some(true),
                    activate: Box::new(move |w, cx| dispatch(w.modifiers().alt, w, cx)),
                }
            })
            .collect()
    }

    pub(super) fn terminal_toolbar_contributions(
        owner: &WeakEntity<Self>,
        sid: &str,
        width: f32,
        cx: &App,
    ) -> Option<AnyElement> {
        let launcher = Self::plugin_toolbar(owner, sid, cx);
        if !views::has_terminal_menus(cx) {
            return launcher;
        }
        let shell = owner.upgrade()?;
        let app = shell.read(cx);
        let mut menus = Vec::new();
        for location in ["terminal/toolbar", "statusBar"] {
            let context = app.terminal_menu_context(sid, location, None, cx)?;
            menus.extend(
                views::menus(cx, &context)
                    .into_iter()
                    .map(|item| (item, context.clone())),
            );
        }
        if menus.is_empty() {
            return launcher;
        }
        menus.sort_by(|(a, _), (b, _)| a.compare_menu(b));
        let tokens = crate::ui_bridge::to_ui_tokens(&app.appearance.read(cx).tokens());
        let buttons = menus.into_iter().map(|(item, context)| {
            let selector = format!("plugin-terminal-{}", item.menu_id);
            let tip = if item.shortcut.is_empty() {
                item.title.clone()
            } else {
                format!("{} ({})", item.title, item.shortcut)
            };
            let status = item.location == "statusBar";
            let checked = item.checked == Some(true);
            let color = if checked {
                tokens.primary
            } else {
                tokens.foreground
            };
            let button = div()
                .id(SharedString::from(selector.clone()))
                .debug_selector(|| selector.clone())
                .role(gpui_kit::Role::Button)
                .aria_label(item.title.clone())
                .tooltip(netcatty_ui::controls::nc_tooltip_builder(tip, tokens))
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .h(px(24.))
                .rounded(px(netcatty_ui::prelude::RADIUS_SM))
                .text_color(color)
                .child(views::menu_icon(cx, &item, 12., color))
                .when(checked, |b| b.bg(tokens.primary.alpha(0.16)))
                .when(!status, |b| b.w(px(24.)))
                .when(status, |b| {
                    b.px(px(8.))
                        .gap(px(4.))
                        .text_size(px(11.))
                        .child(div().max_w(px(144.)).truncate().child(item.title.clone()))
                });
            if !item.enabled {
                return button.opacity(0.5).a11y_disabled(true).into_any_element();
            }
            let dispatch = Self::terminal_menu_dispatch(owner, item, context, None);
            button
                .cursor_pointer()
                .hover(move |b| b.bg(tokens.accent))
                .on_click(move |ev, w, cx| dispatch(ev.modifiers().alt, w, cx))
                .into_any_element()
        });
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(2.))
                .children(launcher)
                .child(
                    div()
                        .id("terminal-command-buttons")
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .max_w(px((width * 0.3).max(48.)))
                        .overflow_x_scroll()
                        .children(buttons),
                )
                .into_any_element(),
        )
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests;
