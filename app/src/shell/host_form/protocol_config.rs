use super::*;

pub(super) fn parse_port(text: &str, protocol: HostProtocol, inherited_vnc_port: Option<u16>) -> Result<Option<u16>, String> {
    if protocol == HostProtocol::Vnc {
        return Ok(super::super::vnc_port_input::host_port(text, inherited_vnc_port));
    }
    if text.trim().is_empty() { return Ok(None); }
    text.trim().parse::<u16>().ok().filter(|port| *port > 0)
        .map(Some)
        .ok_or_else(|| "Enter a port between 1 and 65535".into())
}

/// Write the enabled protocols and the connection default together so switching a tab
/// cannot add a transport, overwrite its port or discard its saved credentials.
pub(super) fn finish(
    h: &mut Host,
    primary: HostProtocol,
    draft: &HostAsideInteractiveState,
    baseline: &HostFormInitial,
    old_port: Option<u16>,
    port_changed: bool,
    telnet_port_changed: bool,
) {
    let initial = &baseline.draft;
    let port = h.port;
    if matches!(
        primary,
        HostProtocol::Ssh | HostProtocol::Mosh | HostProtocol::Et
    ) || (primary == HostProtocol::Telnet && draft.has_ssh_protocol)
    {
        if draft.companion_rdp {
            let r = h.rdp_config.get_or_insert_with(Default::default);
            if draft.rdp_share_login != initial.rdp_share_login
                || draft.reset_login_previews.contains_key(KEY_RDP_IDENTITY)
                || draft.removed_desktop_protocols.contains(&HostProtocol::Rdp)
            {
                r.use_host_credentials = Some(draft.rdp_share_login);
                if draft.rdp_share_login {
                    r.identity_id = None;
                    r.username = None;
                }
            }
            if draft.rdp_tunnel != initial.rdp_tunnel {
                r.tunnel_via_host_ssh = Some(draft.rdp_tunnel);
            }
        }
        if draft.companion_vnc {
            let r = h.vnc_config.get_or_insert_with(Default::default);
            if draft.vnc_share_login != initial.vnc_share_login
                || draft.reset_login_previews.contains_key(KEY_VNC_IDENTITY)
                || draft.removed_desktop_protocols.contains(&HostProtocol::Vnc)
            {
                r.use_host_credentials = Some(draft.vnc_share_login);
                if draft.vnc_share_login {
                    r.identity_id = None;
                    r.username = None;
                }
            }
            if draft.vnc_tunnel != initial.vnc_tunnel {
                r.tunnel_via_host_ssh = Some(draft.vnc_tunnel);
            }
        }
        if draft.protocol_configuration_edited || draft.companion_rdp != initial.companion_rdp {
            if draft.companion_rdp {
                h.rdp_config.get_or_insert_with(Default::default).enabled = Some(true);
            } else {
                h.rdp_config = None;
            }
        }
        if draft.protocol_configuration_edited || draft.companion_vnc != initial.companion_vnc {
            if draft.companion_vnc {
                h.vnc_config.get_or_insert_with(Default::default).enabled = Some(true);
            } else {
                h.vnc_config = None;
            }
        }
        if draft.protocol_configuration_edited || draft.companion_telnet != initial.companion_telnet
        {
            h.telnet_enabled = Some(draft.companion_telnet);
            if !draft.companion_telnet {
                if let Some(values) = h.extras.get_mut("protocols").and_then(|v| v.as_array_mut()) {
                    values.retain(|v| v["protocol"] != "telnet");
                }
            }
        }
        if baseline.legacy_telnet_primary
            && draft.companion_telnet
            && matches!(draft.default_connect_action, "Telnet" | "Ask every time")
        {
            h.protocol = Some(netcatty_domain::models::HostProtocol::BuiltIn(
                netcatty_domain::models::BuiltInHostProtocol::Telnet,
            ));
            if !port_changed {
                h.port = old_port;
            }
        }
        if draft.protocol_configuration_edited
            || draft.default_connect_action != initial.default_connect_action
            || draft.default_protocol_before_ask != initial.default_protocol_before_ask
            || draft.connect_behavior_explicit != initial.connect_behavior_explicit
        {
            let ask = draft.default_connect_action == "Ask every time";
            let enabled = crate::shell::host_protocol::options(h);
            let default = if ask {
                draft
                    .default_protocol_before_ask
                    .filter(|p| enabled.iter().any(|(enabled, _)| enabled == p))
            } else {
                enabled
                    .iter()
                    .find(|(p, _)| p.badge_label() == draft.default_connect_action)
                    .map(|(p, _)| *p)
            };
            if let Some(protocol) = default {
                crate::shell::host_protocol::remember(h, protocol);
            }
            if !draft.connect_behavior_explicit {
                h.connect_protocol_behavior = None;
            } else if ask {
                h.connect_protocol_behavior = Some("ask".into());
            }
        }
        if crate::shell::host_protocol::options(h)
            .iter()
            .filter(|(p, _)| !matches!(p, HostProtocol::Mosh | HostProtocol::Et))
            .count()
            < 2
        {
            h.connect_protocol_behavior = None;
        }
    }
    if draft.protocol_configuration_edited && !draft.has_ssh_protocol {
        if let Some(entries) = h.extras.get_mut("protocols").and_then(|v| v.as_array_mut()) {
            entries.retain(|v| match v["protocol"].as_str() {
                Some("ssh" | "mosh" | "et") => false,
                Some("telnet") => primary == HostProtocol::Telnet,
                _ => true,
            });
        }
        h.connect_protocol_behavior = None;
    }
    if primary.is_remote_desktop() {
        h.mosh_enabled = None;
        h.et_enabled = None;
        h.telnet_enabled = None;
        h.identity_file_id = None;
        h.identity_file_paths = None;
        match primary {
            HostProtocol::Rdp => {
                h.vnc_config = None;
                let config = h.rdp_config.get_or_insert_with(Default::default);
                config.enabled = None;
                if draft.protocol_configuration_edited {
                    config.default_connect = None;
                    config.identity_id = None;
                }
                config.tunnel_via_host_ssh = None;
                config.tunnel_target_host = None;
            }
            HostProtocol::Vnc => {
                h.rdp_config = None;
                let config = h.vnc_config.get_or_insert_with(Default::default);
                config.enabled = None;
                if draft.protocol_configuration_edited {
                    config.default_connect = None;
                    config.identity_id = None;
                }
                config.tunnel_via_host_ssh = None;
                config.tunnel_target_host = None;
            }
            _ => unreachable!(),
        }
    } else if primary == HostProtocol::Telnet && !draft.has_ssh_protocol {
        h.rdp_config = None;
        h.vnc_config = None;
        h.telnet_enabled = Some(true);
    }
    if let Some(desktop) = draft.legacy_primary_desktop {
        let stored = match desktop {
            HostProtocol::Rdp => netcatty_domain::models::BuiltInHostProtocol::Rdp,
            HostProtocol::Vnc => netcatty_domain::models::BuiltInHostProtocol::Vnc,
            _ => unreachable!(),
        };
        h.protocol = Some(netcatty_domain::models::HostProtocol::BuiltIn(stored));
        h.port = match desktop {
            HostProtocol::Rdp => h.rdp_config.as_ref().and_then(|r| r.port).or(old_port),
            _ => h.vnc_config.as_ref().and_then(|r| r.port),
        };
    }
    // Keep historical per-protocol ports consistent with the inputs used by the editor.
    // Connection dispatch reads these entries ahead of the legacy top-level fields.
    if let Some(entries) = h.extras.get_mut("protocols").and_then(|v| v.as_array_mut()) {
        for entry in entries {
            match entry["protocol"].as_str() {
                Some("ssh") if draft.has_ssh_protocol && port_changed => {
                    entry["port"] = serde_json::json!(port);
                }
                Some("telnet") if draft.companion_telnet && telnet_port_changed => {
                    entry["port"] = serde_json::json!(h.telnet_port);
                }
                _ => {}
            }
        }
    }
}

