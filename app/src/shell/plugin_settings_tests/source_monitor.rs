//! Original Monitor in an empty test profile. No vault data, host probes or
//! injected state. Create and edit through real native controls, then reload.
use super::*;
use super::close_plugin_window as finish;
use crate::chrome::plugins::remote_surface::HostDrawnPageStatus;
use crate::chrome::vault::sidebar::VaultNavSidebarPrefs;
use crate::runtime::plugin_host_views as views;
use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::EntityInputHandler;
use netcatty_domain::plugin_semantic::{Node, SemanticView};
use netcatty_transport::traits::PluginHostService;
use std::{cell::RefCell, rc::Rc, sync::Arc};

const DESCRIPTION: &str = "Empty fleet / 待添加";
const EDITED: &str = "Testing edits / 已保存";
const NEW: &str = "plugin-button-New Panel";
const EDIT: &str = "plugin-button-Edit Panel";
const REMOVE: &str = "plugin-button-Delete Panel";

fn any(tree: &SemanticView, f: impl Fn(&Node) -> bool) -> bool {
    fn walk(tree: &SemanticView, id: &str, f: &impl Fn(&Node) -> bool) -> bool {
        let node = tree.node(id).unwrap();
        f(node) || node.children.iter().any(|id| walk(tree, id, f))
    }
    tree.roots().iter().any(|id| walk(tree, id, &f))
}

fn text(tree: &SemanticView, label: &str) -> bool {
    any(tree, |n| n.text == label)
}

fn disabled(tree: &SemanticView, title: &str) -> bool {
    any(tree, |n| {
        n.kind == "Button" && n.props["title"] == title && n.props["disabled"] == true
    })
}

#[track_caller]
fn expect(ui: &mut VisualTestContext, view: &str, f: impl Fn(&SemanticView) -> bool) {
    wait_for(ui, |ui| {
        ui.read(|cx| {
            if let HostDrawnPageStatus::Error(e) = views::render_state(view, cx) {
                panic!("{e}")
            }
            views::semantic_state(view, cx).is_some_and(|t| f(&t))
        })
    });
}

#[track_caller]
fn press(ui: &mut VisualTestContext, selector: &'static str) {
    eprintln!("press {selector}");
    wait_for(ui, |ui| ui.debug_bounds(selector).is_some());
    click(ui, selector)
}

