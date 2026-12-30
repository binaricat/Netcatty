//! The loopback servers can optionally signal their own dedicated test children.
use super::*;

#[path = "service_logs.rs"]
mod service_logs;

fn rows(ui: &mut VisualTestContext, view: &str, present: &str, absent: &str) {
    observe(ui, view, present, |t| text(t, present) && !text(t, absent));
}

fn select_cell(ui: &mut VisualTestContext, view: &str, label: &str) {
    ui.update(|_, cx| {
        let t = views::semantic_state(view, cx).unwrap();
        let cells: Vec<_> = nodes(&t)
            .into_iter()
            .filter(|n| n.events.iter().any(|e| e == "click") && has(&t, n, label))
            .collect();
        assert_eq!(cells.len(), 1, "cell {label}");
        views::send_semantic(
            view,
            &views::mount(view, cx),
            json!({"type":"click","nodeId":cells[0].id.as_ref()}),
            cx,
        )
        .unwrap();
    });
}

fn replaced_process(
    ui: &mut VisualTestContext,
    view: &str,
    shell: &Entity<NetcattyShell>,
    mode: &str,
) {
    use gpui_kit::ClipboardItem;
    let original = mode == "original";
    let paused = mode == "paused";
    observe(ui, view, "all processes after filter", |t| {
        text(t, "alice") && text(t, "bruno")
    });
    if paused {
        press(ui, "plugin-button-Pause");
        wait_for(ui, |u| u.debug_bounds("plugin-button-Resume").is_some());
    }
    select_cell(ui, view, "bruno");
    press(ui, "plugin-button-SIGHUP");
    wait_for(ui, |u| u.debug_bounds("plugin-approve").is_some());
    ui.read(|cx| {
        let prompt = shell.read(cx).plugin_prompts.front().unwrap();
        let args = prompt.fixture_confirmation("com.binaricat.netcatty-monitor");
        assert_eq!(
            args["message"],
            "Send signal to PID 102 (SIGHUP)?\n/opt/worker"
        );
    });
    // The regular six-second refresh changes both the owner and the command.
    if !paused {
        rows(ui, view, "claire", "bruno");
    }
    press(ui, "plugin-approve");
    if original {
        observe(ui, view, "stale action rejected by fixture", |t| {
            nodes(t)
                .iter()
                .any(|n| n.text.contains("fixture rejected stale signal"))
        });
    } else {
        observe(ui, view, "approval expired", |t| {
            text(
                t,
                "Process changed. Select it again before sending a signal.",
            )
        });
        assert!(ui.debug_bounds("plugin-button-Copy Command").is_none());
    }
    if !paused {
        press(ui, "plugin-button-Pause");
    }
    if !original {
        select_cell(ui, view, "claire");
    }
    let expected = r#"/opt/worker --name "新任务  2""#;
    ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("before".into())));
    for approve in [false, true] {
        press(ui, "plugin-button-Copy Command");
        wait_for(ui, |u| u.debug_bounds("plugin-clipboard-preview").is_some());
        ui.read(|cx| {
            let prompt = shell.read(cx).plugin_prompts.front().unwrap();
            let field = prompt.preview_field().upgrade().unwrap();
            assert_eq!(field.read(cx).value().to_string(), expected);
        });
        press(
            ui,
            if approve {
                "plugin-approve"
            } else {
                "plugin-cancel"
            },
        );
        observe(ui, view, "process clipboard", |t| {
            text(t, if approve { "Copied" } else { "Copy failed" })
        });
        let actual = ui.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap());
        assert_eq!(actual, if approve { expected } else { "before" });
    }
}

