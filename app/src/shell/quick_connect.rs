mod identity_picker;
mod proxy;
#[cfg(all(test, feature = "ui-tests"))]
mod picker_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod ssh_route_tests;
mod wizard_inputs;
use super::*;
use crate::chrome::overlays::{
    is_quick_connect_identity_usable, parse_vnc_port_or_display, quick_connect_default_port, QuickConnectAuthMethod as Auth,
    QuickConnectIdentityOption, QuickConnectKeyOption, QuickConnectStep, QUICK_CONNECT_PROTOCOLS,
};
use crate::runtime::vault_runtime::{domain_host_to_ui, ui_proto_to_domain};
use netcatty_domain::models::{Host, HostAuthMethod, IdentityAuthMethod, KeyCategory};
use netcatty_domain::models::settings::SessionNetworkTarget;
use crate::chrome::vault::{QuickConnectTarget, parse_quick_connect_input_with_warnings};

/// Only VNC interprets small numbers as display numbers. The other rows accept
/// decimal ports. Like the Electron number input, a cleared field falls back to
/// its own protocol default. Reject numbers that cannot name a TCP port.
pub(super) fn edited_port(protocol: HostProtocol, raw: &str) -> Option<u16> {
    if protocol == HostProtocol::Vnc {
        if let Some(port) = parse_vnc_port_or_display(raw) {
            return Some(port);
        }
    }
    let text = raw.trim().strip_prefix('+').unwrap_or(raw.trim());
    if text.starts_with('-') { return None; }
    let end = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    if end == 0 { return Some(quick_connect_default_port(protocol)); }
    let port = text[..end].parse::<u16>().ok()?;
    Some(if port == 0 { quick_connect_default_port(protocol) } else { port })
}

impl NetcattyShell {
    pub(super) fn quick_options(
        &self,
    ) -> (Vec<QuickConnectKeyOption>, Vec<QuickConnectIdentityOption>) {
        let Some(vault) = &self.vault_runtime else {
            return Default::default();
        };
        let payload = vault.payload();
        let keys = payload
            .keys
            .iter()
            .map(|k| QuickConnectKeyOption {
                id: k.id.clone(),
                label: k.label.clone(),
                key_type: format!("{:?}", k.key_type).to_uppercase(),
                certificate: k.category != KeyCategory::Key,
            })
            .collect();
        let identities = payload
            .identities
            .iter()
            // QuickConnectWizard filters against the parsed target, never the editable username.
            .filter(|i| !self.quick_connect.is_jump_server_login || i.username == self.quick_connect.target_username)
            .map(|i| QuickConnectIdentityOption {
                id: i.id.clone(),
                label: i.label.clone(),
                username: i.username.clone(),
                domain: i.domain.clone(),
                key_id: i.key_id.clone(),
                auth_method: match i.auth_method {
                    IdentityAuthMethod::Password => Auth::Password,
                    IdentityAuthMethod::Key => Auth::Key,
                    IdentityAuthMethod::Certificate => Auth::Certificate,
                },
                has_password: i.password.as_ref().is_some_and(|p| !p.is_empty()) || i.extras.get("gpuiIdentityPassword").and_then(|v|v.as_bool())==Some(true),
            })
            .collect();
        (keys, identities)
    }

    /// Official `VaultView.tsx:660-682` (`handleConnectClick` / `handleSearchKeyDown`):
    /// if the Vault hosts search bar holds a quick-connect target, parse it with warnings
    /// and open `QuickConnectWizard`; otherwise open `QuickSwitcher`.
    pub(super) fn handle_vault_connect_click(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = self.vault_search_input.read(cx).value().to_string();
        if self.open_quick_connect_from_input(&query, window, cx) {
            self.quick_connect.from_vault_search = true;
        } else {
            self.handle_overlay_action(OverlayAction::OpenQuickSwitcher, window, cx);
        }
    }

    pub(super) fn open_quick_connect_from_input(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let parsed = parse_quick_connect_input_with_warnings(query);
        let Some(target) = parsed.target else { return false };
        self.open_quick_wizard(Some(&target), parsed.warnings, window, cx);
        true
    }

