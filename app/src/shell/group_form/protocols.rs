use super::*;
use crate::chrome::vault::aside::group_protocols::*;
use netcatty_domain::models::{HostProtocol as DomainProtocol, Identity, IdentityAuthMethod};
type Values = BTreeMap<&'static str, String>;

pub(super) fn credential_choice(id: &Option<String>) -> String {
    match id.as_deref() {
        Some("") => MANUAL.into(),
        Some(id) => id.into(),
        None => String::new(),
    }
}
pub(super) fn values(g: &GroupConfig) -> Values {
    let r = g.rdp_config.clone().unwrap_or_default();
    let v = g.vnc_config.clone().unwrap_or_default();
    BTreeMap::from([
        (KEY_GROUP_IDENTITY, credential_choice(&g.identity_id)),
        (AUTH, group_login::auth_label(g.auth_method).to_owned()),
        (KEY_FILE, g.identity_file_id.clone().unwrap_or_default()),
        (
            KEY_PATHS,
            serde_json::to_string(g.identity_file_paths.as_deref().unwrap_or_default()).unwrap(),
        ),
        (NEW_PATH, String::new()),
        (SSH_PASS, g.password.clone().unwrap_or_default()),
        (
            SSH_SAVE,
            g.save_password.map(|v| v.to_string()).unwrap_or_default(),
        ),
        (
            TEL_PORT,
            g.telnet_port.map(|n| n.to_string()).unwrap_or_default(),
        ),
        (TEL_USER, g.telnet_username.clone().unwrap_or_default()),
        (TEL_ID, credential_choice(&g.telnet_identity_id)),
        (TEL_PASS, g.telnet_password.clone().unwrap_or_default()),
        (RDP_PORT, r.port.map(|n| n.to_string()).unwrap_or_default()),
        (RDP_USER, r.username.unwrap_or_default()),
        (RDP_ID, credential_choice(&r.identity_id)),
        (RDP_PASS, String::new()),
        (RDP_DOMAIN, r.domain.unwrap_or_default()),
        (
            RDP_SHARE,
            r.use_host_credentials
                .map(|v| v.to_string())
                .unwrap_or_default(),
        ),
        (
            RDP_TUNNEL,
            r.tunnel_via_host_ssh
                .map(|v| v.to_string())
                .unwrap_or_default(),
        ),
        (RDP_TARGET, r.tunnel_target_host.unwrap_or_default()),
        (VNC_PORT, v.port.map(|n| n.to_string()).unwrap_or_default()),
        (VNC_USER, v.username.unwrap_or_default()),
        (VNC_ID, credential_choice(&v.identity_id)),
        (VNC_PASS, String::new()),
        (
            VNC_SHARE,
            v.use_host_credentials
                .map(|v| v.to_string())
                .unwrap_or_default(),
        ),
        (
            VNC_TUNNEL,
            v.tunnel_via_host_ssh
                .map(|v| v.to_string())
                .unwrap_or_default(),
        ),
        (VNC_TARGET, v.tunnel_target_host.unwrap_or_default()),
    ])
}
pub(super) fn apply(input_owner: gpui_kit::WindowId,
    config: &mut GroupConfig,
    original: &GroupConfig,
    draft: &GroupProtocols,
    name: &str,
    parent: &GroupConfig,
    identities: &[Identity],
    cx: &App,
) -> Result<Vec<Identity>, String> {
    let original = values(original);
    let changed = |key: &'static str| {
        let input = UiInputRegistry::value(input_owner, key, cx);
        (original.get(key) != Some(&input)
            || (draft.ssh_identity_edited && key == KEY_GROUP_IDENTITY)).then_some(input)
    };
    let text = |key: &'static str, value: &mut Option<String>| {
        if let Some(input) = changed(key) {
            *value = (!input.trim().is_empty()).then(|| input.trim().to_string());
        }
    };
    let flag = |key: &'static str, value: &mut Option<bool>| {
        if let Some(input) = changed(key) {
            *value = (!input.is_empty()).then(|| input == "true");
        }
    };
    let port = |key: &'static str, current: &mut Option<u16>| -> Result<(), String> {
        if let Some(input) = changed(key) {
            *current = if input.trim().is_empty() {
                None
            } else {
                Some(
                    input.trim().parse::<u16>().ok()
                    .filter(|n| *n > 0)
                    .ok_or("Enter a port between 1 and 65535")?,
                )
            };
        }
        Ok(())
    };
    let secret = |key: &'static str, value: &mut Option<String>| {
        if let Some(input) = changed(key) {
            *value = (!input.is_empty()).then_some(input);
        }
    };
    let marker = |parent: &Option<String>| {
        parent
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|_| String::new())
    };
    let identity = |key: &'static str, local: &mut Option<String>, parent: &Option<String>| {
        if let Some(input) = changed(key) {
            *local = if input == MANUAL {
                marker(parent)
            } else if input.is_empty() {
                None
            } else {
                Some(input)
            };
        }
    };
    let [ssh, rdp, vnc, telnet] = draft.enabled;
    if ssh {
        config.protocol = Some(DomainProtocol::default());
        secret(SSH_PASS, &mut config.password);
        flag(SSH_SAVE, &mut config.save_password);
        if config.save_password == Some(false) {
            config.password = None;
        }
        if let Some(method) = changed(AUTH) {
            config.auth_method = match method.as_str() {
                "Password" => Some(HostAuthMethod::Password),
                "SSH Key" => Some(HostAuthMethod::Key),
                "Certificate" => Some(HostAuthMethod::Certificate),
                "Automatic" if config.password.as_ref().is_some_and(|s| !s.is_empty())
                    || parent.auth_method.is_some() || marker(&parent.identity_id).is_some()
                    => Some(HostAuthMethod::Auto),
                _ => None,
            };
            if config.identity_id.as_deref().is_some_and(|id| !id.is_empty()) {
                config.identity_id = marker(&parent.identity_id);
            }
            if matches!(method.as_str(), "Password" | "Automatic") {
                config.identity_file_id = None;
                config.identity_file_paths = None;
            }
        }
        if let Some(id) = changed(KEY_FILE) {
            config.identity_file_id = (!id.is_empty()).then_some(id);
            if config.identity_file_id.is_some() {
                config.identity_file_paths = None;
                config.identity_id = marker(&parent.identity_id);
            }
        }
        if let Some(raw) = changed(KEY_PATHS) {
            let paths = if raw.is_empty() {
                Vec::new()
            } else {
                serde_json::from_str::<Vec<String>>(&raw).map_err(|e| e.to_string())?
            };
            config.identity_file_paths = (!paths.is_empty()).then_some(paths);
            if config.identity_file_paths.is_some() {
                config.identity_file_id = None;
                config.identity_id = marker(&parent.identity_id);
            }
        }
        if changed(KEY_GROUP_IDENTITY).is_some() {
            identity(
                KEY_GROUP_IDENTITY,
                &mut config.identity_id,
                &parent.identity_id,
            );
            if let Some(i) = identities
                .iter()
                .find(|i| Some(&i.id) == config.identity_id.as_ref())
            {
                config.username = Some(i.username.clone());
                config.auth_method = Some(match i.auth_method {
                    IdentityAuthMethod::Password => HostAuthMethod::Password,
                    IdentityAuthMethod::Key => HostAuthMethod::Key,
                    IdentityAuthMethod::Certificate => HostAuthMethod::Certificate,
                });
                config.password = None;
                config.save_password = None;
                config.identity_file_id = None;
                config.identity_file_paths = None;
            }
        }
    }
    if telnet {
        config.telnet_enabled = Some(true);
        port(TEL_PORT, &mut config.telnet_port)?;
        text(TEL_USER, &mut config.telnet_username);
        secret(TEL_PASS, &mut config.telnet_password);
        identity(
            TEL_ID,
            &mut config.telnet_identity_id,
            &parent.telnet_identity_id,
        );
        if config
            .telnet_identity_id
            .as_deref()
            .is_some_and(|s| !s.is_empty())
        {
            config.telnet_username = None;
            config.telnet_password = None;
        }
    }
    let mut created = vec![];
    // GroupDetailsPanel sanitizes even unchanged imported fields before creating
    // an identity. Empty local credentials must fall back to the parent, and
    // untyped password or machine-local drive fields must not survive a save.
    config.rdp_config = config.rdp_config.as_ref()
        .and_then(netcatty_domain::remote_desktop::sanitize_rdp_config);
    config.vnc_config = config.vnc_config.as_ref()
        .and_then(netcatty_domain::remote_desktop::sanitize_vnc_config);
    for (is_rdp, enabled, p, u, id, pw, share, tunnel, target) in [
        (
            true, rdp, RDP_PORT, RDP_USER, RDP_ID, RDP_PASS, RDP_SHARE, RDP_TUNNEL, RDP_TARGET,
        ),
        (
            false, vnc, VNC_PORT, VNC_USER, VNC_ID, VNC_PASS, VNC_SHARE, VNC_TUNNEL, VNC_TARGET,
        ),
    ] {
        if !enabled {
            continue;
        }
        let (
            port_field,
            user_field,
            id_field,
            share_field,
            tunnel_field,
            target_field,
            parent_id,
            parent_user,
            domain,
        ) = if is_rdp {
            let r = config.rdp_config.get_or_insert_with(Default::default);
            r.enabled = Some(true);
            text(RDP_DOMAIN, &mut r.domain);
            let ancestor = parent.rdp_config.as_ref();
            (
                &mut r.port,
                &mut r.username,
                &mut r.identity_id,
                &mut r.use_host_credentials,
                &mut r.tunnel_via_host_ssh,
                &mut r.tunnel_target_host,
                ancestor.and_then(|r| r.identity_id.clone()),
                ancestor.and_then(|r| r.username.clone()),
                r.domain
                    .clone()
                    .or_else(|| ancestor.and_then(|r| r.domain.clone())),
            )
        } else {
            let v = config.vnc_config.get_or_insert_with(Default::default);
            v.enabled = Some(true);
            let ancestor = parent.vnc_config.as_ref();
            (
                &mut v.port,
                &mut v.username,
                &mut v.identity_id,
                &mut v.use_host_credentials,
                &mut v.tunnel_via_host_ssh,
                &mut v.tunnel_target_host,
                ancestor.and_then(|v| v.identity_id.clone()),
                ancestor.and_then(|v| v.username.clone()),
                None,
            )
        };
        if is_rdp {
            port(p, port_field)?;
        } else if let Some(raw) = changed(p) {
            *port_field = super::super::vnc_port_input::group_port(&raw, draft.vnc_port);
        }
        text(u, user_field);
        identity(id, id_field, &parent_id);
        flag(share, share_field);
        flag(tunnel, tunnel_field);
        text(target, target_field);
        if *share_field == Some(true) {
            *id_field = None;
            *user_field = None;
        } else if id_field.as_deref().is_some_and(|id| !id.is_empty()) {
            *user_field = None;
            *share_field = Some(false);
        } else if let Some(password) = changed(pw).filter(|s| !s.is_empty()) {
            let id = uuid::Uuid::new_v4().to_string();
            created.push(Identity {
                id: id.clone(),
                label: format!("{name} {}", if is_rdp { "RDP" } else { "VNC" }),
                username: user_field.take().or(parent_user).unwrap_or_default().trim().to_owned(),
                domain,
                auth_method: IdentityAuthMethod::Password,
                password: Some(password),
                key_id: None,
                order: None,
                created: chrono::Utc::now().timestamp_millis(),
                extras: Default::default(),
            });
            *id_field = Some(id);
            *share_field = Some(false);
        }
    }
    draft.clear_fields(config);
    Ok(created)
}
