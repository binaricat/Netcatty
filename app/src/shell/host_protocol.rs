mod editor;
use super::*;
use crate::chrome::protocol_visuals::{protocol_colors, render_protocol_icon};
use crate::theme::{NetcattyTokens, MONO_FONT_FAMILY};
use crate::ui_bridge::to_ui_tokens;
use crate::runtime::vault_runtime::ui_proto_to_domain as stored;
use netcatty_domain::models::{Host, HostProtocol as Stored};
use netcatty_forms::NcInput;
use netcatty_ui::prelude::{NcButton, NcButtonVariant, NcCheckbox, NcDialog};

fn main_protocol(h: &Host) -> &str {
    h.protocol.as_ref().map(Stored::as_str).unwrap_or("ssh")
}
pub(super) fn protocol_entry<'a>(h: &'a Host, p: &str) -> Option<&'a serde_json::Value> {
    h.extras
        .get("protocols")?
        .as_array()?
        .iter()
        .find(|v| v["protocol"] == p)
}
pub(super) fn protocol_port(host: &Host, protocol: &str) -> Option<u16> {
    protocol_entry(host, protocol)?
        .get("port")?
        .as_u64()
        .and_then(|port| u16::try_from(port).ok())
        .filter(|port| *port > 0)
}
pub(super) fn ssh_dial_port(host: &Host) -> u16 {
    protocol_port(host, "ssh")
        .or_else(|| {
            (main_protocol(host) != "telnet")
                .then_some(host.port)
                .flatten()
        })
        .unwrap_or(22)
}

