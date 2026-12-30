use super::*;
use netcatty_domain::launch_args::{collect_launch_intents, LaunchIntent};

pub(super) fn startup_intents() -> Vec<LaunchIntent> {
    // Never substitute a replacement character into a destination or credential.
    let Ok(args) = std::env::args_os()
        .map(|arg| arg.into_string())
        .collect::<Result<Vec<_>, _>>()
    else {
        return vec![];
    };
    collect_launch_intents(&args)
}

#[cfg(any(test, target_os = "macos", target_os = "linux"))]
fn scheme_link(raw_url: String) -> LaunchIntent {
    LaunchIntent {
        raw_url,
        via_command_line: false,
        tab_name: None,
    }
}

use netcatty_domain::deep_link::{
    build_telnet_deep_link_ephemeral_host, host_opens_sftp_panel, parse_jms_deep_link_result,
    parse_ssh_deep_link, parse_telnet_deep_link, plan_ssh_deep_link, JmsDeepLinkParse,
    SshDeepLinkPlan,
};
use netcatty_domain::models::Host;

impl NetcattyShell {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(crate) fn enqueue_ssh_link(&mut self, url: String, cx: &mut Context<Self>) {
        self.enqueue_launch_intents(vec![scheme_link(url)], cx);
    }

    #[cfg(any(windows, test, target_os = "linux", target_os = "macos"))]
    pub(crate) fn enqueue_launch_intents(
        &mut self,
        intents: Vec<LaunchIntent>,
        cx: &mut Context<Self>,
    ) {
        self.cancel_startup_landing();
        self.pending_deep_links.extend(intents);
        cx.notify();
    }

