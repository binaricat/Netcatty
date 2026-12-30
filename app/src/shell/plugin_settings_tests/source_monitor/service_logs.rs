//! Check both the published read-only value and the native editor after each log request.
use super::*;
use gpui_kit::{component::input::TextareaState, ClipboardItem};

fn change(ui: &mut VisualTestContext, view: &str, option: &str, value: &str) {
    ui.update(|_, cx| {
        let tree = views::semantic_state(view, cx).unwrap();
        let matches: Vec<_> = nodes(&tree)
            .into_iter()
            .filter(|n| {
                n.kind == "Select"
                    && n.props["options"][0]["label"] == option
                    && n.props["options"][1]["label"]
                        == if option == "All" {
                            "Warn+"
                        } else {
                            "120 lines"
                        }
            })
            .collect();
        assert_eq!(matches.len(), 1, "log selector {option}");
        views::send_semantic(
            view,
            &views::mount(view, cx),
            json!({"type":"change","nodeId":matches[0].id.as_ref(),"value":value}),
            cx,
        )
        .unwrap();
    });
}

fn refresh(ui: &mut VisualTestContext, view: &str) {
    ui.update(|_, cx| {
        let tree = views::semantic_state(view, cx).unwrap();
        let toolbar = nodes(&tree)
            .into_iter()
            .find(|n| {
                n.children
                    .iter()
                    .any(|id| tree.node(id).unwrap().props["title"] == "Close Logs")
            })
            .expect("log toolbar");
        let button = toolbar
            .children
            .iter()
            .map(|id| tree.node(id).unwrap())
            .find(|n| n.props["title"] == "Refresh")
            .expect("log refresh");
        views::send_semantic(
            view,
            &views::mount(view, cx),
            json!({"type":"click","nodeId":button.id.as_ref()}),
            cx,
        )
        .unwrap();
    });
}

