pub(crate) mod group;
pub(super) mod host;
use super::*;
use crate::chrome::vault::proxies::{
    has_incomplete_proxy_identity, has_missing_proxy_identity, has_unreadable_proxy_credential,
    ProxiesState,
};
use netcatty_ui::i18n::Messages;

#[derive(Debug, Clone)]
struct Profile {
    id: String,
    label: String,
    kind: String,
    endpoint: String,
    issue: Option<&'static str>,
}
#[derive(Debug, Clone)]
struct Identity {
    id: String,
    label: String,
    username: String,
    issue: Option<&'static str>,
}
#[derive(Debug, Default, Clone)]
pub struct ProxyChoices {
    profiles: Vec<Profile>,
    identities: Vec<Identity>,
}

impl ProxyChoices {
    pub fn from_vault(state: &ProxiesState) -> Self {
        let issue = |id: Option<&str>, user: Option<&str>, pass: Option<&str>| {
            let identities = &state.available_identities;
            if has_missing_proxy_identity(id, identities) {
                Some("hostDetails.proxyPanel.missingIdentity")
            } else if has_incomplete_proxy_identity(id, identities) {
                Some("hostDetails.proxyPanel.incompleteIdentity")
            } else if has_unreadable_proxy_credential(id, user, pass, identities) {
                Some("hostDetails.proxyPanel.unreadableIdentity")
            } else {
                None
            }
        };
        Self {
            profiles: state
                .profiles
                .iter()
                .map(|p| Profile {
                    id: p.id.clone(),
                    label: p.name.clone(),
                    kind: p.kind.label().to_owned(),
                    // A saved command can contain authentication material. Only
                    // the proxy editor should ever receive the command itself.
                    endpoint: if p.kind == crate::chrome::vault::proxies::ProxyKind::OpenVpn {
                        "OpenVPN".to_owned()
                    } else if p.kind == crate::chrome::vault::proxies::ProxyKind::ProxyCommand {
                        "ProxyCommand".to_owned()
                    } else {
                        p.endpoint.clone()
                    },
                    issue: issue(
                        state.profile_identity_ids.get(&p.id).map(String::as_str),
                        state.profile_usernames.get(&p.id).map(String::as_str),
                        state.profile_passwords.get(&p.id).map(String::as_str),
                    ),
                })
                .collect(),
            identities: state
                .available_identities
                .iter()
                .map(|i| Identity {
                    id: i.id.clone(),
                    label: i.label.clone(),
                    username: i.username.clone(),
                    issue: issue(Some(&i.id), None, None),
                })
                .collect(),
        }
    }
}
pub(super) struct Validation {
    pub can_save: bool,
    pub can_back: bool,
    issue: Option<&'static str>,
}

struct Selection {
    proxy_kind: &'static str,
    proxy_profile_id: Option<String>,
    proxy_identity_id: Option<String>,
}