fn enabled(h: &Host, p: &str) -> bool {
    protocol_entry(h, p).is_some_and(|v| v["enabled"] == true)
}
pub(super) fn options(h: &Host) -> Vec<(HostProtocol, u16)> {
    let primary = main_protocol(h);
    if matches!(primary, "local" | "serial") || primary.starts_with("plugin:") {
        return Vec::new();
    }
    let mut all = Vec::new();
    let port = |protocol| protocol_port(h, protocol);
    let ssh = matches!(primary, "ssh" | "mosh" | "et") || enabled(h, "ssh");
    if ssh {
        all.push((HostProtocol::Ssh, ssh_dial_port(h)));
    }
    if primary == "mosh" || h.mosh_enabled == Some(true) || enabled(h, "mosh") {
        all.push((HostProtocol::Mosh, port("mosh").or(h.port).unwrap_or(22)));
    }
    if primary == "et" || h.et_enabled == Some(true) || enabled(h, "et") {
        all.push((HostProtocol::Et, h.port.unwrap_or(22)));
    }
    if primary == "rdp"
        || h.rdp_config
            .as_ref()
            .is_some_and(|d| d.enabled == Some(true))
    {
        all.push((
            HostProtocol::Rdp,
            (primary == "rdp")
                .then_some(h.port)
                .flatten()
                .or_else(|| h.rdp_config.as_ref()?.port)
                .unwrap_or(3389),
        ));
    }
    if primary == "vnc"
        || h.vnc_config
            .as_ref()
            .is_some_and(|d| d.enabled == Some(true))
    {
        all.push((
            HostProtocol::Vnc,
            (primary == "vnc")
                .then_some(h.port)
                .flatten()
                .or_else(|| h.vnc_config.as_ref()?.port)
                .unwrap_or(5900),
        ));
    }
    if primary == "telnet" || h.telnet_enabled == Some(true) || enabled(h, "telnet") {
        all.push((
            HostProtocol::Telnet,
            port("telnet")
                .or(h.telnet_port)
                .or((primary == "telnet").then_some(h.port).flatten())
                .unwrap_or(23),
        ));
    }
    all
}
pub(super) fn default_protocol(h: &Host) -> HostProtocol {
    let primary = crate::runtime::vault_runtime::domain_host_to_ui(h).protocol;
    if matches!(
        primary,
        HostProtocol::Ssh | HostProtocol::Mosh | HostProtocol::Et
    ) {
        if h.rdp_config
            .as_ref()
            .is_some_and(|d| d.enabled == Some(true) && d.default_connect == Some(true))
        {
            return HostProtocol::Rdp;
        }
        if h.vnc_config
            .as_ref()
            .is_some_and(|d| d.enabled == Some(true) && d.default_connect == Some(true))
        {
            return HostProtocol::Vnc;
        }
        if h.et_enabled == Some(true) {
            return HostProtocol::Et;
        }
        if h.mosh_enabled == Some(true) {
            return HostProtocol::Mosh;
        }
    }
    primary
}
pub(super) fn should_ask(h: &Host) -> bool {
    if options(h)
        .iter()
        .filter(|(p, _)| !matches!(p, HostProtocol::Mosh | HostProtocol::Et))
        .count()
        < 2
    {
        return false;
    }
    match h.connect_protocol_behavior.as_deref() {
        Some("ask") => true,
        Some("default") => false,
        _ => {
            main_protocol(h) == "ssh"
                && h.telnet_enabled == Some(true)
                && !default_protocol(h).is_remote_desktop()
        }
    }
}
pub(super) fn remember(h: &mut Host, p: HostProtocol) {
    if p == HostProtocol::Plugin || matches!(h.protocol, Some(Stored::Plugin(_))) {
        return;
    }
    let has_ssh = options(h).iter().any(|(p, _)| *p == HostProtocol::Ssh);
    h.connect_protocol_behavior = (options(h)
        .iter()
        .filter(|(p, _)| !matches!(p, HostProtocol::Mosh | HostProtocol::Et))
        .count()
        > 1)
    .then(|| "default".into());
    if let Some(d) = &mut h.vnc_config {
        d.default_connect = None;
    }
    if let Some(d) = &mut h.rdp_config {
        d.default_connect = None;
    }
    match p {
        HostProtocol::Rdp | HostProtocol::Vnc if has_ssh => {
            h.protocol = Some(stored(HostProtocol::Ssh));
            if p == HostProtocol::Rdp {
                let d = h.rdp_config.get_or_insert_with(Default::default);
                d.enabled = Some(true);
                d.default_connect = Some(true);
            } else {
                let d = h.vnc_config.get_or_insert_with(Default::default);
                d.enabled = Some(true);
                d.default_connect = Some(true);
            }
        }
        HostProtocol::Mosh | HostProtocol::Et | HostProtocol::Ssh => {
            if main_protocol(h) == "telnet" {
                if let Some(port) = protocol_entry(h, "ssh")
                    .and_then(|v| v["port"].as_u64())
                    .and_then(|n| u16::try_from(n).ok())
                {
                    h.port = Some(port);
                }
            }
            h.protocol = Some(stored(HostProtocol::Ssh));
            if p != HostProtocol::Ssh {
                h.mosh_enabled = Some(p == HostProtocol::Mosh);
                h.et_enabled = Some(p == HostProtocol::Et);
            }
        }
        HostProtocol::Telnet => {
            if has_ssh {
                let v = h
                    .extras
                    .entry("protocols".into())
                    .or_insert_with(|| serde_json::json!([]));
                if let Some(list) = v.as_array_mut() {
                    if let Some(entry) = list.iter_mut().find(|e| e["protocol"] == "ssh") {
                        entry["enabled"] = true.into();
                        if entry["port"].as_u64().unwrap_or(0) == 0 {
                            entry["port"] = h.port.unwrap_or(22).into();
                        }
                    } else {
                        list.push(serde_json::json!({"protocol":"ssh","enabled":true,"port":h.port.unwrap_or(22)}));
                    }
                }
            }
            h.telnet_enabled = Some(true);
            h.protocol = Some(stored(p));
        }
        _ => h.protocol = Some(stored(p)),
    }
}
pub(super) fn session_override(mut host: Host, p: HostProtocol, port: u16) -> Host {
    if p == HostProtocol::Plugin || matches!(host.protocol, Some(Stored::Plugin(_))) {
        return host;
    }
    let companion = p.is_remote_desktop()
        && main_protocol(&host) != p.as_str()
        && options(&host).iter().any(|(p, _)| *p == HostProtocol::Ssh);
    if p == HostProtocol::Rdp {
        let rdp = host.rdp_config.get_or_insert_with(Default::default);
        rdp.enabled = Some(true);
        rdp.port = Some(port);
    }
    if p == HostProtocol::Vnc {
        let vnc = host.vnc_config.get_or_insert_with(Default::default);
        vnc.enabled = Some(true);
        vnc.port = Some(port);
    }
    if companion {
        host.protocol = Some(stored(HostProtocol::Ssh));
        return host;
    }
    if !p.is_remote_desktop() {
        if let Some(rdp) = &mut host.rdp_config {
            rdp.default_connect = None;
        }
        if let Some(vnc) = &mut host.vnc_config {
            vnc.default_connect = None;
        }
    }
    host.protocol = Some(stored(
        if matches!(p, HostProtocol::Mosh | HostProtocol::Et) {
            HostProtocol::Ssh
        } else {
            p
        },
    ));
    host.port = Some(port);
    host.mosh_enabled = Some(p == HostProtocol::Mosh);
    host.et_enabled = Some(p == HostProtocol::Et);
    if p == HostProtocol::Telnet {
        host.telnet_port = Some(port);
    }
    if let Some(values) = host
        .extras
        .get_mut("protocols")
        .and_then(|v| v.as_array_mut())
    {
        let key = if matches!(p, HostProtocol::Mosh | HostProtocol::Et) {
            "ssh"
        } else {
            p.as_str()
        };
        if let Some(v) = values.iter_mut().find(|v| v["protocol"] == key) {
            v["port"] = port.into();
        }
    }
    host
}

