//! A group shows only its own proxy, never a copy of the parent or global profile.
use super::*;
use netcatty_domain::models::{GroupConfig, ProxyType};

pub(crate) fn hydrate(group: &GroupConfig, choices: ProxyChoices, w: &mut Window, cx: &mut App) {
    let owner = w.window_handle().window_id();
    UiInputRegistry::remove_prefix(owner, "host-aside.sub.proxy_", cx);
    let direct = group.direct_proxy == Some(true);
    let profile = group
        .proxy_profile_id
        .clone()
        .filter(|v| !v.is_empty() && !direct);
    let proxy = group
        .proxy_config
        .as_ref()
        .filter(|_| !direct && profile.is_none());
    let m = Messages::current(cx);
    let port = proxy
        .filter(|p| p.kind != ProxyType::Command)
        .map(|p| p.port.to_string())
        .unwrap_or_default();
    for (key, value, hint) in [
        (
            KEY_SUB_PROXY_HOST,
            proxy.map(|p| p.host.as_str()),
            m.text("hostDetails.proxyPanel.hostPlaceholder"),
        ),
        (
            KEY_SUB_PROXY_CMD,
            proxy.and_then(|p| p.command.as_deref()),
            m.text("hostDetails.proxyPanel.commandPlaceholder"),
        ),
        (
            KEY_SUB_PROXY_USER,
            proxy.and_then(|p| p.username.as_deref()),
            m.text("hostDetails.proxyPanel.usernamePlaceholder"),
        ),
        (KEY_SUB_PROXY_PORT, Some(port.as_str()), "3128"),
    ] {
        UiInputRegistry::ensure(key, value.unwrap_or_default(), hint, w, cx);
    }
    UiInputRegistry::ensure_masked(
        KEY_SUB_PROXY_PASS,
        proxy
            .and_then(|p| p.password.as_deref())
            .unwrap_or_default(),
        m.text("hostDetails.proxyPanel.passwordPlaceholder"),
        w,
        cx,
    );
    for key in [
        KEY_SUB_PROXY_HOST,
        KEY_SUB_PROXY_PORT,
        KEY_SUB_PROXY_USER,
        KEY_SUB_PROXY_PASS,
    ] {
        let window = w.window_handle();
        UiInputRegistry::on_input_change(key, w, cx, move |input, cx| {
            let input = input.clone();
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, w, cx| {
                    if UiInputRegistry::input(owner, key, cx).as_ref() == Some(&input) {
                        begin_manual(key, w, cx);
                    }
                });
            });
        });
    }
    HostAsideInteractiveState::update(owner, cx, |s| {
        s.proxy_choices = choices;
        s.inherited_proxy_kind = None;
        s.inherited_proxy_address.clear();
        s.inherited_proxy_command.clear();
        s.inherited_proxy_profile = None;
        s.inherited_proxy_identity = None;
        s.proxy_kind = if direct {
            "None"
        } else if profile.is_some() {
            "Profile"
        } else {
            match proxy.map(|p| &p.kind) {
                Some(ProxyType::OpenVpn) => "Profile",
                Some(ProxyType::Http) => "HTTP",
                Some(ProxyType::Socks5) => "SOCKS5",
                Some(ProxyType::Command) => "ProxyCommand",
                None => "Inherit",
            }
        };
        s.proxy_profile_id = profile;
        s.proxy_identity_id = proxy.and_then(|p| p.identity_id.clone());
    });
}

/// Empty group proxy controls start without a config. Electron creates the
/// HTTP draft on the first field edit. A deliberately cleared port stays blank.
pub(super) fn begin_manual(key: &str, w: &mut Window, cx: &mut App) {
    let owner = w.window_handle().window_id();
    let state = HostAsideInteractiveState::snapshot(owner, cx);
    if state.proxy_kind != "Inherit"
        && !(state.proxy_kind == "Profile"
            && !state
                .proxy_choices
                .profiles
                .iter()
                .any(|p| Some(&p.id) == state.proxy_profile_id.as_ref()))
    {
        return;
    }
    if key != KEY_SUB_PROXY_PORT && UiInputRegistry::value(owner, KEY_SUB_PROXY_PORT, cx).is_empty()
    {
        UiInputRegistry::set_value(KEY_SUB_PROXY_PORT, "8080", w, cx);
    }
    HostAsideInteractiveState::update(owner, cx, |s| {
        s.proxy_kind = "HTTP";
        s.proxy_profile_id = None;
    });
}