fn displayed(d: &HostAsideInteractiveState) -> Selection {
    if d.proxy_kind == "Inherit" {
        Selection {
            proxy_kind: d.inherited_proxy_kind.unwrap_or("HTTP"),
            proxy_profile_id: d.inherited_proxy_profile.clone(),
            proxy_identity_id: d.inherited_proxy_identity.clone(),
        }
    } else {
        Selection {
            proxy_kind: d.proxy_kind,
            proxy_profile_id: d.proxy_profile_id.clone(),
            proxy_identity_id: d.proxy_identity_id.clone(),
        }
    }
}
pub(super) fn validation(input_owner: gpui_kit::WindowId, d: &HostAsideInteractiveState, cx: &App) -> Validation {
    let data = &d.proxy_choices;
    let d = displayed(d);
    if d.proxy_kind == "None" {
        return Validation {
            can_save: true,
            can_back: true,
            issue: None,
        };
    }
    if let Some(item) = d
        .proxy_profile_id
        .as_ref()
        .and_then(|id| data.profiles.iter().find(|v| v.id == *id))
    {
        return Validation {
            can_save: item.issue.is_none(),
            can_back: item.issue.is_none(),
            issue: item.issue,
        };
    }
    let command = d.proxy_kind == "ProxyCommand";
    let host = UiInputRegistry::value(input_owner, KEY_SUB_PROXY_HOST, cx);
    let port = UiInputRegistry::value(input_owner, KEY_SUB_PROXY_PORT, cx);
    let invalid_port =
        !command && !host.trim().is_empty() && port.parse::<u16>().ok().is_none_or(|p| p == 0);
    let issue = if invalid_port {
        Some("proxyProfiles.error.port")
    } else if command {
        None
    } else if d.proxy_identity_id.is_none()
        && has_unreadable_proxy_credential(
            None,
            Some(&UiInputRegistry::value(input_owner, KEY_SUB_PROXY_USER, cx)),
            Some(&UiInputRegistry::value(input_owner, KEY_SUB_PROXY_PASS, cx)),
            &[],
        )
    {
        Some("hostDetails.proxyPanel.unreadableIdentity")
    } else {
        d.proxy_identity_id.as_ref().and_then(|id| {
            match data.identities.iter().find(|i| &i.id == id) {
                Some(identity) => identity.issue,
                None => Some("hostDetails.proxyPanel.missingIdentity"),
            }
        })
    };
    let filled = if command {
        !UiInputRegistry::value(input_owner, KEY_SUB_PROXY_CMD, cx)
            .trim()
            .is_empty()
    } else {
        !host.trim().is_empty()
    };
    Validation {
        can_save: filled && issue.is_none(),
        can_back: issue.is_none(),
        issue,
    }
}

pub(in crate::chrome::vault) fn section(
    label: &'static str,
    icon: IconName,
    trailing: Option<AnyElement>,
    ui: &UiTokens,
) -> Div {
    div()
        .w_full()
        .rounded(px(8.))
        .border_1()
        .border_color(ui.border.alpha(0.8))
        .bg(ui.card)
        .shadow_sm()
        .p(px(12.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            Icon::new(icon)
                                .size(px(14.))
                                .text_color(ui.muted_foreground),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .line_height(px(16.))
                                .child(label),
                        ),
                )
                .children(trailing),
        )
}

