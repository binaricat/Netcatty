//! Replay controlled input, including the frames between an edit and its
//! acknowledgement. Use the real field subscription and GPUI history actions.
use super::*;
use gpui_kit::component::input::{Redo, Undo};
use gpui_kit::test::TestWindowExt;
use std::{prelude::v1::test, time::Instant};

#[derive(Default)]
struct Probe {
    value: String,
    ack: u64,
    password: bool,
    limit: Option<u32>,
    hidden: bool,
    sent: Rc<RefCell<Vec<String>>>,
}

impl Render for Probe {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div().size_full().id("surface");
        if self.hidden {
            return root;
        }
        let mut tree = SemanticView::new("history".into());
        let batch = json!({"kind":"host-ui.v2.update","instanceId":"history","sequence":1,
        "ops":[{"op":"insert","parentId":"~","index":0,"node":{
           "id":"entry","kind":"Input","events":["change"],
           "props":{"value":self.value,"type":if self.password {"password"} else {"text"},
                    "layout":{"tabIndex":0}}
        }}]});
        let mut batch = batch;
        if let Some(limit) = self.limit {
            batch["ops"][0]["node"]["props"]["maxLength"] = json!(limit);
        }
        tree.apply(&serde_json::to_vec(&batch).unwrap(), Instant::now(), 0)
            .unwrap();
        let order = interaction::Order::default();
        let sent = self.sent.clone();
        let el = field(
            div(),
            &order,
            tree.node("entry").unwrap(),
            "entry".into(),
            Rc::new(move |event, _| {
                assert_eq!(event["type"], "input");
                let mut values = sent.borrow_mut();
                values.push(string(&event, "value").into());
                Some(values.len() as u64)
            }),
            &UiTokens::light_snow(),
            self.ack,
            false,
            w,
            cx,
        );
        order.attach(root.child(el), "history", w, cx)
    }
}

struct Editor<'a> {
    ui: &'a mut VisualTestContext,
    view: Entity<Probe>,
    state: WeakEntity<InputState>,
}