impl NetcattyShell {
    pub(super) fn refresh_companion_identity_preview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input_owner = window.window_handle().window_id();
        let Some(baseline) = &mut self.host_form_initial else {
            return;
        };
        let Some(vault) = &self.vault_runtime else {
            return;
        };
        let host = self
            .aside_editing_host_id
            .as_deref()
            .and_then(|id| vault.find_domain_host(id))
            .or(self.host_copy_draft.as_ref());
        let group = netcatty_domain::host_tree::inherited_group_config(
            &self.aside_group,
            &vault.payload().group_configs,
        );
        let rdp = host.and_then(|h| h.rdp_config.as_ref());
        let vnc = host.and_then(|h| h.vnc_config.as_ref());
        let draft = HostAsideInteractiveState::snapshot(input_owner, cx);
        for (key, own, user, share, group_id) in [
            (
                KEY_RDP_IDENTITY,
                rdp.and_then(|r| r.identity_id.as_ref()),
                KEY_RDP_USER,
                rdp.and_then(|r| r.use_host_credentials),
                group.rdp_config.and_then(|r| r.identity_id),
            ),
            (
                KEY_VNC_IDENTITY,
                vnc.and_then(|r| r.identity_id.as_ref()),
                KEY_VNC_USER,
                vnc.and_then(|r| r.use_host_credentials),
                group.vnc_config.and_then(|r| r.identity_id),
            ),
        ] {
            if let Some(preview) = draft.reset_login_previews.get(key) {
                let sharing = if key == KEY_RDP_IDENTITY { draft.rdp_share_login } else { draft.vnc_share_login };
                let password = if key == KEY_RDP_IDENTITY { KEY_RDP_PASSWORD } else { KEY_VNC_PASSWORD };
                if !sharing && UiInputRegistry::value(input_owner, key, cx) == *preview
                    && UiInputRegistry::value(input_owner, user, cx).is_empty()
                    && UiInputRegistry::value(input_owner, password, cx).is_empty()
                {
                    let next = group_id.unwrap_or_default();
                    UiInputRegistry::set_value(key, &next, window, cx);
                    HostAsideInteractiveState::update(input_owner, cx, |s| {
                        s.reset_login_previews.insert(key, next);
                    });
                }
                continue;
            }
            if own.is_some()
                || share == Some(true)
                || !UiInputRegistry::value(input_owner, user, cx).trim().is_empty()
                || UiInputRegistry::value(input_owner, key, cx) != baseline.text[key]
            {
                continue;
            }
            let id = group_id.unwrap_or_default();
            if id != baseline.text[key] {
                UiInputRegistry::set_value(key, &id, window, cx);
                baseline.text.insert(key, id);
            }
        }
    }

    /// A password inherited solely for display does not make a new host a filled-in draft.
    pub(in crate::shell) fn has_explicit_telnet_password(&self, cx: &App) -> bool {
        let password = UiInputRegistry::value(self.input_owner, KEY_TELNET_PASSWORD, cx);
        !password.is_empty()
            && !self.host_form_initial.as_ref().is_some_and(|baseline| {
                baseline.inherited_telnet_password && password == baseline.text[KEY_TELNET_PASSWORD]
            })
    }

    pub(in crate::shell) fn refresh_telnet_preview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input_owner = window.window_handle().window_id();
        let Some(vault) = self.vault_runtime.as_ref() else {
            return;
        };
        let Some(baseline) = &mut self.host_form_initial else {
            return;
        };
        let host = self
            .aside_editing_host_id
            .as_deref()
            .and_then(|id| vault.find_domain_host(id))
            .or(self.host_copy_draft.as_ref());
        let groups = match vault.connection_groups(&self.aside_group) {
            Ok(groups) => groups,
            Err(error) => {
                toast_error(error.to_string(), None);
                return;
            }
        };
        let group = netcatty_domain::host_tree::inherited_group_config(&self.aside_group, &groups);
        let has_telnet_password = host.is_some_and(|h| {
            h.telnet_password.is_some()
                || h.extras.get("gpuiTelnetPassword").and_then(|v| v.as_bool()) == Some(true)
        });
        let inherited_username = group
            .telnet_username
            .unwrap_or_else(|| self.aside_username_input.read(cx).value().to_string());
        let general_password = self.aside_password_input.read(cx).value();
        let inherited_password = group.telnet_password.unwrap_or_else(|| {
            if general_password.is_empty() {
                group.password.unwrap_or_default()
            } else {
                general_password.to_string()
            }
        });
        for (key, explicit, preview) in [
            (KEY_TELNET_PASSWORD, has_telnet_password, inherited_password),
            (
                KEY_TELNET_USER,
                host.is_some_and(|h| h.telnet_username.is_some()),
                inherited_username,
            ),
        ] {
            if explicit || UiInputRegistry::value(input_owner, key, cx) != baseline.text[key] {
                continue;
            }
            if key == KEY_TELNET_PASSWORD {
                baseline.inherited_telnet_password = true;
            }
            if baseline.text[key] != preview {
                UiInputRegistry::set_value(key, &preview, window, cx);
                baseline.text.insert(key, preview);
            }
        }
    }
}
