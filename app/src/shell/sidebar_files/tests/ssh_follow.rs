use super::*;
#[path = "pending_ssh.rs"]
mod pending_ssh;
#[path = "channel_health.rs"]
mod channel_health;
#[path = "dedicated_drop.rs"]
mod dedicated_drop;
use netcatty_domain::models::{Host, HostAuthMethod};
use russh::{Channel, ChannelId, Pty, server};
#[path = "ssh_directory.rs"]
mod ssh_directory;
use ssh_directory::Directory;
#[path = "terminal_drop_cwd.rs"]
mod terminal_drop_cwd;

struct Peer {
    identity: Option<russh::keys::ssh_key::PublicKey>,
    channels: std::collections::HashMap<ChannelId, Channel<server::Msg>>,
    directory: Directory,
    probes: async_channel::Sender<(ChannelId, server::Handle)>,
    closed: async_channel::Sender<ChannelId>,
    shell: Option<async_channel::Sender<(ChannelId, server::Handle)>>,
}

impl server::Handler for Peer {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, password: &str) -> Result<server::Auth, Self::Error> {
        Ok(if self.identity.is_none() && password == "fixture-password" { server::Auth::Accept } else { server::Auth::reject() })
    }

    async fn auth_publickey(&mut self, _: &str, key: server::VerifiedPublicKey<'_>) -> Result<server::Auth, Self::Error> {
        Ok(if self.identity.as_ref() == Some(key.public_key) { server::Auth::Accept } else { server::Auth::reject() })
    }

    async fn channel_open_session(&mut self, channel: Channel<server::Msg>, reply: server::ChannelOpenHandle, _: &mut server::Session) -> Result<(), Self::Error> {
        self.channels.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn pty_request(&mut self, id: ChannelId, _: &str, _: u32, _: u32, _: u32, _: u32, _: &[(Pty, u32)], s: &mut server::Session) -> Result<(), Self::Error> {
        s.channel_success(id)
    }

    async fn shell_request(&mut self, id: ChannelId, s: &mut server::Session) -> Result<(), Self::Error> {
        if let Some(shell) = self.shell.take() {
            let _ = shell.try_send((id, s.handle()));
        }
        s.channel_success(id)
    }

    async fn subsystem_request(&mut self, id: ChannelId, name: &str, s: &mut server::Session) -> Result<(), Self::Error> {
        if name != "sftp" { return s.channel_failure(id); }
        s.channel_success(id)?;
        let channel = self.channels.remove(&id).unwrap();
        russh_sftp::server::run(channel.into_stream(), self.directory.clone()).await;
        Ok(())
    }

    async fn exec_request(&mut self, id: ChannelId, data: &[u8], s: &mut server::Session) -> Result<(), Self::Error> {
        // Never run received commands. Only the CWD probe gets a scripted reply.
        if !data.starts_with(b"NETCATTY_LOGIN_PID=") {
            s.channel_failure(id)?;
            return s.close(id);
        }
        s.channel_success(id)?;
        let _ = self.probes.try_send((id, s.handle()));
        Ok(())
    }

    async fn channel_close(&mut self, id: ChannelId, _: &mut server::Session) -> Result<(), Self::Error> {
        self.channels.remove(&id);
        let _ = self.closed.try_send(id);
        Ok(())
    }
}

pub(in crate::shell) async fn serve_trust_fixture(
    listener: std::net::TcpListener,
    identity: russh::keys::ssh_key::PublicKey,
) {
    let listener = tokio::net::TcpListener::from_std(listener).unwrap();
    let config = crate::shell::ssh_startup_tests::recorder_config();
    let (paths, _listings) = async_channel::unbounded();
    while let Ok((socket, _)) = listener.accept().await {
        let peer = Peer {
            identity: Some(identity.clone()),
            channels: Default::default(),
            directory: Directory(paths.clone()),
            probes: async_channel::unbounded().0,
            closed: async_channel::unbounded().0,
            shell: None,
        };
        let config = config.clone();
        tokio::spawn(async move {
            if let Ok(session) = server::run_stream(config, socket, peer).await {
                let _ = session.await;
            }
        });
    }
}

#[::core::prelude::v1::test]
fn ssh_auto_follow_ignores_a_delayed_probe_after_switch() {
    exercise_ssh_sidebar(Scenario::Auto);
}

#[::core::prelude::v1::test]
fn split_focus_keeps_the_same_ssh_browser_while_listing() {
    exercise_ssh_sidebar(Scenario::Split);
}

#[::core::prelude::v1::test]
fn manual_terminal_directory_refreshes_and_rejects_superseded_ssh_results() {
    exercise_ssh_sidebar(Scenario::Manual);
}

#[::core::prelude::v1::test]
fn first_ssh_probe_stays_interrupted_until_the_owner_panel_reopens() {
    exercise_ssh_sidebar(Scenario::Visibility);
}

#[::core::prelude::v1::test]
fn switched_file_host_follows_source_terminal_without_sending_cd_back() {
    exercise_ssh_sidebar(Scenario::CrossHost);
}

#[path = "cross_host.rs"]
mod cross_host;

#[::core::prelude::v1::test]
fn file_panel_keeps_a_session_only_saved_identity_without_retargeting_other_hosts() {
    exercise_ssh_sidebar(Scenario::Identity);
}

enum Scenario { Auto, Split, Manual, Visibility, CrossHost, Offline, PendingDisconnect, ComposeDrop, NetworkDrop, Identity }

