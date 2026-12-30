//! Protocol tabs and independently enabled group defaults from GroupDetailsPanel.
use super::*;
use netcatty_domain::models::GroupConfig;
use netcatty_ui::card::host_setting_row;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    #[default]
    Ssh,
    Rdp,
    Vnc,
    Telnet,
}
impl Protocol {
    pub const ALL: [Self; 4] = [Self::Ssh, Self::Rdp, Self::Vnc, Self::Telnet];
    fn title(self) -> &'static str {
        match self {
            Self::Ssh => "SSH",
            Self::Rdp => "RDP",
            Self::Vnc => "VNC",
            Self::Telnet => "Telnet",
        }
    }
    fn id(self) -> &'static str {
        match self {
            Self::Ssh => "ssh",
            Self::Rdp => "rdp",
            Self::Vnc => "vnc",
            Self::Telnet => "telnet",
        }
    }
}
#[derive(Default, Clone, Debug)]
pub struct GroupProtocols {
    pub tab: Protocol,
    pub enabled: [bool; 4],
    pub removed: [bool; 4],
    pub ssh_identity_edited: bool,
    pub reset_startup: bool,
    pub initial_jump_hops: Vec<String>,
    pub reset_proxy: bool,
    pub advanced: bool,
    pub vnc_port: Option<u16>,
    pub form_id: uuid::Uuid,
    pub name_error: Option<(String, String, &'static str)>,
    pub inherited: GroupConfig,
    pub group_choices: Vec<GroupConfig>,
    pub password_identities: Vec<(String, String)>,
}
pub const TEL_PORT: &str = "group-aside.telnet.port";
pub const TEL_USER: &str = "group-aside.telnet.user";
pub const TEL_ID: &str = "group-aside.telnet.identity";
pub const TEL_PASS: &str = "group-aside.telnet.password";
pub const RDP_PORT: &str = "group-aside.rdp.port";
pub const RDP_USER: &str = "group-aside.rdp.user";
pub const RDP_ID: &str = "group-aside.rdp.identity";
pub const RDP_PASS: &str = "group-aside.rdp.password";
pub const RDP_DOMAIN: &str = "group-aside.rdp.domain";
pub const RDP_SHARE: &str = "group-aside.rdp.share";
pub const RDP_TUNNEL: &str = "group-aside.rdp.tunnel";
pub const RDP_TARGET: &str = "group-aside.rdp.target";
pub const VNC_PORT: &str = "group-aside.vnc.port";
pub const VNC_USER: &str = "group-aside.vnc.user";
pub const VNC_ID: &str = "group-aside.vnc.identity";
pub const VNC_PASS: &str = "group-aside.vnc.password";
pub const VNC_SHARE: &str = "group-aside.vnc.share";
pub const VNC_TUNNEL: &str = "group-aside.vnc.tunnel";
pub const VNC_TARGET: &str = "group-aside.vnc.target";
pub const MANUAL: &str = "__manual_group_credentials__";
pub const KEY_FILE: &str = "group-aside.ssh.key";
pub const KEY_PATHS: &str = "group-aside.ssh.paths";
pub const NEW_PATH: &str = "group-aside.ssh.new-path";
pub const AUTH: &str = "group-aside.ssh.auth";
pub const SSH_PASS: &str = "group-aside.ssh.password";
pub const SSH_SAVE: &str = "group-aside.ssh.save-password";

impl GroupProtocols {
    pub fn from_config(g: &GroupConfig) -> Self {
        use netcatty_domain::models::HostProtocol as P;
        let telnet = g.telnet_enabled == Some(true)
            || g.telnet_port.is_some()
            || g.telnet_password.is_some()
            || g.telnet_username.is_some()
            || g.telnet_identity_id.is_some();
        let rdp = g
            .rdp_config
            .as_ref()
            .is_some_and(|r| r != &Default::default());
        let vnc = g
            .vnc_config
            .as_ref()
            .is_some_and(|r| r != &Default::default());
        let ssh = g.protocol == Some(P::default())
            || g.port.is_some()
            || g.username.as_deref().is_some_and(|s| !s.is_empty())
            || g.password.as_deref().is_some_and(|s| !s.is_empty())
            || g.identity_file_id.as_deref().is_some_and(|s| !s.is_empty())
            || g.identity_id.is_some()
            || g.auth_method.is_some()
            || g.device_type.is_some()
            || g.agent_forwarding.is_some()
            || g.x11_forwarding.is_some()
            || g.legacy_algorithms.is_some()
            || g.skip_ecdsa_host_key.is_some()
            || g.algorithms.is_some()
            || g.backspace_behavior.is_some()
            || g.environment_variables
                .as_ref()
                .is_some_and(|v| !v.is_empty())
            || g.mosh_enabled.is_some()
            || g.mosh_server_path.as_deref().is_some_and(|s| !s.is_empty())
            || g.et_enabled.is_some()
            || g.et_port.is_some()
            || g.identity_file_paths
                .as_ref()
                .is_some_and(|v| !v.is_empty())
            || (!(telnet || rdp || vnc)
                && (g.proxy_profile_id.as_deref().is_some_and(|s| !s.is_empty())
                    || g.proxy_config.is_some()
                    || g.direct_proxy == Some(true)
                    || g.host_chain.is_some()
                    || g.startup_command.as_deref().is_some_and(|s| !s.is_empty())
                    || g.startup_command_run_mode.is_some()));
        let enabled = [ssh, rdp, vnc, telnet];
        Self {
            tab: Protocol::ALL
                .into_iter()
                .find(|p| enabled[*p as usize])
                .unwrap_or_default(),
            enabled,
            initial_jump_hops: g.host_chain.as_ref().map(|chain| chain.host_ids.clone()).unwrap_or_default(),
            vnc_port: g.vnc_config.as_ref().and_then(|v| v.port),
            ..Default::default()
        }
    }
    pub fn clear_fields(&self, config: &mut GroupConfig) {
        let [ssh, rdp, vnc, telnet] = self.enabled;
        if !ssh {
            config.protocol = None;
            config.port = None;
            config.username = None;
            config.password = None;
            config.save_password = None;
            config.auth_method = None;
            config.identity_id = None;
            config.identity_file_id = None;
            config.identity_file_paths = None;
            config.device_type = None;
            config.agent_forwarding = None;
            config.x11_forwarding = None;
            config.legacy_algorithms = None;
            config.skip_ecdsa_host_key = None;
            config.algorithms = None;
            config.backspace_behavior = None;
            config.environment_variables = None;
            config.mosh_enabled = None;
            config.mosh_server_path = None;
            config.et_enabled = None;
            config.et_port = None;
        }
        if !rdp {
            config.rdp_config = None;
        }
        if !vnc {
            config.vnc_config = None;
        }
        if !telnet {
            config.telnet_enabled = None;
            config.telnet_port = None;
            config.telnet_identity_id = None;
            config.telnet_username = None;
            config.telnet_password = None;
        }
        if !ssh && !telnet {
            config.startup_command = None;
            config.startup_command_run_mode = None;
        }
        if !ssh && !rdp && !vnc {
            config.host_chain = None;
        }
        if !ssh && !rdp && !vnc && !telnet {
            config.proxy_profile_id = None;
            config.proxy_config = None;
            config.direct_proxy = None;
        }
    }
}

pub(super) fn card(input_owner: gpui_kit::WindowId,
    ui: &UiTokens,
    draft: &HostAsideInteractiveState,
    ssh: Div,
    cx: &App,
) -> AnyElement {
    let msg = netcatty_ui::i18n::Messages::current(cx);
    let state = &draft.group_protocols;
    let tab = state.tab;
    let mut tabs = div()
        .id("group-protocol-tabs")
        .role(Role::RadioGroup)
        .aria_label(msg.text("hostDetails.protocol.label"))
        .w_full()
        .flex()
        .gap_1()
        .p_1()
        .rounded_md()
        .bg(ui.secondary.opacity(0.60));
    for proto in Protocol::ALL {
        let selected = proto == tab;
        let enabled = state.enabled[proto as usize];
        let id = SharedString::from(format!("group-protocol-{}", proto.id()));
        use crate::chrome::protocol_visuals::{protocol_colors, render_protocol_icon};
        use crate::model::HostProtocol as P;
        let model = match proto {
            Protocol::Ssh => P::Ssh,
            Protocol::Rdp => P::Rdp,
            Protocol::Vnc => P::Vnc,
            Protocol::Telnet => P::Telnet,
        };
        let color = if selected || enabled {
            protocol_colors(model).accent
        } else {
            ui.muted_foreground.opacity(0.6)
        };
        let icon = if proto == Protocol::Ssh {
            Icon::new(IconName::Shield)
                .size(px(13.))
                .text_color(color)
                .into_any_element()
        } else {
            render_protocol_icon(model, 13., color)
        };
        let mut t = div()
            .id(id)
            .role(Role::RadioButton)
            .aria_label(proto.title())
            .aria_selected(selected)
            .tab_index(0)
            .debug_selector(move || format!("group-protocol-{}", proto.id()))
            .h(px(32.))
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .rounded_md()
            .text_xs()
            .cursor_pointer()
            .text_color(ui.muted_foreground)
            .when(selected, |d| d.bg(ui.background).text_color(ui.foreground))
            .when(!selected, |d| {
                d.hover(move |s| s.bg(ui.background.alpha(0.60)).text_color(ui.foreground))
            })
            .focus_visible(move |s| {
                s.shadow(vec![gpui_kit::BoxShadow::new(px(0.), px(0.), ui.ring)
                    .spread_radius(px(2.))])
            })
            .child(icon)
            .child(proto.title());
        if enabled {
            t = t.child(div().size(px(6.)).rounded_full().bg(ui.primary));
        }
        tabs = tabs.child(t.on_click(move |_, _, cx| {
            HostAsideInteractiveState::update(input_owner, cx, |s| {
                s.group_protocols.tab = proto;
                s.open_menu = None;
            })
        }));
    }
    let mut content = div().w_full().flex().flex_col().gap(px(10.)).child(tabs);
    let enabled = state.enabled[tab as usize];
    if enabled {
        content = content.child(if tab == Protocol::Ssh {
            ssh.into_any_element()
        } else {
            protocol_fields(input_owner, tab, ui, draft, cx)
        });
    } else {
        content = content.child(
            div()
                .p_3()
                .rounded_md()
                .border_1()
                .border_dashed()
                .border_color(ui.border.alpha(0.70))
                .bg(ui.muted.alpha(0.20))
                .text_xs()
                .text_color(ui.muted_foreground)
                .child(msg.format(
                    "vault.groups.details.protocolNotEnabledDesc",
                    &[("protocol", tab.title())],
                )),
        );
    }
    let key = if enabled {
        "hostDetails.protocol.removeProtocol"
    } else {
        "hostDetails.protocol.addProtocol"
    };
    let button = if enabled {
        "group-protocol-remove"
    } else {
        "group-protocol-add"
    };
    let mut remaining = state.enabled;
    remaining[tab as usize] = false;
    let reset_startup = enabled && !remaining[0] && !remaining[3];
    let reset_jump = enabled && !remaining[0..3].iter().any(|flag| *flag);
    let reset_proxy = enabled && !remaining.iter().any(|flag| *flag);
    content = content.child(div().flex().items_center().justify_end().pt(px(8.)).border_t_1().border_color(ui.border.alpha(0.6))
        .child(NcButton::new(button, ui)
            .variant(NcButtonVariant::Ghost)
            .size(NcButtonSize::Xs)
            .icon(if enabled {IconName::Trash}else{IconName::Plus})
            .icon_size(px(12.)).height(px(28.)).font_size(px(12.))
            .label(msg.format(key, &[("protocol", tab.title())]))
            .on_click(move |_, w, cx| {
                if enabled {
                    if reset_startup {
                        UiInputRegistry::set_value(KEY_GROUP_START, "", w, cx);
                        UiInputRegistry::set_value(KEY_GROUP_START_MODE, "", w, cx);
                    }
                    if reset_proxy {
                        super::proxy::group::clear(w, cx);
                    }
                    super::group_desktop::reset(tab, w, cx);
                    for &key in fields_to_reset(tab) {
                        UiInputRegistry::set_value(key, "", w, cx);
                    }
                }
                HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| {
                    s.group_protocols.enabled[tab as usize] = !enabled;
                    s.group_protocols.reset_startup |= reset_startup;
                    if reset_jump {
                        s.jump_hops.clear();
                        s.jump_overridden = false;
                    }
                    s.group_protocols.reset_proxy |= reset_proxy;
                    if enabled {
                        s.group_protocols.removed[tab as usize] = true;
                    }
                    if enabled && tab == Protocol::Vnc {
                        s.group_protocols.vnc_port = None;
                    }
                    if enabled && tab == Protocol::Ssh {
                        s.group_protocols.ssh_identity_edited = false;
                        s.env_vars = None;
                        s.ssh_algorithms = Default::default();
                    }
                    s.open_menu = None;
                });
            })),
    );
    NcSectionCard::new(msg.text("hostDetails.section.portCredentials"), ui)
        .icon(IconName::KeyRound)
        .child(content)
        .into_any_element()
}
fn fields_to_reset(tab: Protocol) -> &'static [&'static str] {
    match tab {
        Protocol::Telnet => &[TEL_PORT, TEL_USER, TEL_ID, TEL_PASS],
        Protocol::Rdp => &[
            RDP_PORT, RDP_USER, RDP_ID, RDP_PASS, RDP_DOMAIN, RDP_SHARE, RDP_TUNNEL, RDP_TARGET,
        ],
        Protocol::Vnc => &[
            VNC_PORT, VNC_USER, VNC_ID, VNC_PASS, VNC_SHARE, VNC_TUNNEL, VNC_TARGET,
        ],
        Protocol::Ssh => &[
            KEY_GROUP_PORT,
            KEY_GROUP_USER,
            KEY_GROUP_IDENTITY,
            AUTH,
            KEY_FILE,
            KEY_PATHS,
            NEW_PATH,
            SSH_PASS,
            SSH_SAVE,
            KEY_GROUP_MOSH,
            KEY_GROUP_ET,
            KEY_GROUP_MOSH_SERVER,
            KEY_GROUP_ET_PORT,
            KEY_GROUP_AGENT,
            KEY_GROUP_X11,
            KEY_GROUP_NETWORK,
            KEY_GROUP_LEGACY,
            KEY_GROUP_SKIP_ECDSA,
            KEY_GROUP_BACKSPACE,
        ],
    }
}
pub(super) fn desktop_text_input(owner: gpui_kit::WindowId, key: &'static str, ui: &UiTokens, cx: &App) -> Div {
    let input = UiInputRegistry::input(owner, key, cx);
    div().w(px(176.)).when_some(input, |d, field| {
        d.child(NcInput::new(&field, ui).size(NcInputSize::HostField).height(px(32.)))
    })
}

