//! Registered inputs already exist when the cards render. Refresh their hints
//! directly without changing saved overrides or text typed in a live editor.
use super::*;
use group_protocols::*;
use netcatty_domain::models::GroupConfig;
use netcatty_ui::i18n::Messages;

fn hint(value: Option<&str>, fallback: &str) -> String {
    value
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
        .to_owned()
}

pub(crate) struct LoginHints {
    pub ssh_user: String,
    pub rdp_user: String,
    pub vnc_user: String,
    pub domain: String,
    rdp_target: String,
    vnc_target: String,
}

impl LoginHints {
    pub(crate) fn new(group: &GroupConfig, m: Messages) -> Self {
        let rdp = group.rdp_config.as_ref();
        let vnc = group.vnc_config.as_ref();
        Self {
            ssh_user: hint(
                group.username.as_deref(),
                m.text("hostDetails.username.placeholder"),
            ),
            rdp_user: hint(
                rdp.and_then(|r| r.username.as_deref()),
                m.text("hostDetails.rdp.usernamePlaceholder"),
            ),
            vnc_user: hint(
                vnc.and_then(|v| v.username.as_deref()),
                m.text("hostDetails.vnc.usernamePlaceholder"),
            ),
            domain: hint(
                rdp.and_then(|r| r.domain.as_deref()),
                m.text("hostDetails.rdp.domainPlaceholder"),
            ),
            rdp_target: hint(
                rdp.and_then(|r| r.tunnel_target_host.as_deref()),
                "127.0.0.1",
            ),
            vnc_target: hint(
                vnc.and_then(|r| r.tunnel_target_host.as_deref()),
                "127.0.0.1",
            ),
        }
    }

    pub(crate) fn apply_host(&self, w: &mut Window, cx: &mut App) {
        for (key, text) in [
            (KEY_RDP_USER, &self.rdp_user),
            (KEY_VNC_USER, &self.vnc_user),
            (KEY_RDP_DOMAIN, &self.domain),
            (KEY_RDP_TARGET, &self.rdp_target),
            (KEY_VNC_TARGET, &self.vnc_target),
        ] {
            set(key, text.clone(), w, cx);
        }
    }
}

fn set(key: &str, text: String, w: &mut Window, cx: &mut App) {
    if let Some(input) = UiInputRegistry::input(w.window_handle().window_id(), key, cx) {
        input.update(cx, |i, cx| i.set_placeholder(text, w, cx));
    }
}

pub(crate) fn refresh_group(w: &mut Window, cx: &mut App) {
    let m = Messages::current(cx);
    let group = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx)
        .group_protocols
        .inherited;
    let rdp = group.rdp_config.as_ref();
    let hints = LoginHints::new(&group, m);
    let vnc_port = group
        .vnc_config
        .as_ref()
        .and_then(|v| v.port)
        .map(|p| p.to_string())
        .unwrap_or_else(|| m.text("hostDetails.vnc.displayPlaceholder").to_owned());
    for (key, text) in [
        (KEY_GROUP_PORT, group.port.unwrap_or(22).to_string()),
        (KEY_GROUP_USER, hints.ssh_user),
        (KEY_GROUP_ET_PORT, group.et_port.unwrap_or(2022).to_string()),
        (TEL_PORT, group.telnet_port.unwrap_or(23).to_string()),
        (
            TEL_USER,
            hint(
                group.telnet_username.as_deref(),
                m.text("hostDetails.telnet.username"),
            ),
        ),
        (
            RDP_PORT,
            rdp.and_then(|r| r.port).unwrap_or(3389).to_string(),
        ),
        (RDP_USER, hints.rdp_user),
        (RDP_DOMAIN, hints.domain),
        (RDP_TARGET, hints.rdp_target),
        (VNC_PORT, vnc_port),
        (VNC_USER, hints.vnc_user),
        (VNC_TARGET, hints.vnc_target),
    ] {
        set(key, text, w, cx);
    }
    let startup = hint(
        group.startup_command.as_deref(),
        m.text("hostDetails.startupCommand.placeholder"),
    );
    UiInputRegistry::ensure_textarea(KEY_GROUP_START, "", &startup, w, cx)
        .update(cx, |i, cx| i.set_placeholder(startup, w, cx));
    group_desktop::refresh_placeholders(&group, w, cx);
}