impl<'a> Editor<'a> {
    fn mount(app: &'a mut TestAppContext) -> Self {
        app.update(gpui_kit::init);
        let (view, ui) = app.add_window_view(|_, _| Probe {
            hidden: true,
            value: "A🌱B".into(),
            ..Default::default()
        });
        let seen = Rc::new(RefCell::new(None));
        let state = seen.clone();
        let _observe = ui.update(|_, cx| {
            cx.observe_new::<InputState>(move |_, _, cx| {
                state.replace(Some(cx.weak_entity()));
            })
        });
        ui.update(|w, cx| {
            w.activate_window();
            view.update(cx, |s, cx| {
                s.hidden = false;
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
        let state = seen.take().expect("native text input");
        let mut editor = Self { ui, view, state };
        editor.edit(|s, w, cx| s.focus(w, cx));
        editor
    }
    fn update(&mut self, f: impl FnOnce(&mut Probe)) {
        self.ui.update(|w, cx| {
            self.view.update(cx, |s, cx| {
                f(s);
                cx.notify();
            });
            w.render_frame(cx);
        });
        self.ui.run_until_parked();
    }
    fn edit(&mut self, f: impl FnOnce(&mut InputState, &mut Window, &mut Context<InputState>)) {
        self.ui.update(|w, cx| {
            self.state
                .upgrade()
                .unwrap()
                .update(cx, |s, cx| f(s, w, cx))
        });
        self.ui.run_until_parked();
        self.update(|_| {});
    }
    #[track_caller]
    fn expect(&self, text: &str, composing: bool, expected: &[&str]) {
        self.ui.read(|cx| {
            let input = self.state.upgrade().unwrap();
            assert_eq!(input.read(cx).value().as_ref(), text);
            assert_eq!(input.read(cx).is_composing(), composing);
            assert_eq!(&*self.view.read(cx).sent.borrow(), expected);
        });
    }
    fn acknowledge(&mut self) {
        self.update(|s| {
            let sent = s.sent.borrow();
            s.value = sent.last().unwrap().clone();
            s.ack = sent.len() as u64;
        });
    }
    fn history(&mut self, action: Box<dyn Action>) {
        self.ui.update(|w, cx| w.dispatch_action(action, cx));
        self.ui.run_until_parked();
        self.update(|_| {});
    }
    fn start_composition(&mut self) {
        self.edit(|s, w, cx| s.replace_and_mark_text_in_range(Some(1..3), "zh", Some(2..2), w, cx));
        self.edit(|s, w, cx| s.replace_and_mark_text_in_range(None, "zhong", Some(5..5), w, cx));
        self.expect("AzhongB", true, &[]);
    }
    fn unmount(mut self) {
        self.update(|s| s.hidden = true);
        self.update(|_| {});
        assert!(self.state.upgrade().is_none());
    }
}

#[test]
fn one_controlled_change_per_ime_undo_and_redo() {
    for unmark in [true, false] {
        let mut app = TestAppContext::single();
        let mut e = Editor::mount(&mut app);
        e.start_composition();
        if unmark {
            e.edit(|s, w, cx| s.replace_and_mark_text_in_range(None, "中文", Some(2..2), w, cx));
            e.edit(|s, w, cx| s.unmark_text(w, cx));
        } else {
            e.edit(|s, w, cx| s.replace_text_in_range(None, "中文", w, cx));
        }
        e.expect("A中文B", false, &["A中文B"]);
        e.acknowledge();
        e.history(Box::new(Undo));
        e.expect("A🌱B", false, &["A中文B", "A🌱B"]);
        e.history(Box::new(Redo));
        e.update(|s| {
            s.ack = 2;
            s.value = "A🌱B".into();
        });
        e.expect("A中文B", false, &["A中文B", "A🌱B", "A中文B"]);
        e.acknowledge();
        e.update(|s| s.value.clear());
        e.history(Box::new(Undo));
        e.history(Box::new(Redo));
        e.expect("", false, &["A中文B", "A🌱B", "A中文B"]);
        e.unmount();
    }
}

#[test]
fn external_clear_or_replacement_cancels_preedit_and_drops_old_history() {
    for value in ["", "new item"] {
        let mut app = TestAppContext::single();
        let mut e = Editor::mount(&mut app);
        e.start_composition();
        e.update(|s| s.value = value.into());
        e.expect(value, false, &[]);
        e.history(Box::new(Undo));
        e.history(Box::new(Redo));
        e.expect(value, false, &[]);
        e.unmount();
    }
}

#[test]
fn switching_between_plain_and_masked_controls_is_a_history_boundary() {
    let mut app = TestAppContext::single();
    let mut e = Editor::mount(&mut app);
    e.update(|s| {
        s.password = true;
        s.value.clear();
    });
    e.ui.read(|cx| {
        assert!(e
            .state
            .upgrade()
            .unwrap()
            .read(cx)
            .presentation()
            .is_masked())
    });
    e.edit(|s, w, cx| s.replace_text_in_range(None, "example", w, cx));
    e.acknowledge();
    e.edit(|s, w, cx| s.replace_text_in_range(Some(0..7), "", w, cx));
    e.acknowledge();
    e.update(|s| s.password = false);
    e.history(Box::new(Undo));
    e.expect("", false, &["example", ""]);
    e.ui.read(|cx| {
        assert!(!e
            .state
            .upgrade()
            .unwrap()
            .read(cx)
            .presentation()
            .is_masked())
    });
    e.unmount();
}

#[test]
fn blur_finishes_preedit_once_and_keeps_the_original_undo_step() {
    for (limit, expected) in [(None, "A中文🌼B"), (Some(5), "A中文B")] {
        let mut app = TestAppContext::single();
        let mut e = Editor::mount(&mut app);
        e.update(|s| s.limit = limit);
        e.start_composition();
        e.edit(|s, w, cx| s.replace_and_mark_text_in_range(None, "中文🌼", Some(4..4), w, cx));
        e.expect("A中文🌼B", true, &[]);
        e.ui.update(|w, cx| w.blur(cx));
        e.ui.run_until_parked();
        e.expect(expected, false, &[expected]);
        // A platform unmark arriving after blur cannot publish another change.
        e.edit(|s, w, cx| s.unmark_text(w, cx));
        e.expect(expected, false, &[expected]);
        e.acknowledge();
        e.edit(|s, w, cx| s.focus(w, cx));
        e.history(Box::new(Undo));
        e.expect("A🌱B", false, &[expected, "A🌱B"]);
        e.acknowledge();
        e.history(Box::new(Redo));
        e.expect(expected, false, &[expected, "A🌱B", expected]);
        e.unmount();
    }
}