pub(in crate::chrome::vault::aside) fn clear(w: &mut Window, cx: &mut App) {
    reset_inputs(w, cx);
    UiInputRegistry::set_value(KEY_SUB_PROXY_PORT, "", w, cx);
    HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| {
        s.proxy_kind = "Inherit";
        s.proxy_profile_id = None;
        s.proxy_identity_id = None;
    });
}

pub(in crate::chrome::vault::aside) fn card<V: 'static>(
    owner: WindowId,
    d: &HostAsideInteractiveState,
    ui: &UiTokens,
    action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let m = Messages::current(cx);
    let host = UiInputRegistry::value(owner, KEY_SUB_PROXY_HOST, cx);
    let summary = match d.proxy_kind {
        "None" => Some((
            m.text("hostDetails.proxy.direct").to_owned(),
            m.text("hostDetails.proxy.directHint").to_owned(),
        )),
        "Profile" if host.trim().is_empty() => {
            let profile = d
                .proxy_choices
                .profiles
                .iter()
                .find(|p| Some(&p.id) == d.proxy_profile_id.as_ref());
            Some(
                profile
                    .map(|p| (p.kind.clone(), p.label.clone()))
                    .unwrap_or_else(|| {
                        (
                            m.text("hostDetails.proxyPanel.missing").to_string(),
                            m.text("hostDetails.proxyPanel.missingSaved").to_string(),
                        )
                    }),
            )
        }
        "ProxyCommand" => (!UiInputRegistry::value(owner, KEY_SUB_PROXY_CMD, cx)
            .trim()
            .is_empty())
        .then(|| {
            (
                "ProxyCommand".to_owned(),
                m.text("hostDetails.proxyPanel.customProxy").to_owned(),
            )
        }),
        kind if !host.trim().is_empty() => {
            let port = UiInputRegistry::value(owner, KEY_SUB_PROXY_PORT, cx);
            let kind = if kind == "SOCKS5" { "SOCKS5" } else { "HTTP" };
            Some((kind.to_owned(), format!("{}:{port}", host.trim())))
        }
        _ => None,
    };
    let hover = ui.secondary;
    let mut trigger = div()
        .id("group-aside-open-proxy")
        .debug_selector(|| "group-aside-open-proxy".into())
        .flex_1()
        .min_w_0()
        .h(px(if summary.is_some() { 38. } else { 36. }))
        .flex()
        .items_center()
        .gap_2()
        .px(px(if summary.is_some() { 8. } else { 16. }))
        .rounded_md()
        .text_size(px(14.))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(cx.listener(move |v, _, w, cx| {
            action(
                v,
                VaultAction::OpenHostAsideSubPanel(HostAsideSubPanel::Proxy),
                w,
                cx,
            )
        }));
    let remove = summary.is_some();
    if let Some((kind, label)) = summary {
        let tooltip = d
            .proxy_choices
            .profiles
            .iter()
            .find(|p| d.proxy_kind == "Profile" && Some(&p.id) == d.proxy_profile_id.as_ref())
            .map(|p| format!("{} - {}", p.label, p.endpoint))
            .unwrap_or_else(|| format!("{kind} - {label}"));
        trigger = trigger
            .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(tooltip.clone()).build(w, cx))
            .bg(ui.secondary.alpha(0.5))
            .child(NcBadge::new(kind, ui).variant(netcatty_ui::controls::NcBadgeVariant::Secondary))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_center()
                    .truncate()
                    .child(label),
            );
    } else {
        trigger = trigger
            .child(Icon::new(IconName::Plus).size(px(14.)))
            .child(m.text("hostDetails.proxy.configure"));
    }
    NcSectionCard::new(m.text("hostDetails.proxy"), ui)
        .icon(IconName::Globe)
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(trigger)
                .when(remove, |row| {
                    row.child(
                        NcButton::new("group-aside-clear-proxy", ui)
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::IconSm)
                            .width(px(36.))
                            .height(px(36.))
                            .icon(IconName::X)
                            .accessibility_label(m.text("hostDetails.proxyPanel.remove"))
                            .on_click(|_, w, cx| clear(w, cx)),
                    )
                }),
        )
}
