//! Each mounted remote browser owns its SSH connection. Terminal reconnects
//! and focus changes must not swap the proxy under a running WebKit page.
use super::*;
use netcatty_transport::types::PortForwardStatus;
use tokio_util::sync::CancellationToken;

impl NetcattyShell {
    pub(super) fn unmount_closed_browsers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.side_panel_state.closed_browser_tabs.is_empty() {
            return;
        }
        for tab in std::mem::take(&mut self.side_panel_state.closed_browser_tabs) {
            let owners = if tab == FORWARDED_BROWSER_PANEL {
                self.host_browsers
                    .current
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
            } else if let Some(workspace) = self.workspace_controller.get_workspace(&tab) {
                workspace.read(cx).root.collect_session_ids()
            } else {
                vec![tab]
            };
            for id in owners {
                self.host_browsers.parked.remove(&id);
                if self.host_browsers.current.as_ref() == Some(&id) {
                    self.host_browsers.live.hide();
                    self.host_browsers.live = BrowserRuntime::default();
                    self.side_panel_state.browser = HostBrowserPanelState::default();
                    self.sync_browser_address_input(window, cx);
                }
            }
        }
    }

    fn browser_for_owner(
        &mut self,
        owner: &str,
    ) -> Option<(&mut HostBrowserPanelState, &mut BrowserRuntime)> {
        let browsers = &mut self.host_browsers;
        if browsers.current.as_deref() == Some(owner) {
            Some((&mut self.side_panel_state.browser, &mut browsers.live))
        } else {
            browsers
                .parked
                .get_mut(owner)
                .map(|(panel, live)| (panel, live))
        }
    }

    pub(super) fn start_browser_route(&mut self, cx: &mut Context<Self>) {
        let Some(owner) = self.host_browsers.current.clone() else {
            return;
        };
        let live = &self.host_browsers.live;
        if self.app_locked || live.pending_route.is_some() || live.tunnel.is_some() {
            return;
        }
        if let Some(reason) = self.session_execution_error(&owner, cx) {
            self.side_panel_state.browser.status_notice = Some(reason.into());
            cx.notify();
            return;
        }
        let sessions = &self.workspace_controller.sessions;
        let config = match sessions.session_launch_spec(&owner) {
            Some(TerminalLaunchSpec::Ssh(config)) => Some(config.clone()),
            Some(TerminalLaunchSpec::Mosh(mosh)) => self.mosh_browser_ssh_config(&owner, mosh, cx),
            _ => return,
        };
        self.host_browsers.live.route_requested = true;
        if !NativeHostBrowser::supports_routed_pages() {
            self.side_panel_state.browser.status_notice =
                Some("The SSH browser requires macOS 14 or later".into());
            cx.notify();
            return;
        }
        let Some(mut config) = config else {
            self.side_panel_state.browser.status_notice =
                Some("Connect this terminal to SSH first".into());
            cx.notify();
            return;
        };
        sessions.apply_session_logins_for_files(&owner, &mut config);
        self.apply_sftp_reconnect_verification(&mut config);
        let request = uuid::Uuid::new_v4();
        config.session_id = format!("host-browser-{request}");
        let keys = sessions.host_key_store();
        let host_id = config
            .vault_host_id
            .clone()
            .unwrap_or_else(|| config.hostname.clone());
        let cancel = CancellationToken::new();
        self.host_browsers.live.pending_route = Some(request);
        self.host_browsers.live.opening = Some(cancel.clone().drop_guard());
        self.side_panel_state.browser.status_notice = None;

        let runtime = TokioRuntime::handle(cx);
        let (tx, rx) = async_channel::unbounded();
        let (prompts, events) = async_channel::unbounded();
        runtime.spawn(crate::runtime::sftp_runtime::forward_ssh_challenges(
            rx,
            prompts,
            SftpPaneSide::Left,
            host_id,
        ));
        let prompt_owner = owner.clone();
        cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                use crate::runtime::sftp_runtime::SftpRuntimeEvent;
                if matches!(event, SftpRuntimeEvent::ConnectionProgress { .. }) {
                    continue;
                }
                if this
                    .update(cx, |s, cx| {
                        if !s
                            .browser_for_owner(&prompt_owner)
                            .is_some_and(|(_, live)| live.pending_route == Some(request))
                        {
                            return false;
                        }
                        if let SftpRuntimeEvent::StatusBanner(message) = &event {
                            toast_info(message.clone(), None);
                        }
                        LiveSftpController::apply_runtime_event(s.port_auth.state_mut(), event);
                        cx.notify();
                        true
                    })
                    .ok()
                    != Some(true)
                {
                    break;
                }
            }
            let _ = this.update(cx, |s, cx| {
                if let Some(auth) = s.port_auth.0.as_mut() {
                    auth.sync_connection_challenges();
                    cx.notify();
                }
            });
        })
        .detach();

        let task = runtime.spawn(async move {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => None,
                result = HostBrowserTunnel::start_interactive(&config, keys, tx) => Some(result),
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let monitor = this.update(cx, |s, cx| {
                let (panel, live) = s.browser_for_owner(&owner)?;
                if live.pending_route != Some(request) {
                    return None;
                }
                live.pending_route = None;
                live.opening = None;
                cx.notify();
                match result {
                    Ok(Some(Ok(tunnel))) => {
                        let tunnel = Arc::new(tunnel);
                        let updates = tunnel.route_updates();
                        panel.socks5_proxy_active = true;
                        panel.socks5_proxy_addr = tunnel.proxy_addr();
                        panel.status_notice = None;
                        live.update_route();
                        live.tunnel = Some(tunnel.clone());
                        return Some((Arc::downgrade(&tunnel), updates));
                    }
                    Ok(Some(Err(e))) => panel.status_notice = Some(e.to_string()),
                    Err(e) => panel.status_notice = Some(e.to_string()),
                    Ok(None) => {}
                }
                None
            });
            // Observe parked sessions and empty home pages too. Holding only a
            // weak reference lets closing the owner cancel the listener.
            let Ok(Some((bound, updates))) = monitor else {
                return;
            };
            while let Ok(state) = updates.recv().await {
                if !matches!(
                    state.status,
                    PortForwardStatus::Inactive | PortForwardStatus::Error
                ) {
                    continue;
                }
                let _ = this.update(cx, |s, cx| {
                    let Some((panel, live)) = s.browser_for_owner(&owner) else {
                        return;
                    };
                    if !live
                        .tunnel
                        .as_ref()
                        .is_some_and(|t| bound.ptr_eq(&Arc::downgrade(t)))
                    {
                        return;
                    }
                    live.update_route();
                    live.tunnel = None;
                    panel.socks5_proxy_active = false;
                    panel.socks5_proxy_addr.clear();
                    panel.page_snapshot = None;
                    panel.route = BrowserRouteStatus::Disconnected;
                    panel.status_notice = Some(
                        state
                            .error
                            .unwrap_or_else(|| "Connection to the host was lost".into()),
                    );
                    cx.notify();
                });
                break;
            }
        })
        .detach();
        cx.notify();
    }
}
