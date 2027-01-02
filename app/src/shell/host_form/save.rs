use super::*;

impl NetcattyShell {
    pub(in crate::shell) fn connection_test_host(&self, cx: &App) -> Result<Host, String> {
        let mut host = self.host_form_value(cx)?;
        // Probe the selected identity without redirecting the saved manual slot.
        if host.identity_id.as_deref().is_some_and(|id| !id.is_empty()) {
            host.extras.remove("gpuiHostPassword");
            host.password = None;
            return Ok(host);
        }
        if self.vault_runtime.as_ref().is_some_and(|v| v.shares_desktop())
            && self.aside_password_input.read(cx).value().is_empty()
            && host.extras.get("gpuiHostPassword").is_some_and(|v| v == true)
            && host.save_password != Some(false)
        {
            let saved = self.vault_runtime.as_ref().and_then(|v| v.find_domain_host(&host.id));
            if saved.is_none_or(|old| old.hostname != host.hostname || old.port != host.port
                || old.username != host.username || old.group != host.group
                || old.host_chain != host.host_chain || old.proxy_config != host.proxy_config
                || old.proxy_profile_id != host.proxy_profile_id || old.direct_proxy != host.direct_proxy)
            {
                return Err("Enter a password to test a different destination.".into());
            }
            return Ok(host);
        }
        // The editor hydrates local secrets into the input. A test (including
        // a retry) must not re-read an older secret by the saved host ID.
        host.extras.remove("gpuiHostPassword");
        host.password = None;
        if matches!(
            crate::runtime::vault_runtime::domain_host_to_ui(&host).protocol,
            HostProtocol::Ssh | HostProtocol::Mosh | HostProtocol::Et
        ) {
            let password = self.aside_password_input.read(cx).value().to_string();
            let was_filled = self.host_form_initial.as_ref().is_some_and(|initial| {
                !initial.password.is_empty()
            });
            // An explicitly cleared password blocks a group identity, but
            // permits the group's manual password unless saving was disabled.
            host.password = (was_filled || !password.is_empty()).then_some(password);
        }
        Ok(host)
    }