fn protocol_fields(input_owner: gpui_kit::WindowId,
    tab: Protocol,
    ui: &UiTokens,
    draft: &HostAsideInteractiveState,
    cx: &App,
) -> AnyElement {
    let (port, user, identity, password, share, tunnel, target) = match tab {
        Protocol::Rdp => (
            RDP_PORT,
            RDP_USER,
            RDP_ID,
            RDP_PASS,
            Some(RDP_SHARE),
            Some(RDP_TUNNEL),
            RDP_TARGET,
        ),
        Protocol::Vnc => (
            VNC_PORT,
            VNC_USER,
            VNC_ID,
            VNC_PASS,
            Some(VNC_SHARE),
            Some(VNC_TUNNEL),
            VNC_TARGET,
        ),
        _ => (TEL_PORT, TEL_USER, TEL_ID, TEL_PASS, None, None, ""),
    };
    let parent = &draft.group_protocols.inherited;
    let (parent_id, parent_share, parent_tunnel) = match tab {
        Protocol::Rdp => (
            parent
                .rdp_config
                .as_ref()
                .and_then(|v| v.identity_id.as_deref()),
            parent
                .rdp_config
                .as_ref()
                .and_then(|v| v.use_host_credentials),
            parent
                .rdp_config
                .as_ref()
                .and_then(|v| v.tunnel_via_host_ssh),
        ),
        Protocol::Vnc => (
            parent
                .vnc_config
                .as_ref()
                .and_then(|v| v.identity_id.as_deref()),
            parent
                .vnc_config
                .as_ref()
                .and_then(|v| v.use_host_credentials),
            parent
                .vnc_config
                .as_ref()
                .and_then(|v| v.tunnel_via_host_ssh),
        ),
        _ => (parent.telnet_identity_id.as_deref(), None, None),
    };
    let choice = UiInputRegistry::value(input_owner, identity, cx);
    let has_identity = if choice == MANUAL {
        false
    } else if choice.is_empty() {
        parent_id.is_some_and(|id| !id.is_empty())
            && UiInputRegistry::value(input_owner, user, cx).is_empty()
            && (tab != Protocol::Telnet || UiInputRegistry::value(input_owner, TEL_PASS, cx).is_empty())
            && !share.is_some_and(|key| UiInputRegistry::value(input_owner, key, cx) == "true")
    } else {
        true
    };
    let host_credentials = share.is_some_and(|k| match UiInputRegistry::value(input_owner, k, cx).as_str() {
        "true" => true,
        "false" => false,
        _ => {
            !has_identity
                && UiInputRegistry::value(input_owner, user, cx).is_empty()
                && parent_share == Some(true)
        }
    });
    let m = netcatty_ui::i18n::Messages::current(cx);
    let field = |key, label| NcRegisteredInput::new(key, "", label, ui).size(NcInputSize::HostPort).monospace(true);
    let port_input = if tab == Protocol::Vnc {
        let effective = draft.group_protocols.vnc_port
            .or_else(|| parent.vnc_config.as_ref().and_then(|v| v.port))
            .unwrap_or(netcatty_domain::remote_desktop::DEFAULT_VNC_PORT);
        let display = netcatty_domain::remote_desktop::format_vnc_display_number(effective);
        div().flex().items_center().gap(px(6.))
            .child(div().flex_1().min_w_0()
                .debug_selector(|| "group-vnc-port-input".into())
                .child(field(port, m.text("hostDetails.vnc.displayPlaceholder"))))
            .when_some(display, |row, display| row.child(vnc_display_badge(ui, display)))
            .into_any_element()
    } else {
        field(port, if tab == Protocol::Rdp { "3389" } else { "23" }).into_any_element()
    };
    let port_label = m.text(match tab {
        Protocol::Rdp => "hostDetails.rdp.portLabel",
        Protocol::Vnc => "hostDetails.vnc.portLabel",
        _ => "hostDetails.telnetOn",
    });
    let port_control = div().w(px(176.)).flex().items_center().gap(px(8.))
        .child(div().flex_1().min_w_0().child(port_input))
        .when(tab == Protocol::Telnet, |d| d.child(div().text_xs().text_color(ui.muted_foreground).child(m.text("hostDetails.port"))));
    let mut rows = div().flex().flex_col().gap_2().child(
        host_setting_row(ui, port_label.into(), Some(IconName::Plug), None, port_control)
    );
    for (key, label) in [
        (tunnel, "hostDetails.companion.tunnelViaSsh"),
        (share, "hostDetails.companion.credentials.host"),
    ] {
        if let Some(key) = key {
            let checked = if Some(key) == share {
                host_credentials
            } else {
                match UiInputRegistry::value(input_owner, key, cx).as_str() {
                    "true" => true,
                    "false" => false,
                    _ => parent_tunnel.unwrap_or(true),
                }
            };
            rows = rows.child(host_setting_row(
                ui,
                m.text(label).into(),
                Some(if Some(key) == tunnel { IconName::Route } else { IconName::KeyRound }),
                (Some(key) == tunnel).then(|| m.text("hostDetails.companion.tunnelViaSshDesc").into()),
                NcSwitch::new(key, checked, ui).on_change(move |v, w, cx| {
                    if v && share == Some(key) {
                        for field in [identity, user, password] {
                            UiInputRegistry::set_value(field, "", w, cx);
                        }
                    }
                    UiInputRegistry::set_value(key, if v { "true" } else { "false" }, w, cx);
                    HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |_| {});
                }),
            ));
            if Some(key) == tunnel && checked {
                rows = rows.child(host_setting_row(
                    ui, m.text("hostDetails.companion.tunnelTargetHost").into(), Some(IconName::Globe), None,
                    desktop_text_input(input_owner, target, ui, cx),
                ));
            }
        }
    }
    if !host_credentials {
        rows = rows.child(group_login::picker(input_owner, ui, draft, identity, parent_id, has_identity, cx));
        if !has_identity {
            rows = rows
                .child(username_field(input_owner, tab, user, identity, ui, draft, cx))
                .child(
                    NcRegisteredInput::new(password, "", m.text("hostDetails.password.placeholder"), ui)
                        .size(NcInputSize::HostField)
                        .masked(true)
                        .mask_toggle(true),
                );
            if tab != Protocol::Telnet && !UiInputRegistry::value(input_owner, password, cx).is_empty() {
                rows = rows.child(div().debug_selector(|| "group-manual-credential-hint".into())
                    .px(px(4.)).text_size(px(11.)).text_color(ui.muted_foreground)
                    .child(m.text("hostDetails.companion.credentials.manualHint")));
            }
        }
    }
    if tab == Protocol::Rdp {
        rows = rows.child(host_setting_row(
            ui, m.text("hostDetails.rdp.domainLabel").into(), Some(IconName::Building2), None,
            desktop_text_input(input_owner, RDP_DOMAIN, ui, cx).debug_selector(|| "group-rdp-domain".into()),
        ));
    }
    if tab == Protocol::Telnet {
        rows = rows.child(choice::group_encoding(input_owner, draft, ui, cx));
    }
    rows.into_any_element()
}