pub(super) fn run(
    ui: &mut VisualTestContext,
    view: &str,
    shell: &Entity<NetcattyShell>,
    fixture: &Path,
) {
    let filters = Rc::new(RefCell::new(Vec::new()));
    let seen = filters.clone();
    let _filters = ui.update(|_, cx| {
        cx.observe_new::<InputState>(move |_, _, cx| seen.borrow_mut().push(cx.weak_entity()))
    });
    let editors = Rc::new(RefCell::new(Vec::new()));
    let seen = editors.clone();
    let _watch = ui.update(|_, cx| {
        cx.observe_new::<TextareaState>(move |_, _, cx| seen.borrow_mut().push(cx.weak_entity()))
    });
    let verify = |ui: &mut VisualTestContext, phase: &str, counts: [usize; 5]| {
        let value = |tree: &SemanticView| {
            nodes(tree)
                .into_iter()
                .find(|n| n.kind == "Textarea" && n.props["readOnly"] == true)
                .and_then(|n| n.props["value"].as_str())
                .map(str::to_owned)
        };
        observe(ui, view, phase, |tree| {
            value(tree).is_some_and(|text| {
                [
                    "nc-info-启动",
                    "nc-warn-警告",
                    "nc-err-错误",
                    "nc-fresh-追加",
                    "nc-history-",
                ]
                .map(|marker| text.matches(marker).count())
                    == counts
            })
        });
        let expected = ui.read(|cx| value(&views::semantic_state(view, cx).unwrap()).unwrap());
        wait_for(ui, |ui| {
            ui.read(|cx| {
                editors
                    .borrow()
                    .iter()
                    .filter_map(|w| w.upgrade())
                    .any(|editor| editor.read(cx).value().as_ref() == expected)
            })
        });
        expected
    };
    press(ui, "plugin-button-Logs");
    verify(ui, "all journal entries", [3, 3, 3, 0, 60]);
    change(ui, view, "50 lines", "50");
    verify(ui, "journal tail", [3, 3, 3, 0, 41]);
    change(ui, view, "50 lines", "500");
    verify(ui, "full journal", [3, 3, 3, 0, 60]);
    change(ui, view, "All", "warn");
    verify(ui, "warning and error", [0, 3, 3, 0, 0]);
    change(ui, view, "All", "err");
    verify(ui, "only errors", [0, 0, 3, 0, 0]);
    refresh(ui, view);
    verify(ui, "new error after refresh", [0, 0, 3, 1, 0]);
    let filter = ui.read(|cx| {
        filters
            .borrow()
            .iter()
            .filter_map(|w| w.upgrade())
            .find(|field| {
                field
                    .read(cx)
                    .presentation()
                    .placeholder()
                    .starts_with("Filter log lines")
            })
            .expect("native log filter")
    });
    ui.update(|window, cx| {
        filter.update(cx, |input, cx| {
            input.focus(window, cx);
            input.replace_text_in_range(None, "FRESH-追加", window, cx);
        });
    });

    let expected = verify(ui, "filtered error", [0, 0, 0, 1, 0]);
    assert_eq!(expected.lines().count(), 1);
    check_copy(ui, view, shell, &expected);
    ui.update(|window, cx| {
        filter.update(cx, |input, cx| {
            input.replace_text_in_range(
                Some(0.."FRESH-追加".encode_utf16().count()),
                "",
                window,
                cx,
            );
        });
    });
    drop(filter);
    verify(ui, "clear local filter", [0, 0, 3, 1, 0]);
    let check_system = |ui: &mut VisualTestContext, source: &str, markers: [bool; 4]| {
        let title = format!("System Logs ({source})");
        observe(ui, view, &title, |tree| {
            text(tree, &title)
                && any(tree, |n| {
                    n.kind == "Textarea"
                        && n.props["readOnly"] == true
                        && n.props["value"].as_str().is_some_and(|log| {
                            [
                                "nc-system-info",
                                "nc-system-warning",
                                "nc-system-err",
                                "nc-file-独立日志",
                            ]
                            .map(|marker| log.contains(marker))
                                == markers
                        })
                })
        });
        let expected = ui.read(|cx| {
            let t = views::semantic_state(view, cx).unwrap();
            nodes(&t)
                .into_iter()
                .find(|n| n.kind == "Textarea" && n.props["readOnly"] == true)
                .unwrap()
                .props["value"]
                .as_str()
                .unwrap()
                .to_owned()
        });
        wait_for(ui, |ui| {
            ui.read(|cx| {
                editors
                    .borrow()
                    .iter()
                    .filter_map(|w| w.upgrade())
                    .any(|editor| editor.read(cx).value().as_ref() == expected)
            })
        });
    };
    press(ui, "plugin-button-System Logs");
    check_system(ui, "journald", [false, true, true, false]);
    change(ui, view, "All", "err");
    check_system(ui, "journald", [false, false, true, false]);
    change(ui, view, "All", "all");
    let racing = fixture.join("race-logs").exists();
    if racing {
        wait_for(ui, |_| fixture.join("holding-journal").exists());
    } else {
        check_system(ui, "journald", [true, true, true, false]);
    }
    press(ui, "plugin-button-syslog");
    check_system(ui, "syslog", [false, false, false, true]);
    if racing {
        fs::write(fixture.join("release-journal"), "").unwrap();
        wait_for(ui, |_| fixture.join("journal-sent").exists());
        let start = Instant::now();
        wait_for(ui, |ui| {
            ui.read(|cx| {
                let tree = views::semantic_state(view, cx).unwrap();
                assert!(
                    !any(&tree, |n| n.kind == "Textarea"
                        && n.props["value"]
                            .as_str()
                            .is_some_and(|v| v.contains("nc-system-info"))),
                    "late journal replaced syslog"
                );
            });
            start.elapsed() >= Duration::from_secs(1)
        });
        check_system(ui, "syslog", [false, false, false, true]);
    }
    press(ui, "plugin-button-journald");
    check_system(ui, "journald", [true, true, true, false]);
    press(ui, "plugin-button-Close Logs");
    observe(ui, view, "closed journal", |t| {
        !any(t, |n| n.kind == "Textarea")
    });
    wait_for(ui, |_| {
        editors.borrow().iter().all(|w| w.upgrade().is_none())
    });
}

