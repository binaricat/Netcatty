//! Drive the GPUI text input protocol on the independent notebook. This covers
//! composition callbacks and key routing, not an OS candidate-picker window.
use super::*;
use gpui_kit::{EntityInputHandler, Focusable, component::input::InputState};
use std::{cell::RefCell, rc::Rc};

const NOTE: &str = "📒中文";
const SEED: &str = "Pack a sketchbook";

fn open_editor(book: &mut Notebook<'_>, editing: bool) -> Entity<InputState> {
    let fields = Rc::new(RefCell::new(Vec::new()));
    let observe = book.ui.update(|_, cx| {
        let fields = fields.clone();
        cx.observe_new::<InputState>(move |_, _, cx| fields.borrow_mut().push(cx.weak_entity()))
    });
    if editing {
        book.press("plugin-button-Edit 📒中文", |p| p.has("Edit note"));
    } else {
        book.press("plugin-button-Add note", |p| p.has("New note"));
    }
    drop(observe);
    let field = fields
        .borrow()
        .iter()
        .find_map(|i| i.upgrade())
        .expect("editor");
    let position = book.ui.read(|cx| field.read(cx).input_bounds().center());
    book.ui.simulate_click(position, Modifiers::default());
    book.ui.update(|w, cx| {
        let input = field.read(cx);
        assert!(Focusable::focus_handle(input, cx).is_focused(w));
        assert!(!input.is_composing());
        assert_eq!(input.value().as_ref(), if editing { NOTE } else { "" });
    });
    field
}

fn preedit(book: &mut Notebook<'_>, field: &Entity<InputState>, start: usize, text: &str) {
    book.ui.update(|w, cx| {
        field.update(cx, |s, cx| {
            let range = (!s.is_composing()).then_some(start..start);
            let len = text.encode_utf16().count();
            s.replace_and_mark_text_in_range(range, text, Some(len..len), w, cx);
            assert_eq!(
                s.marked_text_range(w, cx),
                (!text.is_empty()).then_some(start..start + len)
            );
        });
    });
}

#[track_caller]
fn expect_preedit(book: &mut Notebook<'_>, field: &Entity<InputState>, local: &str) {
    book.ui.update(|w, cx| {
        w.render_frame(cx);
        let input = field.read(cx);
        assert!(Focusable::focus_handle(input, cx).is_focused(w));
        assert!(input.is_composing(), "preedit terminated by shortcut");
        assert_eq!(input.value().as_ref(), local);
        let page = Page::read(&views::semantic_state(&book.view, cx).unwrap());
        assert!(page.has("New note"));
        assert_eq!(page.field.unwrap().1, "📒");
    });
}

fn released(book: &mut Notebook<'_>, input: Entity<InputState>) -> impl Fn() -> bool + use<> {
    let focus = book
        .ui
        .read(|cx| Focusable::focus_handle(input.read(cx), cx).downgrade());
    let field = input.downgrade();
    move || field.upgrade().is_none() && focus.upgrade().is_none()
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/notebook.ncpkg"]
fn notebook_composition_and_release() {
    exercise_with_release("notebook", |book| {
        book.expect(|p| p.has(SEED));
        for round in 0..100 {
            let input = open_editor(book, false);
            // One preceding astral character occupies two UTF-16 code units.
            book.ui.update(|w, cx| {
                input.update(cx, |s, cx| s.replace_text_in_range(None, "📒", w, cx));
            });
            book.expect(|p| {
                p.field.as_ref().is_some_and(|(_, v)| v == "📒") && p.can_save == Some(true)
            });
            preedit(book, &input, 2, "qu");
            if round == 0 {
                for key in ["enter", "ctrl-enter", "tab", "shift-tab", "escape"] {
                    eprintln!("candidate key {key}");
                    book.key(key);
                    expect_preedit(book, &input, "📒qu");
                }
            }
            // The platform cancels the pending candidate by clearing the
            // marked range. Escape must not close this otherwise valid form.
            preedit(book, &input, 2, "");
            book.ui.update(|w, cx| {
                let s = input.read(cx);
                assert!(!s.is_composing() && Focusable::focus_handle(s, cx).is_focused(w));
                assert_eq!(s.value().as_ref(), "📒");
            });
            preedit(book, &input, 2, "zhong");
            expect_preedit(book, &input, "📒zhong");
            preedit(book, &input, 2, "中文");
            expect_preedit(book, &input, NOTE);
            book.ui
                .update(|w, cx| input.update(cx, |s, cx| s.unmark_text(w, cx)));
            book.expect(|p| p.field.as_ref().is_some_and(|(_, v)| v == NOTE));
            book.key("tab");
            book.ui.update(|w, cx| {
                assert!(!Focusable::focus_handle(input.read(cx), cx).is_focused(w))
            });
            book.key("shift-tab");
            book.ui
                .update(|w, cx| assert!(Focusable::focus_handle(input.read(cx), cx).is_focused(w)));
            let gone = released(book, input);
            book.key("ctrl-enter");
            book.expect(|p| p.has(NOTE) && p.has(SEED));
            wait_for(book.ui, |_| gone());

            let edit = open_editor(book, true);
            preedit(book, &edit, 4, "wei");
            let gone = released(book, edit);
            book.press("plugin-button-Cancel", |p| p.has(NOTE) && p.has(SEED));
            wait_for(book.ui, |_| gone());
            book.press("plugin-button-Delete 📒中文", |p| {
                !p.has(NOTE) && p.has(SEED)
            });
        }
        let input = open_editor(book, false);
        preedit(book, &input, 0, "wei");
        released(book, input)
    });
}
