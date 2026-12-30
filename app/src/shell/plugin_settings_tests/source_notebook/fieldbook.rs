//! Independent layout, scroll and multiline input test on real plugin output.
use super::*;
use gpui_kit::component::input::TextareaState;
use gpui_kit::{EntityInputHandler, MouseButton};

fn scroll(book: &mut Notebook<'_>, delta: f32, expected: usize) {
    let bounds = book.ui.debug_bounds("plugin-scroll").unwrap();
    assert_eq!(bounds.size.height, px(200.));
    let old = book
        .ui
        .read(|cx| Arc::downgrade(&views::semantic_state(&book.view, cx).unwrap()));
    book.ui.simulate_event(ScrollEvent {
        position: bounds.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
        ..Default::default()
    });
    book.expect(|page| {
        let rows = page
            .labels
            .iter()
            .filter_map(|s| s.strip_prefix("Site "))
            .collect::<Vec<_>>();
        assert!(rows.len() <= 14, "materialized offscreen rows");
        page.has(&expected.to_string())
            && page.has(&(expected + 9).to_string())
            && page.has(&format!("Site {expected}"))
            && page.has(&format!("Site {}", expected + 9))
    });
    assert!(old.upgrade().is_none(), "old scroll tree retained");
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/fieldbook.ncpkg"]
fn independent_scroll_and_multiline() {
    exercise("fieldbook", |book| {
        book.expect(|page| page.has("Survey range") && page.has("Site 1") && !page.has("Site 13"));
        book.expect(|page| {
            assert!(
                !page.labels.iter().any(|s| s.starts_with("Mismatch")),
                "{:?}",
                page.labels
            );
            page.has("Aligned")
        });
        for round in 1..=25 {
            scroll(book, -400., 21);
            scroll(book, -70000., 2991);
            scroll(book, 400., 2971);
            scroll(book, 70000., 1);
            if round % 5 == 0 {
                eprintln!("fieldbook completed {} scrolls", round * 4);
            }
        }
        let fields = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let _observation = book.ui.update(|_, cx| {
            let fields = fields.clone();
            cx.observe_new::<TextareaState>(move |_, _, cx| {
                fields.borrow_mut().push(cx.weak_entity())
            })
        });
        book.press("plugin-button-Edit caption", |p| p.field.is_some());
        let input = fields
            .borrow()
            .iter()
            .rev()
            .find_map(|i| i.upgrade())
            .unwrap();
        book.ui.update(|w, cx| {
            input.update(cx, |s, cx| {
                s.focus(w, cx);
                s.replace_text_in_range(Some(0..11), "Site 1\n  🌱 ", w, cx);
            })
        });
        book.expect(|p| p.field.as_ref().is_some_and(|(_, v)| v == "Site 1\n  🌱 "));
        book.ui.update(|w, cx| {
            input.update(cx, |s, cx| {
                s.replace_and_mark_text_in_range(None, "ye", Some(2..2), w, cx);
                assert!(s.is_composing());
            })
        });
        // Multiline Enter normally inserts a newline and Escape closes the
        // editor. Both keys belong to candidate selection during composition.
        for key in ["enter", "escape"] {
            book.key(key);
            book.ui.update(|w, cx| {
                w.render_frame(cx);
                let page = Page::read(&views::semantic_state(&book.view, cx).unwrap());
                assert_eq!(page.field.unwrap().1, "Site 1\n  🌱 ", "{key}");
                let state = input.read(cx);
                assert!(state.is_composing(), "{key} ended composition");
                assert_eq!(state.value().as_ref(), "Site 1\n  🌱 ye", "{key}");
            });
        }
        book.ui.update(|w, cx| {
            input.update(cx, |s, cx| {
                s.replace_and_mark_text_in_range(None, "叶", Some(1..1), w, cx);
                s.unmark_text(w, cx);
            });
        });
        const TEXT: &str = "Site 1\n  🌱 叶";
        book.expect(|p| p.field.as_ref().is_some_and(|(_, v)| v == TEXT));
        book.press("plugin-button-Trim spaces", |p| {
            p.field.as_ref().is_some_and(|(_, v)| v == "Site 1 🌱 叶")
        });
        book.ui
            .update(|w, cx| input.update(cx, |s, cx| s.focus(w, cx)));
        book.ui
            .update(|w, cx| w.dispatch_action(Box::new(gpui_kit::component::input::Undo), cx));
        book.ui.run_until_parked();
        book.ui
            .read(|cx| assert_eq!(input.read(cx).value().as_ref(), TEXT));
        book.expect(|p| p.field.as_ref().is_some_and(|(_, v)| v == TEXT));
        drop(input);
        book.press("plugin-button-Save caption", |p| {
            p.has(TEXT) && p.has("Site 1")
        });
        wait_for(book.ui, |_| {
            fields.borrow().iter().all(|i| i.upgrade().is_none())
        });
        book.press("plugin-button-Edit caption", |p| {
            p.field.as_ref().is_some_and(|(_, v)| v == TEXT)
        });
        let input = fields.borrow().iter().find_map(|i| i.upgrade()).unwrap();
        book.ui.update(|w, cx| {
            input.update(cx, |s, cx| {
                s.focus(w, cx);
                s.replace_text_in_range(Some(4..4), "中🌱abc", w, cx);
            })
        });
        const CLIPPED: &str = "Site中🌱 1\n  🌱 叶";
        book.expect(|p| p.field.as_ref().is_some_and(|(_, v)| v == CLIPPED));
        book.ui.read(|cx| {
            assert_eq!(input.read(cx).value().as_ref(), CLIPPED);
            assert_eq!(input.read(cx).cursor(), "Site中🌱".len());
        });
        drop(input);
        book.press("plugin-button-Discard", |p| p.has(TEXT) && p.has("Site 1"));
        wait_for(book.ui, |_| {
            fields.borrow().iter().all(|i| i.upgrade().is_none())
        });
        // A keyboard dismissal removes the focused control before a new
        // pointer target can take focus. It must not wait for the next edit.
        let mut initial = None;
        for cycle in 1..=100 {
            fields.borrow_mut().clear();
            book.press("plugin-button-Edit caption", |p| p.field.is_some());
            let input = fields.borrow().iter().find_map(|i| i.upgrade()).unwrap();
            book.ui
                .update(|w, cx| input.update(cx, |s, cx| s.focus(w, cx)));
            drop(input);
            let area = book.ui.debug_bounds("plugin-textarea").unwrap();
            assert_eq!(*initial.get_or_insert(area.size), area.size);
            let pos = point(area.right() - px(5.), area.bottom() - px(5.));
            let mods = Modifiers::default();
            book.ui.simulate_mouse_down(pos, MouseButton::Left, mods);
            book.ui
                .update(|w, _| assert!(w.captured_hitbox().is_some()));
            let end = pos + point(px(24.), px(20.));
            book.ui.simulate_mouse_move(end, MouseButton::Left, mods);
            wait_for(book.ui, |ui| {
                ui.debug_bounds("plugin-textarea").is_some_and(|b| {
                    b.size.width == area.size.width && b.size.height == area.size.height + px(20.)
                })
            });
            // The first Escape must release the grip without reaching the editor.
            book.key("escape");
            book.ui
                .update(|w, _| assert!(w.captured_hitbox().is_none()));
            book.ui.simulate_mouse_up(end, MouseButton::Left, mods);
            book.expect(|p| p.field.as_ref().is_some_and(|(_, v)| v == TEXT));
            book.key("escape");
            book.expect(|p| p.has(TEXT) && p.has("Site 1"));
            wait_for(book.ui, |_| {
                fields.borrow().iter().all(|i| i.upgrade().is_none())
            });
            finish_input_cycle(book.ui, cycle);
            if cycle % 10 == 0 {
                eprintln!("fieldbook completed {cycle} cycles");
            }
        }
    });
}