pub(super) fn show_key_fields(owner: gpui_kit::WindowId, method: &str, cx: &App) -> bool {
    matches!(method, "SSH Key" | "Certificate")
        || !UiInputRegistry::value(owner, KEY_FILE, cx).is_empty()
        || !matches!(UiInputRegistry::value(owner, KEY_PATHS, cx).as_str(), "" | "[]")
}

pub(super) fn key_fields(input_owner: gpui_kit::WindowId, ui: &UiTokens, draft: &HostAsideInteractiveState, cx: &App) -> Div {
    let msg = netcatty_ui::i18n::Messages::current(cx);
    let method = group_login::method(input_owner, &draft.group_protocols, cx);
    let certificate = method == "Certificate";
    let selected = UiInputRegistry::value(input_owner, KEY_FILE, cx);
    if !selected.is_empty() {
        let title = draft.known_keys.iter().chain(&draft.known_certs).find(|k| k.id == selected)
            .map(|k| k.label.clone())
            .unwrap_or_else(|| msg.text("hostDetails.credential.key").to_owned());
        return div().flex().items_center().gap_2().p_2().rounded_md().bg(ui.secondary.alpha(0.5))
            .child(Icon::new(if certificate { IconName::Shield } else { IconName::KeyRound }).size(px(14.)))
            .child(div().flex_1().min_w_0().truncate().child(title))
            .child(NcButton::new("group-ssh-remove-key", ui)
                .variant(NcButtonVariant::Ghost)
                .size(NcButtonSize::IconXs)
                .icon(IconName::X)
                .accessibility_label(msg.text("common.clear"))
                .on_click(|_, w, cx| {
                    UiInputRegistry::set_value(KEY_FILE, "", w, cx);
                    UiInputRegistry::set_value(AUTH, "", w, cx);
                    HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |_| {});
                }));
    }
    let title = msg.text(if certificate {
        "hostDetails.credential.certificate"
    } else {
        "hostDetails.credential.key"
    });
    let mut body = div().flex().flex_col().gap_2();
    if matches!(method.as_str(), "SSH Key" | "Certificate") {
        // sync_host_editor_catalog already partitions signed keys and certificates.
        let catalog = if certificate { &draft.known_certs } else { &draft.known_keys };
        let options = std::iter::once((String::new(), title.to_owned()))
            .chain(catalog.iter().map(|k| (k.id.clone(), k.label.clone())))
            .collect();
        body = body.child(group_choice_field(
            input_owner,
            ui,
            draft,
            AsideOpenMenu::GroupSshOption(KEY_FILE),
            KEY_FILE,
            title,
            options,
            cx,
        ));
    }
    {
        let paths: Vec<String> =
            serde_json::from_str(&UiInputRegistry::value(input_owner, KEY_PATHS, cx)).unwrap_or_default();
        for (index, path) in paths.into_iter().enumerate() {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().flex_1().min_w_0().truncate().child(path.clone()))
                    .child(
                        NcButton::new(SharedString::from(format!("group-ssh-remove-path-{index}")), ui)
                            .accessibility_label(msg.text("common.clear"))
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::IconXs)
                            .icon(IconName::X)
                            .on_click(move |_, w, cx| {
                                let mut current: Vec<String> =
                                    serde_json::from_str(&UiInputRegistry::value(w.window_handle().window_id(), KEY_PATHS, cx))
                                        .unwrap_or_default();
                                if current.get(index) != Some(&path) {
                                    return;
                                }
                                current.remove(index);
                                if current.is_empty() {
                                    UiInputRegistry::set_value(AUTH, "", w, cx);
                                }
                                UiInputRegistry::set_value(
                                    KEY_PATHS,
                                    &serde_json::to_string(&current).unwrap(),
                                    w,
                                    cx,
                                );
                                HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |_| {});
                            }),
                    ),
            );
        }
    }
    if method == "SSH Key" {
        body = body.child(
            div()
                .flex()
                .gap_1()
                .child(div().flex_1().min_w_0()
                    .debug_selector(|| "group-ssh-path-input".into())
                    .capture_key_down(|event: &gpui_kit::KeyDownEvent, w, cx| {
                        if event.keystroke.key != "enter" {
                            return;
                        }
                        let path = UiInputRegistry::value(w.window_handle().window_id(), NEW_PATH, cx);
                        if !path.trim().is_empty() {
                            w.prevent_default();
                            cx.stop_propagation();
                            add_key_path(&path, false, w, cx);
                        }
                    })
                    .child(NcRegisteredInput::new(
                        NEW_PATH,
                        "",
                        msg.text("hostDetails.credential.localKeyFilePlaceholder"),
                        ui,
                    )
                    .size(NcInputSize::Sm)),
                )
                .child(
                    NcButton::new("group-ssh-path-add", ui)
                        .size(NcButtonSize::IconSm)
                        .icon(IconName::Plus)
                        .on_click(|_, w, cx| {
                            let path = UiInputRegistry::value(w.window_handle().window_id(), NEW_PATH, cx);
                            add_key_path(&path, false, w, cx);
                        }),
                )
                .child(
                    NcButton::new("group-ssh-path-browse", ui)
                        .size(NcButtonSize::IconSm)
                        .icon(IconName::FolderOpen)
                        .accessibility_label(msg.text("hostDetails.credential.browseKeyFile"))
                        .on_click({
                            let form_id = draft.group_protocols.form_id;
                            move |_, w, cx| {
                                let window = w.window_handle();
                                let rx = cx.prompt_for_paths(PathPromptOptions {
                                    files: true,
                                    directories: false,
                                    multiple: false,
                                    prompt: Some(msg.text("hostDetails.credential.localKeyFile").into()),
                                });
                                cx.spawn(async move |cx| {
                                    let Ok(Ok(Some(paths))) = rx.await else {
                                        return;
                                    };
                                    let Some(path) = paths.first() else { return };
                                    let _ = window.update(cx, |_, w, cx| {
                                        let current = &HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx)
                                            .group_protocols;
                                        if current.form_id == form_id
                                            && current.enabled[0]
                                            && UiInputRegistry::value(w.window_handle().window_id(), KEY_FILE, cx).is_empty()
                                            && group_login::method(w.window_handle().window_id(), current, cx) == "SSH Key"
                                            && !group_login::linked(w.window_handle().window_id(), current, cx)
                                        {
                                            add_key_path(&path.to_string_lossy(), true, w, cx);
                                        }
                                    });
                                })
                                .detach();
                            }
                        }),
                ),
        );
    }
    body
}

