//! Original connection form in a complete, isolated workbench. Never test,
//! save, or connect a draft. Check native controls as well as React state.
use super::*;
use crate::chrome::plugins::remote_surface::HostDrawnPageStatus;
use crate::chrome::vault::sidebar::VaultNavSidebarPrefs;
use crate::runtime::plugin_host_views as views;
use gpui_kit::component::input::InputState;
use gpui_kit::{EntityInputHandler, Focusable};
use netcatty_domain::plugin_semantic::SemanticView;
use netcatty_transport::traits::PluginHostService;
use std::{cell::RefCell, rc::Rc, sync::Arc};

const OPEN: &str = "plugin-button-New Connection";
const CLOSE: &str = "plugin-button-Close";
const PROTOCOL: &str = "plugin-select-2";
const DEFAULT_NAME: &str = "Neo4j Local";
const DRAFT: &str = "Unsaved draft / 临时";
const CONFIRMED: &str = "中文";

fn contains(tree: &SemanticView, id: &str, kind: &str, value: &str) -> bool {
    let n = tree.node(id).unwrap();
    (n.kind == kind && (n.props["value"] == value || n.text == value))
        || n.children.iter().any(|id| contains(tree, id, kind, value))
}

pub(super) fn has(tree: &SemanticView, kind: &str, value: &str) -> bool {
    tree.roots()
        .iter()
        .any(|id| contains(tree, id, kind, value))
}

#[track_caller]
fn expect(ui: &mut VisualTestContext, view: &str, predicate: impl Fn(&SemanticView) -> bool) {
    wait_for(ui, |ui| {
        ui.read(|cx| {
            if let HostDrawnPageStatus::Error(e) = views::render_state(view, cx) {
                panic!("{e}");
            }
            views::semantic_state(view, cx).is_some_and(|tree| predicate(&tree))
        })
    });
}

fn read_only(tree: &SemanticView) -> bool {
    // Match the checkbox by the original label, not the unrelated SSH tunnel option.
    fn find(tree: &SemanticView, id: &str) -> Option<bool> {
        let row = tree.node(id)?;
        if let Some(box_node) = row
            .children
            .iter()
            .filter_map(|c| tree.node(c))
            .find(|n| n.kind == "Checkbox")
        {
            if contains(tree, id, "text", "Read-Only Mode") {
                return box_node.props["checked"].as_bool();
            }
        }
        row.children.iter().find_map(|c| find(tree, c))
    }
    tree.roots()
        .iter()
        .find_map(|id| find(tree, id))
        .expect("Read-Only Mode checkbox")
}

fn check_label_and_checkbox(ui: &mut VisualTestContext, view: &str) {
    let state = |ui: &mut VisualTestContext| {
        ui.read(|cx| {
            let t = views::semantic_state(view, cx).unwrap();
            (read_only(&t), t.acknowledged())
        })
    };
    let (initial, mut ack) = state(ui);
    assert!(!initial, "reopened a cancelled draft in read-only mode");
    // Click the text beyond the checkbox and shield. The first click directly
    // on the box can also deliver focusin. Repeat with focus stationary to
    // catch an extra label click even if both handlers send the same value.
    for (i, (offset, expected)) in [(80., true), (0., false), (0., true), (0., false)]
        .into_iter()
        .enumerate()
    {
        let bounds = ui.debug_bounds("plugin-checkbox-0").expect("read-only box");
        let mut at = bounds.center();
        at.x += px(offset);
        if offset != 0. {
            assert!(!bounds.contains(&at), "label click would hit the checkbox");
        }
        ui.simulate_click(at, Modifiers::default());
        expect(ui, view, |t| {
            t.acknowledged() > ack && read_only(t) == expected
        });
        let (checked, next) = state(ui);
        assert_eq!(checked, expected);
        if i >= 2 {
            assert_eq!(
                next,
                ack + 1,
                "a single checkbox click fired more than once"
            );
        }
        ack = next;
    }
}