    pub(in crate::shell) fn host_form_value(&self, cx: &App) -> Result<Host, String> {
        let baseline = self
            .host_form_initial
            .as_ref()
            .ok_or("The host editor is not open")?;
        let initial = &baseline.draft;
        let draft = HostAsideInteractiveState::snapshot(self.input_owner, cx);
        let old = self.work_editor_baseline().cloned().or_else(|| self
            .aside_editing_host_id.as_deref()
            .and_then(|id| self.vault_runtime.as_ref()?.find_domain_host(id)).cloned());
        let mut h = old.or_else(|| self.host_copy_draft.clone()).unwrap_or_default();
        if !h.id.is_empty() {
            netcatty_domain::ssh_auth::migrate_saved_method(&mut h);
        }
        if h.id.is_empty() {
            h.id = uuid::Uuid::new_v4().to_string();
            h.created_at = Some(chrono::Utc::now().timestamp_millis());
        }
        let hostname = self
            .aside_hostname_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let group = netcatty_domain::host_tree::host_group_for_save(&self.aside_group, h.group.as_deref());
        if let Some(plugin) = &self.plugin_host_draft {
            let plugin = plugin.read(cx);
            if plugin.active {
                let config = plugin.checked(cx).map_err(|key| crate::chrome::i18n::Messages::current(cx).text(key).to_owned())?;
                let label = optional(&self.aside_label_input.read(cx).value());
                let endpoint = optional(&hostname).or_else(|| label.clone()).unwrap_or_else(|| config.provider_id.clone());
                h.label = label.unwrap_or_else(|| endpoint.clone());
                // HostDetails computes the fallback label first. The vault then keeps the first hostname token.
                h.hostname = endpoint.split_whitespace().next().unwrap_or_default().to_owned();
                h.group = group;
                h.tags = draft.tags.clone();
                h.notes = optional(&UiInputRegistry::value(self.input_owner, KEY_HOST_NOTES,cx));
                h.managed_source_id = None;
                h.protocol = Some(netcatty_domain::models::HostProtocol::Plugin(format!("plugin:{}", config.provider_id)));
                h.plugin_connection = Some(config);
                netcatty_domain::plugin_connection::strip_builtin_fields(&mut h);
                return Ok(h);
            }
            h.plugin_connection=None;
        }
        if hostname.is_empty() {
            return Err("Enter a hostname".into());
        }
        let port_text = if self.aside_protocol == HostProtocol::Telnet && !draft.has_ssh_protocol {
            UiInputRegistry::value(self.input_owner, KEY_TELNET_PORT, cx)
        } else {
            self.aside_port_input.read(cx).value().to_string()
        };
        let group_defaults = self.host_protocol_group();
        let inherited_vnc_port = group_defaults.vnc_config.as_ref().and_then(|v| v.port);
        // Editing unrelated fields must not replace an unreadable saved port
        // with a protocol default, even when the old number is out of range.
        let mut port = if h.port == Some(0) && (port_text.trim().is_empty() || port_text == baseline.ssh_port_on_open) {
            Some(0)
        } else {
            protocol_config::parse_port(&port_text, self.aside_protocol, inherited_vnc_port)?
        };
        // A cleared primary port follows the group when possible. Only primary
        // connections materialize a protocol default when there is no group port.
        let use_default = match self.aside_protocol {
            HostProtocol::Ssh => group_defaults.port.is_none(),
            HostProtocol::Telnet if !draft.has_ssh_protocol => {
                group_defaults.telnet_port.or(group_defaults.port).is_none()
            }
            HostProtocol::Rdp => group_defaults.rdp_config.as_ref().and_then(|r| r.port).is_none(),
            HostProtocol::Vnc => inherited_vnc_port.is_none(),
            _ => false,
        };
        if use_default {
            port = port.or(Some(self.aside_protocol.default_port()));
        }
        let (companion_rdp, companion_vnc) = crate::runtime::vault_runtime::companion_desktops(
            self.aside_protocol,
            h.rdp_config.as_ref().is_some_and(|c| c.enabled == Some(true)) && !draft.removed_desktop_protocols.contains(&HostProtocol::Rdp),
            h.vnc_config.as_ref().is_some_and(|c| c.enabled == Some(true)) && !draft.removed_desktop_protocols.contains(&HostProtocol::Vnc),
        );
        let entry = HostEntry {
            group: group.clone(),
            companion_rdp,
            companion_vnc,
            vault_index: usize::MAX,
            notes: h.notes.clone(),
            avatar: crate::shell::host_avatar_override(&h),
            id: h.id.clone(),
            label: optional(&self.aside_label_input.read(cx).value())
                .unwrap_or_else(|| hostname.clone()),
            hostname,
            username: self
                .aside_username_input
                .read(cx)
                .value()
                .trim()
                .to_string(),
            port: port.unwrap_or_else(|| self.aside_protocol.default_port()),
            distro: self.aside_distro.clone(),
            protocol: self.aside_protocol,
            domain: optional(&self.aside_domain_input.read(cx).value()),
            local_shell_name: h.local_shell_name.clone(),
            tags: draft.tags.clone(),
            created_at: h.created_at.unwrap_or(0).max(0) as u64,
        };
        for protocol in &draft.removed_desktop_protocols {
            match protocol {
                HostProtocol::Rdp => h.rdp_config = None,
                HostProtocol::Vnc => h.vnc_config = None,
                _ => {}
            }
        }
        let old_port = h.port;
        let detected_distro=h.distro.clone();
        h = crate::runtime::vault_runtime::merge_ui_host_into_domain(
            &entry,
            group,
            Some(h),
        );
        h.distro = detected_distro;
        if h.os.is_empty() {
            h.os = if self.aside_protocol == HostProtocol::Rdp { "windows" } else { "linux" }.into();
        }
        self.aside_icon_picker.write_changes(&baseline.icon,&self.aside_distro,&baseline.brand,&mut h);
        if port.is_none()
            || (self.aside_protocol != HostProtocol::Vnc && old_port.is_none()
                && (self.aside_editing_host_id.is_some() || self.host_copy_draft.is_some())
                && !draft.protocol_configuration_edited
                && port_text == baseline.ssh_port_on_open
                && !matches!(self.aside_protocol, HostProtocol::Rdp | HostProtocol::Telnet)
                && port == Some(self.aside_protocol.default_port()))
        {
            h.port = None;
        }
        macro_rules! changed {
            ($field:ident,$body:expr) => {
                if draft.$field != initial.$field {
                    $body;
                }
            };
        }
        let method_from_choice = |choice: &str| match choice {
            "Password" => HostAuthMethod::Password,
            "SSH Key" => HostAuthMethod::Key,
            "Certificate" => HostAuthMethod::Certificate,
            _ => HostAuthMethod::Auto,
        };
        if draft.login_method != initial.login_method
            && draft.credential_picker.pending_reference.is_none()
            && draft.credential_picker.selected_key_id.is_none()
        {
            netcatty_domain::ssh_auth::select_method(&mut h, method_from_choice(initial.login_method), method_from_choice(draft.login_method));
        }
        changed!(charset, h.charset = draft.charset.clone());
        changed!(save_password, h.save_password = Some(draft.save_password));
        changed!(
            prefer_interactive_auth,
            h.requires_mfa = Some(draft.prefer_interactive_auth)
        );
        if draft.selected_identity_id != initial.selected_identity_id {
            h.identity_id = draft.selected_identity_id.clone();
            if self.aside_protocol == HostProtocol::Rdp {
                if let Some(config) = &mut h.rdp_config { config.identity_id = None; }
            } else if self.aside_protocol == HostProtocol::Vnc {
                if let Some(config) = &mut h.vnc_config { config.identity_id = None; }
            }
            if h.identity_id.as_deref().is_some_and(|id| !id.is_empty()) {
                h.auth_method = Some(method_from_choice(draft.login_method));
                h.identity_file_id = None;
                h.identity_file_paths = None;
            }
        }
        if draft.credential_picker.selected_key_id != initial.credential_picker.selected_key_id {
            h.identity_file_id = draft.credential_picker.selected_key_id.clone();
            if let Some(key) = h.identity_file_id.as_ref() {
                h.auth_method = Some(if draft.known_certs.iter().any(|i| &i.id == key) {
                    HostAuthMethod::Certificate
                } else {
                    HostAuthMethod::Key
                });
            }
        }
        if draft.credential_picker.local_key_file_paths
            != initial.credential_picker.local_key_file_paths
        {
            h.identity_file_paths = Some(draft.credential_picker.local_key_file_paths.clone());
        }
        if let Some(path) = &draft.credential_picker.pending_reference {
            h.identity_file_id = None;
            h.identity_file_paths = Some(vec![path.clone()]);
            h.auth_method = Some(HostAuthMethod::Key);
        }
        if draft.jump_overridden != initial.jump_overridden || draft.jump_hops != initial.jump_hops {
            let own_chain = draft.jump_overridden || draft.jump_hops != draft.group_jump_hops;
            h.host_chain = own_chain.then(|| HostChainConfig {
                host_ids: draft.jump_hops.clone(),
                ..Default::default()
            });
        }
        changed!(env_vars, h.environment_variables.clone_from(&draft.env_vars));
        changed!(show_line_timestamps, h.show_line_timestamps = draft.show_line_timestamps);
        changed!(sftp_file_protocol, h.sftp_file_protocol = draft.sftp_file_protocol);
        changed!(sftp_sudo, h.sftp_sudo = draft.sftp_sudo);
        changed!(sftp_encoding, h.sftp_encoding = draft.sftp_encoding);
        changed!(external_editor_shell_integration,
            h.external_editor_shell_integration = draft.external_editor_shell_integration);
        if draft.ssh_input_compatibility != initial.ssh_input_compatibility
            || (self.aside_editing_host_id.is_none() && self.host_copy_draft.is_none()
                && draft.has_ssh_protocol)
        {
            h.ssh_input_compatibility = Some(draft.ssh_input_compatibility);
        }
        changed!(network_device, h.device_type = draft.network_device.map(|enabled| {
            if enabled { "network".into() } else { "general".into() }
        }));
        if draft.os_selection != initial.os_selection {
            h.os_override = Some(draft.os_selection.into());
            if matches!(draft.os_selection, "windows" | "linux" | "macos") {
                h.os = draft.os_selection.into();
            }
        }
        changed!(backspace_mode, h.backspace_behavior.clone_from(&draft.backspace_mode));
        changed!(mosh_enabled, h.mosh_enabled = draft.mosh_enabled);
        changed!(et_enabled, h.et_enabled = draft.et_enabled);
        if draft.only_use_configured_keys != initial.only_use_configured_keys
            && (initial.login_method == draft.login_method || draft.only_use_configured_keys) {
            h.identities_only = Some(draft.only_use_configured_keys);
        }
        changed!(
            forward_ssh_agent,
            h.agent_forwarding = Some(draft.forward_ssh_agent)
        );
        changed!(
            x11_forwarding,
            h.x11_forwarding = draft.x11_forwarding
        );
        changed!(multiline_run_mode, h.startup_command_run_mode = draft.multiline_run_mode);
        if draft.theme_edited {
            h.theme = draft.terminal_theme.clone();
            h.theme_override = Some(h.theme.is_some());
        }
        if draft.companion_telnet && draft.companion_telnet_theme != initial.companion_telnet_theme {
            if let Some(theme) = &draft.companion_telnet_theme {
                let port = parse_num::<u16>(&UiInputRegistry::value(self.input_owner, KEY_TELNET_PORT, cx), KEY_TELNET_PORT)?;
                let entries = h.extras.entry("protocols".into()).or_insert_with(|| serde_json::json!([]))
                    .as_array_mut().ok_or("Host protocol settings must be a list")?;
                if let Some(entry) = entries.iter_mut().find(|p| p["protocol"] == "telnet") {
                    entry["theme"] = serde_json::json!(theme);
                } else {
                    entries.push(serde_json::json!({"protocol":"telnet","port":port,"enabled":true,"theme":theme}));
                }
            }
        }
        if draft.font_size_edited {
            h.font_size = draft
                .font_size_overridden
                .then_some(f32::from(draft.font_size));
            h.font_size_override = Some(draft.font_size_overridden);
        }
        if draft.ssh_algorithms.value != initial.ssh_algorithms.value {
            h.algorithms.clone_from(&draft.ssh_algorithms.value);
        }
        if draft.ssh_algorithms.legacy != initial.ssh_algorithms.legacy {
            h.legacy_algorithms = draft.ssh_algorithms.legacy;
        }
        if draft.ssh_algorithms.skip_ecdsa != initial.ssh_algorithms.skip_ecdsa {
            h.skip_ecdsa_host_key = draft.ssh_algorithms.skip_ecdsa;
        }
        let group = group_defaults;
        if draft.keepalive_override != initial.keepalive_override {
            h.keepalive_override = draft.keepalive_override;
        }
        if draft.keepalive_activated {
            // The first activation seeds both fields. Switching back to global keeps these
            // values for the next activation, even when toggled twice before saving.
            h.keepalive_interval.get_or_insert(0);
            h.keepalive_count_max.get_or_insert(3);
        }
        let mut agent_socket_changed = false;
        let mut proxy_edited = draft.proxy_kind != initial.proxy_kind
            || draft.proxy_profile_id != initial.proxy_profile_id || draft.proxy_identity_id != initial.proxy_identity_id;
        for (&key, previous) in &baseline.text {
            let desktop = match key {
                KEY_RDP_PORT | KEY_RDP_USER | KEY_RDP_DOMAIN | KEY_RDP_IDENTITY | KEY_RDP_TARGET => Some(HostProtocol::Rdp),
                KEY_VNC_PORT | KEY_VNC_USER | KEY_VNC_IDENTITY | KEY_VNC_TARGET => Some(HostProtocol::Vnc),
                _ => None,
            };
            if desktop == Some(HostProtocol::Rdp) && !draft.companion_rdp
                || desktop == Some(HostProtocol::Vnc) && !draft.companion_vnc
                || key == KEY_TELNET_PORT && !draft.companion_telnet && self.aside_protocol != HostProtocol::Telnet {
                continue;
            }
            let new = UiInputRegistry::value(self.input_owner, key, cx);
            let recreated = desktop.is_some_and(|p| draft.removed_desktop_protocols.contains(&p));
            let vnc_port_edited = key == KEY_VNC_PORT && draft.desktop.vnc.port != initial.desktop.vnc.port;
            if draft.reset_login_previews.get(key) == Some(&new) {
                // Reusing a parent identity after a reset must not pin its id on the host.
                if key == KEY_RDP_IDENTITY {
                    h.rdp_config.get_or_insert_with(Default::default).identity_id = None;
                } else if key == KEY_VNC_IDENTITY {
                    h.vnc_config.get_or_insert_with(Default::default).identity_id = None;
                }
                continue;
            }
            if &new == previous && !recreated && !vnc_port_edited && !draft.reset_login_previews.contains_key(key) {
                continue;
            }
            let val = optional(&new);
            match key {
                KEY_RDP_PORT | KEY_VNC_PORT | KEY_TELNET_PORT => {
                    let protocol = match key {
                        KEY_RDP_PORT => HostProtocol::Rdp,
                        KEY_VNC_PORT => HostProtocol::Vnc,
                        _ => HostProtocol::Telnet,
                    };
                    let port = protocol_config::parse_port(&new, protocol, inherited_vnc_port)?;
                    match key {
                        KEY_RDP_PORT => {
                            h.rdp_config.get_or_insert_with(Default::default).port = port
                        }
                        KEY_VNC_PORT => {
                            h.vnc_config.get_or_insert_with(Default::default).port = port
                        }
                        _ => h.telnet_port = port,
                    }
                }
                KEY_RDP_PASSWORD | KEY_VNC_PASSWORD => {}
                KEY_RDP_USER => h.rdp_config.get_or_insert_with(Default::default).username = val,
                KEY_RDP_DOMAIN => h.rdp_config.get_or_insert_with(Default::default).domain = val,
                KEY_RDP_IDENTITY => {
                    h.rdp_config
                        .get_or_insert_with(Default::default)
                        .identity_id = val.or_else(|| group.rdp_config.as_ref()?.identity_id.as_ref().map(|_| String::new()))
                }
                KEY_RDP_TARGET => {
                    h.rdp_config
                        .get_or_insert_with(Default::default)
                        .tunnel_target_host = val
                }
                KEY_VNC_USER => h.vnc_config.get_or_insert_with(Default::default).username = val,
                KEY_VNC_IDENTITY => {
                    h.vnc_config
                        .get_or_insert_with(Default::default)
                        .identity_id = val.or_else(|| group.vnc_config.as_ref()?.identity_id.as_ref().map(|_| String::new()))
                }
                KEY_VNC_TARGET => {
                    h.vnc_config
                        .get_or_insert_with(Default::default)
                        .tunnel_target_host = val
                }
                KEY_TELNET_USER => h.telnet_username = Some(new.trim().into()),
                KEY_TELNET_IDENTITY => h.telnet_identity_id = val,
                KEY_TELNET_PASSWORD => {
                    h.telnet_password = Some(new);
                    h.extras.remove("gpuiTelnetPassword");
                }
                KEY_HOST_NOTES => h.notes = optional_notes(&new),
                KEY_HOST_FONT_FAMILY => {
                    h.font_family_override = Some(val.is_some());
                    h.font_family = val;
                }
                KEY_HOST_MOSH_SERVER => h.mosh_server_path = val,
                KEY_HOST_MOSH_PORTS => h.mosh_ports = val,
                KEY_HOST_ET_PORT => h.et_port = parse_num(&new, key)?,
                KEY_HOST_AGENT_SOCK => {
                    h.identity_agent = val;
                    agent_socket_changed = true;
                }
                KEY_HOST_X11_DISPLAY => h.x11_display = val,
                KEY_HOST_KEEPALIVE_SEC => {
                    h.keepalive_interval = parse_num(&new, key)?;
                }
                KEY_HOST_KEEPALIVE_COUNT => {
                    h.keepalive_count_max = parse_num(&new, key)?;
                }
                KEY_HOST_CONNECT_TIMEOUT => {
                    h.ssh_tcp_connect_timeout_seconds = parse_num(&new, key)?
                }
                KEY_HOST_AUTH_TIMEOUT => h.ssh_auth_ready_timeout_seconds = parse_num(&new, key)?,
                // Keep intentional shell whitespace and multiline indentation.
                KEY_HOST_STARTUP_CMD => h.startup_command = (!new.is_empty()).then_some(new),
                KEY_HOST_TOTP_SECRET => {
                    if let Some(text) = val {
                        let parsed = netcatty_domain::totp::TotpEngine::parse_input(&text)
                            .map_err(|_| crate::chrome::i18n::Messages::current(cx).text("hostDetails.totp.error.invalid").to_owned())?;
                        let config = h.totp.get_or_insert_with(|| HostTotpConfig {
                            uri: String::new(),
                            auto_submit: None,
                            prompt_pattern: None,
                            extras: Default::default(),
                        });
                        config.uri = parsed.canonical_uri;
                        config.auto_submit = Some(draft.totp_auto_submit);
                        config.prompt_pattern = optional(&draft.totp_prompt_pattern);
                    } else {
                        h.totp = None;
                    }
                }
                _ => proxy_edited = true,
            }
        }
        // Apply the final switch after collecting all fields. A retained
        // socket may be used for forwarding even when agent login is off.
        let method = method_from_choice(draft.login_method);
        let enabled = draft.use_system_ssh_agent
            && matches!(method, HostAuthMethod::Auto | HostAuthMethod::Key);
        match draft.agent_login_edit {
            AgentLoginEdit::Toggle =>
                netcatty_domain::ssh_auth::set_agent_enabled(&mut h, method, enabled),
            AgentLoginEdit::Directive => h.use_ssh_agent = Some(enabled),
            AgentLoginEdit::Unchanged if agent_socket_changed
                || draft.only_use_configured_keys != initial.only_use_configured_keys =>
                h.use_ssh_agent = Some(enabled),
            AgentLoginEdit::Unchanged if draft.use_system_ssh_agent != initial.use_system_ssh_agent =>
                netcatty_domain::ssh_auth::set_agent_enabled(&mut h, method, enabled),
            AgentLoginEdit::Unchanged => {}
        }
        if let Some(config) = h.totp.as_mut() {
            if draft.totp_auto_submit != initial.totp_auto_submit {
                config.auto_submit = Some(draft.totp_auto_submit);
            }
            if draft.totp_prompt_pattern != initial.totp_prompt_pattern {
                config.prompt_pattern = optional(&draft.totp_prompt_pattern);
            }
        }
        if let Some(editor) = &draft.totp_editor {
            if let Some(mut config) = editor.config(self.input_owner, cx, false).map_err(|key| {
                crate::chrome::i18n::Messages::current(cx).text(key).to_owned()
            })? {
                if let Some(old) = h.totp.take() { config.extras = old.extras; }
                h.totp = Some(config);
            }
        }
        if proxy_edited {
            let read = |key| UiInputRegistry::value(self.input_owner, key, cx);
            let manual_edited = [
                KEY_SUB_PROXY_HOST,
                KEY_SUB_PROXY_PORT,
                KEY_SUB_PROXY_CMD,
                KEY_SUB_PROXY_USER,
                KEY_SUB_PROXY_PASS,
            ]
            .into_iter()
            .any(|key| baseline.text.get(key) != Some(&read(key)));
            let editing_stale_profile = draft.proxy_kind == "Profile"
                && manual_edited
                && draft
                    .proxy_profile_id
                    .as_deref()
                    .is_some_and(|id| !draft.proxy_profiles.iter().any(|option| option.0 == id));
            let kind = match draft.proxy_kind {
                "Profile" if editing_stale_profile => Some(ProxyType::Http),
                "Inherit" if manual_edited => Some(match draft.inherited_proxy_kind {
                    Some("SOCKS5") => ProxyType::Socks5,
                    Some("ProxyCommand") => ProxyType::Command,
                    _ => ProxyType::Http,
                }),
                "HTTP" => Some(ProxyType::Http),
                "SOCKS5" => Some(ProxyType::Socks5),
                "ProxyCommand" => Some(ProxyType::Command),
                _ => None,
            };
            h.direct_proxy = match draft.proxy_kind {
                "None" => Some(true),
                _ => None,
            };
            h.proxy_profile_id = if draft.proxy_kind == "Profile" && !editing_stale_profile {
                Some(
                    draft
                        .proxy_profile_id
                        .clone()
                        .ok_or("Select a saved proxy profile")?,
                )
            } else {
                None
            };
            h.proxy_config = match kind {
                Some(ProxyType::Command) => {
                    optional(&read(KEY_SUB_PROXY_CMD)).map(|command| ProxyConfig {
                        kind: ProxyType::Command,
                        host: String::new(),
                        port: 0,
                        command: Some(command),
                        identity_id: None,
                        username: None,
                        password: None,
                        extras: Default::default(),
                    })
                }
                Some(kind) if !read(KEY_SUB_PROXY_HOST).trim().is_empty() => {
                    let port = read(KEY_SUB_PROXY_PORT)
                        .trim()
                        .parse::<u16>()
                        .ok()
                        .filter(|port| *port > 0)
                        .ok_or("Enter a proxy port between 1 and 65535")?;
                    let editing_inherited = draft.proxy_kind == "Inherit";
                    let identity_id = if editing_inherited {
                        draft.inherited_proxy_identity.clone()
                    } else {
                        draft.proxy_identity_id.clone()
                    };
                    let password = read(KEY_SUB_PROXY_PASS);
                    // This form has the editable secret, including an explicit clear.
                    // Keeping the old keychain marker would re-read the previous password
                    // instead of staging the draft when saving or testing the connection.
                    let mut extras = h.proxy_config.as_ref()
                        .map(|cfg| cfg.extras.clone())
                        .unwrap_or_default();
                    extras.remove("gpuiHostProxyPassword");
                    extras.remove("gpuiInvalidPort");
                    if draft.proxy_kind != initial.proxy_kind {
                        extras.remove("gpuiInvalidProxyType");
                    }
                    Some(ProxyConfig {
                        host: read(KEY_SUB_PROXY_HOST).trim().to_owned(),
                        kind,
                        port,
                        command: None,
                        username: if identity_id.is_none() {
                            optional(&read(KEY_SUB_PROXY_USER))
                        } else {
                            None
                        },
                        password: (identity_id.is_none() && !password.is_empty()).then_some(password),
                        identity_id,
                        extras,
                    })
                }
                _ => None,
            };
        }
        if self.aside_protocol == HostProtocol::Rdp {
            let rdp = h.rdp_config.get_or_insert_with(Default::default);
            rdp.domain = entry.domain.clone();
            rdp.port = h.port;
        }
        if self.aside_protocol == HostProtocol::Vnc {
            h.vnc_config.get_or_insert_with(Default::default).port = h.port;
        }
        if draft.legacy_primary_desktop == Some(HostProtocol::Vnc)
            && h.vnc_config.as_ref().and_then(|v| v.port).is_none()
            && baseline.text[KEY_VNC_PORT] == UiInputRegistry::value(self.input_owner, KEY_VNC_PORT, cx)
            && draft.desktop.vnc.port == initial.desktop.vnc.port
        {
            h.vnc_config.get_or_insert_with(Default::default).port = old_port;
        }
        let mut original_desktop = initial.desktop.clone();
        for removed in &draft.removed_desktop_protocols {
            match removed {
                HostProtocol::Rdp => original_desktop.rdp = Default::default(),
                HostProtocol::Vnc => original_desktop.vnc = Default::default(),
                _ => {}
            }
        }
        draft.desktop.apply(self.input_owner, &original_desktop, &mut h,
            self.aside_protocol == HostProtocol::Rdp || draft.companion_rdp,
            self.aside_protocol == HostProtocol::Vnc || draft.companion_vnc, cx);
        protocol_config::finish(
            &mut h, self.aside_protocol, &draft, baseline, old_port,
            port_text != baseline.ssh_port_on_open,
            baseline.text[KEY_TELNET_PORT] != UiInputRegistry::value(self.input_owner, KEY_TELNET_PORT, cx),
        );
        // Match Electron's cleanup for explicit non-SSH transports. Group-only
        // transport choices suppress the control without rewriting local X11.
        if h.protocol.as_ref().is_some_and(|p| p.as_str() != "ssh")
            || h.mosh_enabled == Some(true) || h.et_enabled == Some(true)
        {
            h.x11_forwarding = None;
        }
        if h.telnet_identity_id.as_deref().is_some_and(|id| !id.is_empty()) {
            h.telnet_username = None;
            h.telnet_password = None;
            h.extras.remove("gpuiTelnetPassword");
        }
        // Resolve the legacy method before assigning the new policy version. The secret
        // itself is staged in the keychain only by save_host_form below.
        if h.auth_method.is_none() && h.save_password == Some(false) {
            let mut candidate = h.clone();
            if !self.aside_password_input.read(cx).value().is_empty() {
                candidate.extras.insert("gpuiHostPassword".into(), true.into());
            } else {
                candidate.password = None;
                candidate.extras.remove("gpuiHostPassword");
            }
            let payload=self.vault_runtime.as_ref().map(|v|v.payload());
            h.auth_method=netcatty_domain::ssh_auth::method_for_persistence(&candidate,
                payload.map(|p|p.keys.as_slice()).unwrap_or_default(),
                payload.map(|p|p.identities.as_slice()).unwrap_or_default(),
                payload.map(|p|p.group_configs.as_slice()).unwrap_or_default());
        }
        if let Some(ids) = draft.edited_queue {
            h.connect_script_ids = Some(ids);
        }
        h.auth_policy_version=Some(1);
        if self.plugin_host_draft.as_ref().is_some_and(|p|p.read(cx).provider_cleared) {
            h.protocol=Some(netcatty_domain::models::HostProtocol::Plugin("plugin:".into()));
        }
        Ok(h)
    }