pub(super) fn run(
    ui: &mut VisualTestContext,
    view: &str,
    shell: &Entity<NetcattyShell>,
    fixture: &Path,
    app: &TestAppContext,
) {
    let confirm = |ui: &mut VisualTestContext,
                   button: &'static str,
                   message: &str,
                   label: &str,
                   destructive: bool,
                   approval: Option<&str>| {
        press(ui, button);
        wait_for(ui, |ui| ui.debug_bounds("plugin-approve").is_some());
        ui.read(|cx| {
            let prompt = shell.read(cx).plugin_prompts.front().unwrap();
            let args = prompt.fixture_confirmation("com.binaricat.netcatty-monitor");
            assert_eq!(args["message"], message);
            assert_eq!(args["confirmLabel"], label);
            assert_eq!(args["destructive"], destructive);
        });
        let marker = fixture.join("approved-action");
        assert!(!marker.exists());
        if let Some(action) = approval {
            fs::write(&marker, action).unwrap();
            press(ui, "plugin-approve");
            wait_for(ui, |_| !marker.exists());
        } else {
            press(ui, "plugin-cancel");
        }
        wait_for(ui, |ui| {
            ui.read(|cx| shell.read(cx).plugin_prompts.is_empty())
        });
    };
    let fields = Rc::new(RefCell::new(Vec::new()));
    let seen = fields.clone();
    let _watch = ui.update(|_, cx| {
        cx.observe_new::<InputState>(move |_, _, cx| seen.borrow_mut().push(cx.weak_entity()))
    });
    let search = |ui: &mut VisualTestContext,
                  placeholder: &str,
                  query: &str,
                  present: &str,
                  absent: &str| {
        let field = ui.read(|cx| {
            fields
                .borrow()
                .iter()
                .filter_map(|w| w.upgrade())
                .find(|s| {
                    s.read(cx)
                        .presentation()
                        .placeholder()
                        .starts_with(placeholder)
                })
                .expect("native detail search")
        });
        ui.update(|w, cx| {
            field.update(cx, |input, cx| {
                input.focus(w, cx);
                input.replace_text_in_range(None, query, w, cx);
            })
        });
        rows(ui, view, present, absent);
        let check = |ui: &mut VisualTestContext, value: &str| {
            observe(ui, view, "search value", |t| {
                nodes(t)
                    .iter()
                    .any(|n| n.props["placeholder"] == placeholder && n.props["value"] == value)
            });
            ui.update(|w, cx| {
                assert!(Focusable::focus_handle(field.read(cx), cx).is_focused(w));
                assert_eq!(field.read(cx).text().len(), value.len());
            });
        };
        check(ui, query);
        let rect = ui.read(|cx| field.read(cx).input_bounds());
        ui.simulate_click(
            point(rect.right() + px(15.), rect.center().y),
            Modifiers::default(),
        );
        check(ui, "");
        observe(ui, view, "unfiltered rows", |t| {
            text(t, present) && text(t, absent)
        });
        // In the active V1 worker, the page shortcut leaves host details
        // even with a nonempty search. A late clear must not affect Fleet.
        if placeholder != SERVICE {
            ui.update(|w, cx| {
                field.update(cx, |input, cx| {
                    input.replace_text_in_range(None, query, w, cx)
                })
            });
            check(ui, query);
        }
        if placeholder == PORT {
            super::super::exports::ports(ui, app, view, shell, fixture);
            ui.update(|w, cx| field.update(cx, |input, cx| input.focus(w, cx)));
            check(ui, query);
        }
        let weak = field.downgrade();
        drop(field);
        ui.simulate_keystrokes("escape");
        observe(ui, view, "back to unfiltered fleet", |t| {
            LABELS.iter().all(|host| text(t, host))
                && nodes(t)
                    .iter()
                    .any(|n| n.props["type"] == "search" && n.props["value"] == "")
        });
        wait_for(ui, |_| weak.upgrade().is_none());
    };
    let target = fixture.join("signal-child");
    let (pid, command) = if target.exists() {
        let pid = fs::read_to_string(target).unwrap().parse::<u32>().unwrap();
        assert!(pid > 1);
        (pid, "monitor-signal-fixture")
    } else {
        (101, "/opt/cache")
    };
    const PROC: &str = "Filter by PID, user, or command...";
    const SERVICE: &str = "Filter services or containers...";
    const PORT: &str = "Filter by port, address, or process...";
    press(ui, "plugin-button-Alpha");
    press(ui, "plugin-button-Processes");
    observe(ui, view, "processes", |t| {
        text(t, "alice") && text(t, "bruno")
    });
    press(ui, "plugin-button-Running");
    rows(ui, view, "alice", "bruno");
    press(ui, "plugin-button-Sleeping");
    rows(ui, view, "bruno", "alice");
    if let Ok(mode) = fs::read_to_string(fixture.join("grid-replay")) {
        // Capture a real clickable node from the filtered view. Deliver its
        // event only after the unfiltered grid has occupied the same slots.
        let old = ui.read(|cx| {
            let t = views::semantic_state(view, cx).unwrap();
            let matches: Vec<_> = nodes(&t)
                .into_iter()
                .filter(|n| n.events.iter().any(|e| e == "click") && has(&t, n, "bruno"))
                .collect();
            assert_eq!(matches.len(), 1);
            matches[0].id.to_string()
        });
        press(ui, "plugin-button-All");
        observe(ui, view, "restored both rows", |t| {
            text(t, "alice") && text(t, "bruno")
        });
        ui.update(|_, cx| {
            let tree = views::semantic_state(view, cx).unwrap();
            let reused = nodes(&tree)
                .iter()
                .any(|n| n.id.as_ref() == old && has(&tree, n, "alice"));
            assert_eq!(reused, mode == "control");
            views::send_semantic(
                view,
                &views::mount(view, cx),
                json!({"type":"click","nodeId":old}),
                cx,
            )
            .unwrap();
        });
        // Wait for an independent subsequent event, even when the click is ignored.
        press(ui, "plugin-button-Pause");
        wait_for(ui, |u| u.debug_bounds("plugin-button-Resume").is_some());
        assert_eq!(
            ui.debug_bounds("plugin-button-Copy Command").is_some(),
            mode == "control"
        );
        eprintln!(
            "stale grid click selected a replacement: {}",
            mode == "control"
        );
        press(ui, "plugin-button-Resume");
        wait_for(ui, |u| u.debug_bounds("plugin-button-Pause").is_some());
    } else {
        press(ui, "plugin-button-All");
    }
    if let Ok(mode) = fs::read_to_string(fixture.join("process-reuse")) {
        replaced_process(ui, view, shell, &mode);
    } else {
        press(ui, "plugin-button-Refresh");
        rows(ui, view, "claire", "bruno");
    }
    select_cell(ui, view, "alice");
    confirm(
        ui,
        "plugin-button-Terminate (SIGTERM)",
        &format!("Send signal to PID {pid} (SIGTERM)?\n{command}"),
        "Send Signal (SIGTERM)",
        true,
        None,
    );
    confirm(
        ui,
        "plugin-button-SIGHUP",
        &format!("Send signal to PID {pid} (SIGHUP)?\n{command}"),
        "Send Signal (SIGHUP)",
        false,
        Some("signal"),
    );
    observe(ui, view, "signal acknowledged", |t| {
        text(t, &format!("SIGHUP -> PID {pid}"))
    });
    search(ui, PROC, "ALICE", "alice", "claire");
    press(ui, "plugin-button-Alpha");

    press(ui, "plugin-button-Services & Containers");
    observe(ui, view, "units", |t| {
        text(t, "cache.service") && text(t, "worker.service")
    });
    // The SDK uses the first React child as the action title. The
    // rendered caption also includes the counter.
    observe(ui, view, "service and container counts", |t| {
        text(t, "Containers (Docker / Podman) (1)") && text(t, "Services (2)")
    });
    press(ui, "plugin-button-Containers (Docker / Podman)");
    rows(ui, view, "queue-worker", "cache.service");
    select_cell(ui, view, "queue-worker");
    let podman = fixture.join("live-podman").exists();
    let engine = if podman { "podman" } else { "docker" };
    let live = fixture.join(format!("live-{engine}"));
    confirm(
        ui,
        "plugin-button-Stop",
        &format!("STOP {engine}:queue-worker on Alpha?"),
        "STOP",
        true,
        None,
    );
    if live.exists() {
        let worker_id = fs::read_to_string(live).unwrap();
        let mut read = 0;
        let mut check_worker = |ui: &mut VisualTestContext, state: &str| {
            read += 1;
            let metrics =
                fs::read_to_string(fixture.join(format!("worker-metrics-{read}"))).unwrap();
            let grid_memory =
                fs::read_to_string(fixture.join(format!("worker-grid-{read}"))).unwrap();
            let previous = metrics.is_empty().then(|| {
                let memory = fs::read_to_string(fixture.join("worker-grid-1")).unwrap();
                let summary = fs::read_to_string(fixture.join("worker-metrics-1")).unwrap();
                (memory, summary)
            });
            let cpu = |summary: &str| {
                summary
                    .trim_start_matches(" · CPU ")
                    .split_once(" · MEM ")
                    .unwrap()
                    .0
                    .to_owned()
            };
            let selected = format!("({worker_id}) · {state}");
            observe(ui, view, &selected, |t| {
                text(t, state)
                    && text(t, "queue-worker")
                    && any(t, |n| n.text.contains(&selected))
                    && any(t, |n| {
                        n.kind == "ScrollArea"
                            && n.events.iter().any(|event| event == "scroll")
                            && has(t, n, "queue-worker")
                            && has(t, n, &grid_memory)
                            && if let Some((memory, summary)) = &previous {
                                !has(t, n, memory) && !has(t, n, &cpu(summary))
                            } else {
                                has(t, n, &cpu(&metrics))
                            }
                    })
                    && if metrics.is_empty() {
                        !any(t, |n| {
                            n.text.contains(" · CPU ") || n.text.contains(" · MEM ")
                        })
                    } else {
                        metrics
                            .split(" · ")
                            .skip(1)
                            .all(|value| any(t, |n| n.text.contains(value)))
                    }
            });
        };
        check_worker(ui, "running");
        for (button, action, state) in [
            ("plugin-button-Stop", "STOP", "exited"),
            ("plugin-button-Start", "START", "running"),
            ("plugin-button-Restart", "RESTART", "running"),
        ] {
            let marker = format!("{engine}-{}", action.to_ascii_lowercase());
            let approval = marker.as_str();
            confirm(
                ui,
                button,
                &format!("{action} {engine}:queue-worker on Alpha?"),
                action,
                action == "STOP",
                Some(approval),
            );
            wait_for(ui, |_| fixture.join(approval).exists());
            observe(ui, view, approval, |t| {
                !disabled(t, "Refresh") && !disabled(t, "Stop") && text(t, state)
            });
            check_worker(ui, state);
        }
        // The image is a virtualized column outside the initial viewport.
        let grid = ui.read(|cx| {
            let tree = views::semantic_state(view, cx).unwrap();
            nodes(&tree)
                .into_iter()
                .find(|n| {
                    n.kind == "ScrollArea"
                        && n.events.iter().any(|event| event == "scroll")
                        && has(&tree, n, "queue-worker")
                        && has(&tree, n, "running")
                })
                .expect("container grid")
                .id
                .clone()
        });
        let image = if podman {
            "localhost/nc-monitor-worker:local"
        } else {
            "nc-monitor-worker:local"
        };
        for (left, label) in [(680, image), (0, "queue-worker")] {
            ui.update(|_, cx| {
                views::send_semantic(
                    view,
                    &views::mount(view, cx),
                    json!({"type":"scroll","nodeId":grid.as_ref(),"scrollLeft":left,"scrollTop":0}),
                    cx,
                )
                .unwrap();
            });
            observe(ui, view, label, |t| text(t, label));
        }
        press(ui, "plugin-button-Logs");
        observe(ui, view, "worker log after restart", |t| {
            any(t, |n| {
                n.kind == "Textarea"
                    && n.props["readOnly"] == true
                    && n.props["value"].as_str().is_some_and(|v| {
                        v.matches("nc-start-启动").count() == 3
                            && v.matches("nc-stop-停止").count() == 2
                    })
            })
        });
        press(ui, "plugin-button-Close Logs");
        observe(ui, view, "closed worker log", |t| {
            !any(t, |n| n.kind == "Textarea")
        });
    } else {
        confirm(
            ui,
            "plugin-button-Restart",
            "RESTART docker:queue-worker on Alpha?",
            "RESTART",
            false,
            Some("container"),
        );
        observe(ui, view, "container error", |t| {
            text(t, "fixture refused restart")
        });
    }
    press(ui, "plugin-button-Services");
    rows(ui, view, "worker.service", "queue-worker");
    press(ui, "plugin-button-Refresh");
    rows(ui, view, "updated.service", "worker.service");
    select_cell(ui, view, "cache.service");
    confirm(
        ui,
        "plugin-button-Stop",
        "STOP cache.service on Alpha?",
        "STOP",
        true,
        None,
    );
    confirm(
        ui,
        "plugin-button-Reload",
        "RELOAD cache.service on Alpha?",
        "RELOAD",
        false,
        Some("service"),
    );
    let acknowledgement = if fixture.join("live-systemd").exists() {
        // systemctl is silent on success. Monitor supplies the acknowledgement.
        "systemctl reload cache.service: OK"
    } else {
        "fixture reloaded cache"
    };
    observe(ui, view, "service acknowledged", |t| {
        text(t, acknowledgement)
    });
    if fixture.join("live-systemd").exists() {
        for (button, action, verb) in [
            ("plugin-button-Stop", "STOP", "stop"),
            ("plugin-button-Start", "START", "start"),
            ("plugin-button-Restart", "RESTART", "restart"),
        ] {
            observe(ui, view, "service controls ready", |t| {
                !disabled(t, "Refresh") && !disabled(t, "Stop")
            });
            confirm(
                ui,
                button,
                &format!("{action} cache.service on Alpha?"),
                action,
                verb == "stop",
                Some(verb),
            );
            let notice = format!("systemctl {verb} cache.service: OK");
            observe(ui, view, &notice, |t| {
                text(t, &notice)
                    && !disabled(t, "Refresh")
                    && text(t, "cache.service")
                    && if verb == "stop" {
                        text(t, "inactive") && text(t, "dead")
                    } else {
                        text(t, "active") && text(t, "running") && !text(t, "inactive")
                    }
            });
        }
        service_logs::run(ui, view, shell, fixture);
    } else if fixture.join("live-kernel").exists() {
        service_logs::system_logs(ui, view, shell, fixture);
    }
    search(ui, SERVICE, "CACHE", "cache.service", "updated.service");
    press(ui, "plugin-button-Alpha");

    press(ui, "plugin-button-Network & Ports");
    observe(ui, view, "listeners", |t| {
        text(t, "8041") && text(t, "8042")
    });
    press(ui, "plugin-button-Refresh");
    rows(ui, view, "8043", "8042");
    search(ui, PORT, "8043", "8043", "8041");
}