    /// Drain `ssh://` / `jms://` / `telnet://` links queued at startup or while the app lock is up.
    /// The actual connect runs after this frame so it does not nest inside render.
    pub(super) fn schedule_pending_deep_links(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.window_role != ShellWindowRole::Primary
            || self.app_locked
            || self.pending_deep_links.is_empty()
        {
            return;
        }
        self.cancel_startup_landing();
        let urls = std::mem::take(&mut self.pending_deep_links);
        let shell = cx.weak_entity();
        let handle = window.window_handle();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = shell.update(cx, |shell, cx| shell.drain_deep_links(urls, window, cx));
            });
        });
    }

    fn drain_deep_links(
        &mut self,
        urls: Vec<LaunchIntent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_locked {
            let mut queued = urls;
            queued.append(&mut self.pending_deep_links);
            self.pending_deep_links = queued;
            return;
        }
        for url in urls {
            self.dispatch_intent(url, window, cx);
        }
    }

    #[cfg(test)]
    pub(super) fn dispatch_deep_link_url(
        &mut self,
        raw_url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch_intent(scheme_link(raw_url.to_owned()), window, cx);
    }

    fn dispatch_intent(
        &mut self,
        intent: LaunchIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.window_role != ShellWindowRole::Primary {
            return;
        }
        let trimmed = intent.raw_url.trim();
        if trimmed.is_empty() {
            return;
        }
        self.cancel_startup_landing();
        if self.app_locked {
            self.pending_deep_links.push(intent);
            return;
        }
        let tab_name = intent
            .tab_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("ssh://") {
            self.dispatch_ssh_deep_link(trimmed, intent.via_command_line, tab_name, window, cx);
        } else if lower.starts_with("jms://") {
            self.dispatch_jms_deep_link(trimmed, cx);
        } else if lower.starts_with("telnet://") {
            self.dispatch_telnet_deep_link(trimmed, intent.via_command_line, tab_name, cx);
        }
    }

    fn dispatch_telnet_deep_link(
        &mut self,
        raw_url: &str,
        explicit: bool,
        title: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        // The visible setting controls both protocols. Also respect an older
        // profile's explicit opt-out for Telnet.
        let enabled = explicit
            || (self.deep_link_flag("sshDeepLinkEnabled", true)
                && self.deep_link_flag("telnetDeepLinkEnabled", true));
        if !enabled {
            return;
        }
        let Some(target) = parse_telnet_deep_link(raw_url) else {
            crate::chrome::overlays::toast_warning(
                netcatty_ui::i18n::Messages::current(cx).text("deepLink.telnet.invalid"),
                None,
            );
            return;
        };
        let id = format!("deep-telnet-{}", uuid::Uuid::new_v4());
        let now = chrono::Utc::now().timestamp_millis();
        let saved = self.vault_runtime.as_ref().and_then(|vault| {
            let payload = vault.payload();
            let effective = payload.hosts.iter().map(|host| {
                let mut view = netcatty_domain::host_tree::resolve_effective_host(
                    host,
                    &payload.group_configs,
                    self.effective_default_proxy_profile_id(),
                )
                .host;
                if let Some(port) = super::host_protocol::protocol_port(&view, "telnet") {
                    view.telnet_port = Some(port);
                }
                view
            });
            netcatty_domain::deep_link::telnet::unique_match(
                effective,
                &payload.identities,
                &target,
            )
        });
        let (host, persistent) = match saved {
            Some(host) => (
                netcatty_domain::deep_link::telnet::connection(host, &target, &id, now),
                target.password.is_none(),
            ),
            None => (
                build_telnet_deep_link_ephemeral_host(&target, &id, now),
                false,
            ),
        };
        self.launch_deep_link_host(host, persistent, title, cx);
    }

    fn dispatch_ssh_deep_link(
        &mut self,
        raw_url: &str,
        explicit: bool,
        title: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let enabled = explicit || self.deep_link_flag("sshDeepLinkEnabled", true);
        if !enabled {
            return;
        }
        let Some(target) = parse_ssh_deep_link(raw_url) else {
            crate::chrome::overlays::toast_warning(
                netcatty_ui::i18n::Messages::current(cx).text("deepLink.ssh.invalid"),
                None,
            );
            return;
        };
        let id = format!("deep-{}", uuid::Uuid::new_v4());
        let now = chrono::Utc::now().timestamp_millis();
        let plan = self.plan_incoming_ssh(&target, &id, now);
        match plan {
            SshDeepLinkPlan::ConnectSaved(host) => {
                self.launch_deep_link_host(host, true, title, cx)
            }
            SshDeepLinkPlan::ConnectEphemeral(host) => {
                self.launch_deep_link_host(host, false, title, cx)
            }
            SshDeepLinkPlan::OpenDraft(mut host) => {
                if let Some(title) = title {
                    host.label = title.into();
                }
                self.open_ssh_deep_link_draft(host, window, cx);
            }
        }
    }

    fn dispatch_jms_deep_link(&mut self, raw_url: &str, cx: &mut Context<Self>) {
        if !self.deep_link_flag("jmsDeepLinkEnabled", false) {
            return;
        }
        let messages = netcatty_ui::i18n::Messages::current(cx);
        match parse_jms_deep_link_result(raw_url) {
            JmsDeepLinkParse::Invalid => {
                crate::chrome::overlays::toast_warning(messages.text("deepLink.jms.invalid"), None);
            }
            JmsDeepLinkParse::UnsupportedProtocol { protocol } => {
                crate::chrome::overlays::toast_warning(
                    messages.format("deepLink.jms.unsupported", &[("protocol", &protocol)]),
                    None,
                );
            }
            JmsDeepLinkParse::Target(target) => {
                let mode = self.settings_runtime.as_ref()
                    .and_then(|runtime| runtime.settings().extras.get("systemPrefs"))
                    .and_then(|prefs| prefs.get("jumpServerRdpLaunchMode"))
                    .and_then(|value| value.as_str());
                if self.system_desktop.should_open_jms(mode, &target) {
                    self.launch_jms_system_rdp(target, cx);
                    return;
                }
                let host = netcatty_domain::deep_link::build_jms_deep_link_ephemeral_host(
                    &target,
                    &format!("deep-{}", uuid::Uuid::new_v4()),
                    chrono::Utc::now().timestamp_millis(),
                );
                self.launch_deep_link_host(host, false, None, cx);
            }
        }
    }

    fn plan_incoming_ssh(
        &self,
        target: &netcatty_domain::deep_link::SshDeepLinkTarget,
        id: &str,
        now: i64,
    ) -> SshDeepLinkPlan {
        let Some(vault) = &self.vault_runtime else {
            return plan_ssh_deep_link(target, None, None, id, now);
        };
        let payload = vault.payload();
        let default_proxy = self.effective_default_proxy_profile_id();
        let views: Vec<Host> = payload
            .hosts
            .iter()
            .map(|host| {
                let mut effective = netcatty_domain::host_tree::resolve_effective_host(
                    host,
                    &payload.group_configs,
                    default_proxy,
                )
                .host;
                let login = netcatty_domain::ssh_auth::resolve(
                    &effective,
                    &payload.keys,
                    &payload.identities,
                    effective
                        .password
                        .as_ref()
                        .is_some_and(|password| !password.is_empty()),
                );
                if !login.username.is_empty() {
                    effective.username = login.username.to_string();
                }
                effective
            })
            .collect();
        let matched = netcatty_domain::deep_link::find_ssh_deep_link_host(&views, target).cloned();
        let original = matched.as_ref().and_then(|matched| {
            payload
                .hosts
                .iter()
                .find(|host| host.id == matched.id)
                .cloned()
        });
        plan_ssh_deep_link(target, matched.as_ref(), original.as_ref(), id, now)
    }

    fn deep_link_flag(&self, key: &str, default: bool) -> bool {
        self.settings_runtime
            .as_ref()
            .and_then(|runtime| runtime.settings().extras.get("systemPrefs"))
            .and_then(|prefs| prefs.get(key))
            .and_then(|value| value.as_bool())
            .unwrap_or(default)
    }

    fn launch_deep_link_host(
        &mut self,
        host: Host,
        saved_vault_host: bool,
        title: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let opens_sftp = host_opens_sftp_panel(&host);
        let id = host.id.clone();
        let entry = crate::runtime::vault_runtime::domain_host_to_ui(&host);
        let kind = WorkTabKind::from_protocol(entry.protocol);
        let host_id = if saved_vault_host || matches!(kind, WorkTabKind::Rdp | WorkTabKind::Vnc) {
            Some(id)
        } else {
            None
        };
        let tab = WorkTabItem {
            id: format!("tab-{}", uuid::Uuid::new_v4()),
            title: title.unwrap_or(&entry.label).to_owned(),
            kind,
            distro: host.distro.clone(),
            host_id,
            address: Some(entry.vault_card_subtitle()),
            status: SessionStatus::Connecting,
        };
        self.transient_hosts.insert(tab.id.clone(), host);
        self.tabs.push(tab.clone());
        self.set_active_tab_id(tab.id.clone());
        self.ensure_live_session_for_tab(&tab, cx);
        if opens_sftp {
            self.side_panel_state.open_tool(SidePanelTool::Sftp);
        }
        self.persist_session_tabs(cx);
        cx.notify();
    }

    fn open_ssh_deep_link_draft(
        &mut self,
        draft: Host,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_tab(VAULT_TAB_ID.into(), window, cx);
        let previous = self.vault_nav_section;
        if previous != VaultNavSection::Hosts {
            self.close_vault_subpage_transient_state(previous, cx);
            self.vault_nav_section = VaultNavSection::Hosts;
        }
        self.vault_selected_group_path = None;
        self.sync_host_editor_surface(cx);
        self.vault_dropdown = None;
        self.open_vault_aside(VaultAsideKind::Host, cx);
        self.aside_editing_host_id = None;
        self.aside_protocol = HostProtocol::Ssh;
        self.aside_group = String::new();
        let port = draft.port.unwrap_or(22).to_string();
        self.aside_label_input.update(cx, |input, cx| {
            input.set_value(draft.label.clone(), window, cx)
        });
        self.aside_hostname_input.update(cx, |input, cx| {
            input.set_value(draft.hostname.clone(), window, cx)
        });
        self.aside_port_input
            .update(cx, |input, cx| input.set_value(port, window, cx));
        self.aside_username_input.update(cx, |input, cx| {
            input.set_value(draft.username.clone(), window, cx)
        });
        self.aside_password_input
            .update(cx, |input, cx| input.set_value(String::new(), window, cx));
        self.aside_domain_input
            .update(cx, |input, cx| input.set_value(String::new(), window, cx));
        let known_hosts = self.all_host_labels();
        HostAsideInteractiveState::reset_for_host(Vec::new(), None, known_hosts, window, cx);
        self.hydrate_host_form(Some(&draft), window, cx);
        cx.notify();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests;
