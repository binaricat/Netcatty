//! Run with isolated source builds. Never use an installed user profile.
use super::*;
mod limits;
use crate::chrome::plugins::remote_surface::HostDrawnPageStatus;
use crate::chrome::vault::sidebar::VaultNavSidebarPrefs;
use crate::runtime::plugin_host_views as views;
use netcatty_domain::plugin_semantic::SemanticView;
use netcatty_transport::traits::PluginHostService;

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES"]
fn original_database_picker() {
    exercise(
        "en",
        "database",
        "plugin-button-New Connection",
        "Select Database Engine",
        "plugin-button-Close",
    );
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES"]
fn original_monitor_panel() {
    exercise(
        "en",
        "monitor",
        "plugin-button-New Panel",
        "Panel Name",
        "plugin-button-Cancel",
    );
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES"]
fn chinese_database_picker() {
    exercise(
        "zh-CN",
        "database",
        "plugin-button-新建连接",
        "选择数据库引擎",
        "plugin-button-关闭",
    );
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES"]
fn chinese_monitor_panel() {
    exercise(
        "zh-CN",
        "monitor",
        "plugin-button-新建面板",
        "面板名称",
        "plugin-button-取消",
    );
}

fn inspect(v: &SemanticView, id: &str, labels: &mut Vec<String>) {
    let node = v.node(id).unwrap();
    assert!(
        matches!(
            node.kind.as_str(),
            "Stack"
                | "Box"
                | "Grid"
                | "Select"
                | "Button"
                | "Text"
                | "text"
                | "Image"
                | "Input"
                | "Textarea"
                | "Checkbox"
                | "ScrollArea"
                | "Popover"
                | "Divider"
                | "Card"
        ),
        "unexpected {}",
        node.kind
    );
    if !node.text.is_empty() {
        labels.push(node.text.clone());
    }
    for child in &node.children {
        inspect(v, child, labels);
    }
}

fn find<'a>(
    view: &'a SemanticView,
    ids: &[std::sync::Arc<str>],
    matches: &impl Fn(&netcatty_domain::plugin_semantic::Node) -> bool,
) -> Option<&'a netcatty_domain::plugin_semantic::Node> {
    ids.iter().find_map(|id| {
        let node = view.node(id)?;
        if matches(node) {
            Some(node)
        } else {
            find(view, &node.children, matches)
        }
    })
}

// Send the same input event as the native text control, without synthesizing IME keystrokes.
fn check_edit(ui: &mut VisualTestContext, view: &str, name: &str) {
    let event = ui.update(|_, cx| {
        let v = views::semantic_state(view, cx).unwrap();
        let modal = find(&v, v.roots(), &|node| {
            node.props["layout"]["absolute"] == true
                && node.kind == "Stack"
                && node.props["layout"]["bottom"] == 0
        })
        .unwrap();
        let field = find(&v, &modal.children, &|node| node.kind == "Input").unwrap();
        if name == "database" {
            for engine in ["PostgreSQL", "OceanBase"] {
                assert!(find(&v, &modal.children, &|node| node.props["title"] == engine).is_some());
            }
        } else {
            assert!(
                find(&v, &modal.children, &|node| node.props["title"] == "Save"
                    && node.props["disabled"] == true)
                .is_some()
            );
        }
        let mount = views::mount(view, cx);
        views::send_semantic(
            view,
            &mount,
            serde_json::json!({
                "type":"input", "nodeId":field.id.as_ref(), "value":"PostgreSQL"
            }),
            cx,
        )
        .unwrap()
    });
    wait_for(ui, |ui| {
        ui.read(|cx| {
            let Some(v) = views::semantic_state(view, cx) else {
                return false;
            };
            if v.acknowledged() < event {
                return false;
            }
            let Some(modal) = find(&v, v.roots(), &|node| {
                node.props["layout"]["absolute"] == true
                    && node.kind == "Stack"
                    && node.props["layout"]["bottom"] == 0
            }) else {
                return false;
            };
            let has = |title: &str| find(&v, &modal.children, &|node| node.props["title"] == title);
            if name == "database" {
                has("PostgreSQL").is_some() && has("OceanBase").is_none()
            } else {
                has("Save").is_some_and(|node| node.props["disabled"] == false)
            }
        })
    });
}

fn exercise(
    locale: &'static str,
    name: &str,
    open: &'static str,
    heading: &str,
    close: &'static str,
) {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window_in_locale(root.path(), locale);
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    let (host, runtime) = ui.read(|cx| {
        let profile = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
        (
            views::controller(Some(profile), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    let package = std::path::PathBuf::from(std::env::var_os("NETCATTY_SOURCE_PACKAGES").unwrap())
        .join(format!("{name}.ncpkg"));
    let entry = runtime.block_on(host.install_ncpkg(&package)).unwrap();
    let id = entry.id;
    let activate = |ui: &mut VisualTestContext| {
        runtime.block_on(host.set_enabled(&id, true)).unwrap();
        ui.update(|_, cx| views::sync_vault_pages(cx));
        wait_for(ui, |ui| {
            ui.read(|cx| !cx.global::<VaultNavSidebarPrefs>().plugin_pages.is_empty())
        });
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx));
            let prefs = cx.global_mut::<VaultNavSidebarPrefs>();
            let page = prefs.plugin_pages[0].clone();
            prefs.selected_plugin_nav_id = Some(page.nav_id);
            cx.refresh_windows();
            page.plugin_view_id
        })
    };
    let view = activate(&mut ui);
    let restart =
        name == "database" && std::env::var("NETCATTY_DATABASE_RESTARTS").as_deref() == Ok("1");
    let disable = |ui: &mut VisualTestContext| {
        let (mount, tree) = ui.read(|cx| {
            (
                views::mount(&view, cx),
                std::sync::Arc::downgrade(&views::semantic_state(&view, cx).unwrap()),
            )
        });
        runtime.block_on(host.set_enabled(&id, false)).unwrap();
        ui.update(|_, cx| views::sync_vault_pages(cx));
        wait_for(ui, |ui| {
            mount.upgrade().is_none()
                && tree.upgrade().is_none()
                && ui.read(|cx| cx.global::<VaultNavSidebarPrefs>().plugin_pages.is_empty())
        });
        assert_eq!(host.byte_streams().active_count(), 0);
    };
    let labels = |ui: &mut VisualTestContext| {
        ui.read(|cx| {
            if let HostDrawnPageStatus::Error(e) = views::render_state(&view, cx) {
                panic!("{e}");
            }
            let mut labels = vec![];
            if let Some(v) = views::semantic_state(&view, cx) {
                for root in v.roots() {
                    inspect(&v, root, &mut labels);
                }
            }
            labels
        })
    };
    wait_for(&mut ui, |ui| {
        !labels(ui).is_empty() && ui.debug_bounds(open).is_some()
    });
    assert!(!labels(&mut ui).iter().any(|s| s == heading));
    // Exercise translated controls in the shell, including the actual
    // package dialog and release. The longer interaction replay uses English.
    if locale == "zh-CN" {
        click(&mut ui, open);
        wait_for(&mut ui, |ui| {
            labels(ui).iter().any(|s| s == heading) && ui.debug_bounds(close).is_some()
        });
        let dialog = ui.read(|cx| {
            std::sync::Arc::downgrade(&views::semantic_state(&view, cx).unwrap())
        });
        click(&mut ui, close);
        wait_for(&mut ui, |ui| {
            !labels(ui).iter().any(|s| s == heading) && ui.debug_bounds(open).is_some()
        });
        assert!(dialog.upgrade().is_none());
        disable(&mut ui);
        app.quit();
        return;
    }
    // A fresh test process per round isolates cold starts from repeated input.
    if std::env::var("NETCATTY_PARALLEL_COLD_START").as_deref() == Ok("1") {
        disable(&mut ui);
        app.quit();
        return;
    }
    {
        let (tools, item) = if name == "database" {
            ("plugin-button-Workbench Tools", "Query History")
        } else {
            click(&mut ui, "plugin-button-Table");
            wait_for(&mut ui, |ui| {
                ui.debug_bounds("plugin-button-Columns").is_some()
            });
            ("plugin-button-Columns", "Network")
        };
        let menu = "plugin-popover";
        for action in ["toggle", "escape", "outside"] {
            click(&mut ui, tools);
            wait_for(&mut ui, |ui| {
                labels(ui).iter().any(|s| s == item) && ui.debug_bounds(menu).is_some()
            });
            let area = ui.debug_bounds("plugin-vault-page").unwrap();
            let popup = ui.debug_bounds(menu).unwrap();
            let anchor = ui.debug_bounds(tools).unwrap();
            assert_eq!(popup.size.width, px(220.));
            assert!(popup.right() <= area.right() && popup.left() >= area.left());
            assert!(popup.top() >= anchor.bottom() && popup.bottom() <= area.bottom());
            match action {
                "toggle" => click(&mut ui, tools),
                "escape" => ui.simulate_keystrokes("escape"),
                // Empty header space. A click on a card must still invoke its
                // action, which could launch a sample database during this test.
                _ => ui.simulate_click(
                    gpui_kit::point(area.center().x, area.top() + px(16.)),
                    Modifiers::default(),
                ),
            }
            wait_for(&mut ui, |ui| {
                !labels(ui).iter().any(|s| s == item) && ui.debug_bounds(menu).is_none()
            });
        }
        if name == "database" {
            // The unmodified handler reads currentTarget.getBoundingClientRect().
            let transfer = "plugin-button-Import / Export Connections";
            let anchor = ui.debug_bounds(transfer).unwrap();
            click(&mut ui, transfer);
            wait_for(&mut ui, |ui| {
                labels(ui).iter().any(|s| s == "Import JSON / DBeaver")
                    && ui.debug_bounds(menu).is_some()
            });
            let popup = ui.debug_bounds(menu).unwrap();
            assert!(
                (popup.left() - anchor.left()).as_f32().abs() <= 1.,
                "{popup:?} vs {anchor:?}"
            );
            assert!(
                (popup.top() - anchor.bottom()).as_f32().abs() <= 7.,
                "{popup:?} vs {anchor:?}"
            );
            ui.simulate_keystrokes("escape");
            wait_for(&mut ui, |ui| ui.debug_bounds(menu).is_none());
        } else {
            click(&mut ui, "plugin-button-Cards");
            wait_for(&mut ui, |ui| ui.debug_bounds(tools).is_none());
        }
    }
    for round in 0..100 {
        let fields = limits::Controls::default();
        let observer = (round == 0 && name == "monitor").then(|| fields.observe(&mut ui));
        click(&mut ui, open);
        wait_for(&mut ui, |ui| {
            labels(ui).iter().any(|s| s == heading) && ui.debug_bounds(close).is_some()
        });
        if name == "monitor" {
            assert_eq!(
                ui.debug_bounds("plugin-textarea").unwrap().size.height,
                px(58.)
            );
        }
        if round == 0 || restart {
            check_edit(&mut ui, &view, name);
            if observer.is_some() {
                fields.check(&mut ui, &view);
            }
        }
        let old =
            ui.read(|cx| std::sync::Arc::downgrade(&views::semantic_state(&view, cx).unwrap()));
        click(&mut ui, close);
        wait_for(&mut ui, |ui| {
            !labels(ui).iter().any(|s| s == heading) && ui.debug_bounds(open).is_some()
        });
        assert!(old.upgrade().is_none());
        if observer.is_some() {
            wait_for(&mut ui, |_| fields.released());
        }
        if restart {
            disable(&mut ui);
            assert_eq!(activate(&mut ui), view);
            wait_for(&mut ui, |ui| {
                !labels(ui).is_empty() && ui.debug_bounds(open).is_some()
            });
            assert!(!labels(&mut ui).iter().any(|s| s == heading));
        }
        finish_input_cycle(&mut ui, round + 1);
        if (round + 1) % 10 == 0 {
            if restart {
                let history = host.permission_snapshot(&id, &entry.version).unwrap().audit;
                assert!(history.len() <= netcatty_domain::plugin_permission_panel::AUDIT_LIMIT);
                eprintln!("permission history: {} entries", history.len());
            }
            eprintln!("{name} completed {} cycles", round + 1);
        }
    }
    disable(&mut ui);
    app.quit();
}