pub(in super::super) fn live_process(
    ui: &mut VisualTestContext,
    view: &str,
    shell: &Entity<NetcattyShell>,
    fixture: &Path,
) {
    press(ui, "plugin-button-Disposable SSH");
    press(ui, "plugin-button-Processes");
    observe(ui, view, "live child listed", |t| text(t, "fixtureuser"));
    let target = fs::read_to_string(fixture.join("process-row")).unwrap();
    let (pid, command) = target.split_once('\n').unwrap();
    assert!(pid.parse::<u32>().unwrap() > 1);
    observe(ui, view, "live PID", |t| text(t, pid));
    select_cell(ui, view, "fixtureuser");
    let approval = fixture.join("terminate-child");
    for approve in [false, true] {
        press(ui, "plugin-button-Terminate (SIGTERM)");
        wait_for(ui, |u| u.debug_bounds("plugin-approve").is_some());
        ui.read(|cx| {
            let prompt = shell.read(cx).plugin_prompts.front().unwrap();
            let args = prompt.fixture_confirmation("com.binaricat.netcatty-monitor");
            assert_eq!(
                args["message"],
                format!("Send signal to PID {pid} (SIGTERM)?\n{command}")
            );
            assert_eq!(args["destructive"], true);
            assert_eq!(args["confirmLabel"], "Send Signal (SIGTERM)");
        });
        assert!(!approval.exists());
        if approve {
            fs::write(&approval, pid).unwrap();
            press(ui, "plugin-approve");
        } else {
            press(ui, "plugin-cancel");
            press(ui, "plugin-button-Refresh");
            wait_for(ui, |_| fixture.join("child-still-live").exists());
            observe(ui, view, "still listed after cancel", |t| {
                text(t, pid) && text(t, "fixtureuser")
            });
        }
    }
    observe(ui, view, "terminated and removed from process list", |t| {
        text(t, &format!("SIGTERM -> PID {pid}")) && !text(t, "fixtureuser") && !text(t, pid)
    });
    assert!(!approval.exists());
    ui.simulate_keystrokes("escape");
}

pub(in super::super) fn platform_logs(
    ui: &mut VisualTestContext,
    view: &str,
    shell: &Entity<NetcattyShell>,
    fixture: &Path,
) {
    press(ui, "plugin-button-Disposable SSH");
    press(ui, "plugin-button-Services & Containers");
    service_logs::system_logs(ui, view, shell, fixture);
    ui.simulate_keystrokes("escape");
}