    pub(super) fn handle_quick_wizard(
        &mut self,
        action: OverlayAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use OverlayAction::*;
        if let QuickConnectHighlightIdentity(index) = action {
            if self.quick_connect.identity_dropdown_open && self.quick_connect.identity_active != index {
                self.quick_connect.identity_active = index;
                cx.notify();
            }
            return;
        }
        let (keys, identities) = self.quick_options();
        match action {
            QuickConnectClose => {
                self.quick_connect.open = false;
                self.quick_connect_password_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                if self.quick_connect.from_vault_search
                    && window.is_window_active()
                    && !self.app_locked
                    && !self.quick_switcher_open
                    && self.active_tab_id == VAULT_TAB_ID
                    && self.vault_nav_section == VaultNavSection::Hosts
                    && crate::chrome::vault::sidebar::VaultNavSidebarPrefs::for_window(window.window_handle().window_id(), cx).selected_plugin_page().is_none()
                {
                    self.vault_search_input.update(cx, |input, cx| input.focus(window, cx));
                }
            }
            QuickConnectDismissMenus => {
                self.quick_connect.handle_escape_child_menus();
            }
            QuickConnectSetProtocol(p) => self.select_quick_protocol(p, false, window, cx),
            QuickConnectSetAuthMethod(a) => {
                self.quick_connect.auth_method = a;
                self.quick_connect.error = None;
                if a == Auth::Password {
                    self.quick_connect_password_input.update(cx, |s,cx| s.focus(window,cx));
                }
            }
            QuickConnectSelectKey(k) => self.quick_connect.selected_key_id = Some(k),
            QuickConnectSetIdentityDropdown(open) => {
                self.quick_connect.identity_dropdown_open = open;
                self.quick_connect.identity_active = -1;
                if open {
                    if let Some(field) = &self.quick_connect.identity_search {
                        field.update(cx, |field, cx| field.focus(window, cx));
                    }
                }
            }
            QuickConnectToggleSaveMenu => {
                self.quick_connect.save_menu_open = !self.quick_connect.save_menu_open
            }
            QuickConnectToggleVncUsername => {
                self.quick_connect.vnc_username_open = !self.quick_connect.vnc_username_open
            }
            QuickConnectSelectIdentity(Some(id)) => {
                if let Some(i) = identities.iter().find(|i| i.id == id) {
                    self.quick_connect.selected_identity_id = Some(id);
                    self.quick_connect.auth_method = i.auth_method;
                    self.quick_connect.selected_key_id = i.key_id.clone();
                    self.quick_connect_username_input
                        .update(cx, |s, cx| s.set_value(i.username.clone(), window, cx));
                    let domain = i.domain.clone().unwrap_or_else(|| self.quick_connect.target_domain.clone());
                    self.quick_connect_domain_input.update(cx, |s, cx| s.set_value(domain, window, cx));
                    self.quick_connect_password_input
                        .update(cx, |s, cx| s.set_value("", window, cx));
                }
                self.quick_connect.identity_dropdown_open = false;
            }
            QuickConnectDetachIdentity | QuickConnectSelectIdentity(None) => {
                self.quick_connect.detach_identity();
                self.quick_connect_password_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                if matches!(action, QuickConnectSelectIdentity(None)) {
                    self.restore_quick_target_login(window, cx);
                    let open = self.quick_connect.identity_dropdown_open;
                    self.restore_quick_identity_label(window, cx);
                    self.quick_connect.identity_dropdown_open = open;
                    if let Some(input) = &self.quick_connect.identity_search {
                        input.update(cx, |s, cx| s.focus(window, cx));
                    }
                } else if self.quick_connect.step == QuickConnectStep::Auth {
                    self.quick_connect_password_input.update(cx, |s,cx| s.focus(window,cx));
                }
            }
            QuickConnectBack => {
                self.quick_connect.step_back();
                if self.quick_connect.step == QuickConnectStep::Username {
                    self.quick_connect_username_input.update(cx, |s,cx| s.focus(window,cx));
                }
            }
            QuickConnectToggleShowPassword => {
                self.quick_connect.show_password = !self.quick_connect.show_password;
                self.quick_connect_password_input.update(cx, |s, cx| {
                    s.set_masked(!self.quick_connect.show_password, window, cx)
                });
            }
            QuickConnectAddKey => {
                self.quick_connect.open = false;
                self.set_active_tab_id(VAULT_TAB_ID.into());
                self.vault_nav_section = VaultNavSection::Keychain;
                self.handle_vault_action(
                    VaultAction::Subpage(VaultSubpageAction::Keychain(KeychainAction::OpenAside(
                        crate::chrome::vault::keychain::KeychainAside::Generate,
                    ))), window, cx,
                );
            }
            QuickConnectContinue | QuickConnectConnect { .. } => {
                let hostname = self
                    .quick_connect_endpoint_input
                    .read(cx)
                    .value()
                    .trim()
                    .to_string();
                let username = self
                    .quick_connect_username_input
                    .read(cx)
                    .value()
                    .trim()
                    .to_string();
                let password = self
                    .quick_connect_password_input
                    .read(cx)
                    .value()
                    .to_string();
                let selected = identities
                    .iter()
                    .find(|i| Some(&i.id) == self.quick_connect.selected_identity_id.as_ref());
                if self.quick_connect.selected_identity_id.is_some()
                    && selected.is_none_or(|id| id.username.trim() != username)
                {
                    // The vault may have changed since the dropdown was rendered.
                    self.quick_connect.detach_identity();
                    self.quick_connect.error = Some(crate::chrome::i18n::Messages::current(cx)
                        .text("quickConnect.identity.unavailable").into());
                    cx.notify();
                    return;
                }
                if !self.quick_connect.can_proceed(
                    &hostname,
                    &username,
                    &password,
                    &keys,
                    &identities,
                ) {
                    return;
                }
                let Some(index) = QUICK_CONNECT_PROTOCOLS
                    .iter()
                    .position(|(p, _, _, _)| *p == self.quick_connect.protocol)
                else {
                    return;
                };
                let raw_port = self.quick_connect_ports[index].read(cx).value();
                // A custom low TCP port carried from another protocol into VNC
                // is already resolved. Only an edit in the VNC row denotes a display.
                let port = if raw_port.as_ref() == self.quick_connect.port.to_string() {
                    Some(self.quick_connect.port)
                } else {
                    edited_port(self.quick_connect.protocol, &raw_port)
                };
                let Some(port) = port else {
                    self.quick_connect.error = Some("Enter a valid port.".into());
                    cx.notify();
                    return;
                };
                self.quick_connect.port = port;
                let save = matches!(action, QuickConnectConnect { save: true });
                let usable =
                    is_quick_connect_identity_usable(selected, &keys, self.quick_connect.protocol);
                if self.quick_connect.step_continue(usable) {
                    let domain = self
                        .quick_connect_domain_input
                        .read(cx)
                        .value()
                        .trim()
                        .to_string();
                    let (username, domain) = self.quick_login_fields(username, domain);
                    if let Err(error) =
                        self.launch_quick_target(hostname, username, password, domain, save, cx)
                    {
                        self.quick_connect.error = Some(error);
                    } else {
                        self.quick_connect.open = false;
                        self.quick_connect_password_input
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        if self.active_tab_id == VAULT_TAB_ID
                            || crate::chrome::vault::is_quick_connect_input(
                                &self.vault_search_input.read(cx).value(),
                            )
                        {
                            self.vault_search_input
                                .update(cx, |s, cx| s.set_value("", window, cx));
                        }
                        // Hand off focus at launch, before a late connection can interrupt another task.
                        if let Some(ws) = self.workspace_controller.get_workspace(&self.active_tab_id) {
                            ws.update(cx, |ws, cx| ws.focus_active_pane(window, cx));
                        }
                    }
                } else if self.quick_connect.step == QuickConnectStep::Username {
                    self.quick_connect_username_input
                        .update(cx, |s, cx| s.focus(window, cx));
                } else if self.quick_connect.auth_method == Auth::Password {
                    self.quick_connect_password_input
                        .update(cx, |s, cx| s.focus(window, cx));
                }
            }
            _ => return,
        }
        if !self.quick_connect.open {
            self.quick_connect.identity_search = None;
        } else if !self.quick_connect.identity_dropdown_open {
            self.restore_quick_identity_label(window, cx);
        }
        cx.notify();
    }

