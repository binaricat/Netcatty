use super::*;

impl NetcattyShell {
    pub(in crate::shell) fn hydrate_host_form(
        &mut self,
        host: Option<&Host>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input_owner = window.window_handle().window_id();
        let empty = Host::default();
        let h = host.unwrap_or(&empty);
        UiInputRegistry::remove_prefix(input_owner, crate::chrome::vault::aside::authenticator::INPUT_PREFIX, cx);
        self.plugin_host_draft = self.watch_host_providers(h, window, cx);
        // A plugin host renders only its plugin form. Prepare the hidden built-in
        // fields for the explicit "Use SSH" action, never for launching a session.
        if self.aside_protocol == HostProtocol::Plugin {
            self.aside_protocol = HostProtocol::Ssh;
            self.aside_port_input.update(cx, |input, cx| input.set_value("22", window, cx));
        }
        self.aside_icon_picker = HostIconPickerState::from_host(h);
        let detected_distro = netcatty_domain::host_tree::normalize_distro_id(h.distro.as_deref());
        self.aside_distro = h.manual_distro.as_deref().filter(|brand| !brand.is_empty())
            .or_else(|| (!detected_distro.is_empty()).then_some(detected_distro))
            .or_else(|| host.map(|host| host.os.as_str()).filter(|os| !os.is_empty()))
            .unwrap_or(if self.aside_protocol == HostProtocol::Rdp { "windows" } else { "linux" })
            .to_owned();
        let font_size = self.appearance.read(cx).terminal_font_size;
        let proxy = h.proxy_config.as_ref();
        let rdp = h.rdp_config.as_ref();
        let vnc = h.vnc_config.as_ref();
        let protocols = super::super::host_protocol::options(h);
        let stored_primary = self.aside_protocol;
        let has_saved_ssh = host.is_some() && protocols.iter().any(|(protocol, _)| *protocol == HostProtocol::Ssh);
        let legacy_telnet_primary = has_saved_ssh && stored_primary == HostProtocol::Telnet;
        let legacy_primary_desktop = (has_saved_ssh && stored_primary.is_remote_desktop()).then_some(stored_primary);
        if legacy_telnet_primary || legacy_primary_desktop.is_some() {
            // The saved default can have a separate SSH login and port.
            self.aside_protocol = HostProtocol::Ssh;
            let ssh_port = super::super::host_protocol::ssh_dial_port(h).to_string();
            self.aside_port_input.update(cx, |input, cx| input.set_value(ssh_port, window, cx));
        }
        let initial_tab = host.map(|host| match super::super::host_protocol::default_protocol(host) {
            HostProtocol::Et | HostProtocol::Mosh | HostProtocol::Plugin => HostProtocol::Ssh,
            other => other,
        });
        let messages = crate::chrome::i18n::Messages::current(cx);
        for (input,key) in [
            (&self.aside_label_input, "hostDetails.label.placeholder"),
            (&self.aside_hostname_input, "hostDetails.hostname.placeholder"),
            (&self.aside_password_input, "hostDetails.password.placeholder"),
            (&self.aside_domain_input, "hostDetails.rdp.domainPlaceholder"),
        ] {
            input.update(cx, |s,cx| s.set_placeholder(messages.text(key), window, cx));
        }
        for (key, placeholder) in [(KEY_HOST_KEY_SEARCH, "hostDetails.keys.search"),
            (KEY_HOST_CERT_SEARCH, "hostDetails.certs.search")] {
            UiInputRegistry::ensure(key, "", messages.text(placeholder), window, cx);
            UiInputRegistry::set_value(key, "", window, cx);
        }
        let group_defaults = self.host_protocol_group();
        let inherited_rdp_port = group_defaults.rdp_config.as_ref().and_then(|r| r.port);
        let local_rdp_port = (legacy_primary_desktop == Some(HostProtocol::Rdp))
            .then_some(h.port).flatten().or_else(|| rdp.and_then(|r| r.port));
        // The list shows fallback ports for display. Editing and copying need
        // the original optional value so a blank can keep following the group.
        let inherited_vnc_port = group_defaults.vnc_config.as_ref().and_then(|v| v.port);
        let local_vnc_port = (legacy_primary_desktop == Some(HostProtocol::Vnc))
            .then_some(h.port).flatten().or_else(|| vnc.and_then(|v| v.port));
        let set_primary_port = |port: Option<u16>, window: &mut Window, cx: &mut Context<Self>| {
            self.aside_port_input.update(cx, |i, cx| {
                let text = if h.port == Some(0) {
                    h.extras.get("gpuiInvalidPort").and_then(|value| {
                        value.as_i64().map(|n| n.to_string()).or_else(|| {
                            value.as_str()?.parse::<i64>().ok().map(|n| n.to_string())
                        })
                    })
                } else {
                    port.filter(|p| *p != 0).map(|p| p.to_string())
                };
                i.set_value(text.unwrap_or_default(), window, cx);
            });
        };
        match stored_primary {
            HostProtocol::Ssh | HostProtocol::Et | HostProtocol::Mosh if host.is_some() => {
                let port = super::super::host_protocol::protocol_port(h, "ssh").or(h.port);
                set_primary_port(port, window, cx);
            }
            HostProtocol::Rdp if host.is_some() && !has_saved_ssh => {
                set_primary_port(h.port.or(local_rdp_port), window, cx);
            }
            HostProtocol::Vnc if !has_saved_ssh => {
                let port = h.port.or(local_vnc_port)
                    .or_else(|| inherited_vnc_port.is_none().then_some(5900));
                set_primary_port(port, window, cx);
            }
            _ => {}
        }
        let mut text = BTreeMap::from([
            (KEY_RDP_PASSWORD, String::new()),
            (KEY_VNC_PASSWORD, String::new()),
            (
                KEY_RDP_PORT,
                local_rdp_port.or_else(|| inherited_rdp_port.is_none().then_some(3389))
                    .filter(|p| *p != 0).map(|p| p.to_string()).unwrap_or_default(),
            ),
            (
                KEY_RDP_USER,
                rdp.and_then(|v| v.username.clone()).unwrap_or_default(),
            ),
            (
                KEY_RDP_DOMAIN,
                rdp.and_then(|v| v.domain.clone()).unwrap_or_default(),
            ),
            (
                KEY_RDP_IDENTITY,
                rdp.and_then(|v| v.identity_id.clone()).unwrap_or_default(),
            ),
            (
                KEY_RDP_TARGET,
                rdp.and_then(|v| v.tunnel_target_host.clone())
                    .unwrap_or_default(),
            ),
            (
                KEY_VNC_PORT,
                local_vnc_port.or_else(|| inherited_vnc_port.is_none().then_some(5900))
                    .map(|p| p.to_string()).unwrap_or_default(),
            ),
            (
                KEY_VNC_USER,
                vnc.and_then(|v| v.username.clone()).unwrap_or_default(),
            ),
            (
                KEY_VNC_IDENTITY,
                vnc.and_then(|v| v.identity_id.clone()).unwrap_or_default(),
            ),
            (
                KEY_VNC_TARGET,
                vnc.and_then(|v| v.tunnel_target_host.clone())
                    .unwrap_or_default(),
            ),
            (
                KEY_TELNET_PORT,
                super::super::host_protocol::protocol_port(h, "telnet")
                    .or(h.telnet_port)
                    .or_else(|| (stored_primary == HostProtocol::Telnet).then_some(h.port).flatten())
                    .filter(|p| *p != 0).map(|p| p.to_string()).unwrap_or_default(),
            ),
            (
                KEY_TELNET_USER,
                h.telnet_username.clone().unwrap_or_default(),
            ),
            (
                KEY_TELNET_IDENTITY,
                h.telnet_identity_id.clone().unwrap_or_default(),
            ),
            (
                KEY_TELNET_PASSWORD,
                h.telnet_password.clone().unwrap_or_default(),
            ),
            (KEY_HOST_NOTES, h.notes.clone().unwrap_or_default()),
            (
                KEY_HOST_FONT_FAMILY,
                h.font_family.clone().unwrap_or_default(),
            ),
            (
                KEY_HOST_MOSH_SERVER,
                h.mosh_server_path.clone().unwrap_or_default(),
            ),
            (
                KEY_HOST_MOSH_PORTS,
                h.mosh_ports.clone().unwrap_or_default(),
            ),
            (KEY_HOST_ET_PORT, h.et_port.unwrap_or(2022).to_string()),
            (
                KEY_HOST_AGENT_SOCK,
                h.identity_agent.clone().unwrap_or_default(),
            ),
            (
                KEY_HOST_X11_DISPLAY,
                h.x11_display.clone().unwrap_or_default(),
            ),
            (
                KEY_HOST_KEEPALIVE_SEC,
                h.keepalive_interval.unwrap_or(0).to_string(),
            ),
            (
                KEY_HOST_KEEPALIVE_COUNT,
                h.keepalive_count_max.unwrap_or(3).to_string(),
            ),
            (
                KEY_HOST_CONNECT_TIMEOUT,
                h.ssh_tcp_connect_timeout_seconds.unwrap_or(20).to_string(),
            ),
            (
                KEY_HOST_AUTH_TIMEOUT,
                h.ssh_auth_ready_timeout_seconds.unwrap_or(120).to_string(),
            ),
            (
                KEY_HOST_STARTUP_CMD,
                h.startup_command.clone().unwrap_or_default(),
            ),
            (
                KEY_HOST_TOTP_SECRET,
                h.totp.as_ref().map(|t| t.uri.clone()).unwrap_or_default(),
            ),
            (
                KEY_SUB_PROXY_HOST,
                proxy.map(|p| p.host.clone()).unwrap_or_default(),
            ),
            (
                KEY_SUB_PROXY_PORT,
                proxy.filter(|p| p.port != 0).map(|p| p.port.to_string()).unwrap_or_default(),
            ),
            (
                KEY_SUB_PROXY_USER,
                proxy.and_then(|p| p.username.clone()).unwrap_or_default(),
            ),
            (
                KEY_SUB_PROXY_PASS,
                proxy.and_then(|p| p.password.clone()).unwrap_or_default(),
            ),
            (
                KEY_SUB_PROXY_CMD,
                proxy.and_then(|p| p.command.clone()).unwrap_or_default(),
            ),
        ]);
        for (&key, value) in &mut text {
            match key {
                KEY_HOST_KEEPALIVE_SEC | KEY_HOST_KEEPALIVE_COUNT | KEY_HOST_CONNECT_TIMEOUT | KEY_HOST_AUTH_TIMEOUT => {
                    let bounds = match key {
                        KEY_HOST_KEEPALIVE_SEC => 0..=3600,
                        KEY_HOST_KEEPALIVE_COUNT => 1..=100,
                        _ => 1..=3600,
                    };
                    UiInputRegistry::ensure_bounded_integer(key, value, bounds, window, cx);
                }
                KEY_HOST_STARTUP_CMD | KEY_HOST_NOTES => {
                    let placeholder = if key == KEY_HOST_NOTES { messages.text("hostDetails.notes.placeholder") } else { "" };
                    UiInputRegistry::ensure_textarea(key, value, placeholder, window, cx);
                }
                KEY_TELNET_PASSWORD => {
                    let placeholder = messages.text("hostDetails.telnet.password");
                    let input = UiInputRegistry::ensure_masked(key, value, placeholder, window, cx);
                    input.update(cx, |s,cx| s.set_placeholder(placeholder, window, cx));
                }
                KEY_HOST_TOTP_SECRET | KEY_SUB_PROXY_PASS
                | KEY_RDP_PASSWORD | KEY_VNC_PASSWORD => {
                    let hint = match key {
                        KEY_SUB_PROXY_PASS => messages.text("hostDetails.proxyPanel.passwordPlaceholder"),
                        KEY_RDP_PASSWORD | KEY_VNC_PASSWORD => messages.text("hostDetails.password.placeholder"),
                        _ => "",
                    };
                    UiInputRegistry::ensure_masked(key, value, hint, window, cx);
                }
                _ => {
                    let hint = match key {
                        KEY_TELNET_USER => messages.text("hostDetails.telnet.username"),
                        KEY_SUB_PROXY_USER => messages.text("hostDetails.proxyPanel.usernamePlaceholder"),
                        KEY_SUB_PROXY_HOST => messages.text("hostDetails.proxyPanel.hostPlaceholder"),
                        KEY_SUB_PROXY_CMD => messages.text("hostDetails.proxyPanel.commandPlaceholder"),
                        KEY_SUB_PROXY_PORT => "8080",
                        KEY_HOST_FONT_FAMILY => messages.text("vault.groups.details.fontFamily"),
                        KEY_HOST_X11_DISPLAY => messages.text("settings.terminal.connection.x11Display.placeholder"),
                        KEY_HOST_AGENT_SOCK => "$SSH_AUTH_SOCK",
                        KEY_HOST_ET_PORT => "2022",
                        KEY_HOST_MOSH_PORTS => "60000:61000",
                        KEY_HOST_MOSH_SERVER => "mosh-server",
                        _ => "",
                    };
                    UiInputRegistry::ensure(key, value, hint, window, cx);
                }
            }
        }
        let known_hosts = self.vault_runtime.as_ref().into_iter()
            .flat_map(|vault| &vault.payload().hosts)
            .map(|host| JumpHostChoice::new(host, Some(&h.id)))
            .collect();
        let profiles = self
            .vault_runtime
            .as_ref()
            .map(|v| {
                v.payload()
                    .proxy_profiles
                    .iter()
                    .map(|p| (p.id.clone(), p.label.clone()))
                    .collect()
            })
            .unwrap_or_default();
        HostAsideInteractiveState::update(input_owner, cx, |s| {
            s.edited_queue = None;
            s.notes_visible = h.notes.as_deref().is_some_and(|v| !crate::chrome::vault::notes::trim_note_field(v).is_empty());
            s.notes_preview = false;
            s.charset = h.charset.clone();
            s.keepalive_override = h.keepalive_override;
            s.totp_editor = None;
            s.totp_prompt_pattern = h.totp.as_ref().and_then(|config| config.prompt_pattern.clone()).unwrap_or_default();
            s.totp_auto_submit = h.totp.as_ref().and_then(|config| config.auto_submit).unwrap_or(true);
            s.ssh_login_identities=self.vault_runtime.as_ref().map(|v|crate::chrome::vault::aside::login_identity::choices(v.payload())).unwrap_or_default();
            s.proxy_profiles = profiles;
            s.proxy_profile_id = h.proxy_profile_id.clone();
            s.proxy_identity_id = proxy.and_then(|p|p.identity_id.clone());
            s.host_choices = known_hosts;
            s.selected_identity_id = h.identity_id.clone();
            s.login_method = match netcatty_domain::ssh_auth::visible_method(h) {
                HostAuthMethod::Key => "SSH Key",
                HostAuthMethod::Certificate => "Certificate",
                HostAuthMethod::Password => "Password",
                _ => "Automatic",
            };
            s.save_password = h.save_password.unwrap_or(true);
            s.prefer_interactive_auth = h.requires_mfa.unwrap_or(false);
            s.credential_picker.selected_key_id = h.identity_file_id.clone();
            s.credential_picker.selected_key_label = h
                .identity_file_id
                .as_ref()
                .and_then(|id| {
                    s.known_keys
                        .iter()
                        .chain(s.known_certs.iter())
                        .find(|item| &item.id == id)
                })
                .map(|key| key.label.clone());
            s.credential_picker.local_key_file_paths =
                h.identity_file_paths.clone().unwrap_or_default();
            s.jump_overridden = h.host_chain.is_some();
            s.jump_hops = h
                .host_chain
                .as_ref()
                .map(|c| c.host_ids.clone())
                .unwrap_or_default();
            s.env_vars.clone_from(&h.environment_variables);
            s.show_line_timestamps = h.show_line_timestamps;
            s.sftp_file_protocol = h.sftp_file_protocol;
            s.sftp_sudo = h.sftp_sudo;
            s.sftp_encoding = h.sftp_encoding;
            s.external_editor_shell_integration = h.external_editor_shell_integration;
            s.ssh_input_compatibility = host.is_some_and(|saved| saved.ssh_input_compatibility.unwrap_or(true));
            s.proxy_kind = match proxy.map(|p| &p.kind) {
                Some(ProxyType::Http) => "HTTP",
                Some(ProxyType::Socks5) => "SOCKS5",
                Some(ProxyType::Command) => "ProxyCommand",
                None if h.proxy_profile_id.is_some() => "Profile",
                None if h.direct_proxy == Some(true) => "None",
                None => "Inherit",
            };
            s.rdp_share_login = rdp.and_then(|v| v.use_host_credentials).unwrap_or(false);
            s.rdp_tunnel = rdp.and_then(|v| v.tunnel_via_host_ssh).unwrap_or(true);
            s.vnc_share_login = vnc.and_then(|v| v.use_host_credentials).unwrap_or(false);
            s.vnc_tunnel = vnc.and_then(|v| v.tunnel_via_host_ssh).unwrap_or(true);
            s.legacy_primary_desktop = legacy_primary_desktop;
            s.companion_rdp = legacy_primary_desktop == Some(HostProtocol::Rdp) || h
                .rdp_config
                .as_ref()
                .is_some_and(|r| r.enabled == Some(true));
            s.companion_vnc = legacy_primary_desktop == Some(HostProtocol::Vnc) || h
                .vnc_config
                .as_ref()
                .is_some_and(|r| r.enabled == Some(true));
            s.active_protocol_tab = initial_tab;
            s.default_protocol_before_ask = initial_tab;
            s.connect_behavior_explicit = h.connect_protocol_behavior.is_some();
            let enabled = &protocols;
            s.has_ssh_protocol = if host.is_some() {
                enabled.iter().any(|(p, _)| *p == HostProtocol::Ssh)
            } else {
                matches!(
                    self.aside_protocol,
                    HostProtocol::Ssh | HostProtocol::Mosh | HostProtocol::Et
                )
            };
            s.companion_telnet = enabled.iter().any(|(p, _)| *p == HostProtocol::Telnet);
            s.default_connect_action = if host.is_none() {
                self.aside_protocol.badge_label()
            } else if super::super::host_protocol::should_ask(h) {
                "Ask every time"
            } else {
                initial_tab.unwrap_or(HostProtocol::Ssh).badge_label()
            };
            s.mosh_enabled = h.mosh_enabled;
            s.et_enabled = h.et_enabled;
            s.use_system_ssh_agent = match s.login_method {
                "Automatic" => h.use_ssh_agent != Some(false),
                "SSH Key" => h.use_ssh_agent == Some(true),
                _ => false,
            };
            s.only_use_configured_keys = h.identities_only.unwrap_or(false);
            s.forward_ssh_agent = h.agent_forwarding.unwrap_or(false);
            s.x11_forwarding = h.x11_forwarding;
            s.companion_telnet_theme = super::super::host_protocol::protocol_entry(h, "telnet")
                .and_then(|protocol| protocol["theme"].as_str()).map(str::to_owned);
            s.terminal_theme = netcatty_domain::appearance::has_host_theme_override(host)
                .then(|| h.theme.clone())
                .flatten();
            s.ssh_algorithms.value.clone_from(&h.algorithms);
            s.ssh_algorithms.legacy = h.legacy_algorithms;
            s.ssh_algorithms.skip_ecdsa = h.skip_ecdsa_host_key;
            s.font_size_overridden = netcatty_domain::appearance::has_host_font_size_override(host);
            s.font_size =
                netcatty_domain::appearance::resolve_host_terminal_font_size(host, font_size) as u8;
            s.multiline_run_mode = h.startup_command_run_mode;
            s.network_device = h.device_type.as_deref().map(|d| d == "network");
            s.os_selection = crate::chrome::vault::aside::host_device::selection(h);
            s.detected_distro.clone_from(&h.distro);
            s.os_open = false;
            s.backspace_mode.clone_from(&h.backspace_behavior);
            s.desktop = desktop_settings::DesktopSettings {
                rdp: rdp.cloned().unwrap_or_default(),
                vnc: vnc.cloned().unwrap_or_default(),
                advanced: [rdp, group_defaults.rdp_config.as_ref()].into_iter().flatten()
                    .any(|r| [&r.load_balance_info,&r.alternate_shell,&r.shell_working_dir].into_iter().any(|v| v.as_ref().is_some_and(|s| !s.is_empty()))),
                dimension_edited: [false; 2],
            };
        });
        desktop_settings::DesktopSettings::load_inputs(&rdp.cloned().unwrap_or_default(), window, cx);
        UiInputRegistry::on_input_change(KEY_HOST_AGENT_SOCK, window, cx, move |_, cx| {
            HostAsideInteractiveState::update(input_owner, cx, |state| {
                state.agent_login_edit = AgentLoginEdit::Directive;
            });
        });
        let mut subscriptions = self.watch_host_vnc_ports(window, cx);
        // Like HostDetailsPanel.updateProxyConfig, editing even just the port or
        // credentials takes ownership of the inherited route until explicitly reset.
        for key in [KEY_SUB_PROXY_HOST, KEY_SUB_PROXY_PORT, KEY_SUB_PROXY_USER,
                    KEY_SUB_PROXY_PASS, KEY_SUB_PROXY_CMD] {
            let Some(field) = UiInputRegistry::input(input_owner, key, cx) else { continue };
            subscriptions.push(cx.subscribe_in(&field, window, move |shell, field, event, _, cx| {
                if !matches!(event, InputEvent::Change)
                    || shell.aside_sub_panel != Some(HostAsideSubPanel::Proxy)
                    || UiInputRegistry::input(input_owner, key, cx).as_ref() != Some(field)
                {
                    return;
                }
                let Some(initial) = &shell.host_form_initial else { return };
                // Hydration and Remove Proxy also update these same inputs.
                if initial.text.get(key).is_some_and(|v| v == field.read(cx).value().as_str()) {
                    return;
                }
                HostAsideInteractiveState::update(input_owner, cx, |state| {
                    if state.proxy_kind == "Inherit" {
                        if let Some(kind @ ("HTTP" | "SOCKS5" | "ProxyCommand")) = state.inherited_proxy_kind {
                            state.proxy_kind = kind;
                            state.proxy_identity_id.clone_from(&state.inherited_proxy_identity);
                        }
                    }
                });
            }));
        }
        self.host_form_initial = Some(HostFormInitial {
            queue_baseline: netcatty_domain::host_connect_scripts::QueueBaseline::capture(
                h, self.vault_runtime.as_ref().map_or(&[], |v| v.payload().snippets.as_slice())),
            _input_subscriptions: subscriptions,
            legacy_telnet_primary,
            inherited_telnet_password: false,
            ssh_port_on_open: self.aside_port_input.read(cx).value().to_string(),
            icon: self.aside_icon_picker.clone(),
            brand: self.aside_distro.clone(),
            detected_distro,
            draft: HostAsideInteractiveState::snapshot(input_owner, cx),
            password: self.aside_password_input.read(cx).value().to_string(),
            text,
        });
        // Keep the saved/default picker as the baseline so a new RDP host's
        // Windows brand is treated as a pending manual icon and written on Save.
        if host.is_none() && self.aside_protocol == HostProtocol::Rdp {
            self.aside_icon_picker.source_manual = true;
        }
        self.refresh_host_group_previews(window, cx);
    }