// Drive the native IME contract, not the plugin's change handler. Ranges
// are in UTF-16 units, including when replacing an existing Chinese name.
fn preedit(
    ui: &mut VisualTestContext,
    view: &str,
    name: &Entity<InputState>,
    committed: &str,
    candidate: &str,
) {
    ui.update(|w, cx| {
        name.update(cx, |s, cx| {
            let range = (!s.is_composing()).then(|| 0..committed.encode_utf16().count());
            let end = candidate.encode_utf16().count();
            s.replace_and_mark_text_in_range(range, candidate, Some(end..end), w, cx);
            assert_eq!(s.marked_text_range(w, cx), Some(0..end));
        });
    });
    if candidate == "zhong" {
        // Wait for a separate React update, so checking the worker's value
        // cannot succeed just because a queued preedit hasn't arrived yet.
        let ack = ui.read(|cx| views::semantic_state(view, cx).unwrap().acknowledged());
        let close = ui.debug_bounds(CLOSE).unwrap();
        ui.simulate_mouse_move(close.center(), None, Modifiers::default());
        expect(ui, view, |t| t.acknowledged() > ack);
    }
    ui.run_until_parked();
    ui.update(|w, cx| {
        w.render_frame(cx);
        let field = name.read(cx);
        assert!(Focusable::focus_handle(field, cx).is_focused(w));
        assert!(field.is_composing());
        assert_eq!(field.value().as_ref(), candidate);
        let t = views::semantic_state(view, cx).unwrap();
        assert!(has(&t, "Input", committed));
        assert!(!has(&t, "Input", candidate), "sent unfinished composition");
    });
}