    pub(super) fn launch_quick_target(
        &mut self,
        hostname: String,
        username: String,
        password: String,
        domain: String,
        save: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let protocol = self.quick_connect.protocol;
        if protocol == HostProtocol::Plugin {
            return Err("Plugin connections require a saved profile.".into());
        }
        let port = self.quick_connect.port;
        let identity_id = self.quick_connect.selected_identity_id.clone();
        let id = format!("quick-{}", uuid::Uuid::new_v4());
        let mut host = Host {
            id: id.clone(),
            label: hostname.clone(),
            hostname,
            username,
            port: Some(port),
            created_at: Some(chrono::Utc::now().timestamp_millis()),
            protocol: Some(ui_proto_to_domain(protocol)),
            ssh_input_compatibility: Some(false),
            identity_id: identity_id.clone(),
            auth_policy_version:Some(1),
            auth_method: Some(match self.quick_connect.auth_method {
                Auth::Password => HostAuthMethod::Password,
                Auth::Key => HostAuthMethod::Key,
                Auth::Certificate => HostAuthMethod::Certificate,
            }),
            identity_file_id: if identity_id.is_none()
                && self.quick_connect.auth_method != Auth::Password
            {
                self.quick_connect.selected_key_id.clone()
            } else {
                None
            },
            password: if identity_id.is_none()
                && self.quick_connect.auth_method == Auth::Password
                && !password.is_empty()
            {
                Some(password)
            } else {
                None
            },
            ..Default::default()
        };
        if protocol == HostProtocol::Rdp {
            host.os = "windows".into();
            host.distro = Some("windows".into());
            host.rdp_config = Some(netcatty_domain::models::RdpConfig {
                enabled: Some(true),
                port: Some(port),
                domain: (!domain.is_empty()).then_some(domain),
                ..Default::default()
            });
        }
        if protocol == HostProtocol::Vnc {
            host.vnc_config = Some(netcatty_domain::models::VncConfig {
                enabled: Some(true),
                port: Some(port),
                ..Default::default()
            });
        }
        // Electron's buildQuickConnectHost stores roaming transports as
        // SSH plus explicit flags. False is meaningful when a saved quick
        // host is later moved under a group with its own transport defaults.
        let ssh = matches!(protocol, HostProtocol::Ssh | HostProtocol::Mosh | HostProtocol::Et);
        if ssh || protocol == HostProtocol::Telnet {
            host.mosh_enabled = Some(protocol == HostProtocol::Mosh);
            host.et_enabled = Some(protocol == HostProtocol::Et);
            host.telnet_enabled = Some(protocol == HostProtocol::Telnet);
            host.et_port = (protocol == HostProtocol::Et).then_some(2022);
            host.telnet_port = (protocol == HostProtocol::Telnet).then_some(port);
            if ssh {
                host.protocol = Some(ui_proto_to_domain(HostProtocol::Ssh));
            }
        }
        if !save && ssh {
            if let Some(settings) = self
                .settings_runtime
                .as_ref()
                .map(|rt| &rt.settings().terminal_settings)
            {
                if protocol == HostProtocol::Ssh && settings.temporary_connections_network_device_mode {
                    host.device_type = Some("network".into());
                }
                if settings.temporary_connections_allow_legacy_algorithms {
                    host.legacy_algorithms = Some(true);
                }
            }
        }
        if !save {
            host.ephemeral = Some(true);
        }
        let entry = domain_host_to_ui(&host);
        let tab = WorkTabItem {
            id: format!("tab-{id}"),
            title: entry.label.clone(),
            kind: WorkTabKind::from_protocol(protocol),
            distro: host.distro.clone(),
            host_id: save.then_some(id.clone()),
            address: Some(entry.vault_card_subtitle()),
            status: SessionStatus::Connecting,
        };
        if save {
            let vault = self
                .vault_runtime
                .as_mut()
                .ok_or("The vault is unavailable.")?;
            let password=host.password.take();
            vault.save_host_form_with_password(host,password).map_err(|e|e.to_string())?;
            self.ungrouped_hosts.push(entry);
        } else {
            self.transient_hosts.insert(tab.id.clone(), host);
        }
        self.tabs.push(tab.clone());
        self.set_active_tab_id(tab.id.clone());
        self.ensure_live_session_for_tab(&tab, cx);
        self.persist_session_tabs(cx);
        Ok(())
    }

