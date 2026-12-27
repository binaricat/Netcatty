//! Run the source workbench in the full Vault, without a saved connection.
//! Do not pick file, server, or provider actions, even when selection fails.
use super::*;

pub(super) const NAV: &str = "vault-nav-plugin-vault:com.binaricat.netcatty-database.workbench";
const PALETTE: &str = "plugin-button-Command Palette (Cmd/Ctrl+K)";
const NEW: &str = "plugin-button-New Connection";
const CLOSE: &str = "plugin-button-Close";
const HISTORY: &str = "Query History & Snippets";

pub(super) fn query(ui: &mut VisualTestContext, view: &str) -> Option<String> {
    fn search<'a>(tree: &'a SemanticView, id: &str) -> Option<&'a str> {
        let node = tree.node(id).unwrap();
        if node.props["placeholder"] == "Search connections, tables, tabs, or actions..." {
            return node.props["value"].as_str();
        }
        node.children.iter().find_map(|id| search(tree, id))
    }
    ui.read(|cx| {
        if let HostDrawnPageStatus::Error(e) = views::render_state(view, cx) {
            panic!("{e}");
        }
        let tree = views::semantic_state(view, cx).unwrap();
        tree.roots()
            .iter()
            .find_map(|id| search(&tree, id))
            .map(str::to_owned)
    })
}

fn has_text(ui: &mut VisualTestContext, view: &str, text: &str) -> bool {
    fn contains(tree: &SemanticView, id: &str, text: &str) -> bool {
        let node = tree.node(id).unwrap();
        node.text == text || node.children.iter().any(|id| contains(tree, id, text))
    }
    ui.read(|cx| {
        let tree = views::semantic_state(view, cx).unwrap();
        tree.roots().iter().any(|id| contains(&tree, id, text))
    })
}

#[track_caller]
fn expect_active(ui: &mut VisualTestContext, view: &str, label: &'static str) {
    // The original renders selection with a background on one option, not
    // by transferring keyboard focus away from the search field.
    fn selected(tree: &SemanticView, id: &str, label: &str) -> bool {
        let node = tree.node(id).unwrap();
        if node.kind == "Button"
            && node.props["title"] == label
            && node.events.iter().any(|e| e == "mouseenter")
            && node.props["layout"]["backgroundRgba"]
                .as_u64()
                .is_some_and(|v| v & 255 != 0)
        {
            return true;
        }
        node.children.iter().any(|id| selected(tree, id, label))
    }
    eprintln!("expect palette selection {label}");
    wait_for(ui, |ui| {
        ui.read(|cx| {
            let tree = views::semantic_state(view, cx).unwrap();
            tree.roots().iter().any(|id| selected(&tree, id, label))
        }) && ui.update(|window, _| {
            // The source snapshot can be newer than the last painted frame.
            use gpui_kit::{test::TestQueryExt, Role};
            window
                .find_all_by_role(Role::ListBoxOption)
                .iter()
                .any(|item| item.label() == Some(label) && item.selected() == Some(true))
        })
    });
    ui.update(|window, _| {
        use gpui_kit::{test::TestQueryExt, Role};
        assert!(window
            .find_all_by_role(Role::Dialog)
            .iter()
            .any(|dialog| dialog.label() == Some("Command Palette")));
        assert_eq!(window.find_all_by_role(Role::ListBox).len(), 1);
        let options = window.find_all_by_role(Role::ListBoxOption);
        assert!(!options.is_empty());
        for option in options {
            assert_eq!(option.selected(), Some(option.label() == Some(label)));
        }
    });
}

#[track_caller]
fn shortcut(ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>, key: &str) {
    ui.simulate_keystrokes(key);
    assert!(
        !ui.read(|cx| shell.read(cx).quick_switcher_open),
        "host took {key} from the visible workbench"
    );
}