pub(super) fn render<V: 'static>(input_owner: gpui_kit::WindowId,
    d: &HostAsideInteractiveState,
    ui: &UiTokens,
    width: f32,
    group: bool,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let menu_width = (width - 57.).max(128.);
    let address = UiInputRegistry::value(input_owner, KEY_SUB_PROXY_HOST, cx);
    let command = UiInputRegistry::value(input_owner, KEY_SUB_PROXY_CMD, cx);
    let allow_remove = (!group && d.proxy_kind != "Inherit")
        || (group && matches!(d.proxy_kind, "None" | "Profile"))
        || (!address.is_empty() && address != d.inherited_proxy_address)
        || (!command.is_empty() && command != d.inherited_proxy_command);
    let data = &d.proxy_choices;
    let issue = validation(input_owner, d, cx).issue;
    let d = displayed(d);
    let m = Messages::current(cx);
    let profile = d
        .proxy_profile_id
        .as_ref()
        .and_then(|id| data.profiles.iter().find(|p| &p.id == id));
    let direct = d.proxy_kind == "None";
    let profile_id = if direct {
        "__direct__"
    } else {
        profile.map(|p| p.id.as_str()).unwrap_or("__custom__")
    };
    let mut menu = vec![
        (
            "__direct__".into(),
            m.text("hostDetails.proxy.direct").into(),
        ),
        (
            "__custom__".into(),
            m.text("hostDetails.proxyPanel.customProxy").into(),
        ),
    ];
    menu.extend(
        data.profiles
            .iter()
            .map(|v| (v.id.clone(), v.label.clone())),
    );
    let mut top = section(
        m.text("hostDetails.proxyPanel.savedProxy"),
        IconName::Globe,
        None,
        ui,
    )
    .child(host_choice("host-proxy-source", 40.,
        profile_id.into(),
        menu,
        ui,
        move |id, w, cx| {
            let before = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx);
            if id == "__custom__" {
                let shown = displayed(&before);
                if matches!(shown.proxy_kind, "HTTP" | "SOCKS5" | "ProxyCommand")
                    && shown.proxy_profile_id.is_none()
                {
                    if before.proxy_kind == "Inherit" {
                        HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| {
                            s.proxy_kind = shown.proxy_kind;
                            s.proxy_identity_id = shown.proxy_identity_id;
                        });
                    }
                    return;
                }
            }
            reset_inputs(w, cx);
            if group {
                UiInputRegistry::set_value(KEY_SUB_PROXY_PORT, "", w, cx);
            }
            HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |d| {
                d.proxy_profile_id = None;
                d.proxy_identity_id = None;
                d.proxy_kind = match id {
                    "__direct__" => "None",
                    "__custom__" if group => "Inherit",
                    "__custom__" => "HTTP",
                    id => {
                        d.proxy_profile_id = Some(id.into());
                        "Profile"
                    }
                };
            });
        },
    ).menu_width(menu_width));
    let alert = |key: &'static str| {
        div()
            .debug_selector(move || format!("host-proxy-issue-{key}"))
            .p(px(8.))
            .border_1()
            .rounded(px(6.))
            .border_color(ui.destructive.alpha(0.3))
            .bg(ui.destructive.alpha(0.1))
            .text_color(ui.destructive)
            .text_size(px(14.))
            .child(m.text(key))
    };
    if !direct && d.proxy_profile_id.is_some() && profile.is_none() {
        top = top.child(alert("hostDetails.proxyPanel.missingSaved"));
    }
    if let Some(p) = profile {
        top = top.child(
            div()
                .debug_selector(|| "host-proxy-profile-summary".into())
                .rounded(px(6.))
                .bg(ui.secondary.alpha(0.5))
                .p(px(8.))
                .flex()
                .gap(px(8.))
                .child(
                    NcBadge::new(p.kind.clone(), ui)
                        .variant(netcatty_ui::controls::NcBadgeVariant::Secondary),
                )
                .items_center().text_size(px(14.))
                .child(div().min_w_0().truncate().child(if p.endpoint == p.kind { p.label.clone() } else { p.endpoint.clone() })),
        );
        if let Some(issue) = p.issue {
            top = top.child(alert(issue));
        }
    }
    let mut body = div().flex().flex_col().gap(px(16.)).child(top);
    if !direct && profile.is_none() {
        let kind = if matches!(d.proxy_kind, "SOCKS5" | "ProxyCommand") {
            d.proxy_kind
        } else {
            "HTTP"
        };
        let options = ["HTTP", "SOCKS5", "ProxyCommand"]
            .map(|s| (s.to_owned(), s.to_owned()))
            .to_vec();
        let mut manual = section(m.text("field.type"), IconName::Globe, None, ui).child(div().mt(px(-4.)).child(host_choice("host-proxy-type", 40.,
            kind.into(),
            options,
            ui,
            move |v, w, cx| {
                let kind = match v {
                    "ProxyCommand" => "ProxyCommand",
                    "SOCKS5" => "SOCKS5",
                    _ => "HTTP",
                };
                if kind == "ProxyCommand" {
                    UiInputRegistry::set_value(KEY_SUB_PROXY_USER, "", w, cx);
                    UiInputRegistry::set_value(KEY_SUB_PROXY_PASS, "", w, cx);
                } else {
                    UiInputRegistry::set_value(KEY_SUB_PROXY_CMD, "", w, cx);
                }
                if (!group || HostAsideInteractiveState::snapshot(input_owner, cx).proxy_kind == "Inherit")
                    && kind != "ProxyCommand"
                    && UiInputRegistry::value(w.window_handle().window_id(), KEY_SUB_PROXY_PORT, cx).is_empty()
                {
                    UiInputRegistry::set_value(KEY_SUB_PROXY_PORT, "8080", w, cx);
                }
                HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |d| {
                    if d.proxy_kind == "Inherit" && matches!(d.inherited_proxy_kind, Some("HTTP" | "SOCKS5")) {
                        d.proxy_identity_id.clone_from(&d.inherited_proxy_identity);
                    }
                    d.proxy_kind = kind;
                    if kind == "ProxyCommand" {
                        d.proxy_identity_id = None;
                    }
                    d.proxy_profile_id = None;
                });
            },
        ).menu_width(menu_width)));
        if kind == "ProxyCommand" {
            manual = manual
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(ui.muted_foreground)
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(Icon::new(IconName::SquareTerminal).size(px(14.)))
                        .child(m.text("hostDetails.proxyPanel.commandHelp")),
                )
                .child(
                    NcRegisteredInput::new(
                        KEY_SUB_PROXY_CMD,
                        "",
                        m.text("hostDetails.proxyPanel.commandPlaceholder"),
                        ui,
                    )
                    .monospace(true),
                );
        } else {
            manual = manual.child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().child(NcRegisteredInput::new(
                        KEY_SUB_PROXY_HOST,
                        "",
                        m.text("hostDetails.proxyPanel.hostPlaceholder"),
                        ui,
                    ).size(NcInputSize::HostField)))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(ui.muted_foreground)
                                    .child(m.text("hostDetails.port")),
                            )
                            .child(div().w(px(80.)).when_some(
                                UiInputRegistry::input(input_owner, KEY_SUB_PROXY_PORT, cx),
                                |row, field| row.child(NcInput::new(&field, ui)
                                    .size(NcInputSize::HostPort).height(px(40.))
                                    .aria_label(m.text("hostDetails.port"))),
                            )),
                    ),
            );
            if issue == Some("proxyProfiles.error.port") {
                manual = manual.child(alert("proxyProfiles.error.port"));
            }
        }
        body = body.child(manual);
        if kind != "ProxyCommand" {
            let mut creds = section(
                m.text("hostDetails.proxyPanel.credentials"),
                IconName::KeyRound,
                Some(
                    NcBadge::new(m.text("common.optional"), ui)
                        .variant(netcatty_ui::controls::NcBadgeVariant::Secondary)
                        .into_any_element(),
                ),
                ui,
            );
            let identity = d
                .proxy_identity_id
                .as_ref()
                .and_then(|id| data.identities.iter().find(|i| &i.id == id));
            if !data.identities.is_empty() || d.proxy_identity_id.is_some() {
                let mut ids = vec![(
                    "__manual__".into(),
                    m.text("hostDetails.proxyPanel.manualCredentials").into(),
                )];
                if d.proxy_identity_id.is_some() && identity.is_none() {
                    ids.push((
                        "__missing__".into(),
                        m.text("hostDetails.proxyPanel.missingIdentity").into(),
                    ));
                }
                ids.extend(
                    data.identities
                        .iter()
                        .map(|i| (i.id.clone(), i.label.clone())),
                );
                let picker = host_choice("host-proxy-credentials", 40.,
                    identity.map(|i| i.id.clone()).unwrap_or_else(|| {
                        if d.proxy_identity_id.is_some() {
                            "__missing__".into()
                        } else {
                            "__manual__".into()
                        }
                    }),
                    ids,
                    ui,
                    move |id, w, cx| {
                        if id == "__missing__" {
                            return;
                        }
                        if group { group::begin_manual(KEY_SUB_PROXY_USER, w, cx); }
                        UiInputRegistry::set_value(KEY_SUB_PROXY_USER, "", w, cx);
                        UiInputRegistry::set_value(KEY_SUB_PROXY_PASS, "", w, cx);
                        HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| {
                            if s.proxy_kind == "Inherit" {
                                s.proxy_kind = s.inherited_proxy_kind.unwrap_or("HTTP");
                            }
                            s.proxy_identity_id = (id != "__manual__").then(|| id.to_owned());
                        });
                    },
                ).menu_width(menu_width);
                creds = creds.child(div().flex().flex_col().gap(px(8.))
                    .child(div().text_size(px(12.)).line_height(px(16.)).text_color(ui.muted_foreground)
                        .child(m.text("hostDetails.proxyPanel.keychainIdentity")))
                    .child(picker));
            }
            if let Some(issue) = issue.filter(|k| *k != "proxyProfiles.error.port") {
                creds = creds.child(alert(issue));
            }
            if let Some(id) = identity {
                creds = creds.child(
                    div()
                        .rounded(px(6.))
                        .bg(ui.secondary.alpha(0.5))
                        .p(px(8.))
                        .flex().items_center().gap_2().text_size(px(14.))
                        .child(NcBadge::new(m.text("hostDetails.proxyPanel.keychainIdentity"), ui)
                            .variant(netcatty_ui::controls::NcBadgeVariant::Secondary))
                        .child(div().flex_1().min_w_0().truncate().child(format!("{} - {}", id.label, id.username))),
                );
            } else {
                creds = creds
                    .child(NcRegisteredInput::new(
                        KEY_SUB_PROXY_USER,
                        "",
                        m.text("hostDetails.proxyPanel.usernamePlaceholder"),
                        ui,
                    ).size(NcInputSize::HostField))
                    .child(
                        NcRegisteredInput::new(
                            KEY_SUB_PROXY_PASS,
                            "",
                            m.text("hostDetails.proxyPanel.passwordPlaceholder"),
                            ui,
                        )
                        .size(NcInputSize::HostField).masked(true),
                    );
            }
            body = body.child(creds);
        }
    }
    if allow_remove {
        let removal = UiTokens { foreground: ui.destructive, ..*ui };
        body = body.child(
            NcButton::new("host-proxy-remove", &removal)
                .full_width()
                .variant(NcButtonVariant::Ghost)
                .icon(IconName::Trash)
                .icon_size(px(14.))
                .label(m.text("hostDetails.proxyPanel.remove"))
                .on_click(cx.listener(move |v, _, w, cx| {
                    if group {
                        group::clear(w, cx);
                        return;
                    }
                    clear_host(w, cx);
                    on_action(v, VaultAction::ClearHostFormProxy, w, cx);
                })),
        );
    }
    body.into_any_element()
}
fn reset_inputs(w: &mut Window, cx: &mut App) {
    for key in [
        KEY_SUB_PROXY_HOST,
        KEY_SUB_PROXY_USER,
        KEY_SUB_PROXY_PASS,
        KEY_SUB_PROXY_CMD,
    ] {
        UiInputRegistry::set_value(key, "", w, cx);
    }
    UiInputRegistry::set_value(KEY_SUB_PROXY_PORT, "8080", w, cx);
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn proxy_command_picker_omits_command_contents() {
    use crate::chrome::vault::proxies::{ProxyKind, ProxyProfileItem};
    let mut vault = ProxiesState::default();
    vault.profiles.push(ProxyProfileItem {
        id: "cmd".into(),
        name: "Test relay".into(),
        kind: ProxyKind::ProxyCommand,
        endpoint: "fixture --private-option %h %p".into(),
        has_auth: false,
        is_global_default: false,
    });
    let choices = ProxyChoices::from_vault(&vault);
    assert_eq!(choices.profiles[0].endpoint, "ProxyCommand");
    assert!(!format!("{choices:?}").contains("private-option"));
    assert_eq!(vault.profiles[0].endpoint, "fixture --private-option %h %p");
}

fn clear_host(w: &mut Window, cx: &mut App) {
    reset_inputs(w, cx);
    HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| {
        s.proxy_kind = "Inherit";
        s.proxy_profile_id = None;
        s.proxy_identity_id = None;
    });
}