// Observe only while this dialog exists; a second open must allocate clean
// native fields and read back the saved values, never a stale cancelled edit.
fn form(
    ui: &mut VisualTestContext,
    view: &str,
    initial: (&str, &str),
    next: (&str, &str),
    save: bool,
) {
    let names = Rc::new(RefCell::new(Vec::new()));
    let bodies = Rc::new(RefCell::new(Vec::new()));
    let _watch = ui.update(|_, cx| {
        let a = names.clone();
        let b = bodies.clone();
        (
            cx.observe_new::<InputState>(move |_, _, cx| a.borrow_mut().push(cx.weak_entity())),
            cx.observe_new::<TextareaState>(move |_, _, cx| b.borrow_mut().push(cx.weak_entity())),
        )
    });
    press(ui, if initial.0.is_empty() { NEW } else { EDIT });
    expect(ui, view, |t| {
        text(t, "Panel Name") && disabled(t, "Save") == initial.0.is_empty()
    });
    {
        let name = names
            .borrow()
            .iter()
            .find_map(|n| n.upgrade())
            .expect("panel name");
        let body = bodies
            .borrow()
            .iter()
            .find_map(|n| n.upgrade())
            .expect("panel description");
        ui.update(|w, cx| {
            assert_eq!(name.read(cx).value().as_ref(), initial.0);
            assert_eq!(body.read(cx).value().as_ref(), initial.1);
            name.update(cx, |s, cx| {
                s.focus(w, cx);
                s.replace_text_in_range(Some(0..initial.0.encode_utf16().count()), next.0, w, cx);
            });
        });
        expect(ui, view, |t| {
            any(t, |n| n.kind == "Input" && n.props["value"] == next.0) && !disabled(t, "Save")
        });
        ui.update(|w, cx| {
            body.update(cx, |s, cx| {
                s.focus(w, cx);
                s.replace_text_in_range(Some(0..initial.1.encode_utf16().count()), next.1, w, cx);
            })
        });
        expect(ui, view, |t| {
            any(t, |n| n.kind == "Textarea" && n.props["value"] == next.1)
        });
    }
    let old = ui.read(|cx| Arc::downgrade(&views::semantic_state(view, cx).unwrap()));
    press(
        ui,
        if save {
            "plugin-button-Save"
        } else {
            "plugin-button-Cancel"
        },
    );
    let (title, sub) = if save { next } else { initial };
    expect(ui, view, |t| {
        !text(t, "Panel Name")
            && text(t, title.trim())
            && text(t, sub.trim())
            && text(t, "No hosts in this panel")
            && (save || !text(t, next.0))
    });
    wait_for(ui, |_| {
        old.upgrade().is_none()
            && names.borrow().iter().all(|n| n.upgrade().is_none())
            && bodies.borrow().iter().all(|n| n.upgrade().is_none())
    });
    eprintln!("form closed, inputs released");
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/monitor.ncpkg"]
fn original_monitor_empty_panel_lifecycle() {
    exercise(Case::Panels)
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/monitor.ncpkg"]
fn original_monitor_selects_only_the_shared_test_host() {
    exercise(Case::Share)
}

#[::core::prelude::v1::test]
#[ignore = "requires original monitor.ncpkg and SDK chart support"]
fn original_monitor_host_cards_pin_restore_and_remove() {
    exercise(Case::Cards)
}

#[::core::prelude::v1::test]
#[ignore = "requires a repaired Monitor package with binding lookup retry"]
fn monitor_binding_retry() {
    exercise(Case::LookupRetry)
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/monitor.ncpkg"]
fn original_monitor_fleet_search_round_trip() {
    exercise(Case::Search)
}

#[::core::prelude::v1::test]
#[ignore = "original Monitor and a second GPUI process with the same temporary profile"]
fn revoke_pending_monitor_picker() {
    if let Some(dir) = std::env::var_os("NETCATTY_MONITOR_REVOKE_FIXTURE") {
        let root = std::path::PathBuf::from(dir);
        assert!(root.join("pending-host-picker.fixture").is_file());
        let (app, shell, mut ui) = window(&root);
        let host = ui.read(|cx| {
            let profile = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
            views::controller(Some(profile), cx).unwrap().plugin_host_service()
        });
        assert!(host.plugins_root().starts_with(&root));
        ui.update(|_, cx| views::sync_vault_pages(cx));
        let owner = "com.binaricat.netcatty-monitor";
        wait_for(&mut ui, |_| host.permission_snapshot(owner, "0.2.6").is_ok());
        host.revoke_grants(owner).unwrap();
        app.quit();
        return;
    }
    exercise(Case::RevokePicker);
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/monitor.ncpkg"]
fn monitor_snapshot_export() {
    exercise(Case::Export)
}

#[::core::prelude::v1::test]
#[ignore = "requires disposable Monitor upgrade packages"]
fn monitor_package_transition() {
    exercise(Case::Upgrade(Upgrade::Shared))
}

#[::core::prelude::v1::test]
#[ignore = "requires disposable Monitor upgrade packages"]
fn monitor_ambiguous_transition() {
    exercise(Case::Upgrade(Upgrade::Duplicate))
}

#[::core::prelude::v1::test]
#[ignore = "requires disposable Monitor upgrade packages"]
fn monitor_mixed_transition() {
    exercise(Case::Upgrade(Upgrade::Mixed))
}

#[::core::prelude::v1::test]
#[ignore = "requires disposable Monitor upgrade packages"]
fn monitor_legacy_group_transition() {
    exercise(Case::Upgrade(Upgrade::LegacyGroup))
}

#[::core::prelude::v1::test]
#[ignore = "requires disposable Monitor upgrade packages"]
fn monitor_incomplete_transition() {
    exercise(Case::Upgrade(Upgrade::Incomplete))
}

enum Upgrade {
    Incomplete,
    LegacyGroup,
    Shared,
    Duplicate,
    Mixed,
}

mod exports;
mod upgrade;

enum Case {
    Upgrade(Upgrade),
    Export,
    RevokePicker,
    Search,
    Panels,
    Share,
    Cards,
    LookupRetry,
}

fn exercise(case: Case) {
    let incomplete = matches!(case, Case::Upgrade(Upgrade::Incomplete));
    let mixed = matches!(case, Case::Upgrade(Upgrade::Mixed | Upgrade::LegacyGroup | Upgrade::Incomplete));
    let ambiguous = mixed || matches!(case, Case::Upgrade(Upgrade::Duplicate));
    let with_hosts = matches!(case, Case::Upgrade(_) | Case::Export | Case::Share | Case::Cards | Case::LookupRetry | Case::RevokePicker);
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    if with_hosts {
        // There is no credential or connection in this profile. Only SSH
        // entries are offered so no RDP/VNC probes are possible.
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.groups.clear();
                s.ungrouped_hosts = ["Only private", "Test east"]
                    .into_iter()
                    .enumerate()
                    .map(|(i, label)| HostEntry {
                        group: None,
                        companion_rdp: false,
                        companion_vnc: false,
                        vault_index: i,
                        notes: Some("Private note".into()),
                        avatar: None,
                        id: format!("mock-{i}"),
                        label: label.into(),
                        hostname: format!("host{i}.invalid"),
                        username: "demo".into(),
                        port: 22,
                        distro: "linux".into(),
                        protocol: HostProtocol::Ssh,
                        domain: None,
                        local_shell_name: None,
                        tags: Vec::new(),
                        created_at: 0,
                    })
                    .collect();
                s.ungrouped_hosts[1].tags.push("east".to_string());
                if matches!(case, Case::Cards | Case::LookupRetry | Case::Export | Case::Upgrade(_)) {
                    // Give the real requestConnect review a saved record to
                    // resolve. Never approve a connection to the fixture.
                    let host = netcatty_domain::models::Host {
                        id: "mock-1".into(),
                        label: "Test east".into(),
                        hostname: "host1.invalid".into(),
                        username: "demo".into(),
                        port: Some(22),
                        ..Default::default()
                    };
                    if mixed {
                        let mut west = s.ungrouped_hosts[1].clone();
                        west.id = "mock-3".into();
                        west.label = "Test west".into();
                        west.vault_index = 3;
                        s.ungrouped_hosts.push(west);
                        let mut record = host.clone();
                        record.id = "mock-3".into();
                        record.label = "Test west".into();
                        s.vault_runtime.as_mut().unwrap().save_edited_host(record, None).unwrap();
                    }
                    if ambiguous {
                        let mut other = s.ungrouped_hosts[1].clone();
                        other.id = "mock-2".into();
                        other.vault_index = 2;
                        s.ungrouped_hosts.push(other);
                        let mut duplicate = host.clone();
                        duplicate.id = "mock-2".into();
                        s.vault_runtime.as_mut().unwrap().save_edited_host(duplicate, None).unwrap();
                    }
                    s.vault_runtime.as_mut().unwrap().save_edited_host(host, None).unwrap();
                }
                if matches!(case, Case::Share | Case::RevokePicker) {
                    for (id, protocol) in [("local", HostProtocol::Local), ("serial", HostProtocol::Serial)] {
                        let mut host = s.ungrouped_hosts[0].clone();
                        host.id = id.into();
                        host.protocol = protocol;
                        host.label = format!("A {id}");
                        s.ungrouped_hosts.push(host);
                    }
                    let hosts = (0..51).map(|i| {
                        let mut host = s.ungrouped_hosts[0].clone();
                        host.id = format!("batch-{i}");
                        host.label = format!("Z {i}");
                        host.group = Some("Large".into());
                        host
                    }).collect();
                    s.groups.push(HostGroup {
                        name: "Large".into(), path: "Large".into(), default_expanded: false, hosts,
                    });
                }
                cx.notify();
            })
        });
    }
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
        .join("monitor.ncpkg");
    let entry = runtime.block_on(host.install_ncpkg(&package)).unwrap();
    assert_eq!(entry.version, "0.2.6");
    let add_conflict = std::env::var("NETCATTY_MONITOR_ADD_CONFLICT").ok()
        .filter(|_| matches!(case, Case::Cards));
    let exec_mode = std::cell::Cell::new(if add_conflict.as_deref() == Some("ask") {
        "ask"
    } else {
        "deny"
    });
    let version = std::cell::Cell::new(entry.version.as_str());
    let open = |ui: &mut VisualTestContext| {
        runtime.block_on(host.set_enabled(&entry.id, true)).unwrap();
        let host_access = [
            ("storage", "allow"),
            ("vault.hostExec", exec_mode.get()),
            ("ui.interact", "allow"),
            ("vault.metadata", "allow"),
        ];
        let access = if with_hosts {
            host_access.as_slice()
        } else {
            [("storage", "allow"), ("ui.interact", "allow")].as_slice()
        };
        for &(perm, mode) in access {
            let policy = host.permission_snapshot(&entry.id, version.get()).unwrap();
            host.set_permission_mode(&entry.id, perm, mode, &policy.policy_revision)
                .unwrap();
        }
        ui.update(|_, cx| views::sync_vault_pages(cx));
        wait_for(ui, |ui| {
            ui.read(|cx| !cx.global::<VaultNavSidebarPrefs>().plugin_pages.is_empty())
        });
        let view = ui.update(|w, cx| {
            shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx));
            let prefs = cx.global_mut::<VaultNavSidebarPrefs>();
            let page = prefs.plugin_pages[0].clone();
            prefs.selected_plugin_nav_id = Some(page.nav_id);
            cx.refresh_windows();
            page.plugin_view_id
        });
        expect(ui, &view, |t| {
            any(t, |n| n.kind == "Button" && n.props["title"] == "New Panel")
        });
        view
    };
    let close = |ui: &mut VisualTestContext, view: &str| {
        let (mount, tree) = ui.read(|cx| {
            (
                views::mount(view, cx),
                Arc::downgrade(&views::semantic_state(view, cx).unwrap()),
            )
        });
        runtime
            .block_on(host.set_enabled(&entry.id, false))
            .unwrap();
        ui.update(|_, cx| views::sync_vault_pages(cx));
        wait_for(ui, |_| {
            mount.upgrade().is_none() && tree.upgrade().is_none()
        });
        eprintln!("disabled, mount and tree released");
    };

    if matches!(case, Case::Search) {
        let fields = Rc::new(RefCell::new(Vec::new()));
        let seen = fields.clone();
        let _watch = ui.update(|_, cx| {
            cx.observe_new::<InputState>(move |_, _, cx| seen.borrow_mut().push(cx.weak_entity()))
        });
        let view = open(&mut ui);
        let query = |value: &'static str| {
            move |t: &SemanticView| {
                any(t, |n| {
                    n.kind == "Input" && n.props["type"] == "search" && n.props["value"] == value
                })
            }
        };
        expect(&mut ui, &view, query(""));
        ui.update(|window, _| {
            use gpui_kit::{test::TestQueryExt, Role};
            for name in ["Filter hosts", "View mode"] {
                assert_eq!(window.find_by_label(name).role(), Some(Role::Group));
            }
            for name in ["Interval", "Window", "Sort"] {
                let field = window.find_by_label(name);
                assert_eq!(field.role(), Some(Role::ComboBox));
                assert!(field.value().is_some_and(|text| !text.is_empty()));
            }
        });
        let field = ui.read(|cx| {
            fields
                .borrow()
                .iter()
                .filter_map(|w| w.upgrade())
                .find(|s| {
                    s.read(cx)
                        .presentation()
                        .placeholder()
                        .starts_with("Search hosts")
                })
                .expect("fleet query")
                .downgrade()
        });
        for click in [false, true] {
            let input = field.upgrade().unwrap();
            ui.update(|w, cx| {
                input.update(cx, |s, cx| {
                    s.focus(w, cx);
                    s.replace_text_in_range(None, "East 中文🌱", w, cx);
                })
            });
            expect(&mut ui, &view, query("East 中文🌱"));
            if click {
                let rect = ui.read(|cx| input.read(cx).input_bounds());
                ui.simulate_click(
                    point(rect.right() + px(15.), rect.center().y),
                    Modifiers::default(),
                );
            } else {
                ui.simulate_keystrokes("escape");
            }
            expect(&mut ui, &view, query(""));
            ui.update(|w, cx| {
                assert!(Focusable::focus_handle(input.read(cx), cx).is_focused(w));
                assert_eq!(input.read(cx).text().len(), 0);
            });
        }
        close(&mut ui, &view);
        wait_for(&mut ui, |_| field.upgrade().is_none());
        finish(app, shell, ui);
        return;
    }

    // Storage writes are asynchronous. Wait for the complete snapshot before
    // disabling the worker, including the selection stored under a second key.
    let path = host
        .plugins_root()
        .join("data")
        .join(&entry.id)
        .join("storage.json");
    assert!(path.starts_with(root.path()));
    if with_hosts {
        let view = open(&mut ui);
        expect(&mut ui, &view, |t| text(t, "No hosts in this panel"));
        let targets = std::cell::Cell::new(&["snippet-target-host-mock-1"][..]);
        let share = |ui: &mut VisualTestContext, confirm: bool| {
            let add = [
                "plugin-button-+ ",
                "plugin-button-+ Add Hosts",
                "plugin-button-+ Select Vault Hosts",
            ]
            .into_iter()
            .find(|id| ui.debug_bounds(id).is_some())
            .expect("Add Hosts");
            let reauthorize = matches!(case, Case::Upgrade(_)) && version.get() == "0.2.7-gpui.1";
            press(ui, if reauthorize { "plugin-button-Reauthorize hosts" } else { add });
            wait_for(ui, |ui| ui.debug_bounds("snippet-target-scroll").is_some());
            assert!(ui.debug_bounds("snippet-target-host-local").is_none());
            assert!(ui.debug_bounds("snippet-target-host-serial").is_none());
            let search = ui.update(|w, cx| {
                let prompt = shell.read(cx).plugin_prompts.front().unwrap();
                let key = prompt.picker_input_key(cx);
                let input = crate::ui_bridge::UiInputRegistry::input(w.window_handle().window_id(), &key, cx).unwrap();
                assert!(input.read(cx).value().is_empty());
                (key, input.downgrade())
            });
            if matches!(case, Case::Share) && !confirm {
                press(ui, "snippet-target-select-group-Large");
                press(ui, "plugin-approve");
                assert!(ui.debug_bounds("snippet-target-scroll").is_some(), "over-limit group was shared");
                press(ui, "snippet-target-select-group-Large");
                press(ui, "snippet-target-tags");
                press(ui, "snippet-target-tag-east");
                press(ui, "snippet-target-tags");
                assert!(ui.debug_bounds("snippet-target-host-mock-0").is_none());
            }
            ui.update(|w, cx| {
                crate::ui_bridge::UiInputRegistry::focus(&search.0, w, cx);
                w.input("host1.invalid", cx);
            });
            wait_for(ui, |ui| ui.debug_bounds("snippet-target-host-mock-0").is_none());
            for target in targets.get() {
                press(ui, target);
            }
            if matches!(case, Case::RevokePicker) && !confirm {
                let grants = path.with_file_name("host-bindings.json");
                assert!(!grants.exists());
                std::fs::write(root.path().join("pending-host-picker.fixture"), []).unwrap();
                let status = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--ignored", "--exact",
                        "shell::plugin_settings_tests::source_monitor::revoke_pending_monitor_picker",
                        "--test-threads=1"])
                    .env("NETCATTY_MONITOR_REVOKE_FIXTURE", root.path())
                    .status().unwrap();
                assert!(status.success() && !grants.exists());
                let started = std::time::Instant::now();
                if std::env::var_os("NETCATTY_MONITOR_LATE_APPROVE").is_some()
                    && ui.debug_bounds("plugin-approve").is_some() {
                    click(ui, "plugin-approve");
                }
                wait_for(ui, |u| {
                    assert!(!grants.exists(), "stale picker persisted a host grant");
                    assert!(started.elapsed() < std::time::Duration::from_secs(4), "stale picker still open");
                    u.debug_bounds("snippet-target-scroll").is_none() && search.1.upgrade().is_none()
                });
                eprintln!("picker released after {:?}", started.elapsed());
                assert!(!grants.exists());
                return;
            }
            press(
                ui,
                if confirm {
                    "plugin-approve"
                } else {
                    "plugin-cancel"
                },
            );
            wait_for(ui, |ui| ui.debug_bounds("plugin-approve").is_none());
            wait_for(ui, |_| search.1.upgrade().is_none());
        };
        share(&mut ui, false);
        expect(&mut ui, &view, |t| text(t, "No hosts in this panel"));
        if let Ok(raw) = std::fs::read_to_string(&path) {
            assert!(!raw.contains("Test east") && !raw.contains("Only private"));
        }
        if let Some(mode) = add_conflict {
            assert!(matches!(mode.as_str(), "ask" | "deny"));
            let mut store = std::fs::read(&path).ok()
                .map(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).unwrap())
                .unwrap_or_else(|| serde_json::json!({}));
            store["monitor:panels"] = serde_json::json!([{
                "id": "default-fleet", "name": "Other window", "hostIds": [],
                "description": "", "view": "charts", "interval": 5, "range": 15, "sort": "manual"
            }]).to_string().into();
            std::fs::write(&path, store.to_string()).unwrap();
            share(&mut ui, true);
            expect(&mut ui, &view, |t| text(t, "Reload saved settings"));
            let bindings = path.with_file_name("host-bindings.json");
            let grants: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&bindings).unwrap()).unwrap();
            let entries = grants["entries"].as_object().unwrap();
            if mode == "deny" {
                assert_eq!(entries.len(), 1);
                assert_eq!(entries.values().next().unwrap()["id"], "mock-1");
                expect(&mut ui, &view, |tree| text(tree, "Host access could not be revoked."));
            } else {
                assert!(entries.is_empty());
            }
            let after: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert_eq!(after["monitor:panels"], store["monitor:panels"]);
            assert_eq!(after["monitor:hosts"], store["monitor:hosts"]);
            eprintln!("add conflict: {mode}, {} durable grants", entries.len());
            close(&mut ui, &view);
            finish(app, shell, ui);
            return;
        }
        share(&mut ui, true);
        let selected = |t: &SemanticView| {
            (text(t, "Test east") || text(t, "★ Test east"))
                && text(t, "host1.invalid")
                && !text(t, "Only private")
                && !text(t, "host0.invalid")
                && !text(t, "No hosts in this panel")
        };
        let saved = |ui: &mut VisualTestContext, count: usize, pins: usize| {
            wait_for(ui, |_| {
                let Ok(raw) = std::fs::read_to_string(&path) else {
                    return false;
                };
                assert!(
                    !raw.contains("Only private")
                        && !raw.contains("host0.invalid")
                        && !raw.contains("Private note")
                );
                let data: serde_json::Value = serde_json::from_str(&raw).unwrap();
                let get = |key: &str| {
                    data[key]
                        .as_str()
                        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
                        .unwrap_or_default()
                };
                let hosts = get("monitor:hosts");
                let panels = get("monitor:panels");
                let pinned = get("monitor:pinned");
                let Some(ids) = panels[0]["hostIds"].as_array() else {
                    return false;
                };
                let Some(entries) = hosts.as_object() else {
                    return false;
                };
                if entries.len() != count
                    || ids.len() != count
                    || pinned.as_array().map_or(0, Vec::len) != pins
                {
                    return false;
                }
                if count == 0 {
                    return true;
                }
                let id = ids[0].as_str().unwrap();
                assert!(id.starts_with("hb_"));
                assert_eq!(hosts[id]["label"], "Test east");
                assert_eq!(hosts[id]["hostname"], "host1.invalid");
                if pins != 0 {
                    assert_eq!(pinned[0], id)
                }
                true
            });
            eprintln!("saved {count} shared hosts with {pins} pinned");
        };
        saved(&mut ui, 1, 0);
        if matches!(case, Case::Share | Case::RevokePicker) {
            close(&mut ui, &view);
            finish(app, shell, ui);
            return;
        }
        let error = RefCell::new(None);
        expect(&mut ui, &view, |tree| {
            selected(tree)
                || any(tree, |n| {
                    if n.text.starts_with("Unsupported source preview component:")
                        || n.text == "Plugin view could not be rendered."
                    {
                        error.replace(Some(n.text.clone()));
                        true
                    } else {
                        false
                    }
                })
        });
        if let Some(failure) = error.into_inner() {
            close(&mut ui, &view);
            finish(app, shell, ui);
            panic!("Original host was selected and saved, but card display failed: {failure}");
        }
        let settle_card = |ui: &mut VisualTestContext, ask: bool| {
            // The worker may still replace the queued host card with the first
            // sample result. Decline any sampling prompt before using the card.
            let since = std::cell::Cell::new(std::time::Instant::now());
            wait_for(ui, |ui| {
                if ask && ui.debug_bounds("plugin-cancel").is_some() {
                    click(ui, "plugin-cancel");
                    since.set(std::time::Instant::now());
                    return false;
                }
                since.get().elapsed() >= std::time::Duration::from_millis(250)
                    && ui.read(|cx| shell.read(cx).plugin_prompts.is_empty())
            });
        };
        settle_card(&mut ui, false);
        if matches!(case, Case::Export) {
            exports::check(&mut ui, &app, &view, &path, root.path());
            saved(&mut ui, 1, 0);
            close(&mut ui, &view);
            finish(app, shell, ui);
            return;
        }
        for (action, mode) in [
            ("plugin-button-Terminal", "common.terminal"),
            ("plugin-button-SFTP", "terminal.layer.sftp"),
        ] {
            press(&mut ui, action);
            wait_for(&mut ui, |ui| {
                ui.read(|cx| shell.read(cx).plugin_prompts.front()
                    .is_some_and(|p| p.reviews_fixture_connection("mock-1", mode)))
            });
            press(&mut ui, "plugin-cancel");
            wait_for(&mut ui, |ui| ui.read(|cx| shell.read(cx).plugin_prompts.is_empty()));
        }
        press(&mut ui, "plugin-button-Pin host");
        wait_for(&mut ui, |ui| {
            ui.debug_bounds("plugin-button-Unpin host").is_some()
        });
        saved(&mut ui, 1, 1);
        if ambiguous {
            targets.set(&["snippet-target-host-mock-2"]);
            share(&mut ui, true);
            saved(&mut ui, 2, 1);
            if mixed {
                targets.set(&["snippet-target-host-mock-3"]);
                share(&mut ui, true);
                saved(&mut ui, 3, 1);
            }
            close(&mut ui, &view);
            let Case::Upgrade(mode) = &case else { unreachable!() };
            upgrade::split(&path, mode);
            let original: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            let next = "0.2.7-gpui.1";
            runtime.block_on(super::source_upgrade::replace(
                &host, "monitor", version.get(), next, false, false,
            ));
            version.set(next);
            targets.set(&["snippet-target-host-mock-1"]);
            let view = open(&mut ui);
            expect(&mut ui, &view, selected);
            settle_card(&mut ui, false);
            // Hydrating can update the sampling feed. Compare the actual
            // action against its settled snapshot, including the feed.
            let before = std::fs::read(&path).unwrap();
            let loaded: serde_json::Value = serde_json::from_slice(&before).unwrap();
            for key in ["monitor:panels", "monitor:hosts", "monitor:pinned"] {
                assert!(loaded[key] == original[key], "changed {key} on load");
            }
            let bindings = path.with_file_name("host-bindings.json");
            let grants = std::fs::read(&bindings).unwrap();
            if mixed {
                targets.set(&["snippet-target-host-mock-3", "snippet-target-host-mock-1"]);
                share(&mut ui, true);
                expect(&mut ui, &view, |tree| text(tree,
                    "Selection did not match the saved hosts. No new access was granted."));
                assert!(grants == std::fs::read(&bindings).unwrap());
                assert!(before == std::fs::read(&path).unwrap());
                targets.set(&["snippet-target-host-mock-3"]);
                share(&mut ui, true);
                wait_for(&mut ui, |_| upgrade::only_west_changed(&path, &original));
                upgrade::check_grants(&path, &["mock-3"]);
                close(&mut ui, &view);
                let view = open(&mut ui);
                expect(&mut ui, &view, |tree| selected(tree) && text(tree, "Test west"));
                settle_card(&mut ui, false);
                press(&mut ui, "plugin-button-Reauthorize hosts");
                let warning = if incomplete {
                    "Incomplete host details. Remove the affected entries and add them again."
                } else {
                    "Multiple saved hosts match. Review duplicate entries across panels before reconnecting."
                };
                expect(&mut ui, &view, |tree| text(tree, warning));
                assert!(ui.debug_bounds("snippet-target-scroll").is_none());
                assert!(upgrade::only_west_changed(&path, &original));
                upgrade::check_grants(&path, &["mock-3"]);
                close(&mut ui, &view);
                eprintln!("mixed batch rejected before publication, unique retry survived restart");
                finish(app, shell, ui);
                return;
            }
            press(&mut ui, "plugin-button-Reauthorize hosts");
            expect(&mut ui, &view, |tree| text(tree,
                "Multiple saved hosts match. Review duplicate entries across panels before reconnecting."));
            assert!(ui.debug_bounds("snippet-target-scroll").is_none());
            assert!(grants == std::fs::read(&bindings).unwrap());
            upgrade::check_grants(&path, &["mock-1", "mock-2"]);
            assert!(before == std::fs::read(&path).unwrap());
            press(&mut ui, "plugin-button-Other panel");
            settle_card(&mut ui, false);
            press(&mut ui, "plugin-button-Remove Host");
            expect(&mut ui, &view, |tree| text(tree, "No hosts in this panel"));
            saved(&mut ui, 1, 1);
            settle_card(&mut ui, false);
            ui.read(|cx| {
                let tree = views::semantic_state(&view, cx).unwrap();
                assert!(!text(&tree, "Host access could not be revoked."),
                    "already revoked binding reported as a removal failure");
            });
            press(&mut ui, "plugin-button-Default Fleet");
            settle_card(&mut ui, false);
            share(&mut ui, true);
            wait_for(&mut ui, |ui| ui.debug_bounds("plugin-button-Reauthorize hosts").is_none());
            saved(&mut ui, 1, 1);
            upgrade::check_grants(&path, &["mock-1"]);
            expect(&mut ui, &view, selected);
            wait_for(&mut ui, |ui| ui.debug_bounds("plugin-button-Unpin host").is_some());
            let terminal = "plugin-button-Terminal";
            wait_for(&mut ui, |ui| ui.debug_bounds(terminal).is_some());
            if std::env::var_os("NETCATTY_MONITOR_HOLD").is_some() {
                // The delayed fixture denies the first sample while the pointer is down.
                let retry = "plugin-button-Retry";
                let rect = ui.debug_bounds(terminal).unwrap();
                let point = rect.center();
                assert!(ui.debug_bounds(retry).is_none(), "already failed before mouse down");
                ui.simulate_event(MouseMoveEvent { position: point, ..Default::default() });
                ui.simulate_event(MouseDownEvent {
                    position: point, button: MouseButton::Left, click_count: 1, ..Default::default()
                });
                wait_for(&mut ui, |ui| ui.debug_bounds(retry).is_some());
                let after = ui.debug_bounds(terminal).unwrap();
                eprintln!("terminal across failed sample {rect:?} -> {after:?}");
                ui.simulate_event(MouseUpEvent {
                    position: point, button: MouseButton::Left, click_count: 1, ..Default::default()
                });
                assert!(after.contains(&point), "terminal shifted away from press");
            } else {
                click(&mut ui, terminal);
            }
            wait_for(&mut ui, |ui| ui.read(|cx| shell.read(cx).plugin_prompts.front()
                .is_some_and(|p| p.reviews_fixture_connection("mock-1", "common.terminal"))));
            press(&mut ui, "plugin-cancel");
            close(&mut ui, &view);
            eprintln!("ambiguous match blocked before picker, explicit removal allowed recovery");
            finish(app, shell, ui);
            return;
        }
        if let Ok(mode) = std::env::var("NETCATTY_MONITOR_RESELECT") {
            assert!(matches!(mode.as_str(), "original" | "repaired" | "external"));
            let bindings = path.with_file_name("host-bindings.json");
            if mode == "external" {
                let initial = std::fs::read_to_string(&bindings).unwrap();
                let changed = initial.replace(r#""issued":1"#, r#""issued":81"#);
                assert!(initial != changed);
                std::fs::write(&bindings, &changed).unwrap();
                share(&mut ui, true);
                expect(&mut ui, &view, |tree| text(tree, "Reload saved settings"));
                assert!(std::fs::read_to_string(&bindings).unwrap() == changed);
                saved(&mut ui, 1, 1);
                press(&mut ui, "plugin-button-Reload saved settings");
                expect(&mut ui, &view, selected);
                settle_card(&mut ui, false);
                eprintln!("external grant update preserved, resumed with pinned host");
            }
            let before = std::fs::read(&bindings).unwrap();
            // A metadata-only change proves the second selection reached storage.
            ui.update(|_, cx| {
                shell.update(cx, |s, _| {
                    s.ungrouped_hosts.iter_mut().find(|h| h.id == "mock-1").unwrap()
                        .label = "East renamed".into();
                })
            });
            share(&mut ui, true);
            wait_for(&mut ui, |_| {
                std::fs::read_to_string(&path).unwrap().contains("East renamed")
            });
            let read = || {
                let store: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
                let get = |key: &str| serde_json::from_str::<serde_json::Value>(
                    store[key].as_str().unwrap()).unwrap();
                (get("monitor:panels"), get("monitor:hosts"), get("monitor:pinned"))
            };
            let expected = if mode == "original" { 2 } else { 1 };
            wait_for(&mut ui, |_| read().0[0]["hostIds"].as_array().unwrap().len() == expected);
            let (panels, hosts, pins) = read();
            assert_eq!(hosts.as_object().unwrap().len(), expected);
            assert_eq!(pins[0], panels[0]["hostIds"][0]);
            assert_eq!(before == std::fs::read(&bindings).unwrap(), mode != "original");
            close(&mut ui, &view);
            if mode != "original" {
                let view = open(&mut ui);
                expect(&mut ui, &view, |tree| text(tree, "★ East renamed") || text(tree, "East renamed"));
                settle_card(&mut ui, false);
                press(&mut ui, "plugin-button-Terminal");
                wait_for(&mut ui, |ui| ui.read(|cx| shell.read(cx).plugin_prompts.front()
                    .is_some_and(|p| p.reviews_fixture_connection("mock-1", "common.terminal"))));
                press(&mut ui, "plugin-cancel");
                close(&mut ui, &view);
            }
            eprintln!("{mode}: {expected} cards after selecting the same renamed host twice");
            finish(app, shell, ui);
            return;
        }
        close(&mut ui, &view);
        if matches!(case, Case::LookupRetry) {
            let bindings = path.with_file_name("host-bindings.json");
            let grants = std::fs::read(&bindings).unwrap();
            upgrade::check_grants(&path, &["mock-1"]);
            ui.update(|_, cx| cx.set_global(MonitorLookupAttempts(std::cell::Cell::new(0))));
            let view = open(&mut ui);
            const RETRY: &str = "plugin-button-Retry host lookup";
            let attempts = |ui: &VisualTestContext| ui.read(|cx| cx.global::<MonitorLookupAttempts>().0.get());
            for attempt in 1..=2 {
                wait_for(&mut ui, |ui| attempts(ui) == attempt && ui.debug_bounds(RETRY).is_some());
                expect(&mut ui, &view, selected);
                settle_card(&mut ui, false);
                assert!(ui.debug_bounds("plugin-button-Reauthorize hosts").is_none());
                assert!(ui.debug_bounds("plugin-button-Unpin host").is_some());
                saved(&mut ui, 1, 1);
                assert!(std::fs::read(&bindings).unwrap() == grants);
                press(&mut ui, "plugin-button-Terminal");
                expect(&mut ui, &view, |t| text(t, "Restore host access at the top of the panel first."));
                assert!(ui.read(|cx| shell.read(cx).plugin_prompts.is_empty()));
                eprintln!("lookup {attempt} failed, no connection review or grant change");
                press(&mut ui, RETRY);
            }
            wait_for(&mut ui, |ui| attempts(ui) == 3 && ui.debug_bounds(RETRY).is_none());
            settle_card(&mut ui, false);
            press(&mut ui, "plugin-button-Terminal");
            wait_for(&mut ui, |ui| ui.read(|cx| shell.read(cx).plugin_prompts.front()
                .is_some_and(|p| p.reviews_fixture_connection("mock-1", "common.terminal"))));
            press(&mut ui, "plugin-cancel");
            close(&mut ui, &view);
            let view = open(&mut ui);
            expect(&mut ui, &view, selected);
            wait_for(&mut ui, |ui| attempts(ui) == 4 && ui.debug_bounds("plugin-button-Unpin host").is_some());
            settle_card(&mut ui, false);
            assert!(ui.debug_bounds(RETRY).is_none());
            saved(&mut ui, 1, 1);
            assert!(std::fs::read(&bindings).unwrap() == grants);
            eprintln!("retry restored the original terminal review, pin and grant survived restart");
            close(&mut ui, &view);
            finish(app, shell, ui);
            return;
        }
        if matches!(case, Case::Upgrade(_)) {
            for (index, (next, rollback)) in [
                ("0.2.7-gpui.1", false), ("0.2.6", true), ("0.2.7-gpui.1", false),
            ].into_iter().enumerate() {
                let prior = (index == 2).then(|| upgrade::seed(&path));
                runtime.block_on(super::source_upgrade::replace(
                    &host, "monitor", version.get(), next, false, rollback,
                ));
                version.set(next);
                let view = open(&mut ui);
                expect(&mut ui, &view, selected);
                settle_card(&mut ui, false);
                saved(&mut ui, 1, 1);
                wait_for(&mut ui, |ui| ui.debug_bounds("plugin-button-Unpin host").is_some());
                if !rollback {
                    let bindings = path.with_file_name("host-bindings.json");
                    let previous = std::fs::read(&bindings).unwrap();
                    share(&mut ui, false);
                    assert!(previous == std::fs::read(&bindings).unwrap());
                    saved(&mut ui, 1, 1);
                    if index == 0 {
                        close(&mut ui, &view);
                        continue;
                    }
                    upgrade::check(&path, prior.as_deref().unwrap(), false);
                    share(&mut ui, true);
                    wait_for(&mut ui, |ui| ui.debug_bounds("plugin-button-Reauthorize hosts").is_none());
                    assert!(previous != std::fs::read(&bindings).unwrap());
                    saved(&mut ui, 1, 1);
                    settle_card(&mut ui, false);
                }
                press(&mut ui, "plugin-button-Terminal");
                wait_for(&mut ui, |ui| ui.read(|cx| shell.read(cx).plugin_prompts.front()
                    .is_some_and(|p| p.reviews_fixture_connection("mock-1", "common.terminal"))));
                press(&mut ui, "plugin-cancel");
                close(&mut ui, &view);
                if let Some(old) = prior {
                    let fresh = upgrade::check(&path, &old, true);
                    let view = open(&mut ui);
                    expect(&mut ui, &view, selected);
                    press(&mut ui, "plugin-button-Continuity");
                    expect(&mut ui, &view, |t| text(t, "Recovery panel"));
                    settle_card(&mut ui, false);
                    assert!(ui.debug_bounds("plugin-button-Reauthorize hosts").is_none());
                    press(&mut ui, "plugin-button-Terminal");
                    wait_for(&mut ui, |ui| ui.read(|cx| shell.read(cx).plugin_prompts.front()
                        .is_some_and(|p| p.reviews_fixture_connection("mock-1", "common.terminal"))));
                    press(&mut ui, "plugin-cancel");
                    close(&mut ui, &view);
                    upgrade::check(&path, &fresh, false);
                    eprintln!("second panel restored with comparison, pin, check, history and mutes");
                }
            }
            finish(app, shell, ui);
            return;
        }
        if std::env::var("NETCATTY_MONITOR_STORAGE_CONFLICT").as_deref() == Ok("repaired") {
            exec_mode.set("ask");
        }
        let view = open(&mut ui);
        expect(&mut ui, &view, selected);
        if let Ok(mode) = std::env::var("NETCATTY_MONITOR_STORAGE_CONFLICT") {
            assert!(matches!(mode.as_str(), "original" | "repaired" | "denied"));
            settle_card(&mut ui, mode == "repaired");
            let bindings = path.with_file_name("host-bindings.json");
            let before = std::fs::read(&bindings).unwrap();
            let grants: serde_json::Value = serde_json::from_slice(&before).unwrap();
            let entries = grants["entries"].as_object().unwrap();
            assert_eq!(entries.len(), 1);
            assert_eq!(entries.values().next().unwrap()["id"], "mock-1");
            let mut store: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            let mut panels: serde_json::Value = serde_json::from_str(store["monitor:panels"].as_str().unwrap()).unwrap();
            panels[0]["name"] = "Updated elsewhere".into();
            store["monitor:panels"] = panels.to_string().into();
            std::fs::write(&path, store.to_string()).unwrap();
            press(&mut ui, "plugin-button-Remove Host");
            if mode == "original" {
                saved(&mut ui, 0, 0);
                assert!(!std::fs::read_to_string(&path).unwrap().contains("Updated elsewhere"));
                eprintln!("original lost concurrent panel edit");
            } else {
                expect(&mut ui, &view, |tree| text(tree, "Reload saved settings"));
                saved(&mut ui, 1, 1);
                assert!(before == std::fs::read(&bindings).unwrap());
                press(&mut ui, "plugin-button-Reload saved settings");
                expect(&mut ui, &view, |tree| selected(tree) && text(tree, "Updated elsewhere"));
                settle_card(&mut ui, mode == "repaired");
                press(&mut ui, "plugin-button-Remove Host");
                saved(&mut ui, 0, 0);
                if mode == "denied" {
                    expect(&mut ui, &view, |tree| text(tree, "Host access could not be revoked."));
                    assert!(before == std::fs::read(&bindings).unwrap());
                } else {
                    wait_for(&mut ui, |_| {
                        let bytes = std::fs::read(&bindings).unwrap();
                        let data: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                        data["entries"].as_object().unwrap().is_empty()
                    });
                }
                eprintln!("conflict preserved panel, host, pin and binding; retry removed host");
            }
            close(&mut ui, &view);
            finish(app, shell, ui);
            return;
        }
        press(&mut ui, "plugin-button-Unpin host");
        wait_for(&mut ui, |ui| {
            ui.debug_bounds("plugin-button-Pin host").is_some()
        });
        press(&mut ui, "plugin-button-Remove Host");
        expect(&mut ui, &view, |t| {
            text(t, "No hosts in this panel") && !text(t, "Test east")
        });
        saved(&mut ui, 0, 0);
        close(&mut ui, &view);
        finish(app, shell, ui);
        return;
    }
    let saved = |ui: &mut VisualTestContext, count: usize, panel: &str, description: &str| {
        wait_for(ui, |_| {
            let Ok(bytes) = std::fs::read(&path) else {
                return false;
            };
            let data: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            let get = |key: &str| {
                data[key]
                    .as_str()
                    .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
            };
            let Some(items) = get("monitor:panels") else {
                return false;
            };
            let Some(active) = get("monitor:activePanelId") else {
                return false;
            };
            items.as_array().is_some_and(|rows| {
                rows.len() == count
                    && rows
                        .iter()
                        .all(|p| p["hostIds"].as_array().is_some_and(Vec::is_empty))
                    && rows.iter().any(|p| {
                        p["id"] == active && p["name"] == panel && p["description"] == description
                    })
            })
        });
        eprintln!("saved {count} panels, active {panel}");
    };
    let rounds =
        std::env::var("NETCATTY_PANEL_ROUNDS").map_or(1, |value| value.parse::<usize>().unwrap());
    assert!((1..=100).contains(&rounds));
    for round in 1..=rounds {
        let view = open(&mut ui);
        expect(&mut ui, &view, |t| disabled(t, "Delete Panel"));
        form(
            &mut ui,
            &view,
            ("", ""),
            ("  Night shift  ", DESCRIPTION),
            true,
        );
        saved(&mut ui, 2, "Night shift", DESCRIPTION);
        // Hold a second descriptor on the disposable profile only. Monitor
        // may display a new selection even when the async save was dropped.
        let competitor = std::env::var_os("NETCATTY_PANEL_CONTENTION").map(|_| {
            let lock = std::fs::File::options()
                .read(true)
                .write(true)
                .open(path.with_file_name(".storage.lock"))
                .unwrap();
            lock.try_lock().unwrap();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(100));
                drop(lock);
                eprintln!("released competing storage lock");
            })
        });
        press(&mut ui, "plugin-button-Default Fleet");
        expect(&mut ui, &view, |t| {
            !text(t, DESCRIPTION) && text(t, "Night shift")
        });
        saved(&mut ui, 2, "Default Fleet", "");
        if let Some(worker) = competitor {
            worker.join().unwrap();
        }
        press(&mut ui, "plugin-button-Night shift");
        expect(&mut ui, &view, |t| {
            text(t, DESCRIPTION) && !disabled(t, "Delete Panel")
        });
        form(
            &mut ui,
            &view,
            ("Night shift", DESCRIPTION),
            ("Discarded", "Not saved"),
            false,
        );
        form(
            &mut ui,
            &view,
            ("Night shift", DESCRIPTION),
            ("New name", EDITED),
            true,
        );
        saved(&mut ui, 2, "New name", EDITED);
        close(&mut ui, &view);

        // Reopen while a writer owns the lock but has not published.
        // The previous complete snapshot must still supply the panel and ID.
        let snapshot_lock = std::env::var_os("NETCATTY_PANEL_READ_CONTENTION").map(|_| {
            let lock = std::fs::File::options()
                .read(true)
                .write(true)
                .open(path.with_file_name(".storage.lock"))
                .unwrap();
            lock.try_lock().unwrap();
            eprintln!("holding writer lock across Monitor restart");
            lock
        });
        let view = open(&mut ui);
        expect(&mut ui, &view, |t| {
            text(t, "New name") && text(t, EDITED) && !text(t, "Night shift")
        });
        if let Some(lock) = snapshot_lock {
            saved(&mut ui, 2, "New name", EDITED);
            drop(lock);
            eprintln!("restored saved selection before writer released lock");
        }
        press(&mut ui, "plugin-button-Duplicate");
        expect(&mut ui, &view, |t| {
            text(t, "New name Copy") && text(t, EDITED)
        });
        saved(&mut ui, 3, "New name Copy", EDITED);
        press(&mut ui, REMOVE);
        press(&mut ui, "plugin-approve");
        expect(&mut ui, &view, |t| {
            !text(t, "New name Copy") && text(t, "New name") && !text(t, EDITED)
        });
        saved(&mut ui, 2, "Default Fleet", "");
        press(&mut ui, "plugin-button-New name");
        expect(&mut ui, &view, |t| text(t, EDITED));
        saved(&mut ui, 2, "New name", EDITED);
        press(&mut ui, REMOVE);
        press(&mut ui, "plugin-cancel");
        wait_for(&mut ui, |ui| ui.debug_bounds("plugin-approve").is_none());
        expect(&mut ui, &view, |t| {
            text(t, EDITED) && !disabled(t, "Delete Panel")
        });
        press(&mut ui, REMOVE);
        press(&mut ui, "plugin-approve");
        expect(&mut ui, &view, |t| {
            !text(t, EDITED) && !text(t, "New name") && disabled(t, "Delete Panel")
        });
        saved(&mut ui, 1, "Default Fleet", "");
        close(&mut ui, &view);
        finish_input_cycle(&mut ui, round);
        eprintln!("panel lifecycle {round}/{rounds}");
    }
    let view = open(&mut ui);
    expect(&mut ui, &view, |t| {
        text(t, "Default Fleet") && !text(t, "New name") && disabled(t, "Delete Panel")
    });
    close(&mut ui, &view);
    finish(app, shell, ui);
}

mod compare;
mod live_ssh;
pub(super) use live_ssh::seed as seed_loopback_ssh;