fn fresh(ui: &mut VisualTestContext, view: &str, shell: &Entity<NetcattyShell>, key: &str) {
    // No pointer press on a plugin control before the shortcut.
    wait_for(ui, |ui| ui.debug_bounds(PALETTE).is_some());
    let before = ui.update(|w, cx| w.focused(cx).map(|f| f.downgrade()));
    shortcut(ui, shell, key);
    wait_for(ui, |ui| query(ui, view).as_deref() == Some(""));
    wait_for(ui, |ui| {
        ui.update(|w, cx| w.focused(cx).is_some_and(|f| Some(f.downgrade()) != before))
    });
    ui.simulate_input("history");
    wait_for(ui, |ui| query(ui, view).as_deref() == Some("history"));
    ui.simulate_keystrokes("escape");
    wait_for(ui, |ui| query(ui, view).is_none());
    // After dismissal there is no focused toolbar button to reopen it.
    shortcut(ui, shell, key);
    wait_for(ui, |ui| query(ui, view).as_deref() == Some(""));
    shortcut(ui, shell, key);
    wait_for(ui, |ui| query(ui, view).is_none());
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg"]
fn original_palette_shortcut_from_fresh_workbench() {
    exercise(
        "database",
        Check::Palette(|ui, view, shell| fresh(ui, view, shell, "cmd-k")),
    );
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg"]
fn original_palette_ctrl_k_from_fresh_workbench() {
    exercise(
        "database",
        Check::Palette(|ui, view, shell| fresh(ui, view, shell, "ctrl-k")),
    );
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg"]
fn original_palette_shortcuts_toggle_from_button_and_input() {
    exercise(
        "database",
        Check::Palette(|ui, view, shell| {
            click(ui, PALETTE);
            wait_for(ui, |ui| query(ui, view).is_some());
            ui.simulate_keystrokes("escape");
            wait_for(ui, |ui| query(ui, view).is_none());
            let trigger = ui.update(|w, cx| w.focused(cx).unwrap().downgrade());
            use gpui_kit::component::input::InputState;
            use std::{cell::RefCell, rc::Rc, sync::Arc};
            let long = std::env::var("NETCATTY_PALETTE_CYCLES").as_deref() == Ok("1");
            for round in 1..=if long { 100 } else { 2 } {
                let key = if round % 2 == 1 { "ctrl-k" } else { "cmd-k" };
                let inputs = Rc::new(RefCell::new(Vec::new()));
                let observe = ui.update(|_, cx| {
                    let inputs = inputs.clone();
                    cx.observe_new::<InputState>(move |_, _, cx| {
                        inputs.borrow_mut().push(cx.weak_entity())
                    })
                });
                eprintln!("toggle palette using {key}");
                shortcut(ui, shell, key);
                wait_for(ui, |ui| query(ui, view).as_deref() == Some(""));
                ui.simulate_input("history");
                wait_for(ui, |ui| query(ui, view).as_deref() == Some("history"));
                let search = ui.update(|w, cx| w.focused(cx).unwrap().downgrade());
                assert_ne!(trigger, search);
                drop(observe);
                assert!(inputs.borrow().iter().any(|input| input.upgrade().is_some()));
                let old = ui.read(|cx| Arc::downgrade(&views::semantic_state(view, cx).unwrap()));
                shortcut(ui, shell, key);
                wait_for(ui, |ui| {
                    query(ui, view).is_none()
                        && search.upgrade().is_none()
                        && old.upgrade().is_none()
                        && inputs.borrow().iter().all(|input| input.upgrade().is_none())
                });
                ui.update(|w, _| assert!(trigger.upgrade().unwrap().is_focused(w)));
                if long {
                    finish_input_cycle(ui, round);
                    if round % 10 == 0 {
                        eprintln!("database completed {round} cycles");
                    }
                }
            }
        }),
    );
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg"]
fn original_palette_keyboard_selection_and_empty_results() {
    exercise(
        "database",
        Check::Palette(|ui, view, _| {
            click(ui, PALETTE);
            wait_for(ui, |ui| query(ui, view).is_some());
            let input = ui.update(|w, cx| w.focused(cx).unwrap().downgrade());
            expect_active(ui, view, "New Connection");
            for (key, label) in [
                ("up", "Export Connections"),
                ("down", "New Connection"),
                ("up", "Export Connections"),
                ("up", "Import Connections"),
                ("up", HISTORY),
            ] {
                ui.simulate_keystrokes(key);
                expect_active(ui, view, label);
                ui.update(|w, _| assert!(input.upgrade().unwrap().is_focused(w)));
            }
            activate(ui);
            wait_for(ui, |ui| {
                query(ui, view).is_none()
                    && ui.debug_bounds(CLOSE).is_some()
                    && has_text(ui, view, HISTORY)
                    && has_text(ui, view, "No results")
            });
            wait_for(ui, |_| input.upgrade().is_none());
            click(ui, CLOSE);
            wait_for(ui, |ui| ui.debug_bounds(CLOSE).is_none());
            activate(ui);
            wait_for(ui, |ui| query(ui, view).as_deref() == Some(""));
            ui.simulate_input("zzzzzz");
            wait_for(ui, |ui| {
                query(ui, view).as_deref() == Some("zzzzzz")
                    && has_text(ui, view, "No matching commands or objects")
            });
            ui.simulate_keystrokes("down up");
            activate(ui);
            // A text edit after Enter proves the empty palette remained mounted.
            ui.simulate_input("x");
            wait_for(ui, |ui| query(ui, view).as_deref() == Some("zzzzzzx"));
            ui.simulate_keystrokes("escape");
            wait_for(ui, |ui| query(ui, view).is_none());
        }),
    );
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg"]
fn original_palette_escape_only_dismisses_top_layer() {
    exercise(
        "database",
        Check::Palette(|ui, view, shell| {
            click(ui, NEW);
            wait_for(ui, |ui| ui.debug_bounds(CLOSE).is_some());
            let drawer = ui.update(|w, cx| w.focused(cx).unwrap().downgrade());
            shortcut(ui, shell, "cmd-k");
            wait_for(ui, |ui| query(ui, view).is_some());
            assert!(has_text(ui, view, "Select Database Engine"));
            assert!(ui.debug_bounds(CLOSE).is_some());
            ui.simulate_keystrokes("escape");
            wait_for(ui, |ui| query(ui, view).is_none());
            assert!(has_text(ui, view, "Select Database Engine"));
            assert!(ui.debug_bounds(CLOSE).is_some());
            ui.update(|w, _| assert!(drawer.upgrade().unwrap().is_focused(w)));
            ui.simulate_keystrokes("escape");
            wait_for(ui, |ui| {
                ui.debug_bounds(CLOSE).is_none() && drawer.upgrade().is_none()
            });
        }),
    );
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg"]
fn original_palette_yields_to_host_search() {
    exercise(
        "database",
        Check::Palette(|ui, view, shell| {
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.handle_overlay_action(OverlayAction::OpenQuickSwitcher, w, cx);
                });
            });
            wait_for(ui, |ui| ui.debug_bounds("qs-search-input").is_some());
            click(ui, "qs-search-input");
            ui.simulate_input("shell");
            ui.simulate_keystrokes("cmd-k");
            ui.simulate_input("query");
            ui.read(|cx| {
                let s = shell.read(cx);
                assert!(s.quick_switcher_open);
                assert_eq!(
                    s.quick_switcher_input.read(cx).value().as_ref(),
                    "shellquery"
                );
            });
            ui.simulate_keystrokes("escape");
            wait_for(ui, |ui| ui.debug_bounds("qs-search-input").is_none());
            assert!(query(ui, view).is_none());
            // A previously forwarded key would toggle the plugin off on this key.
            fresh(ui, view, shell, "cmd-k");
        }),
    );
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg"]
fn original_palette_shortcuts_ignore_parked_workbench() {
    exercise(
        "database",
        Check::Palette(|ui, view, shell| {
            let mounted = ui.read(|cx| views::mount(view, cx));
            for _ in 0..2 {
                click(ui, "vault-nav-hosts");
                wait_for(ui, |ui| ui.debug_bounds(PALETTE).is_none());
                // The host now owns command search. A cached plugin must not see it.
                ui.simulate_keystrokes("cmd-k");
                wait_for(ui, |ui| ui.debug_bounds("qs-search-input").is_some());
                ui.simulate_keystrokes("escape");
                wait_for(ui, |ui| ui.debug_bounds("qs-search-input").is_none());
                click(ui, NAV);
                wait_for(ui, |ui| ui.debug_bounds(PALETTE).is_some());
                assert!(ui.read(|cx| mounted.ptr_eq(&views::mount(view, cx))));
                assert!(query(ui, view).is_none());
                fresh(ui, view, shell, "ctrl-k");
            }
        }),
    );
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg"]
fn original_picker_focus_through_search_icon() {
    use gpui_kit::{component::input::InputState, Focusable};
    use std::{cell::RefCell, rc::Rc};

    exercise(
        "database",
        Check::Palette(|ui, view, _| {
            let fields = Rc::new(RefCell::new(Vec::new()));
            let _watch = ui.update(|_, cx| {
                let fields = fields.clone();
                cx.observe_new::<InputState>(move |_, _, cx| fields.borrow_mut().push(cx.weak_entity()))
            });
            click(ui, NEW);
            wait_for(ui, |ui| ui.debug_bounds(CLOSE).is_some());
            let search = ui.read(|cx| {
                fields.borrow().iter().filter_map(|w| w.upgrade()).find(|s| {
                    s.read(cx).presentation().placeholder() == "Search engines..."
                }).expect("engine filter").downgrade()
            });
            wait_for(ui, |ui| ui.read(|cx| {
                search.upgrade().unwrap().read(cx).input_bounds().size.width > px(50.)
            }));
            let (focus, bounds) = ui.update(|w, cx| {
                let field = search.upgrade().unwrap();
                let state = field.read(cx);
                let handle = Focusable::focus_handle(state, cx);
                assert!(!handle.is_focused(w), "filter already focused before pointer click");
                (handle.downgrade(), state.input_bounds())
            });
            // The V1 input has 30px leading padding. Its decorative icon starts
            // 9px from the outer edge and should not intercept clicks.
            let icon = point(bounds.left() - px(15.), bounds.center().y);
            ui.simulate_click(icon, Modifiers::default());
            ui.update(|w, _| assert!(focus.upgrade().unwrap().is_focused(w),
                "clicking through icon at {icon:?} failed to focus input {bounds:?}"));
            ui.simulate_input("Neo4j");
            wait_for(ui, |ui| has_text(ui, view, "Neo4j") && !has_text(ui, view, "PostgreSQL"));
            ui.simulate_keystrokes("escape");
            wait_for(ui, |ui| ui.debug_bounds(CLOSE).is_none() && search.upgrade().is_none() && focus.upgrade().is_none());
        }),
    );
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg"]
fn original_palette_blocks_drawer_scroll_and_press() {
    const FILTER: &str = "plugin-button-Graph & AI";
    const ENGINE: &str = "plugin-button-Neo4j";
    const PARSE: &str = "plugin-button-Parse";
    exercise(
        "database",
        Check::Palette(|ui, view, shell| {
            click(ui, NEW);
            wait_for(ui, |ui| ui.debug_bounds(FILTER).is_some());
            click(ui, FILTER);
            wait_for(ui, |ui| ui.debug_bounds(ENGINE).is_some());
            click(ui, ENGINE);
            wait_for(ui, |ui| ui.debug_bounds(PARSE).is_some());
            let close = ui.debug_bounds(CLOSE).unwrap().center();
            let initial = ui.debug_bounds(PARSE).unwrap();
            let position = initial.center();
            let scroll = |ui: &mut VisualTestContext, dy| {
                ui.simulate_event(ScrollEvent {
                    position,
                    delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                    ..Default::default()
                });
                ui.run_until_parked();
                ui.update(|w, cx| w.render_frame(cx));
            };
            // Prove the same wheel gesture moves the underlying form.
            eprintln!("drawer before wheel {initial:?}");
            scroll(ui, -60.);
            wait_for(ui, |ui| ui.debug_bounds(PARSE).unwrap().top() < initial.top() - px(20.));
            scroll(ui, 100.);
            wait_for(ui, |ui| ui.debug_bounds(PARSE).unwrap().top() == initial.top());
            let previous = ui.update(|w, cx| w.focused(cx).unwrap().downgrade());
            shortcut(ui, shell, "cmd-k");
            wait_for(ui, |ui| query(ui, view).is_some());
            expect_active(ui, view, "New Connection");
            let search = ui.update(|w, cx| w.focused(cx).unwrap().downgrade());
            assert_ne!(previous, search);
            scroll(ui, -60.);
            ui.simulate_input("history");
            wait_for(ui, |ui| query(ui, view).as_deref() == Some("history"));
            assert_eq!(ui.debug_bounds(PARSE).unwrap(), initial, "wheel reached covered form");
            // The backdrop overlaps the drawer's close button. Only the
            // palette should close. Restore focus before accepting new input.
            ui.simulate_click(close, Modifiers::default());
            wait_for(ui, |ui| query(ui, view).is_none() && search.upgrade().is_none());
            assert_eq!(ui.debug_bounds(PARSE), Some(initial));
            ui.update(|w, _| assert!(previous.upgrade().unwrap().is_focused(w)));
            scroll(ui, -60.);
            wait_for(ui, |ui| ui.debug_bounds(PARSE).unwrap().top() < initial.top() - px(20.));
            ui.simulate_keystrokes("escape");
            wait_for(ui, |ui| ui.debug_bounds(CLOSE).is_none() && previous.upgrade().is_none());
        }),
    );
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/database.ncpkg"]
fn original_palette_resize_over_draft_keeps_input_and_hit_targets() {
    use gpui_kit::{test::TestQueryExt, Role};
    exercise(
        "database",
        Check::Palette(|ui, view, shell| {
            let resize = |ui: &mut VisualTestContext, width, height| {
                ui.simulate_resize(size(px(width), px(height)));
                ui.update(|w, cx| w.render_frame(cx));
            };
            resize(ui, 1440., 940.);
            for selector in [NEW, "plugin-button-Graph & AI", "plugin-button-Neo4j"] {
                wait_for(ui, |ui| ui.debug_bounds(selector).is_some());
                click(ui, selector);
            }
            const PARSE: &str = "plugin-button-Parse";
            wait_for(ui, |ui| ui.debug_bounds(PARSE).is_some());
            let previous = ui.update(|w, cx| w.focused(cx).unwrap().downgrade());
            shortcut(ui, shell, "cmd-k");
            wait_for(ui, |ui| query(ui, view).is_some());
            ui.simulate_input("hist");
            wait_for(ui, |ui| query(ui, view).as_deref() == Some("hist"));
            expect_active(ui, view, HISTORY);
            let search = ui.update(|w, cx| w.focused(cx).unwrap().downgrade());
            let option = |ui: &mut VisualTestContext| {
                ui.update(|w, _| {
                    w.find_all_by_role(Role::ListBoxOption)
                        .iter()
                        .find(|n| n.label() == Some(HISTORY))
                        .unwrap()
                        .bounds()
                })
            };
            // Leave the palette mounted across the split between its fixed
            // width and its percentage cap, in both directions.
            for (width, height) in [(760., 480.), (980., 736.), (1440., 940.), (760., 480.)] {
                resize(ui, width, height);
                ui.run_until_parked();
                ui.update(|w, cx| w.render_frame(cx));
                ui.update(|w, _| assert!(search.upgrade().unwrap().is_focused(w)));
                assert_eq!(query(ui, view).as_deref(), Some("hist"));
                let page = ui.debug_bounds("plugin-vault-page").unwrap();
                let item = option(ui);
                eprintln!("resized palette: page={page:?}, option={item:?}");
                assert!(page.contains(&ui.debug_bounds(CLOSE).unwrap().center()));
                assert!((item.center().x - page.center().x).abs() < px(6.));
                assert!(item.left() >= page.left() && item.right() <= page.right());
                assert!(item.bottom() <= page.bottom());
            }
            ui.simulate_input("ory");
            wait_for(ui, |ui| query(ui, view).as_deref() == Some("history"));
            let bounds = ui.debug_bounds(CLOSE).unwrap();
            // In the narrow viewport the card overlaps the middle of Close.
            // Clicking the card must leave both layers intact. Its backdrop
            // covers the very top edge of the same button.
            ui.simulate_click(bounds.center(), Modifiers::default());
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            assert_eq!(query(ui, view).as_deref(), Some("history"));
            assert!(ui.debug_bounds(PARSE).is_some());
            let close = point(bounds.center().x, bounds.top() + px(2.));
            eprintln!("button={bounds:?}, backdrop click={close:?}");
            ui.simulate_click(close, Modifiers::default());
            wait_for(ui, |ui| {
                query(ui, view).is_none() && search.upgrade().is_none()
            });
            ui.update(|w, _| assert!(previous.upgrade().unwrap().is_focused(w)));
            assert!(ui.debug_bounds(PARSE).is_some());
            ui.simulate_click(close, Modifiers::default());
            wait_for(ui, |ui| {
                ui.debug_bounds(PARSE).is_none() && previous.upgrade().is_none()
            });

            // The same command is now directly clickable after enlarging.
            shortcut(ui, shell, "cmd-k");
            wait_for(ui, |ui| query(ui, view).is_some());
            expect_active(ui, view, "New Connection");
            ui.simulate_input("hist");
            expect_active(ui, view, HISTORY);
            let second = ui.update(|w, cx| w.focused(cx).unwrap().downgrade());
            resize(ui, 1440., 940.);
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            expect_active(ui, view, HISTORY);
            let at = option(ui).center();
            assert!(at.x > px(760.));
            ui.simulate_mouse_move(at, None, Modifiers::default());
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            assert!(option(ui).contains(&at));
            ui.simulate_click(at, Modifiers::default());
            wait_for(ui, |ui| query(ui, view).is_none());
            wait_for(ui, |ui| has_text(ui, view, HISTORY));
            wait_for(ui, |ui| has_text(ui, view, "No results"));
            wait_for(ui, |_| second.upgrade().is_none());
            click(ui, CLOSE);
            wait_for(ui, |ui| ui.debug_bounds(CLOSE).is_none());
        }),
    );
}