fn add_key_path(path: &str, from_dialog: bool, w: &mut Window, cx: &mut App) {
    let input_owner = w.window_handle().window_id();
    let path = if from_dialog { path } else { path.trim() };
    if path.is_empty() {
        return;
    }
    let mut current: Vec<String> =
        serde_json::from_str(&UiInputRegistry::value(input_owner, KEY_PATHS, cx)).unwrap_or_default();
    current.push(path.to_owned());
    UiInputRegistry::set_value(AUTH, "SSH Key", w, cx);
    UiInputRegistry::set_value(KEY_PATHS, &serde_json::to_string(&current).unwrap(), w, cx);
    UiInputRegistry::set_value(KEY_FILE, "", w, cx);
    if !from_dialog {
        UiInputRegistry::set_value(NEW_PATH, "", w, cx);
    }
    HostAsideInteractiveState::update(input_owner, cx, |_| {});
}

/// Keep the standalone picker and the username suggestions consistent.
pub(super) fn select_protocol_identity(key: &str, id: &str, w: &mut Window, cx: &mut App) {
    if key == KEY_GROUP_IDENTITY {
        return group_login::select(id, w, cx);
    }
    if id == MANUAL {
        return;
    }
    let (username, password, share) = match key {
        RDP_ID => (RDP_USER, RDP_PASS, Some(RDP_SHARE)),
        VNC_ID => (VNC_USER, VNC_PASS, Some(VNC_SHARE)),
        TEL_ID => (TEL_USER, TEL_PASS, None),
        _ => return,
    };
    if key == RDP_ID {
        let draft = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx);
        if let Some(domain) = draft.ssh_login_identities.iter()
            .find(|entry| entry.id == id)
            .and_then(|entry| entry.domain.as_deref()).filter(|v| !v.is_empty())
        {
            UiInputRegistry::set_value(RDP_DOMAIN, domain, w, cx);
        }
    }
    if let Some(share) = share {
        UiInputRegistry::set_value(share, "false", w, cx);
    }
    UiInputRegistry::set_value(username, "", w, cx);
    UiInputRegistry::set_value(password, "", w, cx);
}