    pub(in crate::shell) fn refresh_host_group_previews(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input_owner = window.window_handle().window_id();
        self.refresh_host_port_placeholders(window, cx);
        let desktop = HostAsideInteractiveState::snapshot(input_owner, cx).desktop;
        let group = self.host_protocol_group();
        desktop.refresh_group_inputs(&group, window, cx);
        let hops = group.host_chain.map(|chain| chain.host_ids).unwrap_or_default();
        HostAsideInteractiveState::update(input_owner, cx, |s| {
            if !s.jump_overridden {
                s.jump_hops.clone_from(&hops);
            }
            s.group_jump_hops = hops;
        });
        let hint = group.startup_command.filter(|v| !v.is_empty()).unwrap_or_else(|| {
            netcatty_ui::i18n::Messages::current(cx).text("hostDetails.startupCommand.placeholder").to_owned()
        });
        UiInputRegistry::ensure_textarea(KEY_HOST_STARTUP_CMD, "", &hint, window, cx)
            .update(cx, |field, cx| field.set_placeholder(hint, window, cx));
        self.apply_group_login_preview(cx);
        self.apply_group_proxy_preview(false, window, cx);
        self.refresh_telnet_preview(window, cx);
        self.refresh_companion_identity_preview(window, cx);
        self.refresh_host_companion_defaults(cx);
    }

