use super::*;
use crate::chrome::vault::aside::{
    KEY_RDP_DOMAIN, KEY_RDP_IDENTITY, KEY_RDP_PASSWORD, KEY_RDP_PORT, KEY_RDP_TARGET, KEY_RDP_USER,
    KEY_TELNET_IDENTITY, KEY_TELNET_PORT, KEY_VNC_IDENTITY, KEY_VNC_PASSWORD, KEY_VNC_PORT,
    KEY_VNC_TARGET, KEY_VNC_USER,
};
use netcatty_domain::models::{GroupConfig, RdpConfig, VncConfig};

#[derive(Clone, Copy, Default)]
struct CompanionLogin<'a> {
    identity: Option<&'a str>,
    user: Option<&'a str>,
    share: Option<bool>,
    tunnel: Option<bool>,
}
impl<'a> CompanionLogin<'a> {
    fn rdp(c: Option<&'a RdpConfig>) -> Self {
        c.map(|c| Self {
            identity: c.identity_id.as_deref(),
            user: c.username.as_deref(),
            share: c.use_host_credentials,
            tunnel: c.tunnel_via_host_ssh,
        })
        .unwrap_or_default()
    }
    fn vnc(c: Option<&'a VncConfig>) -> Self {
        c.map(|c| Self {
            identity: c.identity_id.as_deref(),
            user: c.username.as_deref(),
            share: c.use_host_credentials,
            tunnel: c.tunnel_via_host_ssh,
        })
        .unwrap_or_default()
    }

    fn effective(self, group: Self, newly_enabled: bool) -> (bool, bool) {
        let local_user = self.user.is_some_and(|s| !s.trim().is_empty());
        let effective_identity = self.identity.or_else(|| {
            if self.share == Some(true) || local_user {
                None
            } else {
                group.identity
            }
        });
        let explicit_login = local_user || self.identity.is_some();
        let group_login = group.identity.is_some_and(|s| !s.is_empty())
            || group.user.is_some_and(|s| !s.is_empty())
            || group.share.is_some();
        let share = effective_identity.is_none_or(str::is_empty)
            && self.share.unwrap_or(
                !explicit_login && (group.share == Some(true) || (newly_enabled && !group_login)),
            );
        (share, self.tunnel.or(group.tunnel).unwrap_or(true))
    }
}