pub(super) fn username_field(input_owner: gpui_kit::WindowId,
    tab: Protocol,
    key: &'static str,
    identity: &'static str,
    ui: &UiTokens,
    draft: &HostAsideInteractiveState,
    cx: &App,
) -> AnyElement {
    use netcatty_ui::controls::NcCombobox;
    let msg = netcatty_ui::i18n::Messages::current(cx);
    let Some(input) = UiInputRegistry::input(input_owner, key, cx) else {
        return NcRegisteredInput::new(key, "", msg.text("hostDetails.username.placeholder"), ui)
            .into_any_element();
    };
    if !draft
        .ssh_login_identities
        .iter()
        .any(|i| i.matches("", tab != Protocol::Ssh))
    {
        return NcInput::new(&input, ui)
            .size(NcInputSize::HostField)
            .into_any_element();
    }
    let query = input.read(cx).value().trim_matches(netcatty_domain::collation::js_whitespace).to_lowercase();
    let options = draft
        .ssh_login_identities
        .iter()
        .filter(|i| i.matches(&query, tab != Protocol::Ssh))
        .map(|i| i.option(msg))
        .collect::<Vec<_>>();
    let has_matches = !options.is_empty();
    let menu = AsideOpenMenu::GroupSshOption(key);
    let focus = input.clone();
    NcCombobox::new(
        SharedString::from(format!("{key}-suggest")),
        &input,
        options,
        ui,
    )
    .height(40.)
    .suggestions(msg.text("hostDetails.identity.suggestions"))
    .option_icon_badge(rgb(netcatty_ui::tokens::GREEN_500).into())
    .clearable(false)
    .searching(false)
    .open(has_matches && draft.open_menu == Some(menu))
    .active_index(draft.identity_active_row)
    .on_open_change(move |open, w, cx| {
        if open {
            let handle = focus.read(cx).focus_handle(cx);
            w.focus(&handle, cx);
        }
        HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| {
            s.open_menu = open.then_some(menu);
            s.identity_active_row = -1;
        });
    })
    .on_active_change(move |idx, _, cx| {
        HostAsideInteractiveState::update(input_owner, cx, |s| s.identity_active_row = idx)
    })
    .on_select(move |id, w, cx| {
        select_protocol_identity(identity, id.as_ref(), w, cx);
        UiInputRegistry::set_value(identity, id.as_ref(), w, cx);
        HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| {
            s.open_menu = None;
            s.identity_active_row = -1;
        });
    })
    .into_any_element()
}
