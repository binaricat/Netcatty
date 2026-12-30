use super::*;
use gpui_kit::test::TestWindowExt;
use std::{prelude::v1::test, time::Instant};

struct Layers {
    tree: SemanticView,
    front: bool,
    back: bool,
    reversed: bool,
    menu: bool,
    native: bool,
    buttons: HashMap<String, WeakFocusHandle>,
    log: Rc<RefCell<Vec<String>>>,
}

impl Render for Layers {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let order = Order::default();
        let mut page = div().id("layers").size_full().flex().flex_col();
        let send = |name: &'static str| -> SendEvent {
            let log = self.log.clone();
            Rc::new(move |event, _| {
                log.borrow_mut()
                    .push(format!("{name}.{}", string(&event, "type")));
                Some(1)
            })
        };
        self.buttons.clear();
        let mut bind = |id: &'static str| {
            let node = self.tree.node(id).unwrap();
            let _node = order.enter(node);
            let key = SharedString::from(id);
            let mut el = order.bind(div().w(px(160.)).h(px(32.)), node, &key, || send(id), w, cx);
            self.buttons.insert(
                id.to_owned(),
                order.stops.borrow().last().unwrap().focus.downgrade(),
            );
            if node.kind == "Select" {
                el = el.child(controls::select(
                    &node.props,
                    key,
                    send(id),
                    &UiTokens::light_snow(),
                    false,
                    w,
                    cx,
                ));
            }
            el
        };
        page = page.child(bind("opener"));
        let (front, back) = if self.reversed {
            ("negative", "positive")
        } else {
            ("positive", "negative")
        };
        if self.front {
            let _wrap = order.enter(self.tree.node(front).unwrap());
            let _layer = order.enter(self.tree.node("high").unwrap());
            page = page.child(bind("one")).child(bind("two"));
        }
        if self.back {
            let _wrap = order.enter(self.tree.node(back).unwrap());
            let _layer = order.enter(self.tree.node("low").unwrap());
            page = page.child(bind("three"));
        }
        if self.menu {
            let _menu = order.enter(self.tree.node("popup").unwrap());
            order.popup("origin", send("popup"));
            if self.native {
                page = page.child(bind("choice"));
            }
        }
        order.attach(page, "layered-dialogs", w, cx)
    }
}

fn setup(app: &mut TestAppContext) -> (Entity<Layers>, &mut VisualTestContext) {
    app.update(gpui_kit::init);
    let mut tree = SemanticView::new("overlay".into());
    let nodes = [
        json!({"id":"opener","kind":"Box","props":{"anchorId":"origin","layout":{"tabIndex":0}}}),
        json!({"id":"positive","kind":"Box","props":{"layout":{"absolute":true,"layer":4}}}),
        json!({"id":"negative","kind":"Box","props":{"layout":{"absolute":true,"layer":-4}}}),
        json!({"id":"high","kind":"Box","props":{"layout":{"dialog":true,"modal":true}}}),
        json!({"id":"low","kind":"Box","props":{"layout":{"dialog":true,"modal":true}}}),
        json!({"id":"one","kind":"Box","props":{"layout":{"tabIndex":0}},"events":["keydown"]}),
        json!({"id":"two","kind":"Box","props":{"layout":{"tabIndex":1}},"events":["keydown"]}),
        json!({"id":"three","kind":"Box","props":{"layout":{"tabIndex":0}},"events":["keydown"]}),
        json!({"id":"popup","kind":"Popover","props":{"anchor":"origin","open":true},"events":["close"]}),
        json!({"id":"choice","kind":"Select","props":{"value":"a","options":[{"label":"A","value":"a"}],
            "layout":{"tabIndex":0}},"events":["change"]}),
    ];
    let ops = nodes
        .iter()
        .enumerate()
        .map(|(i, node)| json!({"op":"insert","parentId":"~","index":i,"node":node}))
        .collect::<Vec<_>>();
    let batch = json!({"kind":"host-ui.v2.update","instanceId":"overlay","sequence":1,"ops":ops});
    tree.apply(&serde_json::to_vec(&batch).unwrap(), Instant::now(), 0)
        .unwrap();
    let (view, ui) = app.add_window_view(|_, _| Layers {
        tree,
        front: false,
        back: false,
        reversed: false,
        menu: false,
        native: false,
        buttons: HashMap::new(),
        log: Default::default(),
    });
    ui.update(|w, cx| {
        w.activate_window();
        w.render_frame(cx);
    });
    ui.run_until_parked();
    ui.update(|w, cx| {
        view.read(cx).buttons["opener"]
            .upgrade()
            .unwrap()
            .focus(w, cx)
    });
    (view, ui)
}

