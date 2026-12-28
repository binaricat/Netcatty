use super::*;
use crate::runtime::terminal_runtime::SshAttemptEvent;

impl NetcattyShell {
    pub(super) fn session_execution_error(&self, id: &str, cx: &App) -> Option<&'static str> {
        let sessions = &self.workspace_controller.sessions;
        let session = sessions.get_session(id)?;
        session.read(cx).host_id.as_deref().and_then(|id| self.host_execution_error("", id))
            .or_else(|| self.ssh_execution_error(sessions.session_launch_spec(id)?.ssh_config()?))
    }

    pub(super) fn saved_ssh_input_compatibility(&self, session_id: &str, cx: &App) -> Option<bool> {
        let session = self.workspace_controller.sessions.get_session(session_id)?;
        let host_id = session.read(cx).host_id.as_deref()?;
        self.vault_runtime.as_ref()?.find_domain_host(host_id)?.ssh_input_compatibility
    }

    fn ssh_retry_delay(&self) -> Option<u32> {
        let settings = self.settings_runtime.as_ref()?;
        let current = SettingsRuntime::open_in_dir(settings.root_dir().to_owned()).ok();
        let terminal = &current
            .as_ref()
            .unwrap_or(settings)
            .settings()
            .terminal_settings;
        terminal
            .ssh_auto_reconnect_enabled
            .then(|| terminal.ssh_auto_reconnect_interval.clamp(5, 3600))
    }

    pub(super) fn ssh_retry_events(
        cx: &mut Context<Self>,
    ) -> Arc<dyn Fn(SshAttemptEvent) + Send + Sync> {
        let (tx, rx) = async_channel::unbounded();
        cx.spawn(async move |this, cx| {
            while let Ok(event) = rx.recv().await {
                if this
                    .update(cx, |s, cx| s.schedule_ssh_retry(event, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Arc::new(move |event| {
            let _ = tx.try_send(event);
        })
    }

    fn schedule_ssh_retry(&mut self, event: SshAttemptEvent, cx: &mut Context<Self>) {
        let Some(seconds) = self.ssh_retry_delay() else {
            self.workspace_controller
                .sessions
                .stop_automatic_reconnect(cx);
            return;
        };
        let sessions = &mut self.workspace_controller.sessions;
        let Some(attempt) = sessions.plan_automatic_retry(&event) else {
            return;
        };
        let Some(session) = sessions.get_session(&event.id) else {
            return;
        };
        let m = crate::chrome::i18n::Messages::current(cx);
        let notice = m.format(
            "terminal.progress.autoReconnectScheduled",
            &[
                ("seconds", &seconds.to_string()),
                ("attempt", &attempt.to_string()),
            ],
        );
        session.update(cx, |s, cx| {
            s.push_connection_log(notice.clone());
            s.auto_reconnect_notice = Some(notice);
            s.last_error = None;
            cx.notify();
        });
        let timer = cx
            .background_executor()
            .timer(std::time::Duration::from_secs(seconds.into()));
        cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |s, cx| {
                if s.ssh_retry_delay().is_none() {
                    s.workspace_controller.sessions.stop_automatic_reconnect(cx);
                    return;
                }
                if let Some(reason) = s.session_execution_error(&event.id, cx) {
                    if s.workspace_controller.sessions.is_current_attempt(&event.id, &event.adapter) {
                        if let Some(session) = s.workspace_controller.sessions.get_session(&event.id) {
                            session.update(cx, |session, cx| {
                                session.auto_reconnect_notice = None;
                                session.last_error = Some(reason.into());
                                session.push_connection_log(reason);
                                cx.notify();
                            });
                        }
                    }
                    return;
                }
                let input_compatibility = s.saved_ssh_input_compatibility(&event.id, cx);
                s.workspace_controller.sessions.retry_if_current(&event, attempt, input_compatibility, cx);
            });
        })
        .detach();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::*;
    use crate::shell::ui_test_support::{click, window};
    use gpui_kit::test::TestWindowExt;
    use netcatty_domain::models::Host;
    use netcatty_terminal::SessionStatus as Status;
    use std::{
        sync::atomic::{AtomicBool, AtomicUsize, Ordering},
        time::{Duration, Instant},
    };
    use tokio_util::sync::CancellationToken;

    fn until(
        ui: &mut VisualTestContext,
        label: &str,
        condition: impl Fn(&mut VisualTestContext) -> bool,
    ) {
        let start = Instant::now();
        loop {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if condition(ui) {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(12), "{label}");
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    #[::core::prelude::v1::test]
    fn native_reconnect_settings_commit_on_enter_or_blur_and_disable_the_interval() {
        use crate::shell::ui_test_support::scroll_click;
        let frames = |ui: &mut VisualTestContext| {
            ui.run_until_parked();
            ui.update(|w,cx| w.render_frame(cx));
            ui.run_until_parked();
        };
        let profile = tempfile::tempdir().unwrap();
        let (mut app, shell, mut main) = window(profile.path());
        let handle = main.update(|w,cx| shell.update(cx, |s,cx| {
            s.open_settings(w,cx);
            s.settings_window(cx).unwrap()
        }));
        let view = main.update(|_,cx| handle.update(cx, |root,_,cx| {
            root.downcast::<gpui_kit::base::Root>().unwrap().read(cx).view().clone()
                .downcast::<crate::chrome::settings::SettingsWindowView>().unwrap()
        }).unwrap());
        let mut ui = VisualTestContext::from_window(handle, &app);
        ui.update(|w,_| w.activate_window());
        frames(&mut ui);
        scroll_click(&mut ui, "settings-tab-terminal");
        let saved = || {
            let runtime = SettingsRuntime::open_in_dir(profile.path().into()).unwrap();
            let terminal = &runtime.settings().terminal_settings;
            (terminal.ssh_auto_reconnect_enabled, terminal.ssh_auto_reconnect_interval)
        };
        let edit = |ui: &mut VisualTestContext, text: &str| {
            scroll_click(ui, "term-auto-reconnect-interval");
            ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
            ui.simulate_input(text);
            frames(ui);
        };
        assert_eq!(saved(), (true, 5));
        scroll_click(&mut ui, "term-auto-reconnect-interval-up");
        frames(&mut ui);
        assert_eq!(ui.read(|cx| view.read(cx).reconnect_interval_draft(cx)), "6");
        assert_eq!(saved(), (true, 5));
        click(&mut ui, "term-auto-reconnect-interval-down");
        frames(&mut ui);
        assert_eq!(ui.read(|cx| view.read(cx).reconnect_interval_draft(cx)), "5");
        edit(&mut ui, "9999");
        assert_eq!(ui.read(|cx| view.read(cx).reconnect_interval_draft(cx)), "9999");
        assert_eq!(saved(), (true, 5));
        ui.simulate_keystrokes("enter");
        frames(&mut ui);
        assert_eq!(saved(), (true, 3600));
        edit(&mut ui, "30.7");
        assert_eq!(ui.read(|cx| view.read(cx).reconnect_interval_draft(cx)), "30.7");
        scroll_click(&mut ui, "term-confirm-multiline-paste-min-lines");
        frames(&mut ui);
        assert_eq!(saved(), (true, 31));
        scroll_click(&mut ui, "term-auto-reconnect");
        assert_eq!(saved(), (false, 31));
        assert!(ui.debug_bounds("term-auto-reconnect-interval-up").is_none());
        scroll_click(&mut ui, "term-auto-reconnect-interval");
        ui.simulate_input("45");
        frames(&mut ui);
        assert_eq!(ui.read(|cx| view.read(cx).reconnect_interval_draft(cx)), "31");
        assert_eq!(saved(), (false, 31));
        scroll_click(&mut ui, "term-auto-reconnect");
        edit(&mut ui, "5");
        ui.simulate_keystrokes("up");
        frames(&mut ui);
        assert_eq!(ui.read(|cx| view.read(cx).reconnect_interval_draft(cx)), "6");
        ui.simulate_keystrokes("down down");
        frames(&mut ui);
        assert_eq!(ui.read(|cx| view.read(cx).reconnect_interval_draft(cx)), "5");
        ui.simulate_keystrokes("tab");
        frames(&mut ui);
        assert_eq!(saved(), (true, 5));
        app.quit();
    }

    #[cfg(unix)]
    #[::core::prelude::v1::test]
    fn native_local_exit_records_each_attempt_and_click_only_focuses_until_enter() {
        let profile = tempfile::tempdir().unwrap();
        let (mut app, shell, mut ui) = window(profile.path());
        let (id, terminal) = ui.update(|_, cx| shell.update(cx, |s,cx| {
            s.start_local_tab(Some(netcatty_transport::LocalShellInfo {
                id: "sh".into(), name: "Local shell".into(), path: "/bin/sh".into(),
                args: vec!["-i".into()], is_default: false,
            }),cx);
            let id = s.workspace_controller.focused_session_id(&s.active_tab_id,cx).unwrap();
            let terminal = s.workspace_controller.sessions.get_session(&id).unwrap();
            (id,terminal)
        }));
        let ready = |ui: &mut VisualTestContext| ui.read(|cx| terminal.read(cx).status == Status::Connected);
        until(&mut ui, "real local shell", ready);
        for (code, command) in [
            (23, &b"printf 'LOCAL_%s\\n' PRIMARY; printf '\\033[?1049h\\033[?1h\\033[?1003h\\033[?1006h\\033[?25l'; exit 23\r"[..]),
            (0, &b"exit 0\r"[..]),
        ] {
            ui.update(|_,cx| terminal.read(cx).sink.send_bytes(bytes::Bytes::copy_from_slice(command)));
            let line = format!("[session closed (code {code})]");
            until(&mut ui, "exit notice and session history published", |ui| {
                ui.debug_bounds("terminal-disconnected-notice").is_some() && ui.read(|cx| {
                    let t=terminal.read(cx);
                    t.exit_code==Some(code) && t.screen_snapshot_text(100).contains(&line) &&
                    {
                        let vault = shell.read(cx).vault_runtime.as_ref().unwrap();
                        vault.snapshot().connection_logs.iter()
                            .any(|l|l.session_id.as_deref()==Some(&id) && l.end_time.is_some()
                                && vault.load_connection_log_terminal_data(&l.id).as_deref()
                                    .is_some_and(|text|text.contains(&line)))
                    }
                })
            });
            assert_eq!(ui.debug_bounds("terminal-disconnected-notice").unwrap().size.height,px(28.));
            assert!(ui.debug_bounds("terminal-connection-dialog").is_none());
            assert!(ui.debug_bounds("terminal-disconnected-enter-hint").is_some());
            assert!(ui.read(|cx|terminal.read(cx).connection_logs.iter().any(|msg|msg==&line)));
            click(&mut ui,"terminal-disconnected-notice");
            assert_eq!(ui.read(|cx|terminal.read(cx).status),Status::Disconnected);
            if code==23 {
                assert!(ui.read(|cx| terminal.read(cx).engine.snapshot(false).alt_screen));
                ui.simulate_keystrokes("enter");
                until(&mut ui,"replacement shell", ready);
                ui.read(|cx| {
                    let t=terminal.read(cx);
                    let restored=t.engine.snapshot(false);
                    assert!(!restored.alt_screen && !restored.mouse_mode && !restored.sgr_mouse);
                    assert!(t.screen_snapshot_text(100).contains("LOCAL_PRIMARY"));
                    assert!(t.last_error.is_none() && t.exit_code.is_none() && t.active_prompt.is_none());
                    let messages = netcatty_ui::i18n::Messages::current(cx);
                    let reconnecting = messages.text("terminal.progress.reconnecting");
                    let divider = t.connection_logs.iter().position(|entry| entry == reconnecting)
                        .expect("missing localized reconnect divider");
                    assert!(t.connection_logs[..divider].iter().any(|entry|entry.contains("code 23")));
                    assert!(t.connection_logs[divider..].iter().all(|entry|!entry.contains("code 23")));
                });
            }
        }
        let settings_handle=ui.update(|w,cx|shell.update(cx,|s,cx|{s.open_settings(w,cx);s.settings_window(cx).unwrap()}));
        let mut settings=VisualTestContext::from_window(settings_handle,&app);
        settings.update(|w,cx|w.render_frame(cx));
        crate::shell::ui_test_support::scroll_click(&mut settings,"settings-tab-terminal");
        for (option,mode) in [("term-disconnected-notice-popover-option-1","dialog"),("term-disconnected-notice-popover-option-0","terminal")] {
            crate::shell::ui_test_support::scroll_click(&mut settings,"term-disconnected-notice");
            click(&mut settings,option);
            assert_eq!(SettingsRuntime::open_in_dir(profile.path().into()).unwrap().settings().terminal_settings.disconnected_notice_mode,mode);
            until(&mut ui,"live settings change in prior terminal",|ui| {
                ui.debug_bounds("terminal-disconnected-notice").is_some()==(mode=="terminal") &&
                ui.debug_bounds("terminal-connection-dialog").is_some()==(mode=="dialog")
            });
        }
        let archive = VaultRuntime::open_in_dir(profile.path().into(),true).unwrap();
        let records:Vec<_>=archive.snapshot().connection_logs.iter().filter(|r|r.session_id.as_deref()==Some(&id)).collect();
        assert_eq!(records.len(),2);
        assert!(records.iter().all(|r|{
            let text=archive.load_connection_log_terminal_data(&r.id).unwrap();
            text.contains("[session closed (code 0)]") ^ text.contains("[session closed (code 23)]")
        }));
        crate::shell::ui_test_support::scroll_click(&mut settings,"term-auto-close-on-exit");
        assert!(SettingsRuntime::open_in_dir(profile.path().into()).unwrap().settings().terminal_settings.auto_close_on_exit);
        click(&mut ui,"terminal-disconnected-notice");
        ui.simulate_keystrokes("enter");
        until(&mut ui,"shell for split",ready);
        let (tab,second)=ui.update(|_,cx|shell.update(cx,|s,cx|{
            s.on_split_action(true,cx);
            let tab=s.active_tab_id.clone();
            let controller = &s.workspace_controller;
            assert_eq!(controller.focused_session_id(&tab, cx).as_ref(), Some(&id));
            let ws = controller.get_workspace(&tab).unwrap();
            let panes = ws.read(cx).root.collect_session_ids();
            assert_eq!(panes.len(), 2);
            assert!(panes.contains(&id));
            let added = panes.iter().find(|pane| *pane != &id).unwrap();
            (tab, controller.sessions.get_session(added).unwrap())
        }));
        assert_ne!(second,terminal);
        until(&mut ui,"second local shell",|ui|ui.read(|cx|second.read(cx).status==Status::Connected));
        ui.read(|cx|second.read(cx).sink.send_bytes(bytes::Bytes::from_static(b"exit 7\r")));
        until(&mut ui,"nonzero exit keeps both panes",|ui|ui.read(|cx| {
            let ws=shell.read(cx).workspace_controller.get_workspace(&tab).unwrap();
            second.read(cx).exit_code==Some(7) && ws.read(cx).root.collect_session_ids().len()==2
        }));
        ui.read(|cx|terminal.read(cx).sink.send_bytes(bytes::Bytes::from_static(b"exit 0\r")));
        until(&mut ui,"only the successfully exited pane closes",|ui|ui.read(|cx|{
            let s=shell.read(cx);
            s.workspace_controller.get_workspace(&tab).is_some_and(|ws|ws.read(cx).root.collect_session_ids()==[second.read(cx).session_id.clone()])
                && s.workspace_controller.sessions.get_session(&id).is_none()
        }));
        click(&mut ui,"terminal-disconnected-notice");
        ui.simulate_keystrokes("enter");
        until(&mut ui,"last pane reconnects",|ui|ui.read(|cx|second.read(cx).status==Status::Connected));
        ui.read(|cx|second.read(cx).sink.send_bytes(bytes::Bytes::from_static(b"exit 0\r")));
        until(&mut ui, "clean exit leaves the split workspace empty", |ui| ui.read(|cx| {
            let s = shell.read(cx);
            s.tabs.iter().any(|t| t.id == tab)
                && s.workspace_controller.sessions.get_session(&second.read(cx).session_id).is_none()
                && s.workspace_controller.get_workspace(&tab).is_some_and(|ws| ws.read(cx).panes.is_empty())
        }));
        let (tab, single) = ui.update(|_, cx| shell.update(cx, |s, cx| {
            s.start_local_tab(None, cx);
            let tab = s.active_tab_id.clone();
            let sid = s.workspace_controller.focused_session_id(&tab, cx).unwrap();
            (tab, s.workspace_controller.sessions.get_session(&sid).unwrap())
        }));
        until(&mut ui, "standalone shell", |ui| ui.read(|cx| single.read(cx).status == Status::Connected));
        ui.read(|cx| single.read(cx).sink.send_bytes(bytes::Bytes::from_static(b"exit 0\r")));
        until(&mut ui,"last cleanly exited pane closes its tab",|ui|ui.read(|cx|shell.read(cx).tabs.iter().all(|t|t.id!=tab)));
        app.quit();
    }

    #[::core::prelude::v1::test]
    #[ignore = "requires isolated SSH server"]
    fn native_default_ssh_retries_network_loss_excludes_shell_logout_and_cancel() {
        let root = tempfile::tempdir().unwrap();
        let (mut app, shell, mut ui) = window(root.path());
        let rt = ui.update(|_, cx| TokioRuntime::handle(cx));
        let listener = rt
            .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let (cuts, _) = tokio::sync::broadcast::channel::<()>(16);
        let accept = Arc::new(AtomicBool::new(true));
        let calls = Arc::new(AtomicUsize::new(0));
        let stop = CancellationToken::new();
        let stopper = stop.clone();
        let signals = cuts.clone();
        let allowed = accept.clone();
        let counter = calls.clone();
        rt.spawn(async move{
            loop{
                let result=tokio::select!{_=stopper.cancelled()=>break,r=listener.accept()=>r};
                let Ok((mut local,_))=result else{break;};counter.fetch_add(1,Ordering::SeqCst);
                if !allowed.load(Ordering::SeqCst){continue;}
                let mut cut=signals.subscribe();let local_stop=stopper.clone();
                tokio::spawn(async move{
                    let mut target=tokio::net::TcpStream::connect(("127.0.0.1",22222)).await.unwrap();
                    tokio::select!{_=cut.recv()=>{},_=local_stop.cancelled()=>{},_=tokio::io::copy_bidirectional(&mut local,&mut target)=>{}}
                });
            }
        });
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let initial = &s.settings_runtime.as_ref().unwrap().settings().terminal_settings;
                assert!(initial.ssh_auto_reconnect_enabled);
                assert_eq!(initial.ssh_auto_reconnect_interval, 5);
                let host = Host {
                    id: "recoverable".into(),
                    hostname: "127.0.0.1".into(),
                    label: "Recoverable SSH".into(),
                    startup_command: Some("printf 'MANUAL_%s\\n' LOGIN".into()),
                    port: Some(port),
                    username: "testuser".into(),
                    password: Some(std::env::var("NETCATTY_SSH_TEST_PASSWORD").unwrap()),
                    ..Default::default()
                };
                let vault = s.vault_runtime.as_mut().unwrap();
                let mut data = vault.payload().clone();
                data.hosts = vec![host.clone()];
                vault.replace_payload(data).unwrap();
                s.ungrouped_hosts = vec![crate::runtime::vault_runtime::domain_host_to_ui(&host)];
                s.handle_vault_action(VaultAction::ActivateHost(host.id), w, cx);
            })
        });
        let id = ui.update(|_, cx| format!("sess-{}", shell.read(cx).active_tab_id));
        let terminal = ui.update(|_, cx| {
            shell
                .read(cx)
                .workspace_controller
                .sessions
                .get_session(&id)
                .unwrap()
        });
        let ready = |ui: &mut VisualTestContext| {
            ui.update(|_, cx| terminal.read(cx).status == Status::Connected)
        };
        let notice = |ui: &mut VisualTestContext| {
            ui.update(|_, cx| terminal.read(cx).auto_reconnect_notice.clone())
        };
        let advance = |ui: &mut VisualTestContext, seconds| {
            ui.cx
                .background_executor
                .advance_clock(Duration::from_secs(seconds));
            ui.run_until_parked();
        };
        use crate::shell::ui_test_support::connection_action;
        let trust = connection_action(&mut ui, "terminal.hostKey.addAndContinue");
        let hide_logs = connection_action(&mut ui, "terminal.connection.hideLogs");
        let show_logs = connection_action(&mut ui, "terminal.connection.showLogs");
        let close = connection_action(&mut ui, "common.close");
        until(&mut ui, "first-use host key", |ui| {
            ui.debug_bounds(trust).is_some()
        });
        click(&mut ui, trust);
        until(&mut ui, "authenticated", ready);
        let markers = |ui: &mut VisualTestContext| ui.read(|cx| terminal.read(cx).screen_snapshot_text(200).matches("MANUAL_LOGIN").count());
        let wait_for_startup = |ui: &mut VisualTestContext, expected| {
            ui.cx.background_executor.advance_clock(Duration::from_millis(20));
            markers(ui) == expected
        };
        until(&mut ui, "explicit host login ran its configured command", |ui| wait_for_startup(ui, 1));
        accept.store(false, Ordering::SeqCst);
        cuts.send(()).unwrap();
        until(&mut ui, "network-loss notice", |ui| notice(ui).is_some());
        assert!(ui.debug_bounds("terminal-disconnected-notice").is_some());
        assert!(ui.debug_bounds("terminal-disconnected-enter-hint").is_none());
        assert!(ui.read(|cx|terminal.read(cx).screen_snapshot_text(100).contains("[session closed unexpectedly]")));
        click(&mut ui,"terminal-disconnected-notice");
        assert_eq!(calls.load(Ordering::SeqCst),1);
        // The optional full dialog also exposes the progress log and cancel button.
        ui.update(|w,cx|{
            netcatty_terminal::view::DisconnectedNoticeMode::publish("dialog",cx);
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("terminal-connection-log-list").is_some());
        click(&mut ui, hide_logs);
        assert!(ui.debug_bounds("terminal-connection-log-list").is_none());
        click(&mut ui,show_logs);
        assert!(ui.debug_bounds("terminal-connection-log-list").is_some());
        let first = calls.load(Ordering::SeqCst);
        advance(&mut ui, 4);
        assert_eq!(calls.load(Ordering::SeqCst), first);
        advance(&mut ui, 1);
        until(&mut ui, "second retry notice", |ui| {
            notice(ui).is_some_and(|n| n.contains('2'))
        });
        accept.store(true, Ordering::SeqCst);
        advance(&mut ui, 5);
        until(&mut ui, "automatically recovered", ready);
        ui.read(|cx| terminal.read(cx).sink.send_bytes(bytes::Bytes::from_static(b"printf 'AFTER_%s\\n' RECOVERY\r")));
        until(&mut ui, "new remote shell processed a command after automatic recovery", |ui| ui.read(|cx|terminal.read(cx).screen_snapshot_text(200).contains("AFTER_RECOVERY")));
        assert_eq!(markers(&mut ui), 1, "automatic retries must not replay the saved host command");
        ui.update(|_, cx| {
            terminal.update(cx, |t, _| {
                t.sink.send_bytes(bytes::Bytes::from_static(b"exit 0\r"))
            })
        });
        until(&mut ui, "clean remote logout", |ui| {
            ui.update(|_, cx| terminal.read(cx).status == Status::Disconnected)
        });
        assert!(ui.read(|cx|terminal.read(cx).screen_snapshot_text(100).contains("[session closed (code 0)]")));
        let count = calls.load(Ordering::SeqCst);
        advance(&mut ui, 12);
        assert_eq!(calls.load(Ordering::SeqCst), count);
        assert!(notice(&mut ui).is_none());
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.workspace_controller.sessions.reconnect_session(&id, cx);
            })
        });
        until(&mut ui, "manual reconnect", ready);
        until(&mut ui, "explicit retry runs the host command again", |ui| wait_for_startup(ui, 2));
        let settings_handle = ui.update(|w,cx| shell.update(cx, |s,cx| {
            s.open_settings(w,cx);
            s.settings_window(cx).unwrap()
        }));
        let mut settings = VisualTestContext::from_window(settings_handle,&app);
        settings.update(|w,cx| w.render_frame(cx));
        crate::shell::ui_test_support::scroll_click(&mut settings, "settings-tab-terminal");
        cuts.send(()).unwrap();
        until(&mut ui, "scheduled before preference is disabled", |ui| notice(ui).is_some());
        crate::shell::ui_test_support::scroll_click(&mut settings, "term-auto-reconnect");
        until(&mut ui, "pending notice cleared before retry timer fires", |ui| notice(ui).is_none());
        let count = calls.load(Ordering::SeqCst);
        advance(&mut ui, 8);
        assert_eq!(calls.load(Ordering::SeqCst), count);
        crate::shell::ui_test_support::scroll_click(&mut settings, "term-auto-reconnect");
        crate::shell::ui_test_support::scroll_click(&mut settings, "term-disconnected-notice");
        click(&mut settings, "term-disconnected-notice-popover-option-1");
        ui.update(|_,cx| shell.update(cx, |s,cx| s.workspace_controller.sessions.reconnect_session(&id,cx)));
        until(&mut ui, "connected again after changing the preference", ready);
        cuts.send(()).unwrap();
        until(&mut ui, "next loss", |ui| notice(ui).is_some());
        click(&mut ui, close);
        let count = calls.load(Ordering::SeqCst);
        advance(&mut ui, 7);
        assert_eq!(calls.load(Ordering::SeqCst), count);
        assert!(notice(&mut ui).is_none());
        ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&s.active_tab_id.clone(), cx)));
        stop.cancel();
        app.quit();
    }
}