    // Check the original record before applying session overrides or group defaults.
    // A blocked profile is still present: treating it as missing permits address fallback.
    pub(super) fn host_execution_error(&self, tab: &str, id: &str) -> Option<&'static str> {
        let vault = self.vault_runtime.as_ref();
        let saved = vault.and_then(|v| v.find_domain_host(id));
        let transient = self.transient_hosts.get(tab).filter(|h| h.id == id);
        if let Some(reason) = saved.and_then(Host::desktop_execution_error)
            .or_else(|| transient.and_then(Host::desktop_execution_error))
        {
            return Some(reason);
        }
        let host = if self.selected_protocol_ports.contains_key(tab) { saved.or(transient) } else { transient.or(saved) }?;
        let payload = vault?.payload();
        let inherited;
        let chain = if host.group.is_some() && payload.group_configs.iter().any(|group| group.host_chain.is_some()) {
            inherited = netcatty_domain::host_tree::resolve_effective_host(host, &payload.group_configs, None);
            inherited.host.host_chain.as_ref()
        } else {
            host.host_chain.as_ref()
        }?;
        chain.host_ids.iter().find_map(|hop| {
            payload.hosts.iter().find(|h| h.id == *hop)?.desktop_execution_error()
        })
    }

    // Pinned connections can still reference a previous route after a vault edit.
    pub(super) fn ssh_execution_error(&self, config: &netcatty_transport::SshConnectConfig) -> Option<&'static str> {
        let vault = self.vault_runtime.as_ref()?;
        std::iter::once(config).chain(&config.jump_chain).find_map(|hop| {
            vault.find_domain_host(hop.vault_host_id.as_deref()?)?.desktop_execution_error()
        })
    }

    pub(super) fn session_host(&self, tab: &str, host_id: &str) -> Option<std::borrow::Cow<'_, Host>> {
        let transient = self.transient_hosts.get(tab).filter(|host| host.id == host_id);
        let saved = self.vault_runtime.as_ref().and_then(|vault| vault.find_domain_host(host_id));
        // A stale protocol override must never turn a saved provider into a built-in transport.
        if let Some(host) = saved.filter(|h| matches!(h.protocol, Some(netcatty_domain::models::HostProtocol::Plugin(_)))) {
            return Some(std::borrow::Cow::Borrowed(host));
        }
        if let Some((host, (protocol, port))) = saved.zip(self.selected_protocol_ports.get(tab))
            .filter(|_| transient.is_some())
        {
            return Some(std::borrow::Cow::Owned(super::host_protocol::session_override(
                host.clone(), *protocol, *port,
            )));
        }
        transient.or(saved).map(std::borrow::Cow::Borrowed)
    }

    pub(super) fn resolved_session_host(&self, tab: &str, host_id: &str) -> Option<Host> {
        let raw = self.session_host(tab, host_id)?;
        if matches!(raw.protocol, Some(netcatty_domain::models::HostProtocol::Plugin(_))) {
            // No group credentials, jump hosts, proxies, local shell or startup command.
            let mut host = raw.into_owned();
            netcatty_domain::plugin_connection::strip_builtin_fields(&mut host);
            host.startup_command = None;
            host.local_shell = None;
            host.local_shell_name = None;
            return Some(host);
        }
        let groups=match self.vault_runtime.as_ref().map(|v|v.connection_groups(raw.group.as_deref().unwrap_or_default())).transpose(){
            Ok(groups)=>groups.unwrap_or_default(),
            Err(error)=>{toast_error(error.to_string(),None);return None;}
        };
        Some(netcatty_domain::host_tree::resolve_connection_host(
            raw.as_ref(),
            &groups,
            self.effective_default_proxy_profile_id(),
            self.vault_runtime.as_ref()
                .map(|vault| vault.payload().proxy_profiles.as_slice())
                .unwrap_or_default(),
        ))
    }

    pub(super) fn read_identity_password(&self,identity:&netcatty_domain::models::Identity)->Option<String>{
        match self.vault_runtime.as_ref()?.identity_password(identity){
            Ok(password)=>password,Err(error)=>{toast_error(error.to_string(),None);None}
        }
    }

    pub(super) fn quick_session_password(&self, tab: &str, host_id: &str) -> Option<String> {
        let host = self.resolved_session_host(tab, host_id)?;
        self.resolved_login_password(&host, Some(host_id))
    }

    // A saved session may resolve a separate local secret. An unsaved editor
    // probe must use only its identity or its effective draft password.
    pub(super) fn resolved_login_password(&self, host: &Host, saved_id: Option<&str>) -> Option<String> {
        if host.protocol.as_ref().is_some_and(|protocol| protocol.built_in().is_none() || protocol.as_str() == "serial") {
            return None;
        }
        if let Some(identity) = host.identity_id.as_ref().and_then(|id| {
            self.vault_runtime
                .as_ref()?
                .payload()
                .identities
                .iter()
                .find(|i| i.id == *id)
        }) {
            match self.vault_runtime.as_ref()?.identity_password(identity) {
                Ok(Some(password)) => return Some(password),
                Ok(None) => {}
                Err(error) => { toast_error(error.to_string(), None); return None; }
            }
        }
        host.password.clone()
            .or_else(|| saved_id.and_then(|id| self.resolve_host_password(id)))
            .filter(|password| !password.is_empty())
    }

    pub(super) fn terminal_destination_launch(
        &self,
        tab: &str,
        entry: &HostEntry,
        host: Option<&Host>,
    ) -> Option<TerminalLaunchSpec> {
        let mut entry = entry.clone();
        if let Some(host) = host {
            if let Some(reason) = host.desktop_execution_error().or_else(|| self.host_execution_error(tab, &entry.id)) {
                toast_error(reason, None);
                return None;
            }
            let protocol = netcatty_domain::protocol::resolve_terminal_protocol(host);
            if protocol.built_in().is_none() {
                return TerminalLaunchSpec::plugin(host);
            }
            let effective = HostProtocol::from_name(protocol.as_str())?;
            if effective == HostProtocol::Local && host.protocol.as_ref().is_none_or(|p| p.as_str() == "ssh") {
                let mut config = LocalPtyConfig::default();
                crate::runtime::local_shell::configure_ssh_localhost(
                    &mut config, Some(host), self.settings_runtime.as_ref(),
                );
                return Some(TerminalLaunchSpec::Local(config));
            }
            entry.protocol = effective;
        }
        self.terminal_launch_for_host(tab, &entry, self.quick_session_password(tab, &entry.id))
    }

    pub(super) fn terminal_host_endpoint(host: &Host) -> SessionNetworkTarget {
        SessionNetworkTarget {
            hostname: host.hostname.clone(),
            username: host.username.clone(),
            port: host.port,
        }
    }

    pub(super) fn terminal_launch_for_host(
        &self,
        tab: &str,
        entry: &HostEntry,
        password: Option<String>,
    ) -> Option<TerminalLaunchSpec> {
        if let Some(reason) = self.host_execution_error(tab, &entry.id) {
            toast_error(reason, None);
            return None;
        }
        // Built-in-only callers (file transfer, tunnels, key export) cannot open a plugin host.
        if self.session_host(tab, &entry.id).is_some_and(|host| {
            host.protocol.as_ref().is_some_and(|protocol| protocol.built_in().is_none())
        }) {
            return None;
        }
        let chain = self.resolved_session_host(tab, &entry.id)
            .and_then(|host| host.host_chain)
            .map(|chain| chain.host_ids)
            .unwrap_or_default();
        match entry.protocol {
            HostProtocol::Mosh if !chain.is_empty() => {
                toast_error("Mosh does not support jump host chains. Use SSH for this host or remove the jump hosts from this connection.", None);
                return None;
            }
            HostProtocol::Et if chain.len() > 1 => {
                toast_error("EternalTerminal currently supports at most one jump host in Netcatty.", None);
                return None;
            }
            _ => {}
        }
        if matches!(entry.protocol, HostProtocol::Ssh | HostProtocol::Et) {
            let mut seen = std::collections::HashSet::from([entry.id.as_str()]);
            let invalid: Vec<_> = chain.iter().filter(|id| {
                !seen.insert(id.as_str()) || !self.session_host("", id).is_some_and(|host|
                    netcatty_domain::protocol::can_serve_as_ssh_jump_host(host.protocol.as_ref()))
            }).map(String::as_str).collect();
            if !invalid.is_empty() {
                let suffix = if invalid.len() > 2 { format!(" +{}", invalid.len() - 2) } else { String::new() };
                let listed = invalid[..invalid.len().min(2)].join(", ");
                toast_error(format!("A configured jump host is missing. Open host settings and repair the jump host chain. ({listed}{suffix})"), None);
                return None;
            }
        }
        // Only the first socket is dialed locally. Its gateway proxy takes
        // precedence before we resolve the destination's fallback credentials.
        let mut hops = Vec::with_capacity(chain.len());
        if entry.protocol == HostProtocol::Ssh {
            for id in &chain {
                let (hop, _) = self.find_host_with_group(id)?;
                let mut hop = hop.clone();
                hop.protocol = HostProtocol::Ssh;
                let password = self.quick_session_password("", id);
                let TerminalLaunchSpec::Ssh(hop_cfg) = self.launch_for_one_host("", &hop, password, false)? else {
                    return None;
                };
                hops.push(hop_cfg);
            }
        }
        let gateway_proxy = hops.first().is_some_and(|hop| hop.proxy.is_some());
        let mut spec = self.launch_for_one_host(tab, entry, password.clone(), gateway_proxy)?;
        if matches!(spec, TerminalLaunchSpec::Mosh(_) | TerminalLaunchSpec::EternalTerminal(_)) {
            let mut target = entry.clone();
            target.protocol = HostProtocol::Ssh;
            let TerminalLaunchSpec::Ssh(ssh) = self.terminal_launch_for_host(tab, &target, password)? else {
                return None;
            };
            // The SSH handshake can traverse a proxy, but the subsequent UDP or ET
            // socket cannot. Never begin the handshake for an unsupported route.
            // Normal resolution filters deleted profile IDs. An explicit saved
            // selection must not silently become a direct roaming connection.
            let missing_profile = |tab: &str, id: &str| {
                self.session_host(tab, id).is_some_and(|host| {
                    host.direct_proxy != Some(true)
                        && host.proxy_profile_id.as_deref().is_some_and(|id| !id.is_empty())
                })
            };
            if (ssh.proxy.is_none() && missing_profile(tab, &entry.id))
                || chain.iter().zip(&ssh.jump_chain).any(|(id, hop)| {
                    hop.proxy.is_none() && missing_profile("", id)
                })
            {
                toast_error("Saved proxy is missing. Open host settings and select a valid proxy.", None);
                return None;
            }
            if ssh.proxy.is_some() || ssh.jump_chain.iter().any(|hop| hop.proxy.is_some()) {
                let reason = match spec {
                    TerminalLaunchSpec::Mosh(_) => "Mosh does not support proxy connections. Use SSH for this host or remove the proxy from this connection.",
                    _ => "EternalTerminal does not currently support Netcatty proxy settings. Use SSH or remove the proxy for this host.",
                };
                toast_error(reason, None);
                return None;
            }
            match &mut spec {
                TerminalLaunchSpec::Mosh(c) => {
                    c.username.clone_from(&ssh.username);
                    c.port = ssh.port;
                    c.ssh_identity_file = ssh.keys.first()
                        .and_then(|key| key.private_key_path.as_deref())
                        .map(|path| path.to_string_lossy().into_owned());
                    c.ssh = Some(Box::new(ssh));
                }
                TerminalLaunchSpec::EternalTerminal(c) => {
                    c.username.clone_from(&ssh.username);
                    c.ssh_port = Some(ssh.port);
                    c.jump_et_port = chain.first().and_then(|id| self.resolved_session_host("", id))
                        .and_then(|h| h.et_port);
                    c.ssh = Some(Box::new(ssh));
                }
                _ => unreachable!(),
            }
        }
        if let TerminalLaunchSpec::Ssh(config) = &mut spec {
            for (id, mut hop_cfg) in chain.iter().zip(hops) {
                // Only the broader legacy flag can be inherited from the destination.
                // Restrictive overrides and skip-ECDSA always belong to the hop itself.
                if self.resolved_session_host("", id).and_then(|h| h.legacy_algorithms).is_none() {
                    hop_cfg.legacy_algorithms = config.legacy_algorithms;
                }
                config.jump_chain.push(hop_cfg);
            }
        }
        Some(spec)
    }

    fn launch_for_one_host(
        &self,
        tab: &str,
        entry: &HostEntry,
        password: Option<String>,
        gateway_proxy: bool,
    ) -> Option<TerminalLaunchSpec> {
        let mut spec = launch_spec_from_host(entry, password)?;
        if let TerminalLaunchSpec::Ssh(config) = &mut spec {
            let settings = self.settings_runtime.as_ref().map(|s| &s.settings().terminal_settings);
            config.keepalive_interval_secs = settings.map_or(30, |s| s.keepalive_interval);
            config.keepalive_count_max = settings.map_or(10, |s| s.keepalive_count_max);
        }
        let Some(host) = self.resolved_session_host(tab, &entry.id) else {
            // A saved host that failed to resolve (e.g. locked group credentials)
            // must not be retried as a bare address without its route.
            return self.session_host(tab, &entry.id).is_none().then_some(spec);
        };
        let payload = self.vault_runtime.as_ref().map(|v| v.payload());
        let has_password = matches!(&spec, TerminalLaunchSpec::Ssh(config) if config.password.as_deref().is_some_and(|value| !value.is_empty()));
        let login = netcatty_domain::ssh_auth::resolve(&host,
            payload.map(|data| data.keys.as_slice()).unwrap_or_default(),
            payload.map(|data| data.identities.as_slice()).unwrap_or_default(),has_password);
        let key = login.key;
        let primary=host.protocol.as_ref().map(|p|p.as_str()).unwrap_or("ssh");
        match &mut spec {
            TerminalLaunchSpec::Ssh(c) => {
                let transport_host =
                    netcatty_domain::protocol::suppress_device_type_for_shell_transport(host.clone());
                c.is_network_device =
                    netcatty_domain::protocol::is_terminal_network_device(&transport_host);
                c.terminal_charset = host.charset.clone();
                c.input_compatibility = host.ssh_input_compatibility.unwrap_or(primary == "ssh");
                c.port = super::host_protocol::ssh_dial_port(&host);
                c.vault_label = Some(host.label.clone()).filter(|label| !label.is_empty());
                c.vault_host_id = self.vault_runtime.as_ref().and_then(|store| store.find_domain_host(&host.id)).map(|saved| saved.id.clone());
                use netcatty_transport::SshAuthMethod as Method;
                c.auth_method = match login.method {
                    HostAuthMethod::Key => Method::Key,
                    HostAuthMethod::Certificate => Method::Certificate,
                    HostAuthMethod::Password => Method::Password,
                    HostAuthMethod::Auto => Method::Auto,
                };
                let agent = netcatty_domain::ssh_auth::agent_selection(&host, &login);
                c.use_ssh_agent = agent.enabled;
                // Auto can consult an agent implicitly. Only an explicit login opt-in
                // carried these directives to Electron's agent preparation.
                if agent.enabled && host.use_ssh_agent == Some(true) {
                    c.add_keys_to_agent = host.effective_add_keys_to_agent().map(|v| v.eq_ignore_ascii_case("yes"));
                    c.use_keychain = host.effective_use_keychain();
                }
                c.identities_only = agent.restricted;
                c.agent_public_keys = agent.public_keys;
                c.identity_agent = agent.identity_agent;
                c.agent_forwarding = host.agent_forwarding.unwrap_or(c.agent_forwarding);
                c.x11_forwarding = host.x11_forwarding.unwrap_or(c.x11_forwarding);
                c.x11_display = host
                    .x11_display
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .or_else(|| {
                        self.settings_runtime
                            .as_ref()
                            .map(|s| s.settings().terminal_settings.x11_display.trim().to_owned())
                            .filter(|s| !s.is_empty())
                    });
                if let Some(passphrases) = self
                    .vault_runtime
                    .as_ref()
                    .and_then(|v| v.load_passphrase_file().ok())
                {
                    c.default_key_passphrases = passphrases;
                }
                c.totp_auto_submit=host.totp.as_ref().and_then(|t|t.auto_submit);
                c.totp_prompt_pattern=host.totp.as_ref().and_then(|t|t.prompt_pattern.clone());
                c.totp_secret = host
                    .totp
                    .as_ref()
                    .map(|t| t.uri.clone())
                    .filter(|v| !v.is_empty() && !v.starts_with("enc:v1:"));
                c.legacy_algorithms = host.legacy_algorithms.unwrap_or(c.legacy_algorithms);
                c.skip_ecdsa_host_key = host.skip_ecdsa_host_key.unwrap_or(c.skip_ecdsa_host_key);
                if host.keepalive_override==Some(true){
                    c.keepalive_interval_secs=host.keepalive_interval.unwrap_or(c.keepalive_interval_secs);
                    c.keepalive_count_max=host.keepalive_count_max.unwrap_or(c.keepalive_count_max);
                }
                let timeout=|seconds:Option<u32>,fallback|seconds.filter(|s|(1..=3600).contains(s)).map(u64::from).unwrap_or(fallback);
                c.connect_timeout_secs=timeout(host.ssh_tcp_connect_timeout_seconds,c.connect_timeout_secs);
                c.auth_timeout_secs=timeout(host.ssh_auth_ready_timeout_seconds,c.auth_timeout_secs);
                c.algorithms=host.algorithms.as_ref().map(|a|netcatty_transport::types::HostAlgorithmOverrides{kex:a.kex.clone(),cipher:a.cipher.clone(),hmac:a.hmac.clone(),server_host_key:a.server_host_key.clone(),compress:a.compress.clone()});
                c.sftp_sudo = host.sftp_sudo.unwrap_or(false);
                c.sftp_file_protocol = Self::sftp_file_protocol(Some(&host));
                c.env=host.environment_variables.as_deref().unwrap_or_default().iter().map(|v|(v.name.clone(),v.value.clone())).collect();
                c.startup_command=host.startup_command.clone();
                c.requires_mfa = host.requires_mfa.unwrap_or(false);
                c.proxy = match self.route_proxy(&host, gateway_proxy) {
                    Ok(proxy) => proxy,
                    Err(error) => {
                        toast_error(error, None);
                        return None;
                    }
                };
                c.username = if login.username.is_empty() { "root".into() } else { login.username.to_owned() };
                if let Some(k) = key {
                    c.keys.push(netcatty_transport::SshKeyMaterial {
                        key_id: Some(k.id.clone()),
                        label: k.label.clone(),
                        private_key_pem: (k.source != netcatty_domain::models::KeySource::Reference && !k.private_key.is_empty()).then(|| k.private_key.clone()),
                        private_key_path: k.file_path.as_ref().filter(|p| k.source == netcatty_domain::models::KeySource::Reference && !p.is_empty()).map(PathBuf::from),
                        certificate_openssh: k.certificate.clone(),
                        passphrase: if k.save_passphrase == Some(false) {
                            None
                        } else {
                            k.passphrase.clone().or_else(|| {
                                let vault = self.vault_runtime.as_ref()?;
                                vault.load_secret(&format!("key:{}:passphrase", k.id)).ok().flatten()
                                    .or_else(|| {
                                        let path = k.file_path.as_deref().filter(|_| k.source == netcatty_domain::models::KeySource::Reference)?;
                                        vault.load_default_key_passphrase(path).ok().flatten()
                                    })
                            }).filter(|p| !p.is_empty() && !netcatty_domain::credentials::is_encrypted_credential_placeholder(Some(p)))
                        },
                    });
                }
                // Electron only offers IdentityFile fallbacks when no key was selected.
                // Even a missing explicit key must not unlock an unrelated file on this device.
                let use_paths = login.method != HostAuthMethod::Password && login.key_id.is_none();
                for path in host.identity_file_paths.iter().flatten().filter(|_| use_paths) {
                    let passphrase = self.vault_runtime.as_ref().and_then(|vault| vault.load_default_key_passphrase(path).ok().flatten());
                    let path = PathBuf::from(path);
                    if !c
                        .keys
                        .iter()
                        .any(|key| key.private_key_path.as_ref() == Some(&path))
                    {
                        c.keys.push(netcatty_transport::SshKeyMaterial {
                            key_id: None,
                            label: path.to_string_lossy().into_owned(),
                            private_key_pem: None,
                            private_key_path: Some(path),
                            certificate_openssh: None,
                            passphrase,
                        });
                    }
                }
            }
            TerminalLaunchSpec::Telnet(config) => {
                config.openvpn = match self.connection_proxy(&host) {
                    Ok(proxy) => proxy.filter(|p| p.kind == netcatty_transport::types::ProxyKind::OpenVpn),
                    Err(error) => {
                        toast_error(error, None);
                        return None;
                    }
                };
                config.terminal_charset = host.charset.clone();
                config.startup_command = host.startup_command.clone();
                config.port = super::host_protocol::protocol_port(&host, "telnet")
                    .or(host.telnet_port)
                    .or(if primary == "telnet" { host.port } else { None })
                    .unwrap_or(23);

                let selected_id = host.telnet_identity_id.as_deref().filter(|id| !id.is_empty());
                let identity = selected_id.and_then(|id| {
                    payload?.identities.iter().find(|identity| identity.id == id)
                });
                if selected_id.is_some() && identity.is_none() {
                    toast_error(
                        "Telnet identity is missing. Open host settings and select a valid identity.",
                        None,
                    );
                    return None;
                }

                let username = identity.map(|identity| identity.username.as_str())
                    .or(host.telnet_username.as_deref())
                    .unwrap_or(&host.username)
                    .trim();
                config.username = (!username.is_empty()).then(|| username.to_owned());
                if let Some(identity) = identity {
                    config.password = self.read_identity_password(identity);
                    if config.username.is_none() || config.password.is_none() {
                        toast_error(
                            "Telnet identity must include a username and password. Open host settings and select a password identity.",
                            None,
                        );
                        return None;
                    }
                } else {
                    let password = if host.extras.contains_key("gpuiTelnetPassword") {
                        match self.vault_runtime.as_ref()?.host_telnet_password(&host) {
                            Ok(password) => password,
                            Err(error) => {
                                toast_error(error.to_string(), None);
                                return None;
                            }
                        }
                    } else {
                        host.telnet_password.clone()
                    };
                    if let Some(password) = password {
                        config.password = Some(password);
                    }
                }
                if netcatty_domain::credentials::is_encrypted_credential_placeholder(config.password.as_deref()) {
                    toast_error(
                        "Saved credentials cannot be decrypted on this device. Please re-enter and save them again.",
                        None,
                    );
                    return None;
                }
            }
            TerminalLaunchSpec::Local(c)=>{
                crate::runtime::local_shell::configure(c,Some(&host),self.settings_runtime.as_ref());
                c.startup_command=host.startup_command.clone();
            }
            TerminalLaunchSpec::Serial(c) => {
                if let Err(message) = crate::runtime::serial_device::configure_host_login(c, &host, self.vault_runtime.as_ref()) {
                    toast_error(message, None);
                    return None;
                }
                if let Some(device) = &host.serial_config {
                    if let Err(message) = crate::runtime::serial_device::apply(c, device) {
                        toast_error(message, None);
                        return None;
                    }
                }
                crate::runtime::serial_device::configure_backspace(c, Some(&host));
            }
            TerminalLaunchSpec::Mosh(c) => {
                c.mosh_server_path=host.mosh_server_path.clone();
                if let Some(ports) = host
                    .mosh_ports
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let normalized = ports.replace('-', ":");
                    c.extra_args.push("-p".into());
                    c.extra_args.push(normalized);
                }
            }
            TerminalLaunchSpec::EternalTerminal(c) => {
                c.et_port = host.et_port.unwrap_or(2022);
            }
            _ => {}
        }
        Some(spec)
    }


}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "quick_connect_tests.rs"]
mod interaction_tests;

#[cfg(all(test, feature = "ui-tests"))]
#[path = "plugin_terminal_tests.rs"]
mod plugin_terminal_tests;
