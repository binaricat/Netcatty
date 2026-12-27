use super::*;

impl NetcattyShell {
    pub(in crate::shell) fn open_quick_wizard(
        &mut self,
        target: Option<&QuickConnectTarget>,
        warnings: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.quick_connect.reset_for_target(target, warnings);
        self.prepare_quick_identity_picker(window, cx);
        self.update_quick_input_hints(window, cx);
        self.quick_connect_endpoint_input.update(cx, |s, cx| {
            s.set_value(
                target.map(|t| t.hostname.as_str()).unwrap_or(""),
                window,
                cx,
            );
            s.focus(window, cx);
        });
        self.quick_connect_username_input.update(cx, |s, cx| {
            s.set_value(
                target.and_then(|t| t.username.as_deref()).unwrap_or(""),
                window,
                cx,
            )
        });
        self.quick_connect_password_input.update(cx, |s, cx| {
            s.set_masked(true, window, cx);
            s.set_value("", window, cx);
        });
        self.quick_connect_domain_input.update(cx, |s, cx| {
            s.set_value(
                target.and_then(|t| t.domain.as_deref()).unwrap_or(""),
                window,
                cx,
            )
        });
        for ((proto, _, _, default_port), input) in QUICK_CONNECT_PROTOCOLS
            .iter()
            .zip(&self.quick_connect_ports)
        {
            let port = if *proto == self.quick_connect.protocol {
                self.quick_connect.port
            } else {
                *default_port
            };
            input.update(cx, |s, cx| s.set_value(port.to_string(), window, cx));
        }
    }

    pub(in crate::shell) fn select_quick_protocol(
        &mut self,
        protocol: HostProtocol,
        editing_port: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.quick_connect.protocol == protocol {
            return;
        }
        let (keys, ids) = self.quick_options();
        let previous = self.quick_connect.protocol;
        let had_identity = self.quick_connect.selected_identity_id.is_some();
        self.quick_connect.select_protocol(protocol, &keys, &ids);
        self.update_quick_input_hints(window, cx);
        self.restore_quick_identity_label(window, cx);
        if had_identity && self.quick_connect.selected_identity_id.is_none() {
            self.restore_quick_target_login(window, cx);
            self.quick_connect_password_input
                .update(cx, |s, cx| s.set_value("", window, cx));
        }
        for ((p, _, _, default), input) in QUICK_CONNECT_PROTOCOLS
            .iter()
            .zip(&self.quick_connect_ports)
        {
            if *p == previous {
                input.update(cx, |s, cx| s.set_value(default.to_string(), window, cx));
            }
            if *p == protocol && !editing_port {
                input.update(cx, |s, cx| {
                    s.set_value(self.quick_connect.port.to_string(), window, cx)
                });
            }
        }
    }

    pub(super) fn restore_quick_target_login(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.quick_connect_username_input.update(cx, |s, cx| {
            s.set_value(self.quick_connect.target_username.clone(), window, cx)
        });
        self.quick_connect_domain_input.update(cx, |s, cx| {
            s.set_value(self.quick_connect.target_domain.clone(), window, cx)
        });
    }

    fn update_quick_input_hints(&self, window: &mut Window, cx: &mut Context<Self>) {
        let messages = crate::chrome::i18n::Messages::current(cx);
        let username = match self.quick_connect.protocol {
            HostProtocol::Rdp => "hostDetails.rdp.usernamePlaceholder",
            HostProtocol::Vnc => "hostDetails.vnc.usernamePlaceholder",
            _ => "terminal.auth.username.placeholder",
        };
        for (field, key) in [
            (&self.quick_connect_username_input, username),
            (
                &self.quick_connect_password_input,
                "terminal.auth.password.placeholder",
            ),
            (
                &self.quick_connect_domain_input,
                "quickConnect.rdp.domainPlaceholder",
            ),
        ] {
            field.update(cx, |input, cx| {
                input.set_placeholder(messages.text(key), window, cx)
            });
        }
    }

    // QuickConnectWizard.handleConnect and buildQuickConnectHost keep parsed
    // desktop login defaults when their optional overrides are empty.
    pub(super) fn quick_login_fields(
        &self,
        mut username: String,
        mut domain: String,
    ) -> (String, String) {
        let state = &self.quick_connect;
        if matches!(state.protocol, HostProtocol::Rdp | HostProtocol::Vnc) && username.is_empty() {
            username = state.target_username.trim().to_owned();
        }
        if state.protocol == HostProtocol::Rdp && domain.is_empty() {
            domain = state.target_domain.trim().to_owned();
        }
        (username, domain)
    }
}