pub(super) struct ProtocolDialog {
    pub(super) source_note: Option<String>,
    pub(super) host: Host,
    choices: Vec<(HostProtocol, Entity<InputState>)>,
    _port_subscriptions: Vec<Subscription>,
    selected: HostProtocol,
    remember: bool,
    focus: FocusHandle,
}
impl NetcattyShell {
    pub(super) fn clipboard_host_credentials(&self, id: &str) -> Result<Option<String>, String> {
        let vault = self.vault_runtime.as_ref().ok_or("Vault storage unavailable")?;
        use netcatty_domain::collation::js_whitespace;
        let host = vault.find_domain_host(id).ok_or("Host does not exist")?;
        if matches!(host.protocol, Some(Stored::Plugin(_))) {
            return Ok(None);
        }
        let groups = vault.connection_groups(host.group.as_deref().unwrap_or_default())
            .map_err(|error| error.to_string())?;
        let host = netcatty_domain::host_tree::resolve_connection_host(
            host, &groups, self.effective_default_proxy_profile_id(), &vault.payload().proxy_profiles,
        );
        let primary = main_protocol(&host);
        let telnet = primary == "telnet";
        let default_port = match primary { "telnet" => 23, "rdp" => 3389, "vnc" => 5900, _ => 22 };
        let port = if telnet { host.telnet_port.or(host.port) } else { host.port }.unwrap_or(default_port);
        let identity = host.identity_id.as_ref().filter(|id| !id.is_empty())
            .and_then(|id| vault.payload().identities.iter().find(|v| &v.id == id));
        let username = if telnet {
            host.telnet_username.as_deref().unwrap_or(&host.username).trim_matches(js_whitespace)
        } else {
            identity.map(|i| i.username.trim_matches(js_whitespace)).filter(|s| !s.is_empty())
                .unwrap_or_else(|| host.username.trim_matches(js_whitespace))
        };
        let override_password = if telnet {
            vault.host_telnet_password(&host).map_err(|e|e.to_string())?
        } else if let Some(i)=identity {
            vault.identity_password(i).map_err(|e|e.to_string())?.filter(|s|!s.is_empty())
        } else {None};
        let password = match override_password {
            Some(value) => Some(value),
            // Resolve only secrets referenced by this host, never a stale slot with the same id.
            None => vault.host_serial_password(&host).map_err(|e| e.to_string())?,
        };
        let Some(password) = netcatty_domain::credentials::sanitize_credential_value(password.as_deref()).filter(|s|!s.is_empty()) else {return Ok(None);};
        let addr = if port == default_port {host.hostname} else if host.hostname.contains(':') && !host.hostname.starts_with('[') {format!("[{}]:{port}",host.hostname)} else {format!("{}:{port}",host.hostname)};
        Ok(Some(format!("host: {addr}\nusername: {username}\npassword: {password}")))
    }

