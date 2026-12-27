use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Request {
    host: String,
    port: u16,
    username: String,
    socket: Option<String>,
    login_explicit: bool,
    forwarding: bool,
}

#[derive(Default)]
pub(super) struct AgentStatus {
    request: Option<Request>,
    generation: u64,
    pub(super) login: Option<bool>,
    pub(super) forwarding: Option<bool>,
}

impl AgentStatus {
    pub(super) fn reset(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.request = None;
        self.login = None;
        self.forwarding = None;
    }
}
impl NetcattyShell {
    pub(super) fn refresh_host_agent_status(&mut self, cx: &mut Context<Self>) {
        if self.vault_aside != Some(VaultAsideKind::Host) || !self.host_editor_visible() {
            if self.host_agent_status.request.is_some() {
                self.host_agent_status.reset();
            }
            return;
        }
        let Some(draft) = crate::ui_bridge::WindowState::<HostAsideInteractiveState>::get(self.input_owner,cx) else {
            return;
        };
        let current = self
            .aside_editing_host_id
            .as_deref()
            .and_then(|id| self.vault_runtime.as_ref()?.find_domain_host(id));
        let address = UiInputRegistry::value(self.input_owner, crate::chrome::vault::aside::KEY_HOST_AGENT_SOCK, cx);
        let socket = (!address.trim().is_empty()).then_some(address);
        let previous = self.host_form_initial.as_ref().map(|form| &form.draft);
        let toggle_changed = previous.is_some_and(|p| {
            p.use_system_ssh_agent != draft.use_system_ssh_agent
                || p.login_method != draft.login_method
        });
        let socket_changed = socket.as_deref()
            != current
                .and_then(|h| h.identity_agent.as_deref())
                .filter(|s| !s.is_empty());
        let strict_changed =
            previous.is_some_and(|p| p.only_use_configured_keys != draft.only_use_configured_keys);
        let directives = socket.is_some()
            || current.is_some_and(|h| {
                h.effective_use_keychain() == Some(true)
                    || h.effective_add_keys_to_agent().is_some_and(|s| {
                        !s.trim().is_empty() && !s.trim().eq_ignore_ascii_case("no")
                    })
            });
        use crate::chrome::vault::aside::AgentLoginEdit;
        let explicit = draft.use_system_ssh_agent
            && matches!(draft.login_method, "Automatic" | "SSH Key")
            && match draft.agent_login_edit {
                AgentLoginEdit::Directive => true,
                AgentLoginEdit::Toggle => directives || draft.login_method == "SSH Key",
                AgentLoginEdit::Unchanged => current.and_then(|h| h.use_ssh_agent) == Some(true)
                    || (socket.is_some() && !netcatty_domain::ssh_auth::is_agent_none(socket.as_deref()))
                    || socket_changed || strict_changed
                    || (toggle_changed && (directives || draft.login_method == "SSH Key")),
            };
        let forwarding = draft.forward_ssh_agent;
        let next = (explicit || forwarding).then(|| Request {
            host: self.aside_hostname_input.read(cx).value().to_string(),
            port: self
                .aside_port_input
                .read(cx)
                .value()
                .trim()
                .parse()
                .unwrap_or(22),
            username: self.aside_username_input.read(cx).value().to_string(),
            socket,
            login_explicit: explicit,
            forwarding,
        });
        if self.host_agent_status.request == next {
            return;
        }
        self.host_agent_status.generation = self.host_agent_status.generation.wrapping_add(1);
        let generation = self.host_agent_status.generation;
        self.host_agent_status.request = next.clone();
        self.host_agent_status.login = None;
        self.host_agent_status.forwarding = None;
        let Some(request) = next else {
            return;
        };
        let rt = TokioRuntime::handle(cx);
        cx.spawn(async move |this, cx| {
            let result = rt
                .spawn(async move {
                    use netcatty_transport::ssh::is_ssh_agent_available;
                    let login_socket = if request.login_explicit {
                        request.socket.as_deref()
                    } else {
                        None
                    };
                    let (login, forward) = tokio::join!(
                        is_ssh_agent_available(
                            login_socket,
                            &request.host,
                            request.port,
                            &request.username,
                            false
                        ),
                        async {
                            if request.forwarding {
                                Some(
                                    is_ssh_agent_available(
                                        request.socket.as_deref(),
                                        &request.host,
                                        request.port,
                                        &request.username,
                                        true,
                                    )
                                    .await,
                                )
                            } else {
                                None
                            }
                        }
                    );
                    (login, forward)
                })
                .await;
            if let Ok((login, forward)) = result {
                let _ = this.update(cx, |s, cx| {
                    if s.host_agent_status.generation == generation
                        && s.host_agent_status.request.is_some()
                    {
                        s.host_agent_status.login = Some(login);
                        s.host_agent_status.forwarding = forward;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
}

#[cfg(all(test, feature = "ui-tests", unix))]
mod tests {
    use super::*;
    use crate::shell::ui_test_support::{scroll_click, window};
    use gpui_kit::test::TestWindowExt;
    use netcatty_domain::models::{Host, HostAuthMethod};
    use std::os::unix::net::UnixListener;
    use std::time::{Duration, Instant};

    #[::core::prelude::v1::test]
    fn host_form_reports_only_the_current_login_and_forwarding_socket() {
        let profile = tempfile::tempdir().unwrap();
        let sockets = tempfile::Builder::new()
            .prefix("nca")
            .tempdir_in("/tmp")
            .unwrap();
        let present = sockets.path().join("ready");
        let listener = UnixListener::bind(&present).unwrap();
        let service = std::thread::spawn(move || {
            use std::io::{Read, Write};
            // Separate login and forwarding probes, both with zero identities.
            for _ in 0..2 {
                let (mut client, _) = listener.accept().unwrap();
                client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut request = [0; 5];
                client.read_exact(&mut request).unwrap();
                assert_eq!(request, [0, 0, 0, 1, 11]);
                client.write_all(&[0, 0, 0, 5, 12, 0, 0, 0, 0]).unwrap();
            }
        });
        let stalled = sockets.path().join("stalled");
        let _silent = UnixListener::bind(&stalled).unwrap();
        let absent = sockets.path().join("missing");
        let (mut app, shell, mut ui) = window(profile.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                for (id, path, forward) in [
                    ("online", &present, true),
                    ("offline", &absent, true),
                    ("silent", &stalled, true),
                    ("implicit", &absent, false),
                ]
                {
                    let h = Host {
                        id: id.into(),
                        label: id.into(),
                        hostname: "127.0.0.1".into(),
                        username: "fixture".into(),
                        auth_method: Some(HostAuthMethod::Auto),
                        auth_policy_version: Some(1),
                        use_ssh_agent: (id != "implicit").then_some(true),
                        identity_agent: Some(path.to_string_lossy().into_owned()),
                        agent_forwarding: Some(forward),
                        ..Default::default()
                    };
                    s.insert_host_in_group(
                        crate::runtime::vault_runtime::domain_host_to_ui(&h),
                        "",
                    );
                    s.vault_runtime.as_mut().unwrap().upsert_host(h).unwrap();
                }
                s.open_edit_host_aside("offline", w, cx);
            })
        });
        let await_status = |ui: &mut VisualTestContext, login, forward| {
            let until = Instant::now() + Duration::from_secs(5);
            loop {
                ui.run_until_parked();
                ui.update(|w, cx| w.render_frame(cx));
                if ui.update(|_, cx| {
                    let status = &shell.read(cx).host_agent_status;
                    status.login == login && status.forwarding == forward
                }) {
                    return;
                }
                assert!(
                    Instant::now() < until,
                    "visible agent status did not update"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        await_status(&mut ui, Some(false), Some(false));
        assert!(ui.debug_bounds("host-login-agent-unavailable").is_some());
        assert!(ui
            .debug_bounds("host-forwarding-agent-unavailable")
            .is_some());
        scroll_click(&mut ui, "host-aside-agent-fwd");
        await_status(&mut ui, Some(false), None);
        assert!(ui
            .debug_bounds("host-forwarding-agent-unavailable")
            .is_none());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_edit_host_aside("offline", w, cx);
                s.open_edit_host_aside("online", w, cx);
            })
        });
        await_status(&mut ui, Some(true), Some(true));
        assert!(ui.debug_bounds("host-login-agent-unavailable").is_none());
        assert!(ui
            .debug_bounds("host-forwarding-agent-unavailable")
            .is_none());
        service.join().unwrap();
        // Older automatic hosts may have a socket path but no saved toggle.
        ui.update(|w, cx| shell.update(cx, |s, cx| s.open_edit_host_aside("implicit", w, cx)));
        await_status(&mut ui, Some(false), None);
        assert!(ui.debug_bounds("host-login-agent-unavailable").is_some());
        ui.update(|w, cx| shell.update(cx, |s, cx| s.open_edit_host_aside("silent", w, cx)));
        await_status(&mut ui, Some(false), Some(false));
        assert!(ui.debug_bounds("host-login-agent-unavailable").is_some());
        assert!(ui.debug_bounds("host-forwarding-agent-unavailable").is_some());
        app.quit();
    }
}
