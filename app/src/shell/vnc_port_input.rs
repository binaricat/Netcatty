//! VNC accepts both a TCP port and a display number in the same text field.
use super::*;
use crate::chrome::vault::aside::{KEY_RDP_PORT, KEY_TELNET_PORT, KEY_VNC_PORT, group_protocols};
use netcatty_domain::remote_desktop::{DEFAULT_VNC_PORT, parse_vnc_port_or_display};

pub(super) fn host_port(raw: &str, inherited: Option<u16>) -> Option<u16> {
    if raw.trim().is_empty() {
        return None;
    }
    parse_vnc_port_or_display(raw).or_else(|| inherited.is_none().then_some(DEFAULT_VNC_PORT))
}

pub(super) fn group_port(raw: &str, previous: Option<u16>) -> Option<u16> {
    if raw.trim().is_empty() {
        None
    } else {
        parse_vnc_port_or_display(raw).or(previous)
    }
}

fn normalize(input: &Entity<InputState>, port: Option<u16>, window: &mut Window, cx: &mut App) {
    let text = port.map(|p| p.to_string()).unwrap_or_default();
    if input.read(cx).value().as_ref() != text.as_str() {
        input.update(cx, |i, cx| i.set_value(text, window, cx));
    }
}

impl NetcattyShell {
    pub(super) fn refresh_host_port_placeholders(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input_owner = window.window_handle().window_id();
        let group = self.host_protocol_group();
        let messages = netcatty_ui::i18n::Messages::current(cx);
        let hints = crate::chrome::vault::aside::protocol_hints::LoginHints::new(&group, messages);
        hints.apply_host(window, cx);
        let username = match self.aside_protocol {
            HostProtocol::Rdp => hints.rdp_user,
            HostProtocol::Vnc => hints.vnc_user,
            _ => hints.ssh_user,
        };
        self.aside_username_input.update(cx, |field,cx| field.set_placeholder(username,window,cx));
        self.aside_domain_input.update(cx, |field,cx| field.set_placeholder(hints.domain,window,cx));
        if let Some(input) = UiInputRegistry::input(input_owner, KEY_TELNET_PORT, cx) {
            let hint = group.telnet_port
                .or_else(|| (self.aside_protocol == HostProtocol::Telnet).then_some(group.port).flatten())
                .unwrap_or(23).to_string();
            input.update(cx, |i, cx| i.set_placeholder(hint, window, cx));
        }
        let rdp_port = group.rdp_config.and_then(|r| r.port);
        if let Some(input) = UiInputRegistry::input(input_owner, KEY_RDP_PORT, cx) {
            let hint = rdp_port.unwrap_or(3389).to_string();
            input.update(cx, |i, cx| i.set_placeholder(hint, window, cx));
        }
        let parent = group.vnc_config.and_then(|v| v.port);
        let hint = parent.map(|p| p.to_string()).unwrap_or_else(|| {
            netcatty_ui::i18n::Messages::current(cx)
                .text("hostDetails.vnc.displayPlaceholder")
                .to_owned()
        });
        if let Some(input) = UiInputRegistry::input(input_owner, KEY_VNC_PORT, cx) {
            input.update(cx, |i, cx| i.set_placeholder(hint.clone(), window, cx));
        }
        let primary_hint = if self.aside_protocol == HostProtocol::Vnc {
            hint
        } else {
            let inherited = match self.aside_protocol {
                HostProtocol::Rdp => rdp_port,
                HostProtocol::Ssh | HostProtocol::Et | HostProtocol::Mosh => group.port,
                _ => None,
            };
            inherited.unwrap_or_else(|| self.aside_protocol.default_port()).to_string()
        };
        self.aside_port_input
            .update(cx, |i, cx| i.set_placeholder(primary_hint, window, cx));
    }

