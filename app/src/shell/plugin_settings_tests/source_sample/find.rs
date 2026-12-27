//! Drive the SDK editor in the original offline SQLite workbench using actual
//! native controls. Only explicit replacements may edit the query.
use super::*;
use gpui_kit::component::input::InputState;

const TEXT: &str = "SELECT '🌱中文' AS title;\nSELECT '中文' AS next;";

fn visible(ui: &VisualTestContext, view: &str, text: &str, label: &str) -> bool {
    ui.read(|cx| {
        let tree = views::semantic_state(view, cx).unwrap();
        let mut page = Page::default();
        for root in tree.roots() {
            page.collect(&tree, root);
        }
        page.draft.as_deref() == Some(text) && page.has(label)
    })
}

pub(super) fn exercise(ui: &mut VisualTestContext, view: &str, editor: &Entity<TextareaState>) {
    let fields = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let watch = ui.update(|w, cx| {
        editor.update(cx, |s, cx| {
            assert!(s.focus_handle(cx).is_focused(w));
            s.replace_text_in_range(Some(0..s.value().encode_utf16().count()), TEXT, w, cx);
            s.set_selected_range(0..0, cx);
        });
        let fields = fields.clone();
        cx.observe_new::<InputState>(move |_, _, cx| fields.borrow_mut().push(cx.weak_entity()))
    });
    let first = TEXT.find("中文").unwrap();
    let last = TEXT.rfind("中文").unwrap();
    let check = |ui: &mut VisualTestContext, at: usize, label: &str| {
        eprintln!("find {label} at {at}");
        wait_for(ui, |ui| {
            visible(ui, view, TEXT, label)
                && ui.read(|cx| {
                    let input = editor.read(cx);
                    input.value().as_ref() == TEXT
                        && input.selected_range() == (at..at + "中文".len())
                })
        });
    };
    for chord in ["cmd-f", "ctrl-f"] {
        ui.simulate_keystrokes(chord);
        eprintln!("open {chord}");
        let focused = |ui: &mut VisualTestContext| {
            ui.update(|w, cx| {
                fields
                    .borrow()
                    .iter()
                    .filter_map(|f| f.upgrade())
                    .find(|f| f.read(cx).focus_handle(cx).is_focused(w))
            })
        };
        wait_for(ui, |ui| focused(ui).is_some());
        let search = focused(ui).unwrap();
        if chord == "cmd-f" {
            ui.update(|w, cx| {
                search.update(cx, |s, cx| {
                    s.replace_and_mark_text_in_range(Some(0..0), "zh", Some(2..2), w, cx);
                })
            });
            ui.simulate_keystrokes("enter escape");
            ui.update(|w, cx| {
                search.update(cx, |s, cx| {
                    assert!(s.is_composing());
                    assert!(s.focus_handle(cx).is_focused(w));
                    s.replace_text_in_range(None, "中文", w, cx);
                })
            });
        } else {
            // Reopening with selected text starts on the selected match.
            ui.read(|cx| assert_eq!(search.read(cx).value().as_ref(), "中文"));
        }
        check(ui, first, "1 / 2");
        ui.update(|w, cx| {
            let state = editor.read(cx);
            assert!(!state.focus_handle(cx).is_focused(w));
            assert!(
                state.has_selection_focus(w, cx),
                "search hid the active match"
            );
        });
        ui.simulate_keystrokes("enter");
        check(ui, last, "2 / 2");
        ui.simulate_keystrokes("enter");
        check(ui, first, "1 / 2");
        ui.simulate_keystrokes("shift-enter");
        check(ui, last, "2 / 2");
        ui.simulate_keystrokes("shift-enter");
        check(ui, first, "1 / 2");
        assert_eq!(focused(ui).unwrap(), search);
        let prior = search.downgrade();
        drop(search);
        ui.simulate_keystrokes("escape");
        eprintln!("return to editor");
        wait_for(ui, |ui| {
            !visible(ui, view, TEXT, "1 / 2")
                && prior.upgrade().is_none()
                && ui.update(|w, cx| {
                    let s = editor.read(cx);
                    s.focus_handle(cx).is_focused(w)
                        && s.value().as_ref() == TEXT
                        && s.selected_range() == (first..first + "中文".len())
                })
        });
    }
    // The selected text seeds Replace. Verify the controlled query through
    // the worker as well as the native field, including the next selection.
    ui.simulate_keystrokes("cmd-alt-f");
    eprintln!("open replace");
    wait_for(ui, |ui| {
        ui.debug_bounds("plugin-button-Replace one").is_some()
    });
    let replacement = ui.update(|w, cx| {
        fields
            .borrow()
            .iter()
            .filter_map(|f| f.upgrade())
            .find(|f| f.read(cx).focus_handle(cx).is_focused(w) && f.read(cx).value().is_empty())
            .expect("replacement should own focus")
    });
    ui.update(|w, cx| {
        replacement.update(cx, |s, cx| {
            s.replace_and_mark_text_in_range(Some(0..0), "yu", Some(2..2), w, cx);
        })
    });
    ui.simulate_keystrokes("enter");
    ui.update(|w, cx| {
        assert_eq!(editor.read(cx).value().as_ref(), TEXT);
        replacement.update(cx, |s, cx| {
            assert!(s.is_composing());
            s.replace_text_in_range(None, "雨🌧", w, cx)
        })
    });
    let prior = replacement.downgrade();
    drop(replacement);
    let once = TEXT.replacen("中文", "雨🌧", 1);
    let next = once.rfind("中文").unwrap();
    ui.simulate_keystrokes("enter");
    eprintln!("replace once");
    wait_for(ui, |ui| {
        visible(ui, view, &once, "1 / 1")
            && ui.read(|cx| {
                let s = editor.read(cx);
                s.value().as_ref() == once && s.selected_range() == (next..next + "中文".len())
            })
    });
    click(ui, "plugin-button-Replace all");
    eprintln!("replace all");
    let all = TEXT.replace("中文", "雨🌧");
    wait_for(ui, |ui| {
        visible(ui, view, &all, "0 / 0") && ui.read(|cx| editor.read(cx).value().as_ref() == all)
    });
    click(ui, "plugin-button-Close find");
    wait_for(ui, |ui| {
        ui.debug_bounds("plugin-button-Replace one").is_none() && prior.upgrade().is_none()
    });
    use gpui_kit::component::input::{Redo, Undo};
    ui.update(|w, cx| editor.update(cx, |s, cx| s.focus(w, cx)));
    for (undo, expected) in [
        (true, once.as_str()),
        (true, TEXT),
        (false, &once),
        (false, &all),
    ] {
        eprintln!("history undo={undo} expect {expected:?}");
        ui.update(|w, cx| {
            if undo {
                w.dispatch_action(Box::new(Undo), cx);
            } else {
                w.dispatch_action(Box::new(Redo), cx);
            }
        });
        ui.run_until_parked();
        ui.read(|cx| assert_eq!(editor.read(cx).value().as_ref(), expected));
        wait_for(ui, |ui| {
            ui.read(|cx| {
                let tree = views::semantic_state(view, cx).unwrap();
                let mut page = Page::default();
                for root in tree.roots() {
                    page.collect(&tree, root);
                }
                page.draft.as_deref() == Some(expected)
            })
        });
    }
    drop(watch);
    options(ui, view, editor);
}

