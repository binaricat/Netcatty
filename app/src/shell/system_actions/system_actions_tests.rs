use super::*;

#[cfg(all(test, feature = "ui-tests"))]
mod polling_tests {
    use super::super::super::ui_test_support::{click, connection_action, window};
    use russh::{server, Channel, ChannelId, Pty};
    use super::super::*;
    use crate::chrome::side_panel::state::SystemManagerTab;
    use crate::chrome::side_panel::system_manager::{
        polling::{SystemPollGlobal, SystemPollTarget},
        telemetry::SystemManagerTelemetryGlobal,
    };
    use gpui_kit::test::TestWindowExt;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant};

    // Only return synthetic samples. Never run the received shell commands.
    #[derive(Default)]
    struct OverviewPeer {
        overview: u32,
        requests: u32,
        toolbar: Option<Arc<AtomicU32>>,
        delayed: Vec<(ChannelId, String)>,
    }

    impl server::Handler for OverviewPeer {
        type Error = russh::Error;

        async fn auth_password(&mut self, _: &str, _: &str) -> Result<server::Auth, Self::Error> {
            Ok(server::Auth::Accept)
        }

        async fn channel_open_session(&mut self, _: Channel<server::Msg>, reply: server::ChannelOpenHandle, _: &mut server::Session) -> Result<(), Self::Error> {
            reply.accept().await;
            Ok(())
        }

        async fn pty_request(&mut self, id: ChannelId, _: &str, _: u32, _: u32, _: u32, _: u32, _: &[(Pty, u32)], s: &mut server::Session) -> Result<(), Self::Error> {
            s.channel_success(id)
        }

        async fn shell_request(&mut self, id: ChannelId, s: &mut server::Session) -> Result<(), Self::Error> {
            s.channel_success(id)
        }

        async fn exec_request(&mut self, id: ChannelId, data: &[u8], s: &mut server::Session) -> Result<(), Self::Error> {
            let command = String::from_utf8_lossy(data);
            let toolbar = command.contains("print \"CPU\"") && self.toolbar.is_some();
            let output = if command.contains("PERCORERAW:") {
                self.overview += 1;
                let n = self.overview;
                // Overview coalesces identical points. Alternate the idle delta on each core.
                let idle = n * 40 + (n % 2) * 10;
                format!("CPURAW:{} {}|CORES:2|PERCORERAW:{n}00:{idle},{n}00:{idle}|\
                    MEMINFO:16000 4000 500 3500 2048 1536|DISKIO:{n}.0;sda:{n}00:{n}0|\
                    HOST:fixture|OS:Linux|UPTIME:90060|LOAD:0.80 0.65 0.50\n", n * 200, idle * 2)
            } else if command.contains("print \"CPU\"") {
                self.requests += 1;
                // The two superseded requests have distinct, observable stale values.
                let n = match self.requests {
                    3 | 4 if toolbar => self.requests + 30,
                    5.. if toolbar => self.requests - 2,
                    n => n,
                };
                format!("CPU {} 0 0 {} 0 0 0\nMEM MemTotal: 10000\nMEM MemAvailable: {}\nDISK 10000 {}\nCORE cpu0 {n}00 {n}0\nCORE cpu1 {n}00 0\nMEM SwapTotal: 2048\nMEM SwapFree: 512\nPROCS 42;7.2;worker\nIFACES eth0:{n}000:{n}00\nDISKS /:10:25:40:fs=ext4:/dev/sda,/data:50:100:50:fs=xfs:/dev/vdb\nUP {n}\n",
                    30 * n, 70 * n, 5000 - 100 * n, 2000 + 100 * n)
            } else if command.contains("__NC_OS__") {
                "__NC_OS__=Linux\nID=ubuntu\n__NC_SS__=1\n__NC_TMUX__=1\n".into()
            } else if command.contains("cat /etc/os-release") {
                // The terminal gates sampling on its own distro probe, separate from Overview.
                "ID=ubuntu\n".into()
            } else if command.contains("__TMUX_VERSION__") {
                "__TMUX_VERSION__=tmux 3.4\n__TMUX_BIN__=/usr/bin/tmux\n".into()
            } else if command.contains("list-sessions") {
                "cedar: 1 windows (created Thu Jun 11 00:38:14 2026)\n".into()
            } else if command.contains("ps -eo pid=") {
                "101 1 fixture S 1.0 0.1 1024 2048 00:20 sample\n".into()
            } else {
                String::new()
            };
            // A slow first two samples must still yield two distinct requests
            // five seconds apart. Reusing the first result for another tick
            // leaves CPU pending and doubles the refresh interval.
            if toolbar && self.requests <= 2 {
                tokio::time::sleep(Duration::from_millis(3200)).await;
            }
            s.channel_success(id)?;
            if toolbar && matches!(self.requests, 3 | 4) {
                self.delayed.push((id, output));
            } else {
                // Release both stale replies after the fresh one, on their original channels.
                let late = if toolbar { std::mem::take(&mut self.delayed) } else { Vec::new() };
                for (channel, body) in std::iter::once((id, output)).chain(late) {
                    s.data(channel, bytes::Bytes::from(body))?;
                    s.exit_status_request(channel, 0)?;
                    s.eof(channel)?;
                    s.close(channel)?;
                }
            }
            if toolbar {
                self.toolbar.as_ref().unwrap().store(self.requests, Ordering::Release);
            }
            Ok(())
        }
    }

    #[::core::prelude::v1::test]
    fn local_toolbar_and_system_panel_refresh_while_idle() {
        use gpui_kit::{size, px};
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = window(root.path());
        ui.update(|w, cx| shell.update(cx, |s, cx| s.on_new_local_shell_action(&NewLocalShellAction, w, cx)));
        until(&mut ui, "local PTY connected", |ui| ui.read(|cx| {
            let s = shell.read(cx);
            s.workspace_controller.focused_session_id(&s.active_tab_id, cx)
                .and_then(|id| s.workspace_controller.sessions.get_session(&id))
                .is_some_and(|t| t.read(cx).status == netcatty_terminal::SessionStatus::Connected)
        }));
        ui.simulate_resize(size(px(1500.), px(920.)));
        let (sid, terminal) = ui.read(|cx| {
            let s = shell.read(cx);
            let sid = s.workspace_controller.focused_session_id(&s.active_tab_id, cx).unwrap();
            let terminal = s.workspace_controller.sessions.get_session(&sid).unwrap();
            (sid, terminal)
        });
        let strip: &'static str = Box::leak(format!("terminal-server-stats-{sid}").into_boxed_str());
        let sample = |ui: &mut VisualTestContext| ui.read(|cx| terminal.read(cx).stats.clone());
        until(&mut ui, "local toolbar", |ui| ui.debug_bounds(strip).is_some());
        let first = sample(&mut ui).unwrap();
        assert!(first.mem_total_bytes > 0 && first.mem_used_bytes > 0);
        assert!(first.disk_total_bytes > 0 && !first.cpu_per_core.is_empty());
        assert!(!first.cpu_pending && (0.0..=100.0).contains(&first.cpu_percent));
        assert!(first.latency_ms.is_none());

        ui.update(|w, cx| shell.update(cx, |s, cx| {
            s.handle_side_panel_action(SidePanelAction::OpenTool(SidePanelTool::SystemManager), w, cx);
            s.handle_side_panel_action(SidePanelAction::SystemSelectTab(SystemManagerTab::Overview), w, cx);
        }));
        until(&mut ui, "two real local overview samples", |ui| {
            ui.debug_bounds("sp-sys-cpu-cores-card").is_some() && ui.read(|cx| {
                let system = &shell.read(cx).side_panel_state.system;
                assert_eq!(system.session_state, SystemSessionState::Connected);
                assert!(system.local_session && !system.can_forward_ports);
                cx.try_global::<SystemManagerTelemetryGlobal>()
                    .and_then(|g| g.attempt(system.source_attempt))
                    .is_some_and(|a| a.overview_history.len() >= 2 && a.overview.as_ref()
                        .is_some_and(|o| o.cpu_cores == first.cpu_cores && o.mem_total_mb.unwrap_or_default() > 0.))
            })
        });
        until(&mut ui, "local toolbar refresh", |ui| {
            sample(ui).is_some_and(|st| st.last_updated_ms > first.last_updated_ms)
        });
        let second = sample(&mut ui).unwrap();
        let elapsed = second.last_updated_ms.unwrap() - first.last_updated_ms.unwrap();
        eprintln!("Local terminal sample interval: {elapsed} ms");
        assert!((3500..8000).contains(&elapsed));
        assert!(ui.debug_bounds(strip).is_some());
    }

    fn until(
        ui: &mut VisualTestContext,
        what: &str,
        mut condition: impl FnMut(&mut VisualTestContext) -> bool,
    ) {
        let start = Instant::now();
        loop {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if condition(ui) {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(15), "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[::core::prelude::v1::test]
    fn live_system_manager_polling_lifecycle_across_tabs_pause_close_switch_and_disconnect() {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = window(root.path());

        let (server, _, _) = connect_peers(&shell, &mut ui, &["one", "two"], None);
        exercise_overview(shell, ui, server);
    }

    #[::core::prelude::v1::test]
    fn ssh_toolbar_refreshes_while_idle_and_obeys_live_settings() {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
        use crate::shell::ssh_multifactor_tests::check_fixture_binding;
        let requests = Arc::new(AtomicU32::new(0));
        let (server, port, pin) = connect_peers(&shell, &mut ui, &["stats"], Some(requests.clone()));
        let terminal = ui.read(|cx| {
            let s = shell.read(cx);
            let sid = s.workspace_controller.focused_session_id(&s.active_tab_id, cx).unwrap();
            s.workspace_controller.sessions.get_session(&sid).unwrap()
        });
        let sid = ui.read(|cx| terminal.read(cx).session_id.clone());
        let strip: &'static str = Box::leak(format!("terminal-server-stats-{sid}").into_boxed_str());
        let sample = |ui: &mut VisualTestContext| ui.read(|cx| terminal.read(cx).stats.clone());
        let configure = |ui: &mut VisualTestContext, enabled, seconds| {
            SettingsRuntime::open_in_dir(root.path().to_owned()).unwrap()
                .update_settings(|s| {
                    s.terminal_settings.show_server_stats = enabled;
                    s.terminal_settings.server_stats_refresh_interval = seconds;
                }).unwrap();
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| s.sync_settings_from_disk(cx));
                w.render_frame(cx);
            });
        };
        until(&mut ui, "first toolbar sample", |ui| sample(ui).is_some());
        ui.read(|cx| check_fixture_binding(shell.read(cx), &sid, "stats", port, Some(&pin)));
        let first = sample(&mut ui).unwrap();
        assert_eq!(first.uptime_secs, 1);
        assert!(first.cpu_pending);
        assert!(ui.debug_bounds(strip).is_some());
        let start = Instant::now();
        until(&mut ui, "second toolbar sample", |ui| {
            sample(ui).is_some_and(|st| st.uptime_secs >= 2)
        });
        let interval = start.elapsed();
        eprintln!("SSH toolbar sample interval: {interval:?}");
        assert!((Duration::from_secs(4)..Duration::from_secs(8)).contains(&interval));
        let second = sample(&mut ui).unwrap();
        assert!(!second.cpu_pending);
        assert!(second.last_updated_ms > first.last_updated_ms);
        assert!((second.cpu_percent - 30.0).abs() < 0.01);
        assert!(second.mem_used_bytes > first.mem_used_bytes);
        assert!(second.disk_used_bytes > first.disk_used_bytes);
        assert_eq!(first.cpu_per_core, vec![0., 0.]);
        assert_eq!(second.cpu_per_core, vec![90., 100.]);
        assert_eq!(second.swap_used_bytes, 1536 * 1024);
        assert_eq!(second.top_processes[0].command, "worker");
        assert_eq!(second.disks[1].mount_point, "/data");
        assert_eq!(second.net_interfaces[0].name, "eth0");
        assert!(second.net_interfaces[0].rx_bytes_per_sec > 0);
        assert_eq!(second.net_rx_bytes_per_sec, second.net_interfaces[0].rx_bytes_per_sec);

        until(&mut ui, "in-flight five-second request", |_| requests.load(Ordering::Acquire) == 3);
        configure(&mut ui, true, 60);
        std::thread::sleep(Duration::from_millis(5400));
        ui.run_until_parked();
        assert_eq!(requests.load(Ordering::Acquire), 4, "long interval must start a new probe");
        assert_eq!(sample(&mut ui).unwrap().uptime_secs, 2);
        configure(&mut ui, true, 5);
        until(&mut ui, "shorter interval on same SSH connection", |ui| {
            let st = sample(ui).unwrap();
            assert!(matches!(st.uptime_secs, 2 | 3), "stale toolbar reply: {}", st.uptime_secs);
            st.uptime_secs == 3
        });
        assert_eq!(requests.load(Ordering::Acquire), 5);
        configure(&mut ui, false, 5);
        assert!(ui.debug_bounds(strip).is_none());
        std::thread::sleep(Duration::from_millis(5400));
        ui.run_until_parked();
        assert_eq!(sample(&mut ui).unwrap().uptime_secs, 3);
        assert_eq!(requests.load(Ordering::Acquire), 5);
        configure(&mut ui, true, 5);
        until(&mut ui, "resumed toolbar sampling", |ui| {
            sample(ui).is_some_and(|st| st.uptime_secs == 4)
        });
        assert_eq!(requests.load(Ordering::Acquire), 6);
        assert!(ui.debug_bounds(strip).is_some());

        // The new connection reuses this terminal id but has its own counters.
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            assert!(s.workspace_controller.sessions.reconnect_session(&sid, cx));
        }));
        assert!(sample(&mut ui).is_none());
        until(&mut ui, "new attempt has an independent baseline", |ui| {
            sample(ui).is_some_and(|st| st.uptime_secs == 1 && st.cpu_pending)
        });
        ui.read(|cx| check_fixture_binding(shell.read(cx), &sid, "stats", port, Some(&pin)));
        server.abort();
    }

    fn connect_peers(
        shell: &Entity<NetcattyShell>, ui: &mut VisualTestContext, ids: &[&str],
        mut toolbar: Option<Arc<AtomicU32>>,
    ) -> (tokio::task::JoinHandle<()>, u16, String) {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let mut config = super::super::super::ssh_startup_tests::recorder_config();
        let pin = config.keys[0].public_key().fingerprint(russh::keys::ssh_key::HashAlg::Sha256).to_string();
        // The default russh banner opts out of auxiliary SSH channels.
        Arc::get_mut(&mut config).unwrap().server_id =
            russh::SshId::Standard("SSH-2.0-OpenSSH_9.9".into());
        let server = ui.read(TokioRuntime::handle).spawn(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            while let Ok((socket, _)) = listener.accept().await {
                let config = config.clone();
                let peer = OverviewPeer { toolbar: toolbar.take(), ..Default::default() };
                tokio::spawn(async move {
                    let _ = server::run_stream(config, socket, peer).await;
                });
            }
        });
        ui.update(|_, cx| {
            cx.default_global::<SystemPollGlobal>().test_interval_override =
                Some(Duration::from_millis(80));
        });
        let add = connection_action(ui, "terminal.hostKey.addAndContinue");
        for &id in ids {
            ui.update(|w, cx| shell.update(cx, |s, cx| {
                let host = netcatty_domain::models::Host {
                    id: id.into(), label: id.into(), hostname: "127.0.0.1".into(),
                    username: "fixture".into(), port: Some(port),
                    auth_method: Some(netcatty_domain::models::HostAuthMethod::Password),
                    ..Default::default()
                };
                s.vault_runtime.as_mut().unwrap().save_host_form_with_password(host.clone(), Some("fixture".into())).unwrap();
                s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
                s.activate_vault_host(id.into(), w, cx);
            }));
            until(ui, "loopback fixture connected", |ui| {
                if ui.debug_bounds(add).is_some() {
                    click(ui, add);
                }
                ui.read(|cx| {
                    let s = shell.read(cx);
                    s.workspace_controller.focused_session_id(&s.active_tab_id, cx)
                        .and_then(|id| s.workspace_controller.sessions.get_session(&id))
                        .is_some_and(|t| t.read(cx).status == netcatty_terminal::SessionStatus::Connected)
                })
            });
        }
        (server, port, pin)
    }

    #[::core::prelude::v1::test]
    fn tmux_old_generation_exits_without_applying_after_reconnect_or_close() {
        use super::super::super::system_tmux::{TmuxPollProbe, TmuxReceipt};
        use futures::channel::oneshot;
        use std::{cell::Cell, rc::Rc};

        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = window(root.path());
        let (server, _, _) = connect_peers(&shell, &mut ui, &["cedar"], None);
        let (tab, sid) = ui.read(|cx| {
            let s = shell.read(cx);
            (s.active_tab_id.clone(), s.workspace_controller.focused_session_id(&s.active_tab_id, cx).unwrap())
        });
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            s.side_panel_state.open_tool(SidePanelTool::SystemManager);
            s.sync_system_source(cx);
        }));
        for reconnect in [true, false] {
            until(&mut ui, "tmux capability", |ui| ui.read(|cx| {
                let state = &shell.read(cx).side_panel_state.system;
                !state.loading && state.capabilities.as_ref().is_some_and(|c| c.has_tmux)
            }));
            ui.update(|w, cx| shell.update(cx, |s, cx| {
                s.handle_side_panel_action(SidePanelAction::SystemSelectTab(SystemManagerTab::Tmux), w, cx);
            }));
            until(&mut ui, "current attempt accepts cedar", |ui| ui.read(|cx| {
                let s = shell.read(cx);
                let state = &s.side_panel_state.system;
                state.source_attempt == s.system_attempt(cx)
                    && state.tmux_sessions.iter().any(|row| row.name == "cedar")
            }));
            let ready = Rc::new(Cell::new(None));
            let applied = Rc::new(Cell::new(false));
            let (resume, release) = oneshot::channel();
            let (exited, mut done) = oneshot::channel();
            let old = ui.update(|w, cx| shell.update(cx, |s, cx| {
                s.handle_side_panel_action(SidePanelAction::SystemSelectTab(SystemManagerTab::Overview), w, cx);
                cx.set_global(TmuxPollProbe(Some(TmuxReceipt {
                    ready: ready.clone(), release, applied: applied.clone(), exited,
                })));
                s.handle_side_panel_action(SidePanelAction::SystemSelectTab(SystemManagerTab::Tmux), w, cx);
                s.system_attempt(cx).unwrap()
            }));
            until(&mut ui, "parsed tmux reply before Shell update", |_| ready.get().is_some());
            let generation = ready.get().unwrap();
            ui.update(|_, cx| shell.update(cx, |s, cx| {
                assert_eq!(cx.global::<SystemPollGlobal>().generation, generation);
                if reconnect {
                    assert!(s.workspace_controller.sessions.reconnect_session(&sid, cx));
                } else {
                    s.close_tab(&tab, cx);
                }
                s.sync_system_source(cx);
            }));
            until(&mut ui, "old attempt replaced or closed", |ui| ui.read(|cx| {
                let s = shell.read(cx);
                cx.global::<SystemPollGlobal>().generation != generation && if reconnect {
                    s.workspace_controller.focused_session_id(&tab, cx).as_ref() == Some(&sid)
                        && s.system_attempt(cx).is_some_and(|a| a != old)
                } else {
                    s.workspace_controller.sessions.get_session(&sid).is_none()
                }
            }));
            resume.send(()).unwrap();
            until(&mut ui, "old tmux loop returned", |_| done.try_recv().unwrap() == Some(generation));
            assert!(!applied.get());
        }
        server.abort();
    }

    fn exercise_overview(shell: Entity<NetcattyShell>, mut ui: VisualTestContext, server: tokio::task::JoinHandle<()>) {
        let (tab1, tab2, sid1, sid2) = ui.read(|cx| {
            let s = shell.read(cx);
            assert_eq!(s.tabs.len(), 2);
            let t1 = s.tabs[0].id.clone();
            let t2 = s.tabs[1].id.clone();
            let s1 = s.workspace_controller.focused_session_id(&t1, cx).unwrap();
            let s2 = s.workspace_controller.focused_session_id(&t2, cx).unwrap();
            (t1, t2, s1, s2)
        });

        until(&mut ui, "both loopback sessions connected", |ui| {
            ui.read(|cx| {
                let s = shell.read(cx);
                let ok1 = s
                    .workspace_controller
                    .sessions
                    .get_session(&sid1)
                    .is_some_and(|t| t.read(cx).status == netcatty_terminal::SessionStatus::Connected);
                let ok2 = s
                    .workspace_controller
                    .sessions
                    .get_session(&sid2)
                    .is_some_and(|t| t.read(cx).status == netcatty_terminal::SessionStatus::Connected);
                ok1 && ok2
            })
        });

        // Open System Manager on Overview for active tab2
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.side_panel_state.open_tool(SidePanelTool::SystemManager);
                s.handle_side_panel_action(
                    SidePanelAction::SystemSelectTab(SystemManagerTab::Overview),
                    w,
                    cx,
                );
            });
            w.render_frame(cx);
        });

        let attempt2 = ui.read(|cx| shell.read(cx).side_panel_state.system.source_attempt.unwrap());

        // Wait until >= 2 real Overview polls complete (populating cpu_per_core & history)
        until(&mut ui, "real overview telemetry & DiskIoSummary + cpuPerCore cards", |ui| {
            let has_ui = ui.debug_bounds("sp-sys-disk-io").is_some()
                && ui.debug_bounds("sp-sys-cpu-cores-card").is_some();
            has_ui
                && ui.read(|cx| {
                    cx.try_global::<SystemManagerTelemetryGlobal>()
                        .and_then(|g| g.attempt(Some(attempt2)))
                        .is_some_and(|a| {
                            a.overview_history.len() >= 2
                                && a.overview
                                    .as_ref()
                                    .is_some_and(|ov| ov.cpu_cores == Some(2) && ov.cpu_per_core.len() == 2)
                        })
                })
        });

        // Switch System Manager tab to Processes -> poll target switches cleanly & populates live processes
        let gen_overview = ui.read(|cx| {
            cx.try_global::<SystemPollGlobal>()
                .map_or(0, |g| g.generation)
        });
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_side_panel_action(
                    SidePanelAction::SystemSelectTab(SystemManagerTab::Processes),
                    w,
                    cx,
                );
            });
            w.render_frame(cx);
        });
        until(&mut ui, "Processes tab polls and switches poll target", |ui| {
            ui.read(|cx| {
                let Some(g) = cx.try_global::<SystemPollGlobal>() else {
                    return false;
                };
                let procs_active = g
                    .active
                    .as_ref()
                    .is_some_and(|k| k.target == SystemPollTarget::Processes && k.attempt == attempt2);
                let has_procs = !shell.read(cx).side_panel_state.system.processes.is_empty();
                procs_active && g.generation > gen_overview && has_procs
            })
        });

        // Switch to Ports -> poll target switches cleanly
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_side_panel_action(
                    SidePanelAction::SystemSelectTab(SystemManagerTab::Ports),
                    w,
                    cx,
                );
            });
            w.render_frame(cx);
        });
        ui.read(|cx| {
            let g = cx.try_global::<SystemPollGlobal>().expect("poll global");
            assert_eq!(
                g.active.as_ref().map(|k| k.target),
                Some(SystemPollTarget::Ports)
            );
        });

        // Switch back to Overview -> close panel cancels poll while preserving cached Overview stats
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_side_panel_action(
                    SidePanelAction::SystemSelectTab(SystemManagerTab::Overview),
                    w,
                    cx,
                );
                s.handle_side_panel_action(SidePanelAction::ClosePanel, w, cx);
            });
            w.render_frame(cx);
        });
        ui.read(|cx| {
            assert!(
                cx.try_global::<SystemPollGlobal>()
                    .is_none_or(|g| g.active.is_none())
            );
            assert!(
                cx.try_global::<SystemManagerTelemetryGlobal>()
                    .and_then(|g| g.attempt(Some(attempt2)))
                    .is_some_and(|a| a.overview.is_some())
            );
        });

        // Reopen panel -> resumes polling; Pause cancels polling cleanly
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_side_panel_action(
                    SidePanelAction::OpenTool(SidePanelTool::SystemManager),
                    w,
                    cx,
                );
            });
            w.render_frame(cx);
        });
        assert!(ui.read(|cx| {
            cx.try_global::<SystemPollGlobal>()
                .and_then(|g| g.active.as_ref())
                .is_some_and(|k| k.target == SystemPollTarget::Overview && k.attempt == attempt2)
        }));

        ui.update(|w, cx| {
            cx.default_global::<SystemPollGlobal>().paused = true;
            shell.update(cx, |s, cx| s.sync_system_source(cx));
            w.render_frame(cx);
        });
        assert!(ui.read(|cx| {
            cx.try_global::<SystemPollGlobal>()
                .is_none_or(|g| g.active.is_none())
        }));

        ui.update(|w, cx| {
            cx.default_global::<SystemPollGlobal>().paused = false;
            shell.update(cx, |s, cx| s.sync_system_source(cx));
            w.render_frame(cx);
        });
        assert!(ui.read(|cx| {
            cx.try_global::<SystemPollGlobal>().is_some_and(|g| g.active.is_some())
        }));

        // Switch to tab1 (SystemManager closed on tab1) -> tab2 poll cancels cleanly
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.set_active_tab_id(tab1.clone());
                s.sync_system_source(cx);
            });
            w.render_frame(cx);
        });
        assert!(ui.read(|cx| {
            cx.try_global::<SystemPollGlobal>()
                .is_none_or(|g| g.active.is_none())
        }));

        // Open SystemManager on tab1 -> attempt1 binds and polls
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.side_panel_state.open_tool(SidePanelTool::SystemManager);
                s.sync_system_source(cx);
            });
            w.render_frame(cx);
        });
        let attempt1 = ui.read(|cx| shell.read(cx).side_panel_state.system.source_attempt.unwrap());
        assert_ne!(attempt1, attempt2);
        assert!(ui.read(|cx| {
            cx.try_global::<SystemPollGlobal>()
                .and_then(|g| g.active.as_ref())
                .is_some_and(|k| k.attempt == attempt1)
        }));
        until(&mut ui, "tab1 poll collects fresh overview telemetry", |ui| {
            ui.read(|cx| {
                cx.try_global::<SystemManagerTelemetryGlobal>()
                    .and_then(|g| g.attempt(Some(attempt1)))
                    .is_some_and(|a| a.overview.is_some())
            })
        });

        // Disconnect tab1 -> polling stops, attempt1 telemetry clears, and session_state returns to NoSession
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.workspace_controller.sessions.disconnect_session(&sid1, cx);
                s.sync_system_source(cx);
            });
            w.render_frame(cx);
        });
        ui.read(|cx| {
            assert!(
                cx.try_global::<SystemPollGlobal>()
                    .is_none_or(|g| g.active.is_none())
            );
            assert!(
                cx.try_global::<SystemManagerTelemetryGlobal>()
                    .and_then(|g| g.attempt(Some(attempt1)))
                    .is_none()
            );
            assert_eq!(
                shell.read(cx).side_panel_state.system.session_state,
                SystemSessionState::NoSession
            );
        });
        server.abort();
        let _ = tab2;
    }
}
