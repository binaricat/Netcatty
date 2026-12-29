//! The host summary may show an inherited route. Only a local override has ×.
use super::*;

pub(in crate::chrome::vault::aside) fn card<V: 'static>(
    owner: WindowId,
    draft: &HostAsideInteractiveState,
    ui: &UiTokens,
    action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> NcSectionCard {
    let m = Messages::current(cx);
    let card = NcSectionCard::new(m.text("hostDetails.proxy"), ui).icon(IconName::Globe);
    let edit = action.clone();
    let open = move |v: &mut V, w: &mut Window, cx: &mut Context<V>| {
        edit(
            v,
            VaultAction::OpenHostAsideSubPanel(HostAsideSubPanel::Proxy),
            w,
            cx,
        );
    };
    let selection = displayed(draft);
    let host = UiInputRegistry::value(owner, KEY_SUB_PROXY_HOST, cx);
    let command = UiInputRegistry::value(owner, KEY_SUB_PROXY_CMD, cx);
    let inherited = draft.proxy_kind == "Inherit"
        && host == draft.inherited_proxy_address
        && command == draft.inherited_proxy_command;
    let (kind, mut label, tip) = match selection.proxy_kind {
        "None" => (
            m.text("hostDetails.proxy.direct").to_owned(),
            m.text("hostDetails.proxy.directHint").to_owned(),
            None,
        ),
        "Profile" => match draft
            .proxy_choices
            .profiles
            .iter()
            .find(|p| Some(&p.id) == selection.proxy_profile_id.as_ref())
        {
            Some(p) => (
                p.kind.clone(),
                p.label.clone(),
                Some(format!("{} - {}", p.label, p.endpoint)),
            ),
            None => {
                let missing = m.text("hostDetails.proxyPanel.missingSaved").to_owned();
                (
                    m.text("hostDetails.proxyPanel.missing").to_owned(),
                    missing.clone(),
                    Some(missing),
                )
            }
        },
        // Never echo ProxyCommand arguments or inline credentials to the summary.
        "ProxyCommand" if !command.is_empty() => (
            "ProxyCommand".to_owned(),
            "ProxyCommand".to_owned(),
            Some("ProxyCommand".to_owned()),
        ),
        kind if !host.is_empty() => {
            let port = UiInputRegistry::value(owner, KEY_SUB_PROXY_PORT, cx);
            let endpoint = format!("{host}:{port}");
            (
                kind.to_owned(),
                endpoint.clone(),
                Some(format!("{kind} {endpoint}")),
            )
        }
        _ => {
            return card.child(host_details::subpanel_link_row(
                "host-aside-open-proxy",
                ui,
                m.text("hostDetails.proxy.configure").to_owned(),
                None,
                open,
                cx,
            ))
        }
    };
    if inherited {
        label.push_str(" · ");
        label.push_str(m.text("vault.groups.details.inherited"));
    }
    let key = open.clone();
    let hover = ui.secondary;
    let summary = div()
        .id("host-aside-open-proxy")
        .debug_selector(|| "host-aside-open-proxy".into())
        .role(Role::Button)
        .aria_label(format!("{kind} {label}"))
        .focusable()
        .tab_index(0)
        .min_w_0()
        .flex_1()
        .flex()
        .items_center()
        .gap(px(8.))
        .p(px(8.))
        .rounded(px(6.))
        .cursor_pointer()
        .bg(hover.alpha(0.5))
        .hover(move |s| s.bg(hover))
        .on_click(cx.listener(move |v, _, w, cx| open(v, w, cx)))
        .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
            if matches!(e.keystroke.key.as_str(), "space" | "enter") {
                cx.stop_propagation();
                key(v, w, cx);
            }
        }))
        .when_some(tip, |el, tip| {
            el.tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(tip.clone()).build(w, cx))
        })
        .child(NcBadge::new(kind, ui).variant(netcatty_ui::controls::NcBadgeVariant::Secondary))
        .child(
            div()
                .debug_selector(move || {
                    if inherited {
                        "host-proxy-summary-inherited".into()
                    } else {
                        "host-proxy-summary-local".into()
                    }
                })
                .flex_1()
                .min_w_0()
                .text_size(px(14.))
                .truncate()
                .child(label),
        );
    let muted = UiTokens {
        foreground: ui.muted_foreground,
        ..*ui
    };
    card.child(
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(summary)
            .when(!inherited, |row| {
                row.child(
                    NcButton::new("host-aside-clear-proxy", &muted)
                        .variant(NcButtonVariant::Ghost)
                        .size(NcButtonSize::IconSm)
                        .width(px(36.))
                        .height(px(36.))
                        .icon(IconName::X)
                        .accessibility_label(m.text("hostDetails.proxyPanel.remove"))
                        .on_click(cx.listener(move |v, _, w, cx| {
                            clear_host(w, cx);
                            action(v, VaultAction::ClearHostFormProxy, w, cx);
                        })),
                )
            }),
    )
}