// Only stand-alone identifiers should change. Read the resulting SQL through
// the original plugin, then execute it against the in-memory sample database.
fn options(ui: &mut VisualTestContext, view: &str, editor: &Entity<TextareaState>) {
    const SOURCE: &str = "SELECT 'id ID Id user_id id2' AS value";
    const RESULT: &str = "SELECT 'key KEY Key user_id id2' AS value";
    let fields = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let watch = ui.update(|w, cx| {
        editor.update(cx, |s, cx| {
            s.focus(w, cx);
            s.replace_text_in_range(Some(0..s.value().encode_utf16().count()), SOURCE, w, cx);
            let i = SOURCE.find("id").unwrap();
            s.set_selected_range(i..i + 2, cx);
        });
        let fields = fields.clone();
        cx.observe_new::<InputState>(move |_, _, cx| fields.borrow_mut().push(cx.weak_entity()))
    });
    wait_for(ui, |ui| visible(ui, view, SOURCE, "Ready"));
    ui.simulate_keystrokes("cmd-alt-f");
    wait_for(ui, |ui| visible(ui, view, SOURCE, "1 / 5"));
    ui.update(|w, cx| {
        let input = fields
            .borrow()
            .iter()
            .filter_map(|f| f.upgrade())
            .find(|f| f.read(cx).focus_handle(cx).is_focused(w))
            .unwrap();
        assert!(input.read(cx).value().is_empty());
        input.update(cx, |s, cx| s.replace_text_in_range(None, "key", w, cx));
    });
    for (button, expected) in [
        ("plugin-button-Match case", "1 / 3"),
        ("plugin-button-Match whole word", "1 / 1"),
        ("plugin-button-Match case", "1 / 3"),
    ] {
        click(ui, button);
        wait_for(ui, |ui| visible(ui, view, SOURCE, expected));
        eprintln!("{button} -> {expected}");
    }
    click(ui, "plugin-button-Preserve case");
    click(ui, "plugin-button-Replace all");
    wait_for(ui, |ui| visible(ui, view, RESULT, "0 / 0"));
    click(ui, "plugin-button-Close find");
    wait_for(ui, |_| {
        fields.borrow().iter().all(|f| f.upgrade().is_none())
    });
    assert!(fields.borrow().len() >= 2);
    drop(watch);
    click(ui, RUN);
    wait_for(ui, |ui| {
        visible(ui, view, RESULT, "key KEY Key user_id id2")
    });
    eprintln!("SQLite find options read back key KEY Key user_id id2 and released both fields");
}