    pub(in crate::shell) fn save_host_form(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let draft = HostAsideInteractiveState::snapshot(self.input_owner, cx);
        let plugin_active = self.plugin_host_draft.as_ref().is_some_and(|d|d.read(cx).active);
        if !plugin_active && (self.aside_protocol == HostProtocol::Rdp || draft.companion_rdp)
            && !draft.desktop.valid(self.input_owner, &self.host_protocol_group(), cx) {
            HostAsideInteractiveState::update(self.input_owner, cx, |s| s.active_protocol_tab = Some(HostProtocol::Rdp));
            return Err(netcatty_ui::i18n::Messages::current(cx).text("hostDetails.rdp.dimensionHint").to_owned());
        }
        let draft_host = self.host_form_value(cx)?;
        let Some(mut host) = self.merge_edited_host(draft_host)? else { return Ok(()); };
        let vault = self
            .vault_runtime
            .as_mut()
            .ok_or("The vault is unavailable")?;
        let password = self.aside_password_input.read(cx).value().to_string();
        let save = HostAsideInteractiveState::snapshot(self.input_owner, cx).save_password;
        let untouched = self.aside_editing_host_id.is_some()
            && self.host_form_initial.as_ref().is_some_and(|start| {
                start.password == password && start.draft.save_password == save
            });
        // A legacy method and its version are a pair. Keep their wire values
        // only if resolving them on the edited host gives the same login.
        if untouched && !plugin_active && draft.agent_login_edit == AgentLoginEdit::Unchanged
            && draft.credential_picker.pending_reference.is_none()
            && self.host_form_initial.as_ref().is_some_and(|start| start.draft.login_method == draft.login_method)
        {
            if let Some(old) = vault.find_domain_host(&host.id).filter(|old| {
                old.auth_policy_version != Some(1) && old.identity_id == host.identity_id
                    && old.identity_file_id == host.identity_file_id && old.identity_file_paths == host.identity_file_paths
                    && old.use_ssh_agent == host.use_ssh_agent && old.identity_agent == host.identity_agent
                    && old.requires_mfa == host.requires_mfa
            }) {
                let mut legacy = host.clone();
                legacy.auth_method = old.auth_method;
                legacy.auth_policy_version = old.auth_policy_version;
                netcatty_domain::ssh_auth::migrate_saved_method(&mut legacy);
                if legacy.auth_method == host.auth_method {
                    host.auth_method = old.auth_method;
                    host.auth_policy_version = old.auth_policy_version;
                }
            }
        }
        let password_edit =
            if plugin_active { Some(None) } else { (!untouched).then_some((save && !password.is_empty()).then_some(password)) };
        let effective = netcatty_domain::host_tree::resolve_effective_host(
            &host,
            &vault.payload().group_configs,
            None,
        )
        .host;
        if !plugin_active && !netcatty_domain::ssh_auth::has_required_credential(&effective,&vault.payload().keys,&vault.payload().identities) {
            return Err(netcatty_ui::i18n::Messages::current(cx).text("hostDetails.auth.credentialRequired").to_string());
        }
        let mut identities = Vec::new();
        for (protocol, key) in [
            (HostProtocol::Rdp, KEY_RDP_PASSWORD),
            (HostProtocol::Vnc, KEY_VNC_PASSWORD),
        ] {
            let password = UiInputRegistry::value(self.input_owner, key, cx);
            if password.is_empty() {
                continue;
            }
            let (enabled, share, id, user, effective_user, domain) = match protocol {
                HostProtocol::Rdp => {
                    let Some(config) = &mut host.rdp_config else {
                        continue;
                    };
                    let inherited = effective.rdp_config.as_ref();
                    (
                        config.enabled,
                        config.use_host_credentials,
                        &mut config.identity_id,
                        &mut config.username,
                        inherited.and_then(|c| c.username.clone()),
                        inherited.and_then(|c| c.domain.clone()),
                    )
                }
                _ => {
                    let Some(config) = &mut host.vnc_config else {
                        continue;
                    };
                    (
                        config.enabled,
                        config.use_host_credentials,
                        &mut config.identity_id,
                        &mut config.username,
                        effective
                            .vnc_config
                            .as_ref()
                            .and_then(|c| c.username.clone()),
                        None,
                    )
                }
            };
            if enabled != Some(true) || share == Some(true)
                || id.as_deref().is_some_and(|value| !value.is_empty())
            {
                continue;
            }
            let new_id = uuid::Uuid::new_v4().to_string();
            identities.push(netcatty_domain::models::Identity {
                id: new_id.clone(),
                label: format!("{} {}", host.label, protocol.badge_label()),
                username: user
                    .take()
                    .or(effective_user)
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                domain,
                auth_method: netcatty_domain::models::IdentityAuthMethod::Password,
                password: Some(password),
                key_id: None,
                created: chrono::Utc::now().timestamp_millis(),
                order: None,
                extras: Default::default(),
            });
            *id = Some(new_id);
        }
        let new_identities = !identities.is_empty();
        let queue = self.host_form_initial.as_ref().filter(|_| !plugin_active &&
            (draft.edited_queue.is_some() || (draft.has_ssh_protocol || draft.companion_telnet
                || matches!(self.aside_protocol,HostProtocol::Ssh|HostProtocol::Telnet)) &&
                 !netcatty_domain::host_connect_scripts::has_unresolved_connect_script_bindings(&host, &vault.payload().snippets)))
            .map(|form| &form.queue_baseline);
        let reference = draft.credential_picker.pending_reference.as_deref().filter(|path| {
            !plugin_active && host.identity_file_paths.iter().flatten().any(|p| p == *path)
        });
        vault
            .save_host_with_scripts(host.clone(), password_edit, identities, queue, reference)
            .map_err(|e| e.to_string())?;
        if reference.is_some() {
            self.vault_subpages.keychain.replace_key_rows(vault.to_ui_subpages().keychain);
        }
        // Saving may normalize a managed SSH alias or bind a file reference.
        // Project the committed host immediately, including before a vault reload.
        if let Some(saved) = vault.find_domain_host(&host.id) {
            host = saved.clone();
        }
        if new_identities {
            let updated = vault.to_ui_subpages();
            self.vault_subpages.proxies.available_identities = updated.proxies.available_identities;
            self.vault_subpages.keychain.replace_identity_rows(updated.keychain);
        }
        if queue.is_some() {
            let updated = vault.to_ui_subpages().snippets;
            let state = &mut self.vault_subpages.snippets;
            state.items = updated.items;
            state.item_options = updated.item_options;
            Self::refresh_compose_snippets(state, cx);
            self.refresh_fresh_shell_hosts();
        }
        for group in &mut self.groups {
            group.hosts.retain(|h| h.id != host.id);
        }
        self.ungrouped_hosts.retain(|h| h.id != host.id);
        self.insert_host_in_group(
            crate::runtime::vault_runtime::domain_host_to_ui(&host),
            host.group.as_deref().unwrap_or(""),
        );
        self.refresh_host_terminal_appearance(&host, cx);
        self.refresh_editor_sessions(cx);
        self.close_saved_host_editor(cx);
        Ok(())
    }
}