fn display(view: &Entity<Layers>, ui: &mut VisualTestContext, change: impl FnOnce(&mut Layers)) {
    ui.update(|w, cx| {
        view.update(cx, |s, cx| {
            change(s);
            cx.notify();
        });
        w.render_frame(cx);
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    ui.run_until_parked();
}

#[track_caller]
fn focused(view: &Entity<Layers>, ui: &mut VisualTestContext, name: &str) -> WeakFocusHandle {
    ui.update(|w, cx| {
        let handle = view.read(cx).buttons[name].clone();
        assert_eq!(
            w.focused(cx).map(|f| f.downgrade()),
            Some(handle.clone()),
            "expected {name}"
        );
        handle
    })
}

#[test]
fn front_modal_owns_tab_order_and_closing_reveals_the_next_layer() {
    let mut app = TestAppContext::single();
    let (view, ui) = setup(&mut app);
    for _ in 0..10 {
        display(&view, ui, |s| {
            s.front = true;
            s.back = true;
        });
        let high = focused(&view, ui, "two");
        ui.simulate_keystrokes("tab");
        focused(&view, ui, "one");
        ui.simulate_keystrokes("shift-tab");
        focused(&view, ui, "two");
        display(&view, ui, |s| s.front = false);
        let low = focused(&view, ui, "three");
        assert!(high.upgrade().is_none());
        display(&view, ui, |s| s.back = false);
        focused(&view, ui, "opener");
        assert!(low.upgrade().is_none());
    }
}

#[test]
fn moving_or_removing_a_covered_dialog_preserves_the_return_path() {
    let mut app = TestAppContext::single();
    let (view, ui) = setup(&mut app);
    display(&view, ui, |s| s.back = true);
    let low = focused(&view, ui, "three");
    display(&view, ui, |s| s.front = true);
    let high = focused(&view, ui, "two");

    // Neither dialog unmounts. A change in stacking alone changes who
    // should receive keyboard input, without recreating either handle.
    display(&view, ui, |s| s.reversed = true);
    assert_eq!(focused(&view, ui, "three"), low);
    display(&view, ui, |s| s.reversed = false);
    assert_eq!(focused(&view, ui, "two"), high);
    display(&view, ui, |s| s.back = false);
    assert!(low.upgrade().is_none());
    focused(&view, ui, "two");
    display(&view, ui, |s| s.front = false);
    assert!(high.upgrade().is_none());
    focused(&view, ui, "opener");
}

#[test]
fn opening_a_lower_layer_does_not_steal_focus_or_escape() {
    let mut app = TestAppContext::single();
    let (view, ui) = setup(&mut app);
    display(&view, ui, |s| s.front = true);
    focused(&view, ui, "two");
    display(&view, ui, |s| s.menu = true);
    ui.simulate_keystrokes("escape");
    ui.read(|cx| assert_eq!(view.read(cx).log.take(), ["two.keydown"]));
    display(&view, ui, |s| s.back = true);
    focused(&view, ui, "two");
    display(&view, ui, |s| {
        s.front = false;
        s.menu = false;
    });
    focused(&view, ui, "three");
    display(&view, ui, |s| s.back = false);
    focused(&view, ui, "opener");
}

#[test]
fn native_picker_handles_escape_before_the_containing_popover() {
    let mut app = TestAppContext::single();
    let (view, ui) = setup(&mut app);
    display(&view, ui, |s| {
        s.menu = true;
        s.native = true;
    });
    ui.simulate_keystrokes("tab");
    focused(&view, ui, "choice");
    ui.simulate_keystrokes("space");
    display(&view, ui, |_| {});
    assert!(ui.debug_bounds("choice:menu-option-0").is_some());
    ui.simulate_keystrokes("escape");
    display(&view, ui, |_| {});
    ui.read(|cx| assert!(view.read(cx).log.borrow().is_empty()));
    assert!(ui.debug_bounds("choice:menu-option-0").is_none());
    focused(&view, ui, "choice");
    ui.simulate_keystrokes("escape");
    ui.read(|cx| assert_eq!(view.read(cx).log.take(), ["popup.dismiss"]));
    focused(&view, ui, "opener");
}