    pub(in crate::shell) fn apply_group_login_preview(&mut self, cx: &mut Context<Self>) {
        let Some(baseline) = self.host_form_initial.as_mut() else { return; };
        let current = HostAsideInteractiveState::snapshot(self.input_owner, cx);
        let untouched = current.login_method == baseline.draft.login_method
            && current.selected_identity_id == baseline.draft.selected_identity_id
            && current.credential_picker.selected_key_id == baseline.draft.credential_picker.selected_key_id
            && current.credential_picker.local_key_file_paths == baseline.draft.credential_picker.local_key_file_paths;
        if !untouched { return; }
        let Some(vault) = self.vault_runtime.as_ref() else { return; };
        let mut host = self.aside_editing_host_id.as_deref().and_then(|id| vault.find_domain_host(id))
            .or(self.host_copy_draft.as_ref()).cloned().unwrap_or_default();
        host.group = optional(&self.aside_group);
        // A group change resolves against the editable form. A manual login
        // entered since opening this host must still exclude a group identity.
        host.username = self.aside_username_input.read(cx).value().trim().to_owned();
        if current.save_password != baseline.draft.save_password {
            host.save_password = Some(current.save_password);
        }
        let password = self.aside_password_input.read(cx).value();
        if password.as_ref() != baseline.password.as_str() {
            // Resolve presence without copying a draft secret into the preview.
            host.password = None;
            if password.is_empty() {
                host.extras.remove("gpuiHostPassword");
            } else {
                host.extras.insert("gpuiHostPassword".into(), serde_json::Value::Bool(true));
            }
        }
        let payload = vault.payload();
        let effective = netcatty_domain::host_tree::resolve_effective_host(&host, &payload.group_configs, None).host;
        let login = netcatty_domain::ssh_auth::resolve(&effective, &payload.keys, &payload.identities,
            netcatty_domain::ssh_auth::has_direct_password(&effective));
        let method=match login.method {
            HostAuthMethod::Auto=>"Automatic", HostAuthMethod::Key=>"SSH Key",
            HostAuthMethod::Certificate=>"Certificate", HostAuthMethod::Password=>"Password",
        };
        let mut unlinked = host.clone();
        unlinked.identity_id = Some(String::new());
        let detached = netcatty_domain::host_tree::resolve_effective_host(&unlinked,&payload.group_configs,None).host;
        let unlinked_method=match netcatty_domain::ssh_auth::resolve(&detached,&payload.keys,&payload.identities,netcatty_domain::ssh_auth::has_direct_password(&detached)).method {
            HostAuthMethod::Password => "Password",HostAuthMethod::Key => "SSH Key",HostAuthMethod::Certificate=>"Certificate",HostAuthMethod::Auto => "Automatic",
        };
        let apply = |state: &mut HostAsideInteractiveState| {
            state.unlinked_login_method=unlinked_method;
            state.effective_login_username=login.username.to_string();
            state.login_method=method;
            state.use_system_ssh_agent=match login.method {
                HostAuthMethod::Auto=>host.use_ssh_agent != Some(false),
                HostAuthMethod::Key=>host.use_ssh_agent == Some(true),
                _=>false,
            };
            state.selected_identity_id = effective.identity_id.clone().filter(|id| !id.is_empty())
                .or_else(|| match self.aside_protocol {
                    HostProtocol::Rdp => effective.rdp_config.as_ref()?.identity_id.clone(),
                    HostProtocol::Vnc => effective.vnc_config.as_ref()?.identity_id.clone(),
                    _ => None,
                })
                .or_else(|| effective.identity_id.clone());
            state.credential_picker.selected_key_id=login.key_id.map(str::to_owned);
            state.credential_picker.selected_key_label=login.key.map(|k|k.label.clone());
            state.credential_picker.local_key_file_paths=effective.identity_file_paths.clone().unwrap_or_default();
        };
        apply(&mut baseline.draft);
        HostAsideInteractiveState::update(self.input_owner, cx, apply);
    }

