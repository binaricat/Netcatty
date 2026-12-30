//! Place the same mounted surface in the main tab strip or above its content.
//! Host permission prompts remain above all plugin content.
use super::*;
use crate::chrome::plugins::{
    remote_surface::render_mounted_view, render_plugin_contribution_icon, Z_PLUGIN_VIEW,
};
use crate::runtime::plugin_host_views::overlay;
use netcatty_transport::plugin_host::PluginRequest;
use netcatty_ui::prelude::{NcButton, NcButtonSize, NcButtonVariant};

impl NetcattyShell {
    pub(super) fn sync_plugin_tabs(&mut self, cx: &mut Context<Self>) {
        if self.window_role != ShellWindowRole::Primary {
            return;
        }
        overlay::sync_tabs(&mut self.plugin_tab_ids, &self.active_tab_id, cx);
        self.tab_order
            .retain(|id| !id.starts_with(overlay::PREFIX) || self.plugin_tab_ids.contains(id));
        if self.active_tab_id.starts_with(overlay::PREFIX)
            && !self.plugin_tab_ids.contains(&self.active_tab_id)
        {
            self.set_active_tab_id(VAULT_TAB_ID.into());
        }
    }
    pub(super) fn close_plugin_tab(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        if !self.plugin_tab_ids.iter().any(|item| item == id) {
            return false;
        }
        let order = self.ordered_work_tab_ids();
        overlay::close(id, cx);
        self.plugin_tab_ids.retain(|item| item != id);
        self.tab_order.retain(|item| item != id);
        if self.active_tab_id == id {
            self.activate_surviving_neighbor(&order, id);
            self.rdp_vnc_controller
                .sync_background_pause(&self.active_tab_id, &TokioRuntime::handle(cx));
        }
        cx.notify();
        true
    }
    pub(super) fn open_plugin_palette_placement(
        &mut self,
        plugin: &str,
        view: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.show_plugin_placement(plugin, view, None, None, w, cx)
    }
    pub(super) fn show_plugin_placement(
        &mut self,
        plugin: &str,
        id: &str,
        params: Option<serde_json::Value>,
        request: Option<PluginRequest>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.app_locked || self.window_role != ShellWindowRole::Primary {
            return false;
        }
        let Some(key) = overlay::open(plugin, id, request.is_none(), params, request, w, cx) else {
            return false;
        };
        if overlay::tab(&key, cx).is_some() {
            self.active_tab_scroll.request_follow();
            if !self.plugin_tab_ids.contains(&key) {
                let mut order = self.all_work_tab_ids();
                order.push(key.clone());
                self.tab_order = order;
                self.plugin_tab_ids.push(key.clone());
            }
            self.select_tab(key, w, cx);
        }
        cx.notify();
        true
    }
    pub(super) fn render_plugin_placement(
        &mut self,
        is_tab: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.app_locked || self.window_role != ShellWindowRole::Primary {
            return None;
        }
        let (key, view, focus, autofocus) = overlay::foreground(is_tab, cx)?;
        let tokens = crate::ui_bridge::to_ui_tokens(&self.appearance.read(cx).tokens());
        let modal = view.location == "modal";
        let area = w.viewport_size();
        let name = view.location.clone();
        let mut surface = div()
            .id(SharedString::from(key.clone()))
            .debug_selector(move || format!("plugin-overlay-{name}"))
            .relative()
            .flex()
            .flex_col()
            .min_w_0()
            .min_h_0()
            .bg(tokens.background)
            .text_color(tokens.foreground)
            .overflow_hidden()
            .occlude()
            .aria_label(view.title.clone());
        if autofocus && self.plugin_prompts.is_empty() && (is_tab || modal) {
            w.focus(&focus, cx);
        }
        let content = render_mounted_view(&key, &tokens, w, cx);
        if is_tab {
            return Some(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .px(px(8.))
                    .pb(px(8.))
                    .child(
                        surface
                            .track_focus(&focus)
                            .flex_1()
                            .rounded(px(12.))
                            .border_1()
                            .border_color(tokens.border.alpha(0.6))
                            .child(content),
                    )
                    .into_any_element(),
            );
        }
        let close = NcButton::new("plugin-overlay-close", &tokens)
            .variant(NcButtonVariant::Ghost)
            .size(NcButtonSize::Sm)
            .icon(gpui_kit::assets::IconName::X)
            .on_click(cx.listener(move |shell, _, w, cx| {
                if overlay::active_key(cx) != Some(&key) {
                    return;
                }
                if let Some(previous) = overlay::close(&key, cx) {
                    w.focus(&previous, cx);
                } else {
                    w.focus(&shell.focus_handle, cx);
                }
                cx.notify();
            }));
        let title = div()
            .flex()
            .items_center()
            .h(px(44.))
            .flex_shrink_0()
            .gap(px(8.))
            .px(px(12.))
            .border_b_1()
            .border_color(tokens.border)
            .child(render_plugin_contribution_icon(
                Some(&view.icon),
                16.,
                tokens.muted_foreground,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_ellipsis()
                            .child(view.title),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(tokens.muted_foreground)
                            .text_ellipsis()
                            .child(view.plugin_name),
                    ),
            )
            .child(
                div()
                    .track_focus(&focus)
                    .when(modal, |s| {
                        s.on_key_down(cx.listener({
                            let entry = focus.clone();
                            move |_, e: &KeyDownEvent, w, cx| {
                                if entry.is_focused(w)
                                    && matches!(e.keystroke.key.as_str(), "enter" | "space")
                                {
                                    if let Some(k) = overlay::active_key(cx).map(str::to_owned) {
                                        if let Some(previous) = overlay::close(&k, cx) {
                                            w.focus(&previous, cx);
                                        }
                                    }
                                    cx.stop_propagation();
                                    cx.notify();
                                }
                            }
                        }))
                    })
                    .child(close),
            );
        surface = surface
            .child(title)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .when(modal, |s| s.p(px(12.)))
                    .child(content),
            )
            .absolute()
            .shadow_2xl()
            .border_color(tokens.border);
        surface = match view.location.as_str() {
            "aside" => surface
                .right_0()
                .top_0()
                .bottom_0()
                .w(area.width.min(px(420.)))
                .border_l_1(),
            "panel" => surface
                .left_0()
                .right_0()
                .bottom_0()
                .h(area.height * 0.42)
                .border_t_1(),
            "modal" => {
                let width = (area.width * 0.85).min(px(800.));
                surface
                    .role(gpui_kit::Role::Dialog)
                    .left((area.width - width) * 0.5)
                    .top(area.height * 0.15)
                    .w(width)
                    .h(area.height * 0.7)
                    .rounded(px(12.))
                    .border_1()
            }
            _ => return None,
        };
        Some(
            deferred(surface)
                .with_priority(Z_PLUGIN_VIEW)
                .into_any_element(),
        )
    }
}