fn check_copy(
    ui: &mut VisualTestContext,
    view: &str,
    shell: &Entity<NetcattyShell>,
    expected: &str,
) {
    ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("unchanged".into())));
    for approve in [false, true] {
        press(ui, "plugin-button-Copy Logs");
        wait_for(ui, |ui| {
            ui.debug_bounds("plugin-clipboard-preview").is_some()
        });
        ui.read(|cx| {
            let preview = shell
                .read(cx)
                .plugin_prompts
                .front()
                .unwrap()
                .preview_field()
                .upgrade()
                .unwrap();
            assert_eq!(preview.read(cx).value().as_ref(), expected);
        });
        press(
            ui,
            if approve {
                "plugin-approve"
            } else {
                "plugin-cancel"
            },
        );
        let result = if approve { "Copied" } else { "Copy failed" };
        observe(ui, view, result, |t| text(t, result));
        assert_eq!(
            ui.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap()),
            if approve { expected } else { "unchanged" }
        );
    }
}

pub(super) fn system_logs(
    ui: &mut VisualTestContext,
    view: &str,
    shell: &Entity<NetcattyShell>,
    fixture: &Path,
) {
    let editors = Rc::new(RefCell::new(Vec::new()));
    let seen = editors.clone();
    let _watch = ui.update(|_, cx| {
        cx.observe_new::<TextareaState>(move |_, _, cx| seen.borrow_mut().push(cx.weak_entity()))
    });
    let check = |ui: &mut VisualTestContext, source: &str, matches: &dyn Fn(&str) -> bool| {
        let title = format!("System Logs ({source})");
        observe(ui, view, &title, |tree| {
            text(tree, &title)
                && any(tree, |n| {
                    n.kind == "Textarea"
                        && n.props["readOnly"] == true
                        && n.props["value"].as_str().is_some_and(matches)
                })
        });
        let expected = ui.read(|cx| {
            let t = views::semantic_state(view, cx).unwrap();
            nodes(&t)
                .into_iter()
                .find(|n| n.kind == "Textarea" && n.props["readOnly"] == true)
                .unwrap()
                .props["value"]
                .as_str()
                .unwrap()
                .to_owned()
        });
        wait_for(ui, |ui| {
            ui.read(|cx| {
                editors
                    .borrow()
                    .iter()
                    .filter_map(|w| w.upgrade())
                    .any(|editor| editor.read(cx).value().as_ref() == expected)
            })
        });
        expected
    };
    press(ui, "plugin-button-System Logs");
    let variant = std::fs::read_to_string(fixture.join("live-darwin-logs"))
        .or_else(|_| std::fs::read_to_string(fixture.join("platform-logs")))
        .or_else(|_| std::fs::read_to_string(fixture.join("live-kernel")))
        .unwrap();
    if variant == "windows" {
        check(ui, "windows", &|s| s.trim() == "nc-event-warning-告警");
        assert!(ui.debug_bounds("plugin-button-Windows Event Log").is_some());
        for hidden in [
            "plugin-button-journald",
            "plugin-button-syslog",
            "plugin-button-dmesg",
            "plugin-button-macOS log",
        ] {
            assert!(ui.debug_bounds(hidden).is_none());
        }
        change(ui, view, "All", "err");
        check(ui, "windows", &|s| s.trim() == "nc-event-error");
        change(ui, view, "All", "all");
        check(ui, "windows", &|s| s.trim() == "nc-event-all");
        change(ui, view, "50 lines", "50");
        check(ui, "windows", &|s| s.trim() == "nc-event-limited");
        refresh(ui, view);
        check(ui, "windows", &|s| s.contains("Access is denied"));
        refresh(ui, view);
        let value = check(ui, "windows", &|s| s.trim() == "nc-event-recovered-恢复");
        check_copy(ui, view, shell, &value);
    } else if matches!(variant.as_str(), "freebsd" | "openbsd" | "netbsd") {
        let file = format!("nc-{variant}-文件");
        check(ui, "syslog", &|s| s.trim() == file);
        assert!(ui.debug_bounds("plugin-button-journald").is_none());
        assert!(ui.debug_bounds("plugin-button-macOS log").is_none());
        press(ui, "plugin-button-dmesg");
        check(ui, "dmesg", &|s| s.trim() == format!("nc-{variant}-kernel"));
        press(ui, "plugin-button-syslog");
        let value = check(ui, "syslog", &|s| s.trim() == format!("{file}-恢复"));
        check_copy(ui, view, shell, &value);
    } else if variant == "original-darwin" {
        check(ui, "macos", &|v| {
            v.contains("too many arguments") && !v.contains("nc-darwin-")
        });
        press(ui, "plugin-button-journald");
        check(ui, "journald", &|v| v.contains("too many arguments"));
        eprintln!("Reproduced zsh log builtin collision and journald alias");
    } else if variant == "darwin" {
        let errors = |s: &str| s.contains("nc-darwin-error") && !s.contains("nc-darwin-default");
        check(ui, "macos", &errors);
        change(ui, view, "All", "all");
        check(ui, "macos", &|s| {
            s.contains("nc-darwin-default") && s.contains("nc-darwin-error")
        });
        change(ui, view, "All", "err");
        check(ui, "macos", &errors);
        refresh(ui, view);
        let value = check(ui, "macos", &|s| errors(s) && s.contains("nc-darwin-追加"));
        check_copy(ui, view, shell, &value);
        assert!(ui.debug_bounds("plugin-button-journald").is_none());
        press(ui, "plugin-button-syslog");
        check(ui, "syslog", &|s| s.trim() == "nc-system-log-独立文件");
        press(ui, "plugin-button-macOS log");
        check(ui, "macos", &|s| {
            errors(s) && s.contains("nc-darwin-追加") && !s.contains("nc-system-log-")
        });
    } else if matches!(variant.as_str(), "original-restricted" | "restricted") {
        let denied = if variant == "restricted" {
            "dmesg: klogctl: Operation not permitted"
        } else {
            "(no log output)"
        };
        check(ui, "journald", &|v| v.trim() == denied);
        press(ui, "plugin-button-dmesg");
        check(ui, "dmesg", &|v| v.trim() == denied);
        press(ui, "plugin-button-syslog");
        check(ui, "syslog", &|v| {
            v.trim() == "System log file (/var/log/syslog or /var/log/messages) is not readable."
        });
        for line in ["messages-可读", "syslog-优先"] {
            refresh(ui, view);
            check(ui, "syslog", &|v| v.trim() == line);
        }
        refresh(ui, view);
        let value = check(ui, "syslog", &|v| v.trim() == "messages-恢复");
        check_copy(ui, view, shell, &value);
    } else {
        let rows = |count: usize, fresh: bool| {
            move |v: &str| {
                v.matches("nc-kernel-").count() == count
                    && v.contains("nc-kernel-追加") == fresh
                    && (count > 0 || v.contains("(no log output)"))
            }
        };
        check(ui, "journald", &rows(120, false));
        press(ui, "plugin-button-dmesg");
        if fixture.join("original-busybox").exists() {
            check(ui, "dmesg", &rows(0, false));
            eprintln!("Reproduced original BusyBox empty dmesg");
        } else {
            check(ui, "dmesg", &rows(120, false));
            assert!(ui.debug_bounds("plugin-button-macOS log").is_none());
            change(ui, view, "50 lines", "50");
            check(ui, "dmesg", &rows(50, false));
            refresh(ui, view);
            let expected = check(ui, "dmesg", &rows(50, true));
            assert_eq!(expected.lines().count(), 50);
            check_copy(ui, view, shell, &expected);
        }
    }
    press(ui, "plugin-button-Close Logs");
    observe(ui, view, "closed system log", |tree| {
        !any(tree, |n| n.kind == "Textarea")
    });
}
