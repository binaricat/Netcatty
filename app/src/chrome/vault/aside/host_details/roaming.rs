use super::*;
use netcatty_ui::i18n::Messages;

pub(super) fn toggle(
    owner: WindowId,
    protocol: HostProtocol,
    local: Option<bool>,
    group: Option<bool>,
    ui: &UiTokens,
    messages: Messages,
) -> Div {
    let (id, inherited, reset) = match protocol {
        HostProtocol::Mosh => (
            "host-aside-mosh-toggle",
            "host-mosh-inherited",
            "host-mosh-reset",
        ),
        HostProtocol::Et => ("host-aside-et-toggle", "host-et-inherited", "host-et-reset"),
        _ => unreachable!("roaming SSH transport"),
    };
    let set = move |s: &mut HostAsideInteractiveState, next: Option<bool>| {
        let (selected, other) = if protocol == HostProtocol::Mosh {
            (&mut s.mosh_enabled, &mut s.et_enabled)
        } else {
            (&mut s.et_enabled, &mut s.mosh_enabled)
        };
        *selected = next;
        if next.or(group) == Some(true) {
            *other = Some(false);
        }
        if next == Some(true) {
            s.x11_forwarding = None;
        }
    };
    div()
        .flex()
        .gap(px(6.))
        .items_center()
        .when(group.is_some(), |el| {
            if local.is_none() {
                el.child(
                    div()
                        .debug_selector(move || inherited.into())
                        .border_1()
                        .border_color(ui.border)
                        .rounded(px(6.))
                        .px(px(5.))
                        .text_size(px(11.))
                        .text_color(ui.muted_foreground)
                        .child(messages.text("vault.groups.details.inherited")),
                )
            } else {
                el.child(
                    override_reset(reset, messages.text("common.useGroup"), NcButtonSize::IconXs, ui)
                        .on_click(move |_, _, cx| {
                            HostAsideInteractiveState::update(owner, cx, |s| set(s, None));
                        }),
                )
            }
        })
        .child(
            NcSwitch::new(id, local.or(group).unwrap_or(false), ui)
                .size(NcSwitchSize::Compact)
                .on_change(move |next, _, cx| {
                    HostAsideInteractiveState::update(owner, cx, |s| set(s, Some(next)));
                }),
        )
}
