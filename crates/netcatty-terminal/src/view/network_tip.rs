use super::NetworkTipAction::*;
use super::*;
use gpui_kit::{
    FontWeight, Role, StatefulInteractiveElement, assets::IconName, component::Icon, rgb,
};
use netcatty_ui::i18n::Messages;

impl TerminalView {
    pub(super) fn network_device_tip(
        &self,
        colors: &crate::TerminalChromeColors,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let callback = self.callbacks.network_tip.clone()?;
        let session = self.session.clone();
        let s = session.read(cx);
        if s.status != SessionStatus::Connected
            || s.is_ephemeral
            || s.ephemeral_host
            || s.protocol != "ssh"
        {
            return None;
        }
        match s.network_tip_visible {
            None if s.network_tip_eligible => {
                // Claim after rendering, outside both the session and shell borrows.
                cx.defer(move |cx| callback(session, Show, cx));
                return None;
            }
            Some(true) => {}
            _ => return None,
        }
        let m = Messages::current(cx);
        let c = colors.clone();
        let enable = callback.clone();
        let target = session.clone();
        let action = m.text("terminal.networkDevice.tip.action");
        Some(
            div()
                .id("network-device-tip")
                .debug_selector(|| "network-device-tip".into())
                .h(px(28.))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(12.))
                .mr(px(if compact { 40. } else { 0. }))
                .text_size(px(11.))
                .text_color(c.surface_fg.alpha(0.9))
                .border_b_1()
                .border_color(c.border.alpha(0.6))
                .bg(crate::themes::mix_srgb_hsla(
                    c.surface_fg,
                    c.surface_bg,
                    0.04,
                ))
                .child(
                    div()
                        .flex_none()
                        .text_color(rgb(0x3b82f6))
                        .child(Icon::new(IconName::Network).size(px(13.))),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .child(m.text("terminal.networkDevice.tip.message")),
                )
                .child(
                    div()
                        .id("network-tip-enable")
                        .debug_selector(|| "network-tip-enable".into())
                        .role(Role::Button)
                        .aria_label(action)
                        .focusable()
                        .tab_index(0)
                        .cursor_pointer()
                        .flex_none()
                        .px(px(8.))
                        .py(px(2.))
                        .rounded(px(4.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c.accent)
                        .hover(move |s| s.bg(c.accent.alpha(0.1)))
                        .child(action)
                        .on_click(move |_, _, cx| {
                            enable(target.clone(), Enable, cx);
                            cx.stop_propagation()
                        }),
                )
                .child(
                    div()
                        .id("network-tip-dismiss")
                        .debug_selector(|| "network-tip-dismiss".into())
                        .role(Role::Button)
                        .aria_label(m.text("terminal.networkDevice.tip.dismiss"))
                        .focusable()
                        .tab_index(0)
                        .cursor_pointer()
                        .flex_none()
                        .flex()
                        .items_center()
                        .rounded(px(4.))
                        .p(px(4.))
                        .text_color(c.muted_fg)
                        .hover(move |s| s.bg(c.toolbar_btn_hover))
                        .child(Icon::new(IconName::X).size(px(12.)))
                        .on_click(move |_, _, cx| {
                            callback(session.clone(), Dismiss, cx);
                            cx.stop_propagation()
                        }),
                )
                .into_any_element(),
        )
    }
}