    pub(super) fn open_protocol_dialog(
        &mut self,
        host: Host,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut port_subscriptions = Vec::new();
        let choices = options(&host)
            .into_iter()
            .map(|(p, port)| {
                let input = cx.new(|cx| {
                    let mut input = InputState::new(window, cx).validate(|text, _| {
                        text.bytes().all(|b| b.is_ascii_digit())
                            && text.parse::<u16>().is_ok_and(|port| port > 0)
                    });
                    input.set_value(port.to_string(), window, cx);
                    input
                });
                // Editable fields can consume the card click and Enter before they
                // reach the overlay. Keep selection and the header in sync here.
                port_subscriptions.push(cx.subscribe_in(
                    &input,
                    window,
                    move |s, field, event: &InputEvent, w, cx| {
                        let Some(d) = s.protocol_dialog.as_mut() else {
                            return;
                        };
                        if !field.read(cx).focus_handle(cx).is_focused(w) {
                            return;
                        }
                        match event {
                            InputEvent::Focus | InputEvent::Change => {
                                d.selected = p;
                                cx.notify();
                            }
                            InputEvent::PressEnter { .. } if !field.read(cx).is_composing() => {
                                d.selected = p;
                                s.submit_protocol_choice(cx);
                            }
                            _ => {}
                        }
                    },
                ));
                (p, input)
            })
            .collect();
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.protocol_dialog = Some(ProtocolDialog {
            source_note: None,
            // Mosh and ET affect direct launches, but the picker defaults to SSH.
            selected: match default_protocol(&host) {
                HostProtocol::Mosh | HostProtocol::Et => HostProtocol::Ssh,
                protocol => protocol,
            },
            host,
            choices,
            _port_subscriptions: port_subscriptions,
            remember: false,
            focus,
        });
        cx.notify();
    }
    fn submit_protocol_choice(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.protocol_dialog.as_ref() else {
            return;
        };
        let p = d.selected;
        let Some(port) = d
            .choices
            .iter()
            .find(|(choice, _)| *choice == p)
            .and_then(|(_, input)| input.read(cx).value().trim().parse::<u16>().ok())
            .filter(|p| *p > 0)
        else {
            toast_error("Enter a port between 1 and 65535", None);
            return;
        };
        let id = d.host.id.clone();
        if d.remember {
            let Some(v) = self.vault_runtime.as_mut() else {
                return;
            };
            let Some(mut raw) = v.find_domain_host(&id).cloned() else {
                return;
            };
            remember(&mut raw, p);
            if let Err(e) = v.upsert_host(raw.clone()) {
                toast_error(e.to_string(), None);
                return;
            }
            let entry = crate::runtime::vault_runtime::domain_host_to_ui(&raw);
            if let Some(h) = self
                .groups
                .iter_mut()
                .flat_map(|g| g.hosts.iter_mut())
                .chain(&mut self.ungrouped_hosts)
                .find(|h| h.id == id)
            {
                *h = entry;
            }
        }
        let dialog = self.protocol_dialog.take().unwrap();
        let host = session_override(dialog.host, p, port);
        let tab = WorkTabItem {
            id: format!("tab-{}", uuid::Uuid::new_v4()),
            title: host.label.clone(),
            kind: WorkTabKind::from_protocol(p),
            distro: host.distro.clone(),
            host_id: Some(id.clone()),
            address: Some(netcatty_domain::host_tree::format_host_port(&host.hostname, Some(port))),
            status: SessionStatus::Connecting,
        };
        self.selected_protocol_ports
            .insert(tab.id.clone(), (p, port));
        self.transient_hosts.insert(tab.id.clone(), host);
        self.tabs.push(tab.clone());
        self.expand_group_for_host(&id);
        self.active_host_id = Some(id);
        self.set_active_tab_id(tab.id.clone());
        self.ensure_live_session_for_tab(&tab, cx);
        self.show_connected_source_note(dialog.source_note);
        self.persist_session_tabs(cx);
        cx.notify();
    }
    pub(super) fn render_protocol_dialog(
        &self,
        tokens: &NetcattyTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let d = self.protocol_dialog.as_ref()?;
        let ui = to_ui_tokens(tokens);
        let messages = crate::chrome::i18n::Messages::current(cx);
        let mut rows = div().flex().flex_col().gap(px(12.)).child(
            div()
                .text_sm()
                .child(messages.text("protocolSelect.chooseProtocol")),
        );
        for (p, input) in &d.choices {
            let p = *p;
            let active = p == d.selected;
            let selector = format!("host-protocol-{}", p.as_str());
            let colors = protocol_colors(p);
            let tint = if active {
                ui.primary_foreground
            } else {
                colors.badge_fg
            };
            let tunneled = match p {
                HostProtocol::Rdp if main_protocol(&d.host) != "rdp" => {
                    d.host
                        .rdp_config
                        .as_ref()
                        .and_then(|c| c.tunnel_via_host_ssh)
                        == Some(true)
                }
                HostProtocol::Vnc if main_protocol(&d.host) != "vnc" => {
                    d.host
                        .vnc_config
                        .as_ref()
                        .and_then(|c| c.tunnel_via_host_ssh)
                        == Some(true)
                }
                _ => false,
            };
            let subtitle = format!(
                "{} {}{}",
                p.as_str(),
                d.host.hostname,
                if tunneled { " · via SSH" } else { "" }
            );
            rows = rows.child(
                div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector)
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(16.))
                    .py(px(12.))
                    .rounded(px(12.))
                    .border_2()
                    .border_color(if active {
                        ui.primary
                    } else {
                        ui.border.alpha(0.6)
                    })
                    .bg(if active {
                        ui.primary.alpha(0.12)
                    } else {
                        ui.background.alpha(0.6)
                    })
                    .when(!active, |e| {
                        e.hover(move |h| h.border_color(ui.border).bg(ui.secondary.alpha(0.5)))
                    })
                    .when(active, |e| e.shadow_sm())
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if let Some(d) = s.protocol_dialog.as_mut() {
                            d.selected = p;
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .size(px(40.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(8.))
                            .bg(if active {
                                colors.accent
                            } else {
                                colors.badge_bg
                            })
                            .child(render_protocol_icon(p, 18., tint)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(if active {
                                ui.foreground
                            } else {
                                ui.muted_foreground
                            })
                            .child(if p == HostProtocol::Et {
                                "EternalTerminal"
                            } else {
                                p.badge_label()
                            })
                            .child(
                                div()
                                    .text_xs()
                                    .font_family(MONO_FONT_FAMILY)
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(if active {
                                        ui.foreground.alpha(0.75)
                                    } else {
                                        ui.muted_foreground
                                    })
                                    .child(subtitle),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(ui.muted_foreground)
                            .child(messages.text("protocolSelect.port")),
                    )
                    .child(
                        div()
                            .debug_selector(move || format!("host-protocol-port-{}", p.as_str()))
                            .w(px(64.))
                            .child(NcInput::new(input, &ui).size(netcatty_forms::NcInputSize::Toolbar)),
                    ),
            );
        }
        let close = cx.listener(|s, _, _, cx| {
            s.protocol_dialog = None;
            cx.notify();
        });
        let title = messages.format(
            "quickConnect.connectTitle",
            &[(
                "host",
                if d.host.label.trim().is_empty() {
                    &d.host.hostname
                } else {
                    d.host.label.trim()
                },
            )],
        );
        let port = d
            .choices
            .iter()
            .find(|(p, _)| *p == d.selected)
            .and_then(|(_, i)| i.read(cx).value().parse::<u16>().ok());
        let endpoint = netcatty_domain::host_tree::format_host_port(&d.host.hostname, port);
        Some(
            div()
                .absolute()
                .inset_0()
                .id("host-protocol-overlay")
                .track_focus(&d.focus)
                .on_key_down(cx.listener(|s, ev: &KeyDownEvent, w, cx| {
                    match ev.keystroke.key.as_str() {
                        "escape" => s.protocol_dialog = None,
                        "enter" if s.protocol_dialog.as_ref().is_some_and(|d| {
                            d.focus.is_focused(w) || d.choices.iter().any(|(_, field)| {
                                let input = field.read(cx);
                                input.focus_handle(cx).is_focused(w) && !input.is_composing()
                            })
                        }) => s.submit_protocol_choice(cx),
                        _ => return,
                    }
                    cx.stop_propagation();
                    cx.notify();
                }))
                .child(
                    NcDialog::new("host-protocol-dialog", title, &ui)
                        .width(560.)
                        .description(endpoint)
                        .hide_close_button(true)
                        .backdrop_alpha(0.)
                        .on_close(cx.listener(|s, _, _, cx| {
                            s.protocol_dialog = None;
                            cx.notify();
                        }))
                        .child(rows)
                        .child(
                            div().flex().child(
                                div()
                                    .debug_selector(|| "host-protocol-remember".into())
                                    .child(
                                        NcCheckbox::new("host-protocol-remember", d.remember, &ui)
                                            .label(messages.text("protocolSelect.rememberDefault"))
                                            .on_change({
                                                let weak = cx.entity().downgrade();
                                                move |value, _, cx| {
                                                    let _ = weak.update(cx, |s, cx| {
                                                        if let Some(d) = s.protocol_dialog.as_mut()
                                                        {
                                                            d.remember = value;
                                                        }
                                                        cx.notify();
                                                    });
                                                }
                                            }),
                                    ),
                            ),
                        )
                        .footer(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    NcButton::new("host-protocol-cancel", &ui)
                                        .variant(NcButtonVariant::Secondary)
                                        .label(messages.text("common.close"))
                                        .on_click(close),
                                )
                                .child(
                                    NcButton::new("host-protocol-connect", &ui)
                                        .label(messages.text("common.continue"))
                                        .on_click(
                                            cx.listener(|s, _, _, cx| s.submit_protocol_choice(cx)),
                                        ),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "host_protocol_tests.rs"]
mod tests;

#[cfg(all(test, feature = "ui-tests"))]
#[path = "host_menu_plugin_tests.rs"]
mod host_menu_plugin_tests;


#[cfg(all(test, feature = "ui-tests"))]
mod clipboard_tests;