// NcSelectPopover options have runtime-generated ids. Locate the *painted*
// two-row menu below this trigger before clicking, never an arbitrary point
// on the form behind it. This also catches an invisible or clipped menu.
fn choose_protocol(ui: &mut VisualTestContext, index: usize) {
    let anchor = ui.debug_bounds(PROTOCOL).expect("protocol control");
    click(ui, PROTOCOL);
    ui.run_until_parked();
    let at = ui.update(|w, cx| {
        w.render_frame(cx);
        let scale = w.scale_factor();
        let menu = w
            .painted_quads()
            .into_iter()
            .rev()
            .find_map(|q| {
                let b = q.bounds.map(|v| px(v.0 / scale));
                let inside = b.left() < anchor.center().x && b.right() > anchor.center().x;
                (inside
                    && (b.top() - anchor.bottom()).as_f32().abs() < 10.
                    && b.size.height >= px(50.)
                    && b.size.height <= px(110.)
                    && b.size.width >= px(130.))
                .then_some(b)
            })
            .unwrap_or_else(|| panic!("no two-option menu below {anchor:?}"));
        point(
            menu.center().x,
            menu.top() + menu.size.height * (if index == 0 { 0.25 } else { 0.75 }),
        )
    });
    ui.simulate_click(at, Modifiers::default());
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg"]
fn original_neo4j_protocol_edit_cancel_reopen_and_release() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    ui.simulate_resize(gpui_kit::size(px(1440.), px(1100.)));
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
        .join("database.ncpkg");
    let entry = runtime.block_on(host.install_ncpkg(&package)).unwrap();
    runtime.block_on(host.set_enabled(&entry.id, true)).unwrap();
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(&mut ui, |ui| {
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
    wait_for(&mut ui, |ui| ui.debug_bounds(OPEN).is_some());
    let long_run = std::env::var("NETCATTY_CONNECTION_CYCLES").as_deref() == Ok("1");
    let rounds = if long_run {
        let total: usize = std::env::var("NETCATTY_CONNECTION_ROUNDS")
            .unwrap_or_else(|_| "100".into())
            .parse()
            .unwrap();
        assert!((100..=1000).contains(&total) && total % 10 == 0);
        total
    } else {
        4
    };
    for round in 0..rounds {
        click(&mut ui, OPEN);
        wait_for(&mut ui, |ui| {
            ui.debug_bounds("plugin-button-Graph & AI").is_some()
        });
        click(&mut ui, "plugin-button-Graph & AI");
        wait_for(&mut ui, |ui| {
            ui.debug_bounds("plugin-button-Neo4j").is_some()
                && ui.debug_bounds("plugin-button-PostgreSQL").is_none()
        });
        let inputs = Rc::new(RefCell::new(Vec::new()));
        let observe = ui.update(|_, cx| {
            let inputs = inputs.clone();
            cx.observe_new::<InputState>(move |_, _, cx| inputs.borrow_mut().push(cx.weak_entity()))
        });
        click(&mut ui, "plugin-button-Neo4j");
        expect(&mut ui, &view, |t| {
            has(t, "Input", DEFAULT_NAME) && has(t, "Input", "7687") && has(t, "Select", "bolt")
        });
        drop(observe);
        check_label_and_checkbox(&mut ui, &view);
        assert!(ui.debug_bounds("plugin-button-Test Connection").is_some());
        assert!(ui.debug_bounds("plugin-button-Save & Connect").is_some());
        let name = ui.read(|cx| {
            inputs
                .borrow()
                .iter()
                .filter_map(|e| e.upgrade())
                .find(|field| field.read(cx).value().as_ref() == DEFAULT_NAME)
                .expect("native connection name")
        });
        let (rect, focus) = ui.read(|cx| {
            let field = name.read(cx);
            (field.input_bounds(), Focusable::focus_handle(field, cx))
        });
        assert!(!rect.is_empty());
        if round == 0 {
            // Name and Folder / Group share the first metadata row.
            // Click only their text, then return to an already used label.
            let group = ui.read(|cx| {
                inputs
                    .borrow()
                    .iter()
                    .filter_map(|e| e.upgrade())
                    .find(|field| {
                        let b = field.read(cx).input_bounds();
                        b.left() > rect.right() && b.top() == rect.top()
                    })
                    .expect("native group field")
            });
            for field in [&name, &group, &name] {
                let (bounds, target) = ui.read(|cx| {
                    let field = field.read(cx);
                    (field.input_bounds(), Focusable::focus_handle(field, cx))
                });
                let caption = point(bounds.left() + px(12.), bounds.top() - px(15.));
                assert!(!bounds.contains(&caption));
                ui.update(|w, _| assert!(!target.is_focused(w)));
                ui.simulate_click(caption, Modifiers::default());
                wait_for(&mut ui, |ui| ui.update(|w, _| target.is_focused(w)));
            }
        }
        ui.simulate_click(rect.center(), Modifiers::default());
        ui.update(|w, cx| {
            assert!(focus.is_focused(w), "click missed name field at {rect:?}");
            name.update(cx, |s, cx| {
                s.replace_text_in_range(Some(0..DEFAULT_NAME.len()), DRAFT, w, cx);
                assert_eq!(s.value().as_ref(), DRAFT, "native edit failed");
            });
        });
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.render_frame(cx);
            assert_eq!(
                name.read(cx).value().as_ref(),
                DRAFT,
                "edit lost on the following frame"
            );
        });
        expect(&mut ui, &view, |t| has(t, "Input", DRAFT));
        preedit(&mut ui, &view, &name, DRAFT, "zhong");
        if round % 2 == 0 {
            preedit(&mut ui, &view, &name, DRAFT, CONFIRMED);
        }
        ui.update(|w, cx| {
            name.update(cx, |s, cx| {
                if round % 2 == 0 {
                    s.unmark_text(w, cx);
                } else {
                    // macOS can insert a confirmed candidate without unmarking.
                    s.replace_text_in_range(None, CONFIRMED, w, cx);
                }
                assert!(!s.is_composing());
            });
        });
        expect(&mut ui, &view, |t| has(t, "Input", CONFIRMED));
        ui.update(|w, _| assert!(focus.is_focused(w)));
        ui.simulate_keystrokes("tab");
        ui.update(|w, _| assert!(!focus.is_focused(w)));
        ui.simulate_keystrokes("shift-tab");
        ui.update(|w, _| assert!(focus.is_focused(w)));
        // Numeric keyboard actions must reach the controlled React field.
        let port = ui.read(|cx| {
            inputs
                .borrow()
                .iter()
                .filter_map(|e| e.upgrade())
                .find(|field| field.read(cx).value().as_ref() == "7687")
                .expect("native port")
        });
        let port_bounds = ui.read(|cx| port.read(cx).input_bounds());
        ui.simulate_click(port_bounds.center(), Modifiers::default());
        for (key, expected) in [("up", "7688"), ("down", "7687")] {
            ui.simulate_keystrokes(key);
            expect(&mut ui, &view, |t| has(t, "Input", expected));
            assert_eq!(ui.read(|cx| port.read(cx).value().to_string()), expected);
        }
        drop(port);
        for (idx, protocol, port) in [
            (1, "http", "7474"),
            (0, "bolt", "7687"),
            (1, "http", "7474"),
        ] {
            choose_protocol(&mut ui, idx);
            expect(&mut ui, &view, |t| {
                has(t, "Select", protocol) && has(t, "Input", port) && has(t, "Input", CONFIRMED)
            });
        }
        assert_eq!(ui.read(|cx| name.read(cx).value().to_string()), CONFIRMED);
        if round % 2 == 1 {
            // Cancel with a second composition still live. No explicit
            // unmark or blur here: closing the real drawer owns cleanup.
            let rect = ui.read(|cx| name.read(cx).input_bounds());
            ui.simulate_click(rect.center(), Modifiers::default());
            preedit(&mut ui, &view, &name, CONFIRMED, "wei");
        }
        let weak_focus = focus.downgrade();
        drop((name, focus));
        let old = ui.read(|cx| Arc::downgrade(&views::semantic_state(&view, cx).unwrap()));
        click(&mut ui, CLOSE);
        wait_for(&mut ui, |ui| {
            ui.debug_bounds(PROTOCOL).is_none() && ui.debug_bounds(CLOSE).is_none()
        });
        expect(&mut ui, &view, |t| {
            [DRAFT, CONFIRMED, "zhong", "wei"]
                .iter()
                .all(|v| !has(t, "Input", v) && !has(t, "text", v))
        });
        wait_for(&mut ui, |_| {
            old.upgrade().is_none()
                && weak_focus.upgrade().is_none()
                && inputs.borrow().iter().all(|e| e.upgrade().is_none())
        });
        finish_input_cycle(&mut ui, round + 1);
        assert!(ui.debug_bounds(PROTOCOL).is_none());
        eprintln!(
            "cancelled draft {} and released {} native inputs",
            round + 1,
            inputs.borrow().len()
        );
        // Optional macOS heap snapshots on the short replay. Keep the
        // process at an identical idle point while the profiler attaches.
        if !long_run
            && std::env::var_os("NETCATTY_PROFILE_DRAFTS").is_some()
            && (round == 0 || round + 1 == rounds)
        {
            std::thread::sleep(std::time::Duration::from_secs(6));
        }
        if (round + 1) % 10 == 0 {
            eprintln!("database completed {} cycles", round + 1);
        }
    }
    let (mount, tree) = ui.read(|cx| {
        (
            views::mount(&view, cx),
            Arc::downgrade(&views::semantic_state(&view, cx).unwrap()),
        )
    });
    runtime
        .block_on(host.set_enabled(&entry.id, false))
        .unwrap();
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(&mut ui, |_| {
        mount.upgrade().is_none() && tree.upgrade().is_none()
    });
    app.quit();
}
