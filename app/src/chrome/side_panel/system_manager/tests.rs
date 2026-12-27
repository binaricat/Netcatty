//! Unit and GPUI UI tests for Overview subcards, GPU sparklines/vendor badges, and confirm dialog variants.

#[cfg(all(test, feature = "ui-tests"))]
mod ui_tests {
    use std::sync::Arc;

    use gpui_kit::test::TestWindowExt;
    use gpui_kit::*;
    use netcatty_transport::system_manager::{
        AcceleratorDeviceInfo, AcceleratorProcessInfo, AcceleratorSnapshot, AcceleratorVendor,
        ExtendedSystemCapabilities, ServiceScope,
    };
    use netcatty_transport::types::SystemdAction;

    use super::super::super::state::{
        DockerImageRow, SystemConfirmAction, SystemDockerContainerOp, SystemManagerPanelState,
        SystemManagerTab, SystemSessionState,
    };
    use super::super::telemetry::{
        GpuHistorySample, MountedDiskInfo, NetInterfaceSample, OverviewStatsSnapshot,
        SystemManagerTelemetryGlobal, TopProcessSample, apply_overview_to_panel_state,
        gpu_device_key,
    };
    use super::super::{render_system_manager_panel};

    struct PanelHarness(SystemManagerPanelState);