fn desktop_fields(protocol: HostProtocol) -> (&'static str, &'static [&'static str]) {
    if protocol == HostProtocol::Rdp {
        (
            KEY_RDP_PORT,
            &[
                KEY_RDP_USER,
                KEY_RDP_PASSWORD,
                KEY_RDP_IDENTITY,
                KEY_RDP_DOMAIN,
                KEY_RDP_TARGET,
            ],
        )
    } else {
        (
            KEY_VNC_PORT,
            &[
                KEY_VNC_USER,
                KEY_VNC_PASSWORD,
                KEY_VNC_IDENTITY,
                KEY_VNC_TARGET,
            ],
        )
    }
}

fn clear_desktop(protocol: HostProtocol, group: &GroupConfig, window: &mut Window, cx: &mut App) {
        let input_owner = window.window_handle().window_id();
    let (port, fields) = desktop_fields(protocol);
    for &field in fields {
        UiInputRegistry::set_value(field, "", window, cx);
    }
    let inherited = match protocol {
        HostProtocol::Vnc => group.vnc_config.as_ref().and_then(|v| v.port),
        HostProtocol::Rdp => group.rdp_config.as_ref().and_then(|r| r.port),
        _ => None,
    };
    let default = if inherited.is_some() {
        String::new()
    } else {
        protocol.default_port().to_string()
    };
    UiInputRegistry::set_value(port, &default, window, cx);
    if protocol == HostProtocol::Rdp {
        crate::chrome::vault::aside::desktop_settings::DesktopSettings::load_inputs(
            &Default::default(),
            window,
            cx,
        );
    }
    HostAsideInteractiveState::update(input_owner, cx, |s| {
        if !s.removed_desktop_protocols.contains(&protocol) {
            s.removed_desktop_protocols.push(protocol);
        }
        if protocol == HostProtocol::Rdp {
            s.reset_login_previews.remove(KEY_RDP_IDENTITY);
            s.rdp_share_login = false;
            s.rdp_tunnel = true;
            s.desktop.rdp = Default::default();
            s.desktop.dimension_edited = [false; 2];
        } else {
            s.reset_login_previews.remove(KEY_VNC_IDENTITY);
            s.vnc_share_login = false;
            s.vnc_tunnel = true;
            s.desktop.vnc = Default::default();
        }
    });
    if protocol == HostProtocol::Rdp {
        HostAsideInteractiveState::snapshot(input_owner, cx).desktop.refresh_group_inputs(group, window, cx);
    }
}

impl NetcattyShell {
    fn primary_protocol_port(&self, cx: &App) -> String {
        if self.aside_protocol == HostProtocol::Telnet {
            UiInputRegistry::value(self.input_owner, KEY_TELNET_PORT, cx)
        } else {
            self.aside_port_input.read(cx).value().to_string()
        }
    }

    pub(in crate::shell) fn host_protocol_group(&self) -> GroupConfig {
        self.vault_runtime
            .as_ref()
            .map(|vault| {
                netcatty_domain::host_tree::inherited_group_config(
                    &self.aside_group,
                    &vault.payload().group_configs,
                )
            })
            .unwrap_or_default()
    }
    pub(in crate::shell) fn refresh_host_companion_defaults(&mut self, cx: &mut Context<Self>) {
        let group = self.host_protocol_group();
        let Some(initial) = self.host_form_initial.as_mut() else {
            return;
        };
        let current = HostAsideInteractiveState::snapshot(self.input_owner, cx);
        let (rdp_share, rdp_tunnel) = CompanionLogin::rdp(Some(&current.desktop.rdp))
            .effective(CompanionLogin::rdp(group.rdp_config.as_ref()), false);
        let (vnc_share, vnc_tunnel) = CompanionLogin::vnc(Some(&current.desktop.vnc))
            .effective(CompanionLogin::vnc(group.vnc_config.as_ref()), false);
        // Move the baseline together with inherited values, so opening an existing host
        // cannot turn group preferences into new host overrides when it is saved.
        HostAsideInteractiveState::update(self.input_owner, cx, |draft| {
            let inherit = |initial: &mut bool, value: &mut bool, inherited| {
                if *initial == *value {
                    *initial = inherited;
                    *value = inherited;
                }
            };
            if !draft.reset_login_previews.contains_key(KEY_RDP_IDENTITY) {
                inherit(&mut initial.draft.rdp_share_login, &mut draft.rdp_share_login, rdp_share);
            }
            inherit(
                &mut initial.draft.rdp_tunnel,
                &mut draft.rdp_tunnel,
                rdp_tunnel,
            );
            if !draft.reset_login_previews.contains_key(KEY_VNC_IDENTITY) {
                inherit(&mut initial.draft.vnc_share_login, &mut draft.vnc_share_login, vnc_share);
            }
            inherit(
                &mut initial.draft.vnc_tunnel,
                &mut draft.vnc_tunnel,
                vnc_tunnel,
            );
        });
    }

    pub(in crate::shell) fn select_host_protocol_tab(
        &mut self,
        tab: HostProtocol,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input_owner = window.window_handle().window_id();
        if tab == HostProtocol::Telnet {
            self.refresh_telnet_preview(window, cx);
        }
        let draft = HostAsideInteractiveState::snapshot(input_owner, cx);
        let enabled = draft.enabled_host_protocols(self.aside_protocol);
        let direct_switch = self.aside_editing_host_id.is_none()
            && self.host_copy_draft.is_none()
            && enabled.len() == 1
            && !enabled.contains(&tab)
            && self.aside_password_input.read(cx).value().is_empty()
            && (draft
                .selected_identity_id
                .as_deref()
                .unwrap_or("")
                .is_empty()
                || self.host_form_initial.as_ref().is_some_and(|initial| {
                    draft.selected_identity_id == initial.draft.selected_identity_id
                }))
            // A chosen key or certificate belongs to the SSH draft. A
            // group-only preview, like an inherited identity, is not an edit.
            && (draft.credential_picker.selected_key_id.as_deref().is_none_or(str::is_empty)
                || self.host_form_initial.as_ref().is_some_and(|initial| {
                    draft.credential_picker.selected_key_id
                        == initial.draft.credential_picker.selected_key_id
                }))
            && (draft.credential_picker.local_key_file_paths.is_empty()
                || self.host_form_initial.as_ref().is_some_and(|initial| {
                    draft.credential_picker.local_key_file_paths
                        == initial.draft.credential_picker.local_key_file_paths
                }))
            && !self.has_explicit_telnet_password(cx)
            && UiInputRegistry::value(input_owner, KEY_TELNET_IDENTITY, cx).is_empty();
        if direct_switch {
            self.switch_only_host_protocol(tab, window, cx);
        } else {
            HostAsideInteractiveState::update(input_owner, cx, |s| {
                s.active_protocol_tab = Some(tab);
                s.open_menu = None;
            });
        }
    }
    pub(in crate::shell) fn switch_only_host_protocol(
        &mut self,
        next: HostProtocol,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input_owner = window.window_handle().window_id();
        let draft = HostAsideInteractiveState::snapshot(input_owner, cx);
        let enabled = draft.enabled_host_protocols(self.aside_protocol);
        let group = self.host_protocol_group();
        let current = self.primary_protocol_port(cx);
        let mut port = current.clone();
        if matches!(current.as_str(), "" | "22" | "23" | "3389" | "5900") {
            port = match next {
                HostProtocol::Rdp if group.rdp_config.as_ref().and_then(|r| r.port).is_some() => {
                    String::new()
                }
                HostProtocol::Vnc if group.vnc_config.as_ref().and_then(|r| r.port).is_some() => {
                    String::new()
                }
                HostProtocol::Telnet if group.telnet_port.is_some() || group.port.is_some() => {
                    String::new()
                }
                HostProtocol::Ssh if group.port.is_some() => current,
                _ => next.default_port().to_string(),
            };
        }
        let configured_desktop_port = match next {
            HostProtocol::Rdp => draft.desktop.rdp.port,
            HostProtocol::Vnc => draft.desktop.vnc.port,
            _ => None,
        };
        if next.is_remote_desktop()
            && (enabled.contains(&next) || configured_desktop_port.is_some())
            && self.aside_protocol != next
        {
            let (key, _) = desktop_fields(next);
            let desktop_port = UiInputRegistry::value(input_owner, key, cx);
            if !desktop_port.is_empty() {
                port = desktop_port;
            }
        }
        let carried_identity = match next {
            HostProtocol::Rdp => UiInputRegistry::value(input_owner, KEY_RDP_IDENTITY, cx),
            HostProtocol::Vnc => UiInputRegistry::value(input_owner, KEY_VNC_IDENTITY, cx),
            _ => String::new(),
        };
        for p in [HostProtocol::Rdp, HostProtocol::Vnc] {
            if p != next && enabled.contains(&p) {
                clear_desktop(p, &group, window, cx);
            }
        }
        if next == HostProtocol::Telnet {
            if !draft.companion_telnet {
                UiInputRegistry::set_value(KEY_TELNET_PORT, &port, window, cx);
            }
        }
        self.aside_port_input
            .update(cx, |s, cx| s.set_value(port, window, cx));
        if self.aside_editing_host_id.is_none() && self.host_copy_draft.is_none() {
            let username = self.aside_username_input.read(cx).value();
            if next.is_remote_desktop() && username.as_ref() == "root" {
                self.aside_username_input
                    .update(cx, |i, cx| i.set_value("", window, cx));
            } else if next == HostProtocol::Ssh
                && username.is_empty()
                && group.username.as_deref().unwrap_or("").is_empty()
            {
                self.aside_username_input
                    .update(cx, |i, cx| i.set_value("root", window, cx));
            }
            if next == HostProtocol::Rdp && self.aside_distro == "linux" {
                self.aside_distro = "windows".into();
                self.aside_icon_picker.source_manual = true;
            } else if next == HostProtocol::Ssh
                && self.aside_protocol == HostProtocol::Rdp
                && self.aside_distro == "windows"
                && self.aside_icon_picker.source_manual
                && !self.aside_icon_picker.choice_edited
            {
                self.aside_distro = "linux".into();
                self.aside_icon_picker.source_manual = false;
            }
        }
        self.aside_protocol = next;
        self.refresh_host_port_placeholders(window, cx);
        HostAsideInteractiveState::update(input_owner, cx, |s| {
            s.protocol_configuration_edited = true;
            s.active_protocol_tab = Some(next);
            s.legacy_primary_desktop = None;
            s.has_ssh_protocol = next == HostProtocol::Ssh;
            s.companion_rdp = false;
            s.companion_vnc = false;
            s.companion_telnet = next == HostProtocol::Telnet;
            s.default_connect_action = next.badge_label();
            s.default_protocol_before_ask = Some(next);
            s.connect_behavior_explicit = false;
            if next != HostProtocol::Ssh {
                s.mosh_enabled = Some(false);
                s.et_enabled = Some(false);
            }
            if next.is_remote_desktop() {
                s.login_method = "Password";
                if !carried_identity.is_empty() {
                    s.selected_identity_id = Some(carried_identity);
                }
            }
            s.open_menu = None;
        });
    }
    pub(in crate::shell) fn enable_host_protocol(
        &mut self,
        next: HostProtocol,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input_owner = window.window_handle().window_id();
        let draft = HostAsideInteractiveState::snapshot(input_owner, cx);
        let primary = HostAsideInteractiveState::editor_protocol(self.aside_protocol);
        let enabled = draft.enabled_host_protocols(primary);
        if enabled.contains(&next)
            || !(next == HostProtocol::Ssh || enabled.contains(&HostProtocol::Ssh))
        {
            return;
        }
        let group = self.host_protocol_group();
        if next == HostProtocol::Ssh {
            let prior_port = self.primary_protocol_port(cx);
            let port_key = match primary {
                HostProtocol::Rdp => KEY_RDP_PORT,
                HostProtocol::Vnc => KEY_VNC_PORT,
                _ => KEY_TELNET_PORT,
            };
            UiInputRegistry::set_value(port_key, &prior_port, window, cx);
            self.aside_protocol = HostProtocol::Ssh;
            self.refresh_host_port_placeholders(window, cx);
            self.aside_port_input.update(cx, |i, cx| {
                i.set_value(if group.port.is_some() { "" } else { "22" }, window, cx)
            });
            if self.aside_username_input.read(cx).value().is_empty()
                && group.username.as_deref().unwrap_or("").is_empty()
            {
                self.aside_username_input
                    .update(cx, |i, cx| i.set_value("root", window, cx));
            }
            if primary.is_remote_desktop() {
                if let Some(id) = draft
                    .selected_identity_id
                    .as_deref()
                    .filter(|s| !s.is_empty())
                {
                    UiInputRegistry::set_value(
                        if primary == HostProtocol::Rdp {
                            KEY_RDP_IDENTITY
                        } else {
                            KEY_VNC_IDENTITY
                        },
                        id,
                        window,
                        cx,
                    );
                }
            }
        }
        let added = if next == HostProtocol::Ssh {
            primary
        } else {
            next
        };
        // The existing credential choice takes precedence over the group. A brand-new
        // companion only inherits the host login automatically when neither defines one.
        let (mut local, inherited, user_key, id_key) = if added == HostProtocol::Rdp {
            (
                CompanionLogin::rdp(Some(&draft.desktop.rdp)),
                CompanionLogin::rdp(group.rdp_config.as_ref()),
                KEY_RDP_USER,
                KEY_RDP_IDENTITY,
            )
        } else {
            (
                CompanionLogin::vnc(Some(&draft.desktop.vnc)),
                CompanionLogin::vnc(group.vnc_config.as_ref()),
                KEY_VNC_USER,
                KEY_VNC_IDENTITY,
            )
        };
        let username = UiInputRegistry::value(input_owner, user_key, cx);
        let identity = UiInputRegistry::value(input_owner, id_key, cx);
        if !username.is_empty() {
            local.user = Some(&username);
        }
        if !identity.is_empty() {
            local.identity = Some(&identity);
        }
        let (default_share, tunnel) = local.effective(inherited, true);
        HostAsideInteractiveState::update(input_owner, cx, |s| {
            s.has_ssh_protocol = true;
            s.active_protocol_tab = Some(next);
            s.protocol_configuration_edited = true;
            s.open_menu = None;
            match added {
                HostProtocol::Rdp => {
                    s.companion_rdp = true;
                    s.rdp_share_login = default_share;
                    s.rdp_tunnel = tunnel;
                }
                HostProtocol::Vnc => {
                    s.companion_vnc = true;
                    s.vnc_share_login = default_share;
                    s.vnc_tunnel = tunnel;
                }
                HostProtocol::Telnet => s.companion_telnet = true,
                _ => {}
            }
            if next == HostProtocol::Ssh {
                s.default_connect_action = if primary.is_remote_desktop() {
                    primary.badge_label()
                } else {
                    "SSH"
                };
                s.default_protocol_before_ask = Some(if primary.is_remote_desktop() {
                    primary
                } else {
                    HostProtocol::Ssh
                });
            }
            if s.companion_telnet
                && !s.connect_behavior_explicit
                && s.default_connect_action == "SSH"
            {
                s.default_connect_action = "Ask every time";
            }
        });
    }
    pub(in crate::shell) fn remove_host_protocol(
        &mut self,
        protocol: HostProtocol,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input_owner = window.window_handle().window_id();
        let state = HostAsideInteractiveState::snapshot(input_owner, cx);
        let enabled = state.enabled_host_protocols(self.aside_protocol);
        if enabled.len() <= 1 || !enabled.contains(&protocol) {
            return;
        }
        if protocol == HostProtocol::Ssh {
            let next = enabled
                .iter()
                .find(|p| {
                    p.is_remote_desktop()
                        && (p.badge_label() == state.default_connect_action
                            || (state.default_connect_action == "Ask every time"
                                && Some(**p) == state.default_protocol_before_ask))
                })
                .or_else(|| enabled.iter().find(|p| **p != HostProtocol::Ssh))
                .copied()
                .unwrap();
            self.switch_only_host_protocol(next, window, cx);
            return;
        }
        if protocol.is_remote_desktop() {
            clear_desktop(protocol, &self.host_protocol_group(), window, cx);
        }
        HostAsideInteractiveState::update(input_owner, cx, |s| {
            match protocol {
                HostProtocol::Rdp => s.companion_rdp = false,
                HostProtocol::Vnc => s.companion_vnc = false,
                HostProtocol::Telnet => s.companion_telnet = false,
                _ => {}
            }
            s.protocol_configuration_edited = true;
            s.active_protocol_tab = Some(HostProtocol::Ssh);
            if s.legacy_primary_desktop == Some(protocol) {
                s.legacy_primary_desktop = None;
            }
            s.open_menu = None;
            if s.default_protocol_before_ask == Some(protocol) || enabled.len() == 2 {
                s.default_protocol_before_ask = Some(HostProtocol::Ssh);
            }
            if enabled.len() == 2 {
                s.default_connect_action = "SSH";
                s.connect_behavior_explicit = false;
            } else if s.default_connect_action == protocol.badge_label() {
                s.default_connect_action = if !s.connect_behavior_explicit && s.companion_telnet {
                    "Ask every time"
                } else {
                    "SSH"
                };
            }
        });
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::*;
    use crate::shell::ui_test_support::{click, window};
    use gpui_kit::test::TestWindowExt;

    #[::core::prelude::v1::test]
    fn companion_credentials_follow_group_only_without_a_host_override() {
        let no_config = CompanionLogin::default();
        let group = CompanionLogin {
            share: Some(true),
            tunnel: Some(false),
            ..Default::default()
        };
        assert_eq!(no_config.effective(no_config, false), (false, true));
        assert_eq!(no_config.effective(no_config, true), (true, true));
        assert_eq!(no_config.effective(group, false), (true, false));
        let manual = CompanionLogin {
            user: Some("local-user"),
            ..Default::default()
        };
        assert_eq!(manual.effective(group, false), (false, false));
        let identity = CompanionLogin {
            identity: Some("saved-identity"),
            ..Default::default()
        };
        assert_eq!(no_config.effective(identity, true), (false, true));
        let host = CompanionLogin {
            share: Some(true),
            ..Default::default()
        };
        assert_eq!(host.effective(identity, true), (true, true));
    }

    fn scroll_click(ui: &mut VisualTestContext, id: &'static str) {
        for _ in 0..20 {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            let center = ui
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("Missing {id}"))
                .center();
            let top = ui
                .debug_bounds("host-details-panel-close")
                .unwrap()
                .bottom()
                + px(16.);
            let bottom = ui.debug_bounds("host-aside-save-footer").unwrap().top() - px(16.);
            if (top..bottom).contains(&center.y) {
                click(ui, id);
                return;
            }
            let middle = (top + bottom) * 0.5;
            ui.simulate_event(ScrollEvent {
                position: point(center.x, middle),
                delta: ScrollDelta::Pixels(point(
                    px(0.),
                    (middle - center.y).clamp(px(-500.), px(500.)),
                )),
                ..Default::default()
            });
        }
        panic!("Could not reach {id}");
    }

    #[::core::prelude::v1::test]
    fn saved_host_tabs_enable_remove_choose_default_and_promote_without_editing_by_navigation() {
        let home = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(home.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let host = Host {
                    id: "switch-example".into(),
                    label: "Switch example".into(),
                    hostname: "example.test".into(),
                    port: Some(2222),
                    protocol: Some(stored(HostProtocol::Ssh)),
                    ..Default::default()
                };
                s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
                s.vault_runtime.as_mut().unwrap().upsert_host(host).unwrap();
                s.open_edit_host_aside("switch-example", w, cx);
            });
            w.render_frame(cx);
        });
        scroll_click(&mut ui, "host-aside-protocol-bar-rdp");
        assert!(ui.debug_bounds("host-protocol-add").is_some());
        assert!(ui.debug_bounds("host-aside-connect-action").is_none());
        assert!(ui.debug_bounds("host-port-input").is_none());
        ui.update(|window, cx| {
            assert_eq!(shell.read(cx).aside_protocol, HostProtocol::Ssh);
            assert_eq!(
                shell.read(cx).aside_port_input.read(cx).value().as_ref(),
                "2222"
            );
            assert!(!HostAsideInteractiveState::snapshot(window.window_handle().window_id(), cx).protocol_configuration_edited);
        });
        scroll_click(&mut ui, "host-protocol-add");
        assert!(ui.debug_bounds("host-protocol-add").is_none());
        assert!(ui.debug_bounds("host-aside-connect-action").is_some());
        scroll_click(&mut ui, "host-aside-connect-action");
        click(&mut ui, "host-aside-connect-action-list-option-1");
        ui.update(|window, cx| {
            assert_eq!(
                HostAsideInteractiveState::snapshot(window.window_handle().window_id(), cx).default_connect_action,
                "RDP"
            )
        });
        scroll_click(&mut ui, "host-aside-protocol-bar-vnc");
        scroll_click(&mut ui, "host-protocol-add");
        scroll_click(&mut ui, "host-protocol-remove");
        ui.update(|window, cx| {
            let s = HostAsideInteractiveState::snapshot(window.window_handle().window_id(), cx);
            assert_eq!(s.active_protocol_tab, Some(HostProtocol::Ssh));
            assert!(!s.companion_vnc);
            assert!(s.companion_rdp);
            assert_eq!(s.default_connect_action, "RDP");
        });
        scroll_click(&mut ui, "host-protocol-remove");
        ui.update(|window, cx| {
            let s = HostAsideInteractiveState::snapshot(window.window_handle().window_id(), cx);
            assert_eq!(s.active_protocol_tab, Some(HostProtocol::Rdp));
            assert_eq!(shell.read(cx).aside_protocol, HostProtocol::Rdp);
            assert_eq!(
                s.enabled_host_protocols(HostProtocol::Rdp),
                vec![HostProtocol::Rdp]
            );
        });
        scroll_click(&mut ui, "host-aside-protocol-bar-vnc");
        assert!(ui.debug_bounds("host-protocol-add").is_none());
        scroll_click(&mut ui, "host-protocol-only");
        ui.update(|_, cx| assert_eq!(shell.read(cx).aside_protocol, HostProtocol::Vnc));
        scroll_click(&mut ui, "host-aside-protocol-bar-ssh");
        scroll_click(&mut ui, "host-protocol-add");
        ui.update(|window, cx| {
            let s = HostAsideInteractiveState::snapshot(window.window_handle().window_id(), cx);
            assert!(s.companion_vnc);
            assert_eq!(s.default_connect_action, "VNC");
            assert_eq!(shell.read(cx).aside_protocol, HostProtocol::Ssh);
        });
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn fresh_host_direct_switch_keeps_custom_port_until_credentials_are_entered() {
        let home = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(home.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_new_host_aside(HostProtocol::Ssh, w, cx);
                s.aside_label_input
                    .update(cx, |i, cx| i.set_value("Workstation", w, cx));
                s.aside_port_input
                    .update(cx, |i, cx| i.set_value("2222", w, cx));
            });
            w.render_frame(cx);
        });
        scroll_click(&mut ui, "host-aside-protocol-bar-rdp");
        assert!(ui.debug_bounds("host-protocol-add").is_none());
        scroll_click(&mut ui, "host-aside-protocol-bar-rdp");
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                assert_eq!(s.aside_protocol, HostProtocol::Rdp);
                assert_eq!(s.aside_port_input.read(cx).value().as_ref(), "2222");
                s.aside_password_input
                    .update(cx, |i, cx| i.set_value("test-fixture", w, cx));
            });
        });
        scroll_click(&mut ui, "host-aside-protocol-bar-ssh");
        assert!(ui.debug_bounds("host-protocol-add").is_some());
        ui.update(|_, cx| assert_eq!(shell.read(cx).aside_protocol, HostProtocol::Rdp));
        app.quit();
    }
}
