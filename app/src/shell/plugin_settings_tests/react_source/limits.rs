use super::*;
use gpui_kit::component::input::{InputState, Paste, Redo, TextareaState, Undo};
use gpui_kit::{EntityInputHandler, Subscription, WeakEntity};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
pub(super) struct Controls {
    names: Rc<RefCell<Vec<WeakEntity<InputState>>>>,
    bodies: Rc<RefCell<Vec<WeakEntity<TextareaState>>>>,
}

impl Controls {
    pub fn observe(&self, ui: &mut VisualTestContext) -> (Subscription, Subscription) {
        let names = self.names.clone();
        let bodies = self.bodies.clone();
        ui.update(|_, cx| {
            (
                cx.observe_new::<InputState>(move |_, _, cx| {
                    names.borrow_mut().push(cx.weak_entity())
                }),
                cx.observe_new::<TextareaState>(move |_, _, cx| {
                    bodies.borrow_mut().push(cx.weak_entity())
                }),
            )
        })
    }

    pub fn released(&self) -> bool {
        self.names.borrow().iter().all(|i| i.upgrade().is_none())
            && self.bodies.borrow().iter().all(|i| i.upgrade().is_none())
    }

    pub fn check(&self, ui: &mut VisualTestContext, view: &str) {
        let name = ui.read(|cx| {
            self.names
                .borrow()
                .iter()
                .filter_map(|i| i.upgrade())
                .find(|i| i.read(cx).value().as_ref() == "PostgreSQL")
                .expect("controlled title")
        });
        let body = self
            .bodies
            .borrow()
            .iter()
            .find_map(|i| i.upgrade())
            .expect("description");
        let expect = |ui: &mut VisualTestContext, limit: u64, expected: &str| {
            wait_for(ui, |ui| {
                ui.read(|cx| {
                    let v = views::semantic_state(view, cx).unwrap();
                    find(&v, v.roots(), &|n| {
                        n.props["maxLength"] == limit && n.props["value"] == expected
                    })
                    .is_some()
                })
            });
        };
        resize(ui, 58., 0., 80., 138.);
        resize(ui, 138., 45., 0., 138.);
        let full = format!("{}😀", "中".repeat(118));
        ui.update(|w, cx| {
            name.update(cx, |s, cx| {
                s.focus(w, cx);
                s.replace_text_in_range(Some(0..10), &format!("{full}z"), w, cx);
            })
        });
        ui.run_until_parked();
        assert_eq!(ui.read(|cx| name.read(cx).value()), full.as_str());
        expect(ui, 120, &full);
        // TestAppContext provides an in-memory clipboard.
        resize(ui, 138., -60., -36., 102.);
        let paste = |ui: &mut VisualTestContext, text: &str| {
            ui.update(|w, cx| {
                w.render_frame(cx);
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.to_owned()));
                w.dispatch_action(Box::new(Paste), cx);
            });
            ui.run_until_parked();
        };
        ui.update(|_, cx| name.update(cx, |s, cx| s.set_selected_range(33..42, cx)));
        paste(ui, "PASTED-X");
        let replaced = format!("{}PAS{}😀", "中".repeat(11), "中".repeat(104));
        expect(ui, 120, &replaced);
        ui.read(|cx| {
            assert_eq!(name.read(cx).value().as_ref(), replaced.as_str());
            assert_eq!(name.read(cx).cursor(), 36);
        });
        paste(ui, "Q");
        // Rejecting text when full must preserve the earlier replacement.
        ui.simulate_keystrokes("q");
        ui.run_until_parked();
        assert_eq!(ui.read(|cx| name.read(cx).value()), replaced.as_str());
        ui.update(|w, cx| w.dispatch_action(Box::new(Undo), cx));
        expect(ui, 120, &full);
        ui.update(|w, cx| w.dispatch_action(Box::new(Redo), cx));
        expect(ui, 120, &replaced);
        ui.update(|_, cx| name.update(cx, |s, cx| s.set_selected_range(0..replaced.len(), cx)));
        paste(ui, "a\r\nb\rc\nd");
        expect(ui, 120, "a b c d");
        ui.update(|w, cx| body.update(cx, |s, cx| s.focus(w, cx)));
        paste(ui, "a\r\nb\rc\nd");
        expect(ui, 1000, "a\nb\nc\nd");
        resize(ui, 102., 0., -180., 16.);
        resize(ui, 16., 0., -48., 16.);
        resize(ui, 16., 0., 40., 56.);
        let draft = "a".repeat(999);
        ui.update(|w, cx| {
            body.update(cx, |s, cx| {
                s.focus(w, cx);
                s.replace_text_in_range(Some(0..7), &format!("{draft}🌱z"), w, cx);
            })
        });
        expect(ui, 1000, &draft);
        ui.update(|w, cx| {
            body.update(cx, |s, cx| {
                s.replace_and_mark_text_in_range(None, "中文", Some(2..2), w, cx);
            })
        });
        ui.run_until_parked();
        ui.read(|cx| {
            assert!(body.read(cx).is_composing());
            assert_eq!(
                body.read(cx).value().as_ref(),
                format!("{draft}中文").as_str()
            );
        });
        ui.update(|w, cx| body.update(cx, |s, cx| s.unmark_text(w, cx)));
        let committed = format!("{draft}中");
        expect(ui, 1000, &committed);
        ui.read(|cx| assert_eq!(body.read(cx).value().as_ref(), committed.as_str()));
        ui.update(|w, cx| w.render_frame(cx));
        ui.simulate_keystrokes("enter q");
        assert_eq!(ui.read(|cx| body.read(cx).value()), committed.as_str());
        ui.update(|w, cx| w.dispatch_action(Box::new(Undo), cx));
        expect(ui, 1000, &draft);
        ui.update(|w, cx| w.dispatch_action(Box::new(Redo), cx));
        expect(ui, 1000, &committed);

    }
}

// Match the pointer sequence recorded in the original Electron dialog.
fn resize(ui: &mut VisualTestContext, before: f32, dx: f32, dy: f32, after: f32) {
    use gpui_kit::{MouseButton, point};
    let m = Modifiers::default();
    let focus = ui.update(|w, cx| w.focused(cx).expect("dialog focus"));
    let area = ui.debug_bounds("plugin-textarea").unwrap();
    assert_eq!(area.size.height, px(before));
    let start = point(area.right() - px(5.), area.bottom() - px(5.));
    let end = start + point(px(dx), px(dy));
    ui.simulate_mouse_down(start, MouseButton::Left, m);
    ui.update(|w, _| assert!(w.captured_hitbox().is_some()));
    ui.simulate_mouse_move(end, MouseButton::Left, m);
    ui.simulate_mouse_up(end, MouseButton::Left, m);
    ui.update(|w, _| assert!(w.captured_hitbox().is_none()));
    wait_for(ui, |ui| {
        ui.debug_bounds("plugin-textarea")
            .is_some_and(|b| b.size.height == px(after))
    });
    let resized = ui.debug_bounds("plugin-textarea").unwrap();
    assert_eq!(resized.size.width, area.size.width);
    assert!((resized.center().y - area.center().y).abs() <= px(1.));
    ui.update(|w, _| assert!(focus.is_focused(w)));
}