    impl Render for PanelHarness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let tokens =
                crate::theme::AppearanceStore::new(crate::theme::ResolvedThemeMode::Dark).tokens();
            let panel = cx.weak_entity();
            let panel_view = render_system_manager_panel(
                &tokens,
                &self.0,
                380.0,
                std::rc::Rc::new(move |action, _, cx| {
                    if let super::super::super::state::SidePanelAction::SystemForwardEdited(id) = action {
                        let _ = panel.update(cx, |panel, cx| {
                            let draft = panel.0.forward_editor.as_mut().unwrap();
                            assert_eq!(draft.id, id);
                            draft.validation = None;
                            cx.notify();
                        });
                    } else if let super::super::super::state::SidePanelAction::SystemSignalProcess { pid, signal } = action {
                        let _ = panel.update(cx, |panel, cx| {
                            panel.0.confirm_action = Some(SystemConfirmAction::SignalProcess { pid, signal });
                            cx.notify();
                        });
                    } else if let super::super::super::state::SidePanelAction::SystemRetryFullRefresh(request) = action {
                        let _ = panel.update(cx, |panel, cx| {
                            assert_eq!(panel.0.refresh_request, Some(request));
                            panel.0.error = None;
                            cx.notify();
                        });
                    } else if let super::super::super::state::SidePanelAction::SystemRequestConfirm(target) = action {
                        let _ = panel.update(cx, |panel, cx| {
                            panel.0.confirm_action = Some(target);
                            cx.notify();
                        });
                    }
                }),
                window,
                cx,
            );
            if self.0.active_tab.is_system_list() {
                div().size_full().flex().flex_col().child(panel_view).into_any_element()
            } else {
                panel_view
            }
        }
    }

    fn test_window_with_state(
        state: SystemManagerPanelState,
    ) -> (TestAppContext, Entity<PanelHarness>, VisualTestContext) {
        let mut cfg = test_scheduler::TestSchedulerConfig::with_seed(0);
        cfg.randomize_order = false;
        let scheduler = Arc::new(test_scheduler::TestScheduler::new(cfg));
        let mut app = TestAppContext::build(TestDispatcher::from_scheduler(scheduler), None);
        let (handle, panel) = app.update(|cx| {
            gpui_kit::init(cx);
            crate::ui_bridge::UiInputRegistry::init(cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(460.), px(780.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |_, cx| cx.new(|_| PanelHarness(state)),
            )
            .unwrap()
        });
        let ui = VisualTestContext::from_window(handle, &app);
        (app, panel, ui)
    }

    #[::core::prelude::v1::test]
    fn ui_full_refresh_retry_targets_the_failed_request_after_list_refresh() {
        for active_tab in [SystemManagerTab::Ports, SystemManagerTab::Services] {
            let (_app, panel, mut ui) = test_window_with_state(SystemManagerPanelState {
                session_state: SystemSessionState::Connected, active_tab, loaded: true,
                error: Some("probe failed".into()), refresh_request: Some(uuid::Uuid::new_v4()),
                ..Default::default()
            });
            for busy in [true, false] {
                ui.update(|_, cx| panel.update(cx, |p, cx| {
                    p.0.list_refreshing = busy;
                    cx.notify();
                }));
                ui.update(|w, cx| w.render_frame(cx));
                let retry = ui.debug_bounds("sp-system-retry-full").unwrap();
                ui.simulate_click(retry.center(), Modifiers::default());
                ui.read(|cx| assert_eq!(panel.read(cx).0.error.is_some(), busy));
            }
        }
    }

    #[::core::prelude::v1::test]
    fn ui_ports_and_services_keep_independent_queries_after_no_matches() {
        use super::super::super::state::{ListeningPortRow, SystemServiceRow};
        use super::super::filter_key;
        use crate::ui_bridge::UiInputRegistry;
        use SystemManagerTab::{Ports, Services};

        let (_app, panel, mut ui) = test_window_with_state(SystemManagerPanelState {
            session_state: SystemSessionState::Connected, active_tab: Ports, loaded: true,
            listening_ports: vec![ListeningPortRow {
                proto: "tcp".into(), bind_addr: "192.0.2.1".into(), port: 20121,
                process: "Écho121".into(), pid: 20121, forwarded: false,
            }],
            services: vec![SystemServiceRow {
                unit: "lab20009.service".into(), description: "Écho009".into(),
                scope: ServiceScope::System, active_state: "active".into(), sub_state: "running".into(),
                active: true, enabled: true,
            }],
            ..Default::default()
        });
        for (tab, edit, expected, visible) in [
            (Ports, Some("missing"), "missing", false),
            (Services, None, "", true),
            (Services, Some("écho009"), "écho009", true),
            (Ports, None, "missing", false),
            (Ports, Some("écho121"), "écho121", true),
            (Services, None, "écho009", true),
        ] {
            ui.update(|w, cx| {
                panel.update(cx, |p, cx| { p.0.active_tab = tab; cx.notify(); });
                w.render_frame(cx);
                let key = filter_key(&panel.read(cx).0);
                if let Some(value) = edit {
                    UiInputRegistry::set_value(key, value, w, cx);
                    panel.update(cx, |_, cx| cx.notify());
                    w.render_frame(cx);
                }
                assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), key, cx), expected);
            });
            let list = if tab == Ports { "sp-sys-ports-list" } else { "sp-sys-services-list" };
            assert_eq!(ui.debug_bounds(list).is_some(), visible, "{tab:?}: {expected}");
        }
    }

    #[::core::prelude::v1::test]
    fn ui_ports_refresh_keeps_tied_endpoints_and_filter_anchor() {
        use super::super::super::state::{ListeningPortRow, PortsFilter};
        let listening_ports = (1..=240).map(|n| ListeningPortRow {
            proto: if n % 3 == 0 { "udp" } else { "tcp" }.into(),
            bind_addr: if n == 122 { "192.0.2.2" } else { "192.0.2.1" }.into(),
            port: 20000 + if n == 122 { 121 } else { n },
            process: format!("worker {n}"), pid: 71000 + u32::from(n), forwarded: false,
        }).collect();
        let (_app, panel, mut ui) = test_window_with_state(SystemManagerPanelState {
            session_state: SystemSessionState::Connected, active_tab: SystemManagerTab::Ports,
            source_attempt: Some(uuid::Uuid::new_v4()), loaded: true, listening_ports, ..Default::default()
        });
        let pos = scroll_to_middle(&mut ui, "sp-sys-ports-list", 22.);
        ui.update(|_, cx| panel.update(cx, |p, cx| {
            p.0.listening_ports.reverse();
            cx.notify();
        }));
        for (filter, pid) in [(PortsFilter::All, 71121), (PortsFilter::Udp, 71117)] {
            ui.update(|_, cx| panel.update(cx, |p, cx| {
                p.0.ports_filter = filter;
                p.0.confirm_action = None;
                cx.notify();
            }));
            ui.update(|w, cx| w.render_frame(cx));
            ui.simulate_click(pos, Modifiers::default());
            ui.read(|cx| assert_eq!(panel.read(cx).0.confirm_action,
                Some(SystemConfirmAction::SignalProcess { pid, signal: "TERM" })));
        }
    }

    #[::core::prelude::v1::test]
    fn ui_services_refresh_keeps_target_until_membership_or_host_changes() {
        use super::super::super::state::SystemServiceRow;
        let services = (1..=240).map(|n| SystemServiceRow {
            unit: format!("A{n:03}.service"), description: format!("worker {n}"),
            scope: ServiceScope::System, active_state: "active".into(), sub_state: "running".into(),
            active: true, enabled: true,
        }).collect();
        let (_app, panel, mut ui) = test_window_with_state(SystemManagerPanelState {
            session_state: SystemSessionState::Connected, active_tab: SystemManagerTab::Services,
            source_attempt: Some(uuid::Uuid::new_v4()), loaded: true, services, ..Default::default()
        });
        let pos = scroll_to_middle(&mut ui, "sp-sys-services-list", 50.);
        for host in ['A', 'B'] {
            ui.update(|_, cx| panel.update(cx, |p, cx| {
                if host == 'A' {
                    let svc = &mut p.0.services[120];
                    svc.active = false;
                    svc.active_state = "failed".into();
                } else {
                    p.0.source_attempt = Some(uuid::Uuid::new_v4());
                    p.0.confirm_action = None;
                    for svc in &mut p.0.services { svc.unit.replace_range(..1, "B"); }
                }
                cx.notify();
            }));
            ui.update(|w, cx| w.render_frame(cx));
            ui.simulate_click(pos, Modifiers::default());
            ui.read(|cx| assert_eq!(panel.read(cx).0.confirm_action,
                Some(SystemConfirmAction::ServiceAction {
                    unit: format!("{host}121.service"), scope: ServiceScope::System, action: SystemdAction::Start,
                })));
        }
    }

    #[::core::prelude::v1::test]
    fn ui_services_same_name_keeps_clicked_scope_after_reversed_refresh() {
        use super::super::super::state::SystemServiceRow;
        let services = [ServiceScope::System, ServiceScope::User].map(|scope| SystemServiceRow {
            unit: "worker.service".into(), description: scope.as_str().into(),
            scope, active_state: "active".into(), sub_state: "running".into(),
            active: true, enabled: true,
        });
        let (_app, panel, mut ui) = test_window_with_state(SystemManagerPanelState {
            session_state: SystemSessionState::Connected, active_tab: SystemManagerTab::Services,
            source_attempt: Some(uuid::Uuid::new_v4()), loaded: true,
            services: services.into(), ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
        ui.update(|_, cx| panel.update(cx, |p, cx| {
            p.0.services.reverse();
            cx.notify();
        }));
        for (y, scope) in [(27., ServiceScope::System), (81., ServiceScope::User)] {
            ui.update(|w, cx| w.render_frame(cx));
            let bounds = ui.debug_bounds("sp-sys-services-list").unwrap();
            ui.simulate_click(point(bounds.right() - px(50.), bounds.top() + px(y)), Modifiers::default());
            ui.update(|_, cx| panel.update(cx, |p, cx| {
                assert_eq!(p.0.confirm_action.take(), Some(SystemConfirmAction::ServiceAction {
                    unit: "worker.service".into(), scope, action: SystemdAction::Stop,
                }));
                cx.notify();
            }));
        }
    }

    fn scroll_to_middle(ui: &mut VisualTestContext, list: &'static str, inset: f32) -> Point<Pixels> {
        ui.update(|w, cx| w.render_frame(cx));
        ui.run_until_parked();
        let bounds = ui.debug_bounds(list).unwrap();
        ui.simulate_event(ScrollEvent {
            position: bounds.center(), delta: ScrollDelta::Pixels(point(px(0.), px(-6480.))),
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
        point(bounds.right() - px(inset), bounds.top() + px(27.))
    }

    #[::core::prelude::v1::test]
    fn ui_process_virtual_scroll_keeps_offset_and_retargets_inserted_rows() {
        use super::super::super::state::ProcessRow;
        let processes = (1..=240).map(|n| ProcessRow {
            pid: 7410000 + n, ppid: 7400000, user: "member".into(),
            name: format!("worker {n}"), cpu_pct: 0., mem_pct: 0., mem_mb: 0,
            rss_kb: 0, vsz_kb: 0, elapsed: "00:01".into(), state: "S".into(),
        }).collect();
        let (_app, panel, mut ui) = test_window_with_state(SystemManagerPanelState {
            session_state: SystemSessionState::Connected,
            active_tab: SystemManagerTab::Processes, source_attempt: Some(uuid::Uuid::new_v4()),
            loaded: true, processes, ..Default::default()
        });
        let frame = |ui: &mut VisualTestContext| {
            ui.update(|w, cx| {
                w.render_frame(cx);
                w.simulate_next_frame(cx);
            });
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        };
        frame(&mut ui);
        let list = ui.debug_bounds("sp-sys-processes-list").unwrap();
        assert_eq!(ui.debug_bounds("sp-proc-row-7410001").unwrap().size.height, px(56.));
        assert!(ui.debug_bounds("sp-proc-row-7410121").is_none());
        let scroll = |ui: &mut VisualTestContext, delta| {
            ui.simulate_event(ScrollEvent {
                position: list.center(),
                delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
                ..Default::default()
            });
            frame(ui);
        };
        scroll(&mut ui, -6720.);
        let middle = ui.debug_bounds("sp-proc-row-7410121").unwrap();
        assert_eq!(middle.origin.y, list.origin.y);
        assert!(ui.debug_bounds("sp-proc-row-7410001").is_none());
        assert!(ui.debug_bounds("sp-proc-row-7410240").is_none());
        ui.update(|_,cx| panel.update(cx, |panel, cx| {
            panel.0.selected_pid = Some(7410121);
            cx.notify();
        }));
        frame(&mut ui);
        assert_eq!(ui.debug_bounds("sp-proc-row-7410121").unwrap().size.height, px(168.));
        ui.update(|_,cx| panel.update(cx, |panel, cx| {
            panel.0.processes.drain(0..3);
            cx.notify();
        }));
        frame(&mut ui);
        let replacement = ui.debug_bounds("sp-proc-row-7410122").unwrap();
        assert_eq!(replacement.origin.y, list.origin.y);
        ui.simulate_click(point(replacement.right()-px(106.), replacement.center().y), Modifiers::default());
        ui.update(|_, cx| {
            assert_eq!(panel.read(cx).0.confirm_action, Some(SystemConfirmAction::SignalProcess { pid: 7410122, signal: "STOP" }));
            panel.update(cx, |panel, cx| {
                panel.0.confirm_action = None;
                cx.notify();
            });
        });
        frame(&mut ui);
        scroll(&mut ui, -15000.);
        assert_eq!(ui.debug_bounds("sp-proc-row-7410240").unwrap().bottom(), list.bottom());
        assert!(ui.debug_bounds("sp-proc-row-7410122").is_none());
        ui.update(|_,cx| panel.update(cx, |panel, cx| {
            panel.0.source_attempt = Some(uuid::Uuid::new_v4());
            cx.notify();
        }));
        frame(&mut ui);
        assert_eq!(ui.debug_bounds("sp-proc-row-7410004").unwrap().origin.y, list.origin.y);
    }

    #[::core::prelude::v1::test]
    fn ui_forward_editor_selects_initial_port_and_shows_only_current_validation() {
        use super::super::super::state::{ForwardEditor, ListeningPortRow};
        use crate::ui_bridge::UiInputRegistry;
        let attempt = uuid::Uuid::new_v4();
        let editor = ForwardEditor {
            id: uuid::Uuid::new_v4(),
            attempt,
            row: ListeningPortRow {
                proto: "tcp".into(), bind_addr: "127.0.0.1".into(), port: 8000,
                process: "echo".into(), pid: 42, forwarded: false,
            },
            host_id: "alpha".into(), host_label: "Alpha".into(),
            local: 8181, bind: "127.0.0.1".into(), busy: false,
            validation: Some("In use".into()), error: None,
        };
        let (_app, _, mut ui) = test_window_with_state(SystemManagerPanelState {
            session_state: SystemSessionState::Connected, active_tab: SystemManagerTab::Ports,
            source_attempt: Some(attempt), can_forward_ports: true, loaded: true,
            forward_editor: Some(editor), ..Default::default()
        });
        ui.update(|w, cx| {
            w.render_frame(cx);
            w.simulate_next_frame(cx);
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(ui.debug_bounds("sp-forward-dialog").unwrap().size.width, px(380.));
        assert!(ui.debug_bounds("sp-forward-error").is_some());
        ui.update(|w, cx| {
            let owner = w.window_handle().window_id();
            let input = UiInputRegistry::input(owner, "sp.sys.forward.port", cx).unwrap();
            assert!(input.focus_handle(cx).is_focused(w));
            assert_eq!(input.read(cx).selected_range(), 0..4);
            assert_eq!(UiInputRegistry::value(owner, "sp.sys.forward.bind", cx), "127.0.0.1");
        });
        ui.simulate_input("8182");
        ui.update(|w, cx| w.render_frame(cx));
        ui.update(|w, cx| assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), "sp.sys.forward.port", cx), "8182"));
        assert!(ui.debug_bounds("sp-forward-error").is_none());
        ui.simulate_keystrokes("up");
        ui.update(|w, cx| assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), "sp.sys.forward.port", cx), "8183"));
    }

    #[::core::prelude::v1::test]
    fn ui_image_rows_and_tag_prompt_have_independent_alias_targets() {
        use super::super::super::state::{DockerRuntimeKind, DockerSubTab};
        let images: Vec<_> = ["prod", "dev"].into_iter().map(|tag| DockerImageRow {
            id: "abab11111111".into(),
            repository: "alpine".into(),
            tag: tag.into(),
            size: "16 MB".into(),
            created: String::new(),
        }).collect();
        let state = SystemManagerPanelState {
            active_tab: SystemManagerTab::Docker,
            docker_sub_tab: DockerSubTab::Images,
            session_state: SystemSessionState::Connected,
            loaded: true,
            capabilities: Some(ExtendedSystemCapabilities {
                has_docker: true,
                ..Default::default()
            }),
            detected_container_sources: vec![DockerRuntimeKind::Docker],
            docker_images: images,
            ..Default::default()
        };
        let (_app, panel, mut ui) = test_window_with_state(state);
        ui.update(|w, cx| w.render_frame(cx));
        let first = ui.debug_bounds("sp-image-row-0").unwrap();
        let second = ui.debug_bounds("sp-image-row-1").unwrap();
        assert_eq!(first.size.height, px(57.));
        assert_eq!(second.origin.y - first.origin.y, px(57.));
        ui.update(|w, cx| {
            panel.update(cx, |panel, cx| {
                panel.0.image_tag_target = Some(panel.0.docker_images[1].key());
                cx.notify();
            });
            w.render_frame(cx);
            let owner = w.window_handle().window_id();
            assert_eq!(crate::ui_bridge::UiInputRegistry::value(owner, "sp.system.container.tag.repo", cx), "alpine");
            assert_eq!(crate::ui_bridge::UiInputRegistry::value(owner, "sp.system.container.tag.name", cx), "dev");
        });
        assert!(ui.debug_bounds("sp-image-tag-dialog").is_some());
    }

    #[::core::prelude::v1::test]
    fn ui_container_selects_only_appear_for_detected_and_valid_scopes() {
        use super::super::super::state::DockerRuntimeKind::{Docker, Kubernetes};
        let state = SystemManagerPanelState {
            active_tab: SystemManagerTab::Docker,
            session_state: SystemSessionState::Connected,
            loaded: true,
            capabilities: Some(ExtendedSystemCapabilities {
                has_docker: true,
                ..Default::default()
            }),
            detected_container_sources: vec![Docker],
            ..Default::default()
        };
        let (_app, panel, mut ui) = test_window_with_state(state);
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("sp-docker-rt").is_none());
        ui.update(|w, cx| {
            panel.update(cx, |panel, cx| {
                let state = &mut panel.0;
                state.capabilities.as_mut().unwrap().has_kubectl = true;
                state.detected_container_sources.push(Kubernetes);
                state.docker_runtime = Kubernetes;
                state.kube_contexts = vec!["east".into(), "west".into()];
                state.kube_context = Some("west".into());
                state.kube_namespaces = vec!["green".into()];
                state.kube_namespace = Some("missing".into());
                cx.notify();
            });
            w.render_frame(cx);
        });
        assert_eq!(ui.debug_bounds("sp-docker-rt").unwrap().size.height, px(24.));
        assert!(ui.debug_bounds("sp-k8s-context-select").is_some());
        assert!(ui.debug_bounds("sp-k8s-namespace-select").is_none());
        ui.update(|w, cx| {
            panel.update(cx, |panel, cx| {
                panel.0.kube_namespace = Some("green".into());
                cx.notify();
            });
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("sp-k8s-namespace-select").is_some());
    }

    #[::core::prelude::v1::test]
    fn ui_overview_renders_disk_io_summary_and_real_cpu_per_core_bars() {
        let attempt = uuid::Uuid::new_v4();
        let mut state = SystemManagerPanelState::default();
        state.session_state = SystemSessionState::Connected;
        state.active_tab = SystemManagerTab::Overview;
        state.source_attempt = Some(attempt);
        state.loaded = true;

        let (_app, panel, mut ui) = test_window_with_state(state);

        // First sample: disk I/O is pending (--) and cpuPerCore is empty ("No data", never fabricated)
        ui.update(|w, cx| {
            let snap1 = OverviewStatsSnapshot {
                cpu_percent: Some(28.0),
                cpu_cores: Some(4),
                cpu_per_core: Vec::new(),
                mem_used_mb: Some(4096.0),
                mem_total_mb: Some(16384.0),
                swap_used_mb: Some(128.0),
                swap_total_mb: Some(2048.0),
                disk_percent: Some(42.0),
                disk_used_gb: Some(42.0),
                disk_total_gb: Some(100.0),
                disks: vec![MountedDiskInfo {
                    available_gb: None,
                    mount_point: "/".into(),
                    used_gb: 42.0,
                    total_gb: 100.0,
                    percent: 42.0,
                    capacity_key: Some("/dev/sda1".into()),
                    filesystem_type: Some("ext4".into()),
                }],
                disk_read_speed: None,
                disk_write_speed: None,
                net_rx_speed: 2048.0,
                net_tx_speed: 1024.0,
                net_interfaces: vec![NetInterfaceSample {
                    name: "eth0".into(),
                    rx_bytes: 1_048_576,
                    tx_bytes: 524_288,
                    rx_speed: 2048.0,
                    tx_speed: 1024.0,
                }],
                top_processes: vec![TopProcessSample {
                    pid: "101".into(),
                    mem_percent: 4.5,
                    command: "postgres".into(),
                }],
                hostname: "prod-01".into(),
                os_name: "Ubuntu 24.04".into(),
                kernel_release: "6.8.0".into(),
                uptime_secs: Some(90_000),
                load_average: vec![1.0, 0.8, 0.6],
                latency_ms: Some(12.0),
            };
            panel.update(cx, |p, cx| {
                apply_overview_to_panel_state(&mut p.0, &snap1);
                SystemManagerTelemetryGlobal::record_overview_success(cx, attempt, snap1);
                cx.notify();
            });
            w.render_frame(cx);
        });

        assert!(ui.debug_bounds("sp-sys-disk-io").is_some());
        assert!(ui.debug_bounds("sp-sys-cpu-cores-card").is_some());
        assert!(ui.debug_bounds("sp-sys-cpu-cores-empty").is_some());

        // Second sample: real disk I/O rates and real 4-core CPU bars appear
        ui.update(|w, cx| {
            let snap2 = OverviewStatsSnapshot {
                cpu_percent: Some(54.0),
                cpu_cores: Some(4),
                cpu_per_core: vec![20.0, 45.0, 70.0, 92.0],
                mem_used_mb: Some(4096.0),
                mem_total_mb: Some(16384.0),
                swap_used_mb: Some(128.0),
                swap_total_mb: Some(2048.0),
                disk_percent: Some(42.0),
                disk_used_gb: Some(42.0),
                disk_total_gb: Some(100.0),
                disks: Vec::new(),
                disk_read_speed: Some(4_200_000.0),
                disk_write_speed: Some(1_100_000.0),
                net_rx_speed: 4096.0,
                net_tx_speed: 2048.0,
                net_interfaces: Vec::new(),
                top_processes: Vec::new(),
                hostname: "prod-01".into(),
                os_name: "Ubuntu 24.04".into(),
                kernel_release: "6.8.0".into(),
                uptime_secs: Some(90_003),
                load_average: vec![1.2, 0.9, 0.7],
                latency_ms: Some(11.0),
            };
            panel.update(cx, |p, cx| {
                apply_overview_to_panel_state(&mut p.0, &snap2);
                SystemManagerTelemetryGlobal::record_overview_success(cx, attempt, snap2);
                cx.notify();
            });
            w.render_frame(cx);
        });

        assert!(ui.debug_bounds("sp-sys-disk-io").is_some());
        assert!(ui.debug_bounds("sp-sys-cpu-cores-card").is_some());
        assert!(ui.debug_bounds("sp-sys-cpu-cores-empty").is_none());
    }

    #[::core::prelude::v1::test]
    fn ui_gpu_tab_renders_vendor_badges_and_two_column_sparklines_from_history() {
        let attempt = uuid::Uuid::new_v4();
        let mut state = SystemManagerPanelState::default();
        state.session_state = SystemSessionState::Connected;
        state.active_tab = SystemManagerTab::Gpu;
        state.source_attempt = Some(attempt);
        state.loaded = true;
        state.capabilities = Some(ExtendedSystemCapabilities {
            has_nvidia_smi: true,
            has_npu_smi: true,
            ..Default::default()
        });

        let (_app, panel, mut ui) = test_window_with_state(state);

        let dev_nv = AcceleratorDeviceInfo {
            vendor: AcceleratorVendor::Nvidia,
            index: 0,
            uuid: "GPU-NV-0".into(),
            name: "NVIDIA L40S".into(),
            utilization_percent: Some(68.0),
            memory_used_mb: Some(24576.0),
            memory_total_mb: Some(49152.0),
            temperature_c: Some(61.0),
            power_draw_w: Some(215.0),
            power_limit_w: Some(350.0),
            fan_percent: Some(45.0),
            driver_version: Some("550.54.15".into()),
            health: Some("OK".into()),
        };
        let dev_asc = AcceleratorDeviceInfo {
            vendor: AcceleratorVendor::Ascend,
            index: 1,
            uuid: "NPU-ASC-1".into(),
            name: "Ascend 910B".into(),
            utilization_percent: Some(82.0),
            memory_used_mb: Some(32768.0),
            memory_total_mb: Some(65536.0),
            temperature_c: Some(55.0),
            power_draw_w: Some(280.0),
            power_limit_w: Some(400.0),
            fan_percent: None,
            driver_version: Some("24.1".into()),
            health: Some("Warning".into()),
        };

        ui.update(|w, cx| {
            let g = cx.default_global::<SystemManagerTelemetryGlobal>();
            let entry = g.ensure_attempt(attempt);
            entry.gpu_history.insert(
                gpu_device_key(&dev_nv),
                vec![
                    GpuHistorySample { util: 30.0, memory: 40.0 },
                    GpuHistorySample { util: 50.0, memory: 45.0 },
                    GpuHistorySample { util: 68.0, memory: 50.0 },
                ],
            );
            entry.gpu_history.insert(
                gpu_device_key(&dev_asc),
                vec![
                    GpuHistorySample { util: 60.0, memory: 48.0 },
                    GpuHistorySample { util: 82.0, memory: 50.0 },
                ],
            );
            SystemManagerTelemetryGlobal::record_gpu_success(
                cx,
                attempt,
                AcceleratorSnapshot {
                    devices: vec![dev_nv, dev_asc],
                    processes: vec![AcceleratorProcessInfo {
                        vendor: AcceleratorVendor::Nvidia,
                        gpu_index: 0,
                        pid: 9001,
                        process_name: "vllm-worker".into(),
                        memory_used_mb: Some(18432.0),
                    }],
                    nvidia_driver_version: Some("550.54.15".into()),
                    probed_at: 2000,
                },
            );
            panel.update(cx, |_, cx| cx.notify());
            w.render_frame(cx);
        });

        assert!(ui.debug_bounds("sp-gpu-card-0").is_some());
        assert!(ui.debug_bounds("sp-gpu-card-1").is_some());
        assert!(ui.debug_bounds("sp-gpu-vendor-badge-nvidia").is_some());
        assert!(ui.debug_bounds("sp-gpu-vendor-badge-ascend").is_some());
        let u0 = ui.debug_bounds("sp-gpu-sparkline-util-0").unwrap();
        let m0 = ui.debug_bounds("sp-gpu-sparkline-mem-0").unwrap();
        let u1 = ui.debug_bounds("sp-gpu-sparkline-util-1").unwrap();
        let m1 = ui.debug_bounds("sp-gpu-sparkline-mem-1").unwrap();
        assert!(u0.size.width > px(10.0) && u0.size.height > px(10.0));
        assert!(m0.size.width > px(10.0) && m0.size.height > px(10.0));
        assert!(u1.size.width > px(10.0) && u1.size.height > px(10.0));
        assert!(m1.size.width > px(10.0) && m1.size.height > px(10.0));
    }

    #[::core::prelude::v1::test]
    fn ui_confirm_dialog_renders_matching_variants_across_all_confirm_tabs() {
        let mut state = SystemManagerPanelState::default();
        state.session_state = SystemSessionState::Connected;
        state.loaded = true;
        state.docker_images.push(DockerImageRow {
            id: "sha256:abc".into(),
            repository: "nginx".into(),
            tag: "alpine".into(),
            size: "12 MB".into(),
            created: "1d".into(),
        });

        let (_app, panel, mut ui) = test_window_with_state(state);

        let cases = [
            (
                SystemConfirmAction::SignalProcess {
                    pid: 77,
                    signal: "STOP",
                },
                false,
            ),
            (
                SystemConfirmAction::SignalProcess {
                    pid: 77,
                    signal: "KILL",
                },
                true,
            ),
            (
                SystemConfirmAction::ServiceAction {
                    unit: "sshd.service".into(),
                    scope: ServiceScope::System,
                    action: SystemdAction::Restart,
                },
                false,
            ),
            (
                SystemConfirmAction::ServiceAction {
                    unit: "sshd.service".into(),
                    scope: ServiceScope::System,
                    action: SystemdAction::Stop,
                },
                true,
            ),
            (
                SystemConfirmAction::DockerContainer {
                    container_id: "c1".into(),
                    container_name: "web".into(),
                    action: SystemDockerContainerOp::Remove,
                },
                true,
            ),
            (
                SystemConfirmAction::DockerRemoveImage {
                    image_id: "sha256:abc".into(),
                    repository: "nginx".into(),
                    tag: "alpine".into(),
                    label: "nginx:alpine".into(),
                },
                true,
            ),
            (
                SystemConfirmAction::KubeDeletePod {
                    pod_name: "worker-0".into(),
                },
                true,
            ),
        ];

        for (action, expect_destructive) in cases {
            ui.update(|w, cx| {
                panel.update(cx, |p, cx| {
                    p.0.confirm_action = Some(action);
                    cx.notify();
                });
                w.render_frame(cx);
            });
            assert!(ui.debug_bounds("sp-sys-confirm-dialog").is_some());
            assert!(ui.debug_bounds("sp-sys-confirm-cancel").is_some());
            assert!(ui.debug_bounds("sp-sys-confirm-submit").is_some());
            if expect_destructive {
                assert!(ui.debug_bounds("sp-sys-confirm-variant-destructive").is_some());
                assert!(ui.debug_bounds("sp-sys-confirm-variant-default").is_none());
            } else {
                assert!(ui.debug_bounds("sp-sys-confirm-variant-default").is_some());
                assert!(ui.debug_bounds("sp-sys-confirm-variant-destructive").is_none());
            }
        }
    }
}