    pub(super) fn watch_host_vnc_ports(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Subscription> {
        let input_owner = window.window_handle().window_id();
        let mut subscriptions = Vec::new();
        for (primary, input) in [
            (true, Some(self.aside_port_input.clone())),
            (false, UiInputRegistry::input(input_owner, KEY_VNC_PORT, cx)),
        ] {
            let Some(input) = input else { continue };
            subscriptions.push(cx.subscribe_in(
                &input,
                window,
                move |shell, input, event, w, cx| {
                    if !matches!(event, InputEvent::Change | InputEvent::Blur) {
                        return;
                    }
                    // The primary field is reused by SSH and the other protocols. A parked
                    // work-page editor also retains its own input entities.
                    let active = if primary {
                        shell.aside_protocol == HostProtocol::Vnc
                            && input == &shell.aside_port_input
                    } else {
                        UiInputRegistry::input(w.window_handle().window_id(), KEY_VNC_PORT, cx).as_ref() == Some(input)
                    };
                    if !active {
                        return;
                    }
                    let raw = input.read(cx).value();
                    let previous = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx).desktop.vnc.port;
                    let port = if matches!(event, InputEvent::Blur) {
                        let inherited = shell.host_protocol_group().vnc_config.and_then(|v| v.port);
                        let resolved = host_port(&raw, inherited);
                        normalize(input, resolved, w, cx);
                        resolved
                    } else if input.focus_handle(cx).is_focused(w) {
                        group_port(&raw, previous)
                    } else {
                        return;
                    };
                    if previous != port {
                        HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| s.desktop.vnc.port = port);
                    }
                },
            ));
        }
        subscriptions
    }

    pub(super) fn watch_group_vnc_port(&self, window: &mut Window, cx: &mut Context<Self>) {
        let input_owner = window.window_handle().window_id();
        let Some(input) = UiInputRegistry::input(input_owner, group_protocols::VNC_PORT, cx) else {
            return;
        };
        // Opening another group drops this field and its observer.
        cx.subscribe_in(&input, window, |_, input, event, w, cx| {
            if !matches!(event, InputEvent::Change | InputEvent::Blur)
                || UiInputRegistry::input(w.window_handle().window_id(), group_protocols::VNC_PORT, cx).as_ref() != Some(input)
            {
                return;
            }
            let previous = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx)
                .group_protocols
                .vnc_port;
            let port = group_port(&input.read(cx).value(), previous);
            if previous != port {
                HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| s.group_protocols.vnc_port = port);
            }
            if matches!(event, InputEvent::Blur) {
                normalize(input, port, w, cx);
            }
        })
        .detach();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::*;
    use crate::shell::ui_test_support::{click, scroll_click, window};
    use gpui_kit::test::TestWindowExt;
    use netcatty_domain::models::{GroupConfig, Host, VncConfig};

    fn frame(ui: &mut VisualTestContext) {
        ui.update(|w, cx| w.render_frame(cx));
        ui.run_until_parked();
    }

    fn replace(ui: &mut VisualTestContext, id: &'static str, text: &str) {
        scroll_click(ui, id);
        ui.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        });
        if text.is_empty() {
            ui.simulate_keystrokes("backspace");
        } else {
            ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned())));
            ui.simulate_keystrokes(if cfg!(target_os = "macos") {
                "cmd-v"
            } else {
                "ctrl-v"
            });
        }
        frame(ui);
    }

    #[::core::prelude::v1::test]
    fn vnc_host_and_companion_blur_and_save_resolve_display_or_inherit() {
        let root = tempfile::tempdir().unwrap();
        let (mut app, shell, mut ui) = window(root.path());
        ui.update(|w, _| w.activate_window());
        for companion in [false, true] {
            for inherited in [None, Some(5917)] {
                ui.update(|w, cx| {
                    shell.update(cx, |s, cx| {
                        let vault = s.vault_runtime.as_mut().unwrap();
                        let mut payload = vault.payload().clone();
                        payload.custom_groups = vec!["Lab".into()];
                        payload.group_configs = vec![GroupConfig {
                            path: "Lab".into(),
                            vnc_config: inherited.map(|p| VncConfig {
                                port: Some(p),
                                ..Default::default()
                            }),
                            ..Default::default()
                        }];
                        let protocol = if companion { "ssh" } else { "vnc" };
                        let host = Host {
                            id: "target".into(),
                            label: "Target".into(),
                            hostname: "localhost".into(),
                            group: Some("Lab".into()),
                            protocol: Some(serde_json::from_value(protocol.into()).unwrap()),
                            port: Some(if companion { 2208 } else { 5907 }),
                            vnc_config: Some(VncConfig {
                                enabled: companion.then_some(true),
                                port: Some(5907),
                                ..Default::default()
                            }),
                            ..Default::default()
                        };
                        payload.hosts = vec![host];
                        vault.replace_payload(payload).unwrap();
                        s.refresh_named_rows();
                        s.open_edit_host_aside("target", w, cx);
                    })
                });
                ui.update(|w, cx| w.render_frame(cx));
                if companion {
                    click(&mut ui, "host-aside-protocol-bar-vnc");
                }
                replace(&mut ui, "host-port-input", ":12");
                ui.update(|w, cx| {
                    shell
                        .read(cx)
                        .aside_hostname_input
                        .clone()
                        .update(cx, |i, cx| i.focus(w, cx))
                });
                frame(&mut ui);
                ui.update(|window, cx| {
                    let field = if companion {
                        UiInputRegistry::input(window.window_handle().window_id(), KEY_VNC_PORT, cx).unwrap()
                    } else {
                        shell.read(cx).aside_port_input.clone()
                    };
                    assert_eq!(field.read(cx).value().as_ref(), "5912");
                });
                replace(&mut ui, "host-port-input", "");
                ui.update(|w, cx| {
                    shell.read(cx).aside_hostname_input.clone()
                        .update(cx, |i, cx| i.focus(w, cx))
                });
                frame(&mut ui);
                ui.read(|cx| {
                    let s = shell.read(cx);
                    let field = if companion {
                        UiInputRegistry::input(s.input_owner, KEY_VNC_PORT, cx).unwrap()
                    } else {
                        s.aside_port_input.clone()
                    };
                    assert!(field.read(cx).value().is_empty());
                    let expected = (!companion && inherited.is_none()).then_some(5900);
                    let draft = s.host_form_value(cx).unwrap();
                    assert_eq!(draft.vnc_config.unwrap().port, expected);
                    assert_eq!(draft.port, if companion { Some(2208) } else { expected });
                });
                replace(&mut ui, "host-port-input", ":100");
                let expected = inherited.is_none().then_some(5900);
                // The header save can run while the input is still focused.
                ui.read(|cx| {
                    let draft = shell.read(cx).host_form_value(cx).unwrap();
                    assert_eq!(draft.vnc_config.unwrap().port, expected);
                    assert_eq!(draft.port, if companion { Some(2208) } else { expected });
                });
                click(&mut ui, "host-aside-save-check");
                ui.read(|cx| {
                    let vault = shell
                        .read(cx)
                        .vault_runtime
                        .as_ref()
                        .unwrap()
                        .reopen()
                        .unwrap();
                    let saved = vault.find_domain_host("target").unwrap();
                    // sanitize_host drops an empty standalone override, never an enabled companion.
                    let config = saved.vnc_config.as_ref();
                    if companion {
                        assert_eq!(config.unwrap().enabled, Some(true));
                    }
                    assert_eq!(config.and_then(|c| c.port), expected);
                    assert_eq!(saved.port, if companion { Some(2208) } else { expected });
                    let effective = netcatty_domain::host_tree::resolve_effective_host(
                        saved, &vault.payload().group_configs, None,
                    );
                    use netcatty_domain::remote_desktop::{RemoteDesktopProtocol, resolve_remote_desktop_connection_spec};
                    let spec = resolve_remote_desktop_connection_spec(
                        &effective.host, RemoteDesktopProtocol::Vnc, &[],
                    );
                    assert_eq!(spec.is_companion, companion);
                    assert_eq!(spec.port, inherited.unwrap_or(5900));
                });
            }
        }
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn vnc_group_blur_restores_last_valid_port_and_empty_removes_override() {
        let root = tempfile::tempdir().unwrap();
        let (mut app, shell, mut ui) = window(root.path());
        ui.update(|w, _| w.activate_window());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let vault = s.vault_runtime.as_mut().unwrap();
                let mut payload = vault.payload().clone();
                payload.custom_groups = vec!["Lab".into(), "Lab/Child".into()];
                payload.group_configs = [("Lab", 5917), ("Lab/Child", 5907)]
                    .into_iter()
                    .map(|(path, port)| GroupConfig {
                        path: path.into(),
                        vnc_config: Some(VncConfig {
                            enabled: Some(true),
                            port: Some(port),
                            ..Default::default()
                        }),
                        ..Default::default()
                    })
                    .collect();
                vault.replace_payload(payload).unwrap();
                s.refresh_named_rows();
                s.open_group_form("Lab/Child", w, cx);
            })
        });
        ui.update(|w, cx| w.render_frame(cx));
        replace(&mut ui, "group-vnc-port-input", ":2");
        replace(&mut ui, "group-vnc-port-input", "bad");
        let blur = |ui: &mut VisualTestContext| {
            ui.update(|w, cx| {
                let name = UiInputRegistry::input(w.window_handle().window_id(), crate::chrome::vault::aside::KEY_GROUP_NAME, cx)
                    .unwrap();
                name.update(cx, |i, cx| i.focus(w, cx));
            });
            frame(ui);
        };
        blur(&mut ui);
        assert_eq!(
            ui.update(|window, cx| UiInputRegistry::value(window.window_handle().window_id(), group_protocols::VNC_PORT, cx)),
            "5902"
        );
        replace(&mut ui, "group-vnc-port-input", "invalid");
        click(&mut ui, "group-details-save-btn");
        let port = |ui: &mut VisualTestContext| {
            ui.read(|cx| {
                let vault = shell
                    .read(cx)
                    .vault_runtime
                    .as_ref()
                    .unwrap()
                    .reopen()
                    .unwrap();
                vault
                    .payload()
                    .group_configs
                    .iter()
                    .find(|g| g.path == "Lab/Child")
                    .unwrap()
                    .vnc_config
                    .as_ref()
                    .unwrap()
                    .port
            })
        };
        assert_eq!(port(&mut ui), Some(5902));
        ui.update(|w, cx| shell.update(cx, |s, cx| s.open_group_form("Lab/Child", w, cx)));
        replace(&mut ui, "group-vnc-port-input", "");
        blur(&mut ui);
        assert_eq!(
            ui.update(|window, cx| UiInputRegistry::value(window.window_handle().window_id(), group_protocols::VNC_PORT, cx)),
            ""
        );
        click(&mut ui, "group-details-save-btn");
        assert_eq!(port(&mut ui), None);
        app.quit();
    }
}