    pub(in crate::shell) fn apply_group_proxy_preview(&mut self, explicit_reset: bool, window: &mut Window, cx: &mut Context<Self>) {
        let input_owner = window.window_handle().window_id();
        use netcatty_domain::models::ProxySelection;
        let current = HostAsideInteractiveState::snapshot(input_owner, cx);
        if current.proxy_kind != "Inherit" {
            return;
        }
        let Some(original) = &mut self.host_form_initial else {
            return;
        };
        let keys = [
            KEY_SUB_PROXY_HOST,
            KEY_SUB_PROXY_PORT,
            KEY_SUB_PROXY_CMD,
            KEY_SUB_PROXY_USER,
            KEY_SUB_PROXY_PASS,
        ];
        // A custom address typed before opening the selector belongs to the host.
        if !explicit_reset && self.aside_sub_panel != Some(HostAsideSubPanel::Proxy)
            && keys.iter().any(|k| {
                UiInputRegistry::value(input_owner, k, cx) != original.text.get(k).cloned().unwrap_or_default()
            })
        {
            return;
        }
        let groups = self
            .vault_runtime
            .as_ref()
            .map(|v| v.payload().group_configs.as_slice())
            .unwrap_or_default();
        let h = Host {
            group: optional(&self.aside_group),
            ..Default::default()
        };
        // Keep an unavailable inherited ID so the editor can show the missing
        // profile. Previewing a route must not silently substitute direct access.
        let selection = netcatty_domain::host_tree::resolve_effective_host(&h, groups, None)
            .effective_proxy;
        let direct = netcatty_domain::host_tree::ancestor_group_paths(&self.aside_group)
            .iter()
            .rev()
            .filter_map(|path| groups.iter().find(|g| g.path == *path))
            .find(|g| {
                g.direct_proxy == Some(true) || g.proxy_profile_id.is_some() || g.proxy_config.is_some()
            })
            .is_some_and(|g| g.direct_proxy == Some(true));
        let (kind, profile, mut config) = match selection {
            Some(ProxySelection::Inline(c)) => (
                Some(match c.kind {
                    ProxyType::Command => "ProxyCommand",
                    ProxyType::Http => "HTTP",
                    ProxyType::Socks5 => "SOCKS5",
                }),
                None,
                Some(c),
            ),
            Some(ProxySelection::Profile(p)) => (Some("Profile"), Some(p), None),
            None => (direct.then_some("None"), None, None),
        };
        if let (Some(vault), Some(proxy)) = (&self.vault_runtime, config.as_mut()) {
            vault.preview_group_proxy(proxy);
        }
        let cfg = config.as_ref();
        let fields = [
            (
                KEY_SUB_PROXY_HOST,
                cfg.map(|c| c.host.clone()).unwrap_or_default(),
            ),
            (
                KEY_SUB_PROXY_PORT,
                cfg.map(|c| c.port).unwrap_or(8080).to_string(),
            ),
            (
                KEY_SUB_PROXY_CMD,
                cfg.and_then(|c| c.command.clone()).unwrap_or_default(),
            ),
            (
                KEY_SUB_PROXY_USER,
                cfg.and_then(|c| c.username.clone()).unwrap_or_default(),
            ),
            (
                KEY_SUB_PROXY_PASS,
                cfg.and_then(|c| c.password.clone()).unwrap_or_default(),
            ),
        ];
        for (key, text) in fields {
            UiInputRegistry::set_value(key, &text, window, cx);
            original.text.insert(key, text);
        }
        HostAsideInteractiveState::update(input_owner, cx, |s| {
            s.inherited_proxy_address = cfg.map(|c| c.host.clone()).unwrap_or_default();
            s.inherited_proxy_command = cfg.and_then(|c| c.command.clone()).unwrap_or_default();
            s.inherited_proxy_kind = kind;
            s.inherited_proxy_profile = profile;
            s.inherited_proxy_identity = cfg.and_then(|c| c.identity_id.clone());
        });
    }

}