fn exercise_ssh_sidebar(scenario: Scenario) {
    let split = matches!(scenario, Scenario::Split);
    let identity = matches!(scenario, Scenario::Identity);
    let root = tempfile::tempdir().unwrap();
    let mut settings = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    settings.update_settings(|s| {
        s.terminal_settings.verify_host_keys = false;
        s.sftp_follow_terminal_cwd = matches!(scenario, Scenario::Auto | Scenario::Visibility);
    }).unwrap();
    let (_app, shell, mut ui) = window(root.path());
    let rt = ui.read(TokioRuntime::handle);
    let mut config = crate::shell::ssh_startup_tests::recorder_config();
    Arc::get_mut(&mut config).unwrap().server_id = russh::SshId::Standard("SSH-2.0-NetcattyCwdFixture".into());
    let (shell_tx, shell_rx) = async_channel::bounded(1);
    let mut connect = |name: &str| {
        let listener = rt.block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0))).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (probes, requests) = async_channel::unbounded();
        let (closed, closes) = async_channel::unbounded();
        let (paths, listings) = async_channel::unbounded();
        let config = config.clone();
        let interactive = matches!(scenario, Scenario::ComposeDrop | Scenario::NetworkDrop).then(|| shell_tx.clone());
        let task = rt.spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let peer = Peer { identity: None, channels: Default::default(), directory: Directory(paths.clone()), probes: probes.clone(), closed: closed.clone(), shell: interactive.clone() };
                let session = server::run_stream(config.clone(), socket, peer).await.unwrap();
                tokio::spawn(async move { let _ = session.await; });
            }
        });
        let tab = ui.update(|w, cx| shell.update(cx, |s, cx| {
            let host = Host {
                id: name.into(), label: name.into(), hostname: "127.0.0.1".into(), port: Some(port),
                protocol: matches!(scenario, Scenario::ComposeDrop | Scenario::NetworkDrop)
                    .then_some(netcatty_domain::models::HostProtocol::BuiltIn(netcatty_domain::models::BuiltInHostProtocol::Ssh)),
                username: name.into(), auth_method: Some(HostAuthMethod::Password),
                password: (!identity).then(|| "fixture-password".into()),
                auth_policy_version: identity.then_some(1),
                ..Host::default()
            };
            s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
            let vault = s.vault_runtime.as_mut().unwrap();
            vault.upsert_host(host.clone()).unwrap();
            if identity {
                use netcatty_domain::models::{Identity, IdentityAuthMethod};
                let mut payload = vault.payload().clone();
                for id in ["deploy", "alternate-deploy"] {
                    payload.identities.push(Identity {
                        id: id.into(), label: id.into(), username: name.into(),
                        domain: None, auth_method: IdentityAuthMethod::Password,
                        password: Some("fixture-password".into()), key_id: None,
                        created: 0, order: None, extras: Default::default(),
                    });
                }
                vault.replace_payload(payload).unwrap();
            } else {
                vault.store_secret(&format!("host:password:{name}"), "fixture-password").unwrap();
            }
            s.handle_vault_action(VaultAction::ActivateHost(host.id), w, cx);
            s.active_tab_id.clone()
        }));
        if identity {
            until(&mut ui, "choose a temporary SSH identity", |ui| {
                ui.debug_bounds("connection-password-input").is_some()
            });
            click(&mut ui, "connection-auth-identity-menu");
            click(&mut ui, "connection-auth-identity-deploy");
            click(&mut ui, "connection-auth-continue");
        }
        until(&mut ui, "SSH session", |ui| ui.read(|cx| {
            let s = shell.read(cx);
            s.workspace_controller.focused_session_id(&tab, cx)
                .and_then(|id| s.workspace_controller.sessions.get_session(&id))
                .is_some_and(|t| t.read(cx).status == netcatty_terminal::SessionStatus::Connected)
        }));
        (tab, requests, closes, listings, task)
    };
    let (a, probes_a, closed_a, paths_a, server_a) = connect("alpha");
    if matches!(scenario, Scenario::ComposeDrop | Scenario::NetworkDrop) {
        drop(connect);
        terminal_drop_cwd::exercise(&mut ui, &shell, &a, shell_rx, probes_a, paths_a, matches!(scenario, Scenario::NetworkDrop));
        server_a.abort();
        return;
    }
    if matches!(scenario, Scenario::PendingDisconnect) {
        drop(connect);
        cross_host::disconnect_during_open(&mut ui, &shell, &a, &paths_a);
        assert!(probes_a.is_empty());
        server_a.abort();
        return;
    }
    if identity {
        drop(connect);
        let sid = ui.update(|_, cx| shell.update(cx, |s, cx| {
            s.side_panel_state.open_tool(SidePanelTool::Sftp);
            s.sync_sidebar_files(cx);
            s.workspace_controller.focused_session_id(&a, cx).unwrap()
        }));
        ui.read(|cx| {
            let s = shell.read(cx);
            let sessions = &s.workspace_controller.sessions;
            assert_eq!(sessions.file_login_identity(&sid, "alpha").and_then(Option::as_deref), Some("deploy"));
            assert!(sessions.get_ssh_connection(&sid).is_some());
            let saved = s.vault_runtime.as_ref().unwrap().find_domain_host("alpha").unwrap();
            let host = crate::runtime::vault_runtime::domain_host_to_ui(saved);
            let mut config = s.sftp_ssh_config(&host, &a).unwrap();
            let mut changed = config.clone();
            changed.host_key_policy = netcatty_transport::types::HostKeyPolicy::Strict;
            sessions.apply_session_logins_for_files(&sid, &mut changed);
            assert!(changed.password.is_none(), "changed host-key policy inherited session login");
            let mut edited = config.clone();
            edited.password = Some("new-fixture-password".into());
            sessions.apply_session_logins_for_files(&sid, &mut edited);
            assert!(edited.password.as_deref() == Some("new-fixture-password"));
            sessions.apply_session_logins_for_files(&sid, &mut config);
            assert!(config.password.as_deref() == Some("fixture-password"), "session login was not applied");
        });
        until(&mut ui, "authenticated file browser", |ui| ui.read(|cx| {
            let s = shell.read(cx);
            assert!(s.port_auth.state().is_none(), "a second login prompt was opened");
            let t = &s.sidebar_files.tabs[&sid];
            assert!(t.attached || t.state.status_notice.as_deref() == Some("Opening files…"),
                "unexpected file browser state: {:?}", t.state.status_notice);
            t.attached && t.folder == "/home"
        }));
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            let current = &s.sidebar_files.tabs[&sid].selected_endpoint;
            assert_eq!(current.identity_id.as_deref(), Some("deploy"));
            let saved = s.vault_runtime.as_ref().unwrap().find_domain_host("alpha").unwrap();
            assert!(saved.identity_id.is_none());
            let mut alternate = saved.clone();
            alternate.identity_id = Some("alternate-deploy".into());
            let selected = |host: &Host, follows| s.file_panel_endpoint(
                &sid, &host.id, "ssh", Some(host), follows,
            );
            assert!(selected(&alternate, true) == *current);
            assert!(selected(&alternate, false) != *current);
            alternate.port = Some(1);
            assert_eq!(selected(&alternate, true).identity_id.as_deref(), Some("alternate-deploy"));
            alternate.port = saved.port;
            alternate.id = "beta".into();
            assert_eq!(selected(&alternate, true).identity_id.as_deref(), Some("alternate-deploy"));
            s.workspace_controller.close_all(cx);
        }));
        server_a.abort();
        return;
    }
    if matches!(scenario, Scenario::Visibility) {
        drop(connect);
        // Same-ID session snapshot predates a vault reset to global.
        ui.update(|_, cx| shell.update(cx, |s, _| {
            let mut snapshot = s.vault_runtime.as_ref().unwrap().find_domain_host("alpha").unwrap().clone();
            snapshot.sftp_follow_terminal_cwd = Some(false);
            s.transient_hosts.insert(a.clone(), snapshot);
        }));
        let open = |ui: &mut VisualTestContext| ui.update(|_, cx| shell.update(cx, |s, cx| {
            s.side_panel_state.open_tool(SidePanelTool::Sftp);
            s.sync_sidebar_files(cx);
            cx.notify();
        }));
        open(&mut ui);
        until(&mut ui, "initial pwd request", |_| !probes_a.is_empty());
        assert_eq!(paths_a.try_recv().unwrap(), "/home");
        // Keep the same channel across owner closes, so that only a real
        // panel reopen (not an implicit reconnect) can re-arm the probe.
        let (sid, lease) = ui.update(|_, cx| shell.update(cx, |s, _| {
            let sid = s.sidebar_files.active.clone().unwrap();
            let lease = s.sidebar_files.hold_for_operation(&s.sidebar_files.tabs[&sid].key).unwrap();
            s.sftp_state.sidebar.active_tab_mut().unwrap().filter_query = "keep.log".into();
            (sid, lease)
        }));
        for return_before_reply in [true, false] {
            let (id, handle) = probes_a.try_recv().unwrap();
            ui.update(|_, cx| shell.update(cx, |s, cx| {
                assert!(s.sidebar_files.tabs[&sid].pending_follow_probe.is_some());
                s.side_panel_state.open_tool(SidePanelTool::History);
                s.sync_sidebar_files(cx);
                assert!(s.side_panel_state.open && s.sidebar_files.active.is_none());
            }));
            if return_before_reply {
                open(&mut ui);
            }
            rt.block_on(async {
                handle.data(id, bytes::Bytes::from_static(b"/stale-probe\n")).await.unwrap();
                handle.eof(id).await.unwrap();
            });
            until(&mut ui, "interrupted probe channel closed", |_| {
                std::iter::from_fn(|| closed_a.try_recv().ok()).any(|channel| channel == id)
            });
            if !return_before_reply {
                open(&mut ui);
            }
            ui.run_until_parked();
            ui.update(|_, cx| shell.update(cx, |s, cx| {
                s.sync_sidebar_files(cx);
                assert_eq!(s.sidebar_files.active.as_ref(), Some(&sid));
                let tab = &s.sidebar_files.tabs[&sid];
                assert!(tab.attached && tab.pending_follow_probe.is_none() && !tab.follow_loading);
                assert_eq!(tab.folder, "/home");
                assert_eq!(s.sftp_state.sidebar.active_tab().unwrap().filter_query, "keep.log");
                assert!(paths_a.is_empty() && probes_a.is_empty());
                s.side_panel_state.apply(SidePanelAction::ClosePanel);
                s.sync_sidebar_files(cx);
                assert!(!s.side_panel_state.open);
                assert!(s.sidebar_files.tabs[&sid].attached);
            }));
            open(&mut ui);
            until(&mut ui, "panel reopen re-arms pwd", |_| !probes_a.is_empty());
        }
        let (id, handle) = probes_a.try_recv().unwrap();
        rt.block_on(async {
            handle.data(id, bytes::Bytes::from_static(b"/fresh-probe\n")).await.unwrap();
            handle.eof(id).await.unwrap();
        });
        until(&mut ui, "fresh cwd applied", |ui| ui.read(|cx| {
            shell.read(cx).sidebar_files.tabs[&sid].folder == "/fresh-probe"
        }));
        assert_eq!(paths_a.try_recv().unwrap(), "/fresh-probe");
        assert!(paths_a.is_empty() && probes_a.is_empty());
        ui.read(|cx| assert!(shell.read(cx).sftp_state.sidebar.active_tab().unwrap().filter_query.is_empty()));
        drop(lease);
        ui.update(|_, cx| shell.update(cx, |s, cx| s.workspace_controller.close_all(cx)));
        server_a.abort();
        return;
    }
    if matches!(scenario, Scenario::Manual) {
        drop(connect);
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            s.side_panel_state.open_tool(SidePanelTool::Sftp);
            cx.notify();
        }));
        until(&mut ui, "manual directory ready", |ui| ui.read(|cx| {
            let files = &shell.read(cx).sidebar_files;
            files.active.as_ref().and_then(|id| files.tabs.get(id))
                .is_some_and(|tab| tab.attached && !tab.follow_loading && tab.folder == "/home")
        }));
        assert_eq!(paths_a.try_recv().unwrap(), "/home");
        let sid = ui.read(|cx| shell.read(cx).sidebar_files.active.clone().unwrap());
        let go = |ui: &mut VisualTestContext| ui.update(|_, cx| shell.update(cx, |s, cx| {
            assert!(s.handle_sidebar_file_action(&SidePanelAction::SftpGoToTerminalDirectory, cx));
        }));
        let idle = |ui: &mut VisualTestContext| ui.read(|cx| {
            let tab = &shell.read(cx).sidebar_files.tabs[&sid];
            tab.pending_follow_probe.is_none() && !tab.follow_loading
        });
        let reply = |ui: &mut VisualTestContext, path: &'static [u8]| {
            until(ui, "manual pwd request", |_| !probes_a.is_empty());
            let (id, handle) = probes_a.try_recv().unwrap();
            rt.block_on(async {
                handle.data(id, bytes::Bytes::from_static(path)).await.unwrap();
                handle.eof(id).await.unwrap();
            });
            until(ui, "manual directory reply applied", idle);
        };
        go(&mut ui);
        reply(&mut ui, b"/home/project\n");
        assert_eq!(paths_a.try_recv().unwrap(), "/home/project");
        go(&mut ui);
        reply(&mut ui, b"/home/project\n");
        assert_eq!(paths_a.try_recv().unwrap(), "/home/project");
        go(&mut ui);
        reply(&mut ui, b"/removed\n");
        assert_eq!(paths_a.try_recv().unwrap(), "/removed");
        ui.read(|cx| {
            let tab = &shell.read(cx).sidebar_files.tabs[&sid];
            assert_eq!(tab.folder, "/home/project");
            assert!(tab.blocked_follow.is_none());
            assert!(tab.state.status_notice.is_some());
        });
        go(&mut ui);
        until(&mut ui, "delayed manual request", |_| !probes_a.is_empty());
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            let terminal = s.workspace_controller.sessions.get_session(&sid).unwrap();
            terminal.update(cx, |t, cx| {
                t.apply_osc7_setup_output("\x1b]7;file://localhost/newer\x07", cx);
            });
        }));
        reply(&mut ui, b"/obsolete\n");
        assert!(paths_a.is_empty());
        go(&mut ui);
        until(&mut ui, "manual jump uses OSC 7 without another exec", idle);
        assert!(probes_a.is_empty());
        assert_eq!(paths_a.try_recv().unwrap(), "/newer");
        ui.read(|cx| assert_eq!(shell.read(cx).sidebar_files.tabs[&sid].folder, "/newer"));
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            let mut snapshot = s.vault_runtime.as_ref().unwrap().find_domain_host("alpha").unwrap().clone();
            snapshot.sftp_follow_terminal_cwd = Some(true);
            snapshot.hostname = "temporary.invalid".into();
            s.transient_hosts.insert(a.clone(), snapshot);
            assert_eq!(s.sidebar_terminal_controls(cx), (true, Some(false)));
            s.toggle_sidebar_follow("retired-session", cx);
            assert_eq!(s.sidebar_terminal_controls(cx), (true, Some(false)));
            s.toggle_sidebar_follow(&sid, cx);
            assert_eq!(s.sidebar_terminal_controls(cx), (true, Some(true)));
            let saved = s.vault_runtime.as_ref().unwrap().find_domain_host("alpha").unwrap();
            assert_eq!(saved.sftp_follow_terminal_cwd, Some(true));
            assert_eq!(saved.hostname, "127.0.0.1");
            assert_eq!(s.transient_hosts[&a].hostname, "temporary.invalid");
            assert!(!s.settings_runtime.as_ref().unwrap().settings().sftp_follow_terminal_cwd);
        }));
        ui.update(|_, cx| shell.update(cx, |s, cx| s.workspace_controller.close_all(cx)));
        server_a.abort();
        return;
    }
    if split {
        drop(connect);
        let b = ui.update(|w, cx| shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::ActivateHost("alpha".into()), w, cx);
            s.active_tab_id.clone()
        }));
        assert_ne!(a, b);
        until(&mut ui, "second SSH login", |ui| ui.read(|cx| {
            let s = shell.read(cx);
            s.workspace_controller.focused_session_id(&b, cx)
                .and_then(|id| s.workspace_controller.sessions.get_session(&id))
                .is_some_and(|t| t.read(cx).status == netcatty_terminal::SessionStatus::Connected)
        }));
        let (first, second) = ui.update(|_, cx| shell.update(cx, |s, cx| {
            let first = s.workspace_controller.focused_session_id(&a, cx).unwrap();
            let second = s.workspace_controller.focused_session_id(&b, cx).unwrap();
            let workspace = s.workspace_controller.get_workspace(&b).unwrap();
            workspace.update(cx, |view, _| {
                view.drop_hint = Some(netcatty_terminal::SplitDropHint {
                    target_session_id: second.clone(),
                    position: netcatty_terminal::SplitDropPosition::Right,
                });
            });
            s.drop_tab_on_workspace(&a, cx);
            s.side_panel_state.switch_active_tab(b.clone());
            workspace.update(cx, |view, cx| view.set_focused(first.clone(), cx));
            s.side_panel_state.open_tool(SidePanelTool::Sftp);
            s.sync_sidebar_files(cx);
            (first, second)
        }));
        until(&mut ui, "split SSH directory", |ui| ui.read(|cx| {
            shell.read(cx).sidebar_files.tabs.get(&first)
                .is_some_and(|tab| tab.attached && !tab.follow_loading)
        }));
        assert_eq!(paths_a.try_recv().unwrap(), "/home");
        let channel = ui.update(|_, cx| shell.update(cx, |s, cx| {
            let key = s.sidebar_files.tabs[&first].key.clone();
            let channel = s.sftp_controller.session(&key).unwrap();
            // A transfer lease or another account must keep its original owner.
            let attempt = s.workspace_controller.sessions.get_script_output_buffer(&second).unwrap();
            let lease = s.sidebar_files.hold_for_operation(&key).unwrap();
            s.move_split_listing(&b, &second, &attempt, cx);
            assert!(s.sidebar_files.tabs.contains_key(&first));
            drop(lease);
            channel_health::reject_failed_split(s, &first, &second, &b, &attempt, cx);
            s.sidebar_files.tabs.get_mut(&first).unwrap().selected_endpoint.target.username.push('x');
            s.move_split_listing(&b, &second, &attempt, cx);
            assert!(s.sidebar_files.tabs.contains_key(&first));
            s.sidebar_files.tabs.get_mut(&first).unwrap().selected_endpoint.target.username.pop();
            s.list_sidebar_directory(&first, "/in-flight".into(), cx);
            let workspace = s.workspace_controller.get_workspace(&b).unwrap();
            workspace.update(cx, |view, cx| view.set_focused(second.clone(), cx));
            s.sync_sidebar_files(cx);
            let tab = &s.sidebar_files.tabs[&second];
            assert_eq!(tab.key, key);
            assert!(tab.follow_loading && tab.attached);
            assert!(!s.sidebar_files.tabs.contains_key(&first));
            channel
        }));
        until(&mut ui, "in-flight read published to the mounted browser", |ui| ui.read(|cx| {
            shell.read(cx).side_panel_state.sftp.cwd == "/in-flight"
        }));
        assert_eq!(paths_a.try_recv().unwrap(), "/in-flight");
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            let workspace = s.workspace_controller.get_workspace(&b).unwrap();
            workspace.update(cx, |view, cx| view.set_focused(first.clone(), cx));
            s.sync_sidebar_files(cx);
            let tab = &s.sidebar_files.tabs[&first];
            assert_eq!(tab.folder, "/in-flight");
            assert!(Arc::ptr_eq(&channel, &s.sftp_controller.session(&tab.key).unwrap()));
            assert_eq!(s.sidebar_location(cx).unwrap().0, first);
        }));
        assert!(paths_a.is_empty());
        // The focused shell has a known path. Its sibling has never reported
        // one, so the reused panel should return home once, without probing.
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            s.settings_runtime.as_mut().unwrap().update_settings(|settings| {
                settings.sftp_follow_terminal_cwd = true;
            }).unwrap();
            let terminal = s.workspace_controller.sessions.get_session(&first).unwrap();
            terminal.update(cx, |session, cx| {
                session.apply_osc7_setup_output("\x1b]7;file://localhost/in-flight\x07", cx);
            });
            s.sync_sidebar_files(cx);
        }));
        until(&mut ui, "initial follow completed", |ui| ui.read(|cx| {
            let tab = &shell.read(cx).sidebar_files.tabs[&first];
            tab.initial_follow_requested && tab.pending_follow_probe.is_none() && !tab.follow_loading
        }));
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            let workspace = s.workspace_controller.get_workspace(&b).unwrap();
            workspace.update(cx, |view, cx| view.set_focused(second.clone(), cx));
            s.sync_sidebar_files(cx);
        }));
        until(&mut ui, "untracked sibling returns home", |ui| ui.read(|cx| {
            shell.read(cx).sidebar_files.tabs[&second].folder == "/home"
        }));
        assert_eq!(paths_a.try_recv().unwrap(), "/home");
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            s.list_sidebar_directory(&second, "/browse".into(), cx);
        }));
        until(&mut ui, "browse on sibling", |ui| ui.read(|cx| {
            shell.read(cx).sidebar_files.tabs[&second].folder == "/browse"
        }));
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            s.sync_sidebar_files(cx);
            assert!(!s.sidebar_files.tabs[&second].follow_loading);
        }));
        assert_eq!(paths_a.try_recv().unwrap(), "/browse");
        assert!(paths_a.is_empty() && probes_a.is_empty());
        channel_health::recover_closed_subsystem(&mut ui, &shell, &second);
        server_a.abort();
        return;
    }
    let (b, probes_b, _, paths_b, server_b) = connect("beta");
    assert!(probes_a.is_empty() && probes_b.is_empty());
    if matches!(scenario, Scenario::CrossHost | Scenario::Offline) {
        drop(connect);
        let sid = cross_host::open(&mut ui, &shell, &a);
        let wait_for = |ui: &mut VisualTestContext, host: &str, path: &str| {
            cross_host::wait_for_listing(ui, &shell, &sid, host, path);
        };
        wait_for(&mut ui, "alpha", "/home");
        assert_eq!(paths_a.try_recv().unwrap(), "/home");
        if matches!(scenario, Scenario::Offline) {
            cross_host::after_disconnect(&mut ui, &shell, &sid, &b, &paths_a, &paths_b);
            assert!(probes_a.is_empty() && probes_b.is_empty());
            server_a.abort();
            server_b.abort();
            return;
        }
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            // A saved host ID can outlive an endpoint edit. The reverse
            // action must agree with the live shell on all three fields.
            assert_eq!(s.sidebar_location(cx), Some((sid.as_str(), "/home")));
            let original = s.sidebar_files.tabs[&sid].selected_endpoint.target.clone();
            for field in ["hostname", "port", "username"] {
                let mut changed = original.clone();
                match field {
                    "hostname" => changed.hostname = "other.invalid".into(),
                    "port" => changed.port = Some(1),
                    _ => changed.username = "other-user".into(),
                }
                s.sidebar_files.tabs.get_mut(&sid).unwrap().selected_endpoint.target = changed;
                assert!(s.sidebar_location(cx).is_none(), "{field}");
            }
            s.sidebar_files.tabs.get_mut(&sid).unwrap().selected_endpoint.target = original;
            assert_eq!(s.sidebar_location(cx), Some((sid.as_str(), "/home")));
            assert!(s.handle_sidebar_file_action(
                &SidePanelAction::SftpSwitchHost(Some("beta".into())), cx,
            ));
        }));
        wait_for(&mut ui, "beta", "/home");
        assert_eq!(paths_b.try_recv().unwrap(), "/home");
        ui.read(|cx| {
            let s = shell.read(cx);
            let header = s.sftp_workspace_host(s.sidebar_files.tabs.get(&sid), cx).unwrap();
            assert_eq!(header.label, "beta");
            assert_eq!(header.target.username, "beta");
            assert_eq!(header.target.port, s.session_host(&a, "beta").unwrap().port);
            assert_eq!(s.sidebar_terminal_controls(cx), (true, Some(false)));
            assert!(s.sidebar_location(cx).is_none());
            assert!(s.sidebar_terminal_path_owner(cx).is_none());
        });
        assert!(ui.debug_bounds("sp-sftp-locate-terminal").is_none());
        let reply = |ui: &mut VisualTestContext, path: &str| {
            until(ui, "pwd on the source terminal", |_| !probes_a.is_empty());
            let (id, handle) = probes_a.try_recv().unwrap();
            rt.block_on(async {
                handle.data(id, bytes::Bytes::from(format!("{path}\n"))).await.unwrap();
                handle.eof(id).await.unwrap();
            });
            wait_for(ui, "beta", path);
            assert_eq!(paths_b.try_recv().unwrap(), path);
        };
        click(&mut ui, "sp-sftp-go-terminal");
        reply(&mut ui, "/manual-alpha");
        click(&mut ui, "sp-sftp-follow-terminal");
        reply(&mut ui, "/initial-alpha");
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_ref().unwrap();
            assert_eq!(vault.find_domain_host("alpha").unwrap().sftp_follow_terminal_cwd, None);
            assert_eq!(vault.find_domain_host("beta").unwrap().sftp_follow_terminal_cwd, Some(true));
            assert!(!s.settings_runtime.as_ref().unwrap().settings().sftp_follow_terminal_cwd);
            assert_eq!(s.sidebar_terminal_controls(cx), (true, Some(true)));
            let terminal = s.workspace_controller.sessions.get_session(&sid).unwrap();
            terminal.update(cx, |t, cx| {
                t.apply_osc7_setup_output("\x1b]7;file://localhost/live-alpha\x07", cx);
            });
            s.sync_sidebar_files(cx);
        }));
        wait_for(&mut ui, "beta", "/live-alpha");
        assert_eq!(paths_b.try_recv().unwrap(), "/live-alpha");
        assert!(paths_a.is_empty() && paths_b.is_empty());
        assert!(probes_a.is_empty() && probes_b.is_empty());
        dedicated_drop::reject_changed_route(&mut ui, &shell, &sid, root.path());
        ui.update(|_, cx| shell.update(cx, |s, cx| s.workspace_controller.close_all(cx)));
        server_a.abort();
        server_b.abort();
        return;
    }
    pending_ssh::check_retarget_during_login(&mut ui, &shell, &a, &b);
    // A second panel targeting the same host should not start another login
    // while its peer is connecting. Account, host and port are all significant.
    let alpha = ui.update(|_, cx| shell.update(cx, |s, cx| {
        use netcatty_terminal::SessionStatus;
        let sessions = &s.workspace_controller;
        let first = sessions.focused_session_id(&a, cx).unwrap();
        let alpha = sessions.sessions.get_session(&first).unwrap();
        let second = sessions.focused_session_id(&b, cx).unwrap();
        let saved = s.resolved_session_host(&b, "alpha").unwrap();
        let mut endpoint = s.file_panel_endpoint(&second, "alpha", "ssh", Some(&saved), false);
        assert!(!s.wait_for_matching_ssh(&endpoint, cx));
        alpha.update(cx, |t, _| t.status = SessionStatus::Connecting);
        endpoint.target.username.push('x');
        assert!(!s.wait_for_matching_ssh(&endpoint, cx));
        endpoint.target.username.pop();
        let port = endpoint.target.port.replace(1);
        assert!(!s.wait_for_matching_ssh(&endpoint, cx));
        endpoint.target.port = port;
        endpoint.target.hostname.push('x');
        assert!(!s.wait_for_matching_ssh(&endpoint, cx));
        endpoint.target.hostname.pop();
        endpoint.host_id.push('x');
        assert!(!s.wait_for_matching_ssh(&endpoint, cx));
        endpoint.host_id.pop();
        s.side_panel_state.open_tool(SidePanelTool::Sftp);
        s.sidebar_files.transfer_targets.insert(second.clone(), transfer_target::Navigation {
            host_id: "alpha".into(), path: Some("/pending".into()),
        });
        s.sync_sidebar_files(cx);
        assert!(s.sidebar_files.pending_login.is_some());
        assert!(!s.sidebar_files.tabs.contains_key(&second));
        let target = s.sidebar_files.transfer_targets.remove(&second).unwrap();
        assert_eq!(target.path.as_deref(), Some("/pending"));
        s.side_panel_state.apply(SidePanelAction::ClosePanel);
        alpha.update(cx, |t, cx| {
            t.status = SessionStatus::Connected;
            cx.notify();
        });
        alpha
    }));
    ui.run_until_parked();
    assert!(ui.read(|cx| shell.read(cx).sidebar_files.pending_login.is_none()));
    assert_eq!(ui.read(|cx| alpha.read(cx).status), netcatty_terminal::SessionStatus::Connected);
    let select = |ui: &mut VisualTestContext, tab| ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.select_tab(tab, w, cx);
        s.side_panel_state.open_tool(SidePanelTool::Sftp);
        cx.notify();
    }));
    select(&mut ui, a);
    until(&mut ui, "first automatic probe", |_| !probes_a.is_empty());
    let (id, handle) = probes_a.try_recv().unwrap();
    let first = ui.read(|cx| shell.read(cx).sidebar_files.active.clone().unwrap());
    assert!(ui.read(|cx| shell.read(cx).sidebar_files.tabs[&first].pending_follow_probe.is_some()));
    select(&mut ui, b);
    until(&mut ui, "second automatic probe", |_| !probes_b.is_empty());
    let (next, other) = probes_b.try_recv().unwrap();
    ui.read(|cx| {
        let files = &shell.read(cx).sidebar_files;
        let second = files.active.as_ref().unwrap();
        assert_ne!(second, &first);
        assert!(files.tabs[second].pending_follow_probe.is_some());
    });
    assert!(!std::iter::from_fn(|| closed_a.try_recv().ok()).any(|channel| channel == id));
    rt.block_on(async {
        handle.data(id, bytes::Bytes::from_static(b"/late-alpha\n")).await.unwrap();
        handle.eof(id).await.unwrap();
    });
    until(&mut ui, "client closed delayed probe", |_| {
        std::iter::from_fn(|| closed_a.try_recv().ok()).any(|channel| channel == id)
    });
    rt.block_on(async {
        other.data(next, bytes::Bytes::from_static(b"/current-beta\n")).await.unwrap();
        other.eof(next).await.unwrap();
    });
    until(&mut ui, "followed current directory", |ui| ui.read(|cx| shell.read(cx).side_panel_state.sftp.cwd == "/current-beta"));
    assert_eq!(ui.read(|cx| shell.read(cx).sidebar_files.tabs[&first].folder.clone()), "/home");
    assert_eq!(paths_a.try_recv().unwrap(), "/home");
    assert!(paths_a.is_empty());
    assert_eq!(paths_b.try_recv().unwrap(), "/home");
    assert_eq!(paths_b.try_recv().unwrap(), "/current-beta");
    assert!(paths_b.is_empty());
    // A report matching the current folder must count as handled even if no
    // listing was necessary. Manual browsing must not snap back on the next tick.
    let second = ui.read(|cx| shell.read(cx).sidebar_files.active.clone().unwrap());
    let report = |s: &mut NetcattyShell, path: &str, cx: &mut Context<NetcattyShell>| {
        let terminal = s.workspace_controller.sessions.get_session(&second).unwrap();
        terminal.update(cx, |session, cx| {
            session.apply_osc7_setup_output(&format!("\x1b]7;file://localhost{path}\x07"), cx);
            assert_eq!(session.live_cwd(), Some(path));
        });
        s.sync_sidebar_files(cx);
    };
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        report(s, "/current-beta", cx);
        s.list_sidebar_directory(&second, "/manual".into(), cx);
    }));
    until(&mut ui, "manual folder", |ui| ui.read(|cx| shell.read(cx).sidebar_files.tabs[&second].folder == "/manual"));
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.sync_sidebar_files(cx);
        assert!(!s.sidebar_files.tabs[&second].follow_loading);
        // Switching tools leaves the panel open and must not repeat initial follow.
        s.side_panel_state.open_tool(SidePanelTool::History);
        s.sync_sidebar_files(cx);
        assert!(s.sidebar_files.active.is_none());
        let terminal = s.workspace_controller.sessions.get_session(&second).unwrap();
        terminal.update(cx, |session, _| session.cwd = None);
        s.sync_sidebar_files(cx);
        let hidden = &s.sidebar_files.tabs[&second];
        assert_eq!(hidden.follow_last_cwd.as_deref(), Some("/current-beta"));
        assert!(hidden.handled_follow.is_some());
        report(s, "/current-beta", cx);
        s.side_panel_state.open_tool(SidePanelTool::Sftp);
        s.sync_sidebar_files(cx);
        let tab = &s.sidebar_files.tabs[&second];
        assert!(tab.pending_follow_probe.is_none() && !tab.follow_loading);
        assert_eq!(tab.folder, "/manual");
        // The same null while visible represents actual loss of the linked cwd.
        terminal.update(cx, |session, _| session.cwd = None);
        s.sync_sidebar_files(cx);
        let visible = &s.sidebar_files.tabs[&second];
        assert!(visible.follow_last_cwd.is_none() && visible.handled_follow.is_none());
        report(s, "/not-current", cx);
        assert!(s.sidebar_files.tabs[&second].follow_loading);
        // Clear the live report before the listing returns.
        terminal.update(cx, |session, _| session.cwd = None);
    }));
    until(&mut ui, "stale listing finished", |ui| ui.read(|cx| {
        !shell.read(cx).sidebar_files.tabs[&second].follow_loading
    }));
    ui.read(|cx| {
        let tab = &shell.read(cx).sidebar_files.tabs[&second];
        assert_eq!(tab.folder, "/manual");
        assert_ne!(tab.state.status_notice.as_deref(), Some("Loading files…"));
    });
    assert_eq!(paths_b.try_recv().unwrap(), "/manual");
    assert_eq!(paths_b.try_recv().unwrap(), "/not-current");
    // A manual request has visible progress. If invalidated before completion,
    // neither its directory nor its progress notice should survive.
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        let tab = &s.sidebar_files.tabs[&second];
        let guard = (tab.follow_sync_generation, tab.key.clone(), "/stale".to_owned(),
            crate::shell::sidebar_files::transfers::FollowSource::Manual);
        s.list_sidebar_directory_inner(&second, "/stale".into(), Some(guard), cx);
        let tab = s.sidebar_files.tabs.get_mut(&second).unwrap();
        assert_eq!(tab.state.status_notice.as_deref(), Some("Loading files…"));
        tab.follow_sync_generation += 1;
    }));
    until(&mut ui, "manual listing invalidated", |ui| ui.read(|cx| {
        !shell.read(cx).sidebar_files.tabs[&second].follow_loading
    }));
    ui.read(|cx| {
        let tab = &shell.read(cx).sidebar_files.tabs[&second];
        assert_eq!(tab.folder, "/manual");
        assert!(tab.state.status_notice.is_none());
    });
    assert_eq!(paths_b.try_recv().unwrap(), "/stale");
    assert!(paths_b.is_empty());
    // A user-initiated read supersedes the live follow even if the report
    // remains unchanged after that read completes.
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        report(s, "/superseded", cx);
        assert!(s.sidebar_files.tabs[&second].follow_loading);
        s.list_sidebar_directory(&second, "/browse".into(), cx);
    }));
    until(&mut ui, "manual read wins", |ui| ui.read(|cx| {
        shell.read(cx).sidebar_files.tabs[&second].folder == "/browse" && paths_b.len() >= 2
    }));
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.sync_sidebar_files(cx);
        assert!(!s.sidebar_files.tabs[&second].follow_loading);
        s.list_sidebar_directory(&second, "/manual".into(), cx);
    }));
    until(&mut ui, "manual read restored", |ui| ui.read(|cx| {
        shell.read(cx).sidebar_files.tabs[&second].folder == "/manual"
    }));
    let mut reads = [paths_b.try_recv().unwrap(), paths_b.try_recv().unwrap()];
    reads.sort();
    assert_eq!(reads, ["/browse", "/superseded"]);
    assert_eq!(paths_b.try_recv().unwrap(), "/manual");
    assert!(paths_b.is_empty());
    // Keep the channel alive as an outstanding file operation would. Hidden
    // null reports are synthetic, but a round trip to another cwd is real.
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        report(s, "/manual", cx);
        let hold = s.sidebar_files.hold_for_operation(&s.sidebar_files.tabs[&second].key).unwrap();
        s.side_panel_state.open = false;
        s.sync_sidebar_files(cx);
        let before = s.sidebar_files.tabs[&second].follow_sync_generation;
        let terminal = s.workspace_controller.sessions.get_session(&second).unwrap();
        terminal.update(cx, |session, _| session.cwd = None);
        s.sync_sidebar_files(cx);
        let tab = &s.sidebar_files.tabs[&second];
        assert_eq!(tab.follow_sync_generation, before);
        assert_eq!(tab.follow_last_cwd.as_deref(), Some("/manual"));
        assert!(tab.handled_follow.is_some());
        report(s, "/hidden-away", cx);
        report(s, "/manual", cx);
        let tab = &s.sidebar_files.tabs[&second];
        assert_eq!(tab.follow_sync_generation, before + 2);
        assert!(tab.handled_follow.is_none());
        assert!(!tab.follow_loading);
        assert_eq!(tab.folder, "/manual");
        report(s, "/reopened", cx);
        assert!(s.sidebar_files.active.is_none());
        assert!(paths_b.is_empty());
        s.side_panel_state.open_tool(SidePanelTool::Sftp);
        s.sync_sidebar_files(cx);
        drop(hold);
    }));
    until(&mut ui, "reopened at latest live cwd", |ui| ui.read(|cx| {
        shell.read(cx).sidebar_files.tabs[&second].folder == "/reopened"
    }));
    assert_eq!(paths_b.try_recv().unwrap(), "/reopened");
    assert!(paths_b.is_empty());
    // The terminal still exists, but its sidebar can lose the registered channel
    // or retain a selection that belongs to another endpoint of the same host.
    for change_endpoint in [false, true] {
        let previous = ui.update(|_, cx| shell.update(cx, |s, cx| {
            let listing = &s.sidebar_files.tabs[&second];
            let previous = s.sftp_controller.session(&listing.key).unwrap();
            let request = listing.request;
            s.sync_sidebar_files(cx);
            assert_eq!(s.sidebar_files.tabs[&second].request, request);
            let listing = s.sidebar_files.tabs.get_mut(&second).unwrap();
            if change_endpoint {
                listing.selected_endpoint.target.username = "stale-account".into();
                listing.folder = "/other-account".into();
            } else {
                assert!(s.sftp_controller.take_session(&listing.key).is_some());
            }
            s.sync_sidebar_files(cx);
            let reopening = s.sidebar_files.tabs[&second].request;
            assert_ne!(request, reopening);
            assert!(!s.sidebar_files.tabs[&second].attached);
            s.sync_sidebar_files(cx);
            assert_eq!(s.sidebar_files.tabs[&second].request, reopening);
            previous
        }));
        until(&mut ui, "fresh sidebar channel", |ui| ui.read(|cx| {
            let s = shell.read(cx);
            let listing = &s.sidebar_files.tabs[&second];
            listing.attached && !listing.follow_loading
                && listing.selected_endpoint.target.username != "stale-account"
                && listing.folder != "/other-account"
                && s.sftp_controller.session(&listing.key)
                    .is_ok_and(|live| !Arc::ptr_eq(&previous, &live))
        }));
        // Reopening after an account switch must use the previous confirmed
        // directory for the returning endpoint, never the outgoing account.
        assert_eq!(paths_b.try_recv().unwrap(), "/reopened");
    }
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        // A live OSC 7 report takes precedence when following is enabled.
        // Disable it to observe the directory chosen by reconnect alone.
        s.settings_runtime.as_mut().unwrap().update_settings(|settings| {
            settings.sftp_follow_terminal_cwd = false;
        }).unwrap();
        let listing = s.sidebar_files.tabs.get_mut(&second).unwrap();
        assert_eq!(listing.home_dir.as_deref(), Some("/home"));
        listing.paths.remember(&listing.selected_endpoint, "/removed");
        assert!(s.sftp_controller.take_session(&listing.key).is_some());
        s.sync_sidebar_files(cx);
    }));
    until(&mut ui, "missing directory falls back to the real home", |ui| ui.read(|cx| {
        let listing = &shell.read(cx).sidebar_files.tabs[&second];
        listing.attached && !listing.follow_loading && paths_b.len() >= 2
    }));
    assert_eq!(paths_b.try_recv().unwrap(), "/removed");
    assert_eq!(paths_b.try_recv().unwrap(), "/home");
    ui.update(|_, cx| shell.update(cx, |s, _| {
        let listing = s.sidebar_files.tabs.get_mut(&second).unwrap();
        assert_eq!(listing.folder, "/home");
        assert_eq!(listing.paths.recall(&listing.selected_endpoint).as_deref(), Some("/home"));
    }));
    // A separate login to alpha, opened on beta's panel, survives beta's
    // failed reconnect. It must never silently transfer to another account.
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.sidebar_files.transfer_targets.insert(second.clone(), transfer_target::Navigation {
            host_id: "alpha".into(), path: Some("/superseded".into()),
        });
        s.sync_sidebar_files(cx);
        let target = s.sidebar_files.transfer_targets.get_mut(&second).unwrap();
        assert_eq!(target.path.as_deref(), Some("/superseded"), "login has not completed");
        target.path = Some("/independent".into());
    }));
    until(&mut ui, "standalone file login", |ui| ui.read(|cx| {
        let listing = &shell.read(cx).sidebar_files.tabs[&second];
        listing.attached && !listing.follow_loading && listing.folder == "/independent"
    }));
    // Only the latest path should be listed. A duplicate on this channel is
    // acknowledged without another read, even while its first read is in flight.
    assert_eq!(paths_a.try_recv().unwrap(), "/independent");
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        assert!(s.sidebar_files.transfer_targets[&second].path.is_none());
        let before = s.sidebar_files.tabs[&second].request;
        let request = |s: &mut NetcattyShell, path: &str| {
            s.sidebar_files.transfer_targets.get_mut(&second).unwrap().path = Some(path.into());
        };
        request(s, "/independent");
        s.sync_sidebar_files(cx);
        assert_eq!(s.sidebar_files.tabs[&second].request, before);
        assert!(s.sidebar_files.transfer_targets[&second].path.is_none());

        // A stale browser for another account cannot consume this request.
        let browser = s.sftp_state.sidebar.tabs.iter_mut().find(|t| t.id == second).unwrap();
        browser.fs_key = "wrong-channel".into();
        request(s, "/next");
        s.sync_sidebar_files(cx);
        let pending = s.sidebar_files.tabs[&second].request;
        assert_ne!(pending, before);
        assert!(!s.sidebar_files.tabs[&second].attached);
        assert_eq!(s.sidebar_files.transfer_targets[&second].path.as_deref(), Some("/next"));
        request(s, "/next");
        s.sync_sidebar_files(cx);
        assert_eq!(s.sidebar_files.tabs[&second].request, pending);
        assert_eq!(s.sidebar_files.transfer_targets[&second].path.as_deref(), Some("/next"));
    }));
    until(&mut ui, "exact channel receives only one new location", |ui| ui.read(|cx| {
        let listing = &shell.read(cx).sidebar_files.tabs[&second];
        listing.attached && listing.folder == "/next" && !listing.follow_loading
            && shell.read(cx).sidebar_files.transfer_targets[&second].path.is_none()
    }));
    assert_eq!(paths_a.try_recv().unwrap(), "/next");
    assert!(paths_a.is_empty() && paths_b.is_empty());
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        use netcatty_terminal::SessionStatus;
        let terminal = s.workspace_controller.sessions.get_session(&second).unwrap();
        let listing = &s.sidebar_files.tabs[&second];
        let key = listing.key.clone();
        let original = s.sftp_controller.session(&key).unwrap();
        for status in [SessionStatus::Reconnecting, SessionStatus::Error, SessionStatus::Disconnected] {
            terminal.update(cx, |t, _| t.status = status);
            s.sync_sidebar_files(cx);
            assert!(s.sidebar_source_available(&second, cx));
            assert_eq!(s.side_panel_state.sftp.cwd, "/next");
            assert!(Arc::ptr_eq(&original, &s.sftp_controller.session(&key).unwrap()));
        }
        s.sidebar_files.tabs.get_mut(&second).unwrap().selected_endpoint.target.username.push('x');
        s.sync_sidebar_files(cx);
        assert!(!s.sidebar_source_available(&second, cx));
        assert!(s.sftp_controller.session(&key).is_err());
        assert!(!s.sidebar_files.tabs[&second].attached);
    }));
    server_a.abort();
    server_b.abort();
}
