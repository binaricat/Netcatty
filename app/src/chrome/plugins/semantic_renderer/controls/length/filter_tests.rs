use super::*;
use gpui_kit::component::input::{Redo, Textarea, TextareaState, Undo};
use gpui_kit::test::TestWindowExt;
use std::prelude::v1::test;

struct Editor(Entity<TextareaState>);

impl Render for Editor {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Textarea::new(&self.0)
    }
}

#[test]
fn composing_past_the_limit_keeps_the_suffix_and_undo_transaction() {
    for unmark in [false, true] {
        let mut app = TestAppContext::single();
        app.update(gpui_kit::init);
        let (editor, ui) = app.add_window_view(|w, cx| {
            Editor(cx.new(|cx| TextareaState::new(w, cx).default_value("🌱xB")))
        });
        let input = ui.read(|cx| editor.read(cx).0.clone());
        ui.update(|w, cx| {
            w.activate_window();
            input.update(cx, |s, cx| s.focus(w, cx));
            w.render_frame(cx);
            let mut handler = Limited {
                inner: ElementInputHandler::new(
                    input.read(cx).text_bounds().unwrap(),
                    input.clone(),
                ),
                limit: 4,
            };
            handler.set_selected_text_range(2..3, w, cx);
            handler.replace_and_mark_text_in_range(None, "中文", Some(2..2), w, cx);
            assert_eq!(input.read(cx).value().as_ref(), "🌱中文B");
            assert_eq!(handler.marked_text_range(w, cx), Some(2..4));
            if unmark {
                handler.unmark_text(w, cx);
            } else {
                handler.replace_text_in_range(None, "中文", w, cx);
            }
            assert_eq!(handler.marked_text_range(w, cx), None);
            assert_eq!(
                handler.selected_text_range(false, w, cx).unwrap().range,
                3..3
            );
            assert_eq!(input.read(cx).value().as_ref(), "🌱中B");
            handler.replace_text_in_range(Some(2..3), "🎈", w, cx);
            assert_eq!(input.read(cx).value().as_ref(), "🌱中B");
        });
        ui.update(|w, cx| w.dispatch_action(Box::new(Undo), cx));
        ui.run_until_parked();
        assert_eq!(ui.read(|cx| input.read(cx).value()), "🌱xB");
        ui.update(|w, cx| w.dispatch_action(Box::new(Redo), cx));
        ui.run_until_parked();
        assert_eq!(ui.read(|cx| input.read(cx).value()), "🌱中B");
    }
}
