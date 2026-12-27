//! Per-frame input routing for source elements. Only a focus handle in this
//! surface may receive a key, even while another view is mounted off screen.
use super::*;
use std::cell::{Cell, OnceCell};

#[cfg(test)]
mod dialog_tests;
mod dialogs;
#[cfg(test)]
mod disabled_tests;
#[cfg(test)]
mod label_tests;
mod labels;
#[cfg(test)]
mod layer_tests;
use dialogs::{Dialog, Scope};

#[cfg(test)]
mod tests;

// GPUI does not send mouseleave when a hovered element disappears. A view can
// remain alive in its worker while offscreen, so close the interaction on the
// host side before discarding the frame. Keep only hovered and focused targets.
struct Contact {
    send: SendEvent,
    enter: bool,
    exit: bool,
}
impl Contact {
    fn hover(&self, over: bool, cx: &mut App) {
        if if over { self.enter } else { self.exit } {
            (self.send)(
                json!({"type": if over { "mouseenter" } else { "mouseleave" }}),
                cx,
            );
        }
    }
}

struct Contacts {
    active: bool,
    hovered: HashMap<SharedString, Contact>,
    focused: Option<(FocusHandle, Contact)>,
    _listeners: [Subscription; 2],
}

impl Contacts {
    fn new(w: &mut Window, cx: &mut Context<Self>) -> Self {
        let activation =
            cx.observe_window_activation(w, |s, w, cx| s.activate(w.is_window_active(), cx));
        let release = w.observe_release(&cx.entity(), cx, |s, _, cx| s.activate(false, cx));
        Self {
            active: w.is_window_active(),
            hovered: HashMap::new(),
            focused: None,
            _listeners: [activation, release],
        }
    }
    fn activate(&mut self, active: bool, cx: &mut App) {
        if active == self.active {
            return;
        }
        self.active = active;
        for contact in self.hovered.values() {
            contact.hover(active, cx);
        }
        if !active {
            self.focus(None, false, cx);
        }
    }
    fn focus(&mut self, next: Option<(FocusHandle, Contact)>, visible: bool, cx: &mut App) {
        if self.focused.as_ref().map(|v| &v.0) == next.as_ref().map(|v| &v.0) {
            self.focused = next;
            return;
        }
        if let Some((_, previous)) = self.focused.take() {
            if previous.exit {
                (previous.send)(json!({"type":"focusout"}), cx);
            }
        }
        if let Some((_, contact)) = &next {
            if contact.enter {
                (contact.send)(json!({"type":"focusin","focusVisible":visible}), cx);
            }
        }
        self.focused = next;
    }
}

pub(super) enum FieldAction<'a> {
    IsComposing,
    SelectionFocus(Option<FocusHandle>),
    Key(&'a Keystroke, &'a mut Value),
    ClearSearch {
        window: &'a mut Window,
        before: &'a dyn Fn(&str, &mut App),
    },
}

type FieldHandler = Box<dyn Fn(FieldAction<'_>, &mut App) -> bool>;

struct Disabled {
    id: std::sync::Arc<str>,
    at: usize,
    index: i64,
    scope: Scope,
}

struct Stop {
    id: Option<std::sync::Arc<str>>,
    request: Option<u64>,
    scope: Scope,
    autofocus: bool,
    focus: FocusHandle,
    anchor: Option<String>,
    index: i64,
    down: bool,
    up: bool,
    enter_click: bool,
    send: Option<SendEvent>,
    field: Option<FieldHandler>,
}

// Sibling paint order is independent of keyboard traversal. Keep the
// ancestry only for overlays, never for every focusable control.
type PaintPath = Vec<(i64, usize)>;

struct Popup {
    anchor: String,
    dismiss: SendEvent,
    modal: Option<usize>,
    path: PaintPath,
}

#[derive(Default)]
pub(super) struct Order {
    pub(super) reveal: reveal::Request,
    click: Rc<Cell<Option<labels::Click>>>,
    acknowledged: u64,
    scope: RefCell<Scope>,
    dialogs: RefCell<Vec<Dialog>>,
    stops: RefCell<Vec<Stop>>,
    disabled: RefCell<Vec<Disabled>>,
    contacts: Rc<OnceCell<WeakEntity<Contacts>>>,
    hover_keys: RefCell<HashSet<SharedString>>,
    focused: RefCell<Option<(FocusHandle, Contact)>>,
    popups: RefCell<Vec<Popup>>,
    path: RefCell<PaintPath>,
    ordinal: Cell<usize>,
}

struct Frame {
    reveal: reveal::Pending,
    click: Rc<Cell<Option<labels::Click>>>,
    modal: Option<usize>,
    dialogs: Vec<Dialog>,
    selection_pair: Option<(usize, usize)>,
    stops: Vec<Stop>,
    popup: Option<(String, SendEvent)>,
}

fn key_name(key: &str) -> &str {
    match key {
        "tab" => "Tab",
        "escape" => "Escape",
        "space" => " ",
        "left" => "ArrowLeft",
        "right" => "ArrowRight",
        "up" => "ArrowUp",
        "down" => "ArrowDown",
        "enter" | "return" => "Enter",
        "backspace" => "Backspace",
        "delete" => "Delete",
        "home" => "Home",
        "end" => "End",
        "pageup" => "PageUp",
        "pagedown" => "PageDown",
        other => other,
    }
}

impl Order {
    pub(super) fn acknowledge(&mut self, id: u64) {
        self.acknowledged = id;
    }

    // A shortcut may open a dialog before the user has clicked a control.
    // Its return target is the page itself, never an unrelated toolbar button.
    pub(super) fn set_root(&self, focus: FocusHandle) {
        self.stops.borrow_mut().push(Stop {
            id: None,
            scope: Scope::default(),
            autofocus: false,
            request: None,
            focus,
            anchor: None,
            index: -1,
            down: false,
            up: false,
            enter_click: false,
            send: None,
            field: None,
        });
    }

    pub(super) fn popup(&self, anchor: &str, dismiss: SendEvent) {
        self.popups.borrow_mut().push(Popup {
            anchor: anchor.to_owned(),
            dismiss,
            modal: self.scope.borrow().modal,
            path: self.path.borrow().clone(),
        });
    }

    pub(super) fn field(
        &self,
        node: &Node,
        key: &SharedString,
        handle: FocusHandle,
        field: impl Fn(FieldAction<'_>, &mut App) -> bool + 'static,
        send: SendEvent,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.push(node, key, handle, Some(Box::new(field)), send, window, cx);
    }

    // Called immediately after binding this control, before its children.
    pub(super) fn rounded_focus(&self, el: Div, node: &Node, shape: pointer::Rounded) -> Div {
        let stops = self.stops.borrow();
        let Some(stop) = stops.last().filter(|s| s.id.as_ref() == Some(&node.id)) else {
            return el;
        };
        let focus = stop.focus.clone();
        el.on_mouse_down(MouseButton::Left, move |e, w, cx| {
            // The framework's rectangular focus listener would otherwise
            // select the top button even where only its neighbour is visible.
            w.prevent_default();
            if shape.hit(e.position) {
                w.focus(&focus, cx);
            }
        })
    }

    pub(super) fn bind(
        &self,
        mut el: Div,
        node: &Node,
        key: &SharedString,
        send: impl Fn() -> SendEvent,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        if node.kind != "Button"
            && node.kind != "Card"
            && listens(node, "click")
            && node.props["disabled"] != true
        {
            let notify = send();
            el.interactivity().element_id = Some(key.clone().into());
            let receipt = matches!(
                node.kind.as_str(),
                "Text" | "Stack" | "Grid" | "ScrollArea" | "Image" | "Divider"
            )
            .then(|| self.click.clone());
            // GPUI synthesizes a click on Enter/Space release. A custom
            // region that handles keys already decides how to activate.
            // Do not send a second action if the worker hasn't repainted
            // between keydown and keyup. Keep native controls unchanged.
            let custom_keys =
                receipt.is_some() && (listens(node, "keydown") || listens(node, "keyup"));
            el.interactivity().on_click(move |event, w, cx| {
                if custom_keys && matches!(event, ClickEvent::Keyboard(_)) {
                    return;
                }
                cx.stop_propagation();
                if let Some(id) = notify(json!({"type":"click"}), cx) {
                    if let Some(receipt) = &receipt {
                        receipt.set(Some(labels::Click::new(id, w, cx)));
                    }
                }
            });
        }
        let enter = listens(node, "mouseenter");
        let leave = listens(node, "mouseleave");
        if enter || leave {
            let notify = send();
            let contacts = self.contacts.clone();
            let key = key.clone();
            self.hover_keys.borrow_mut().insert(key.clone());
            let inset = pointer::hit_slop(node);
            let mut expanded = (inset.x > px(0.) || inset.y > px(0.)).then(|| {
                div()
                    .absolute()
                    .left(-inset.x)
                    .right(-inset.x)
                    .top(-inset.y)
                    .bottom(-inset.y)
            });
            let surface = expanded.as_mut().unwrap_or(&mut el);
            surface.interactivity().element_id = Some(key.clone().into());
            surface
                .interactivity()
                .hover_listener_mode(HoverListenerMode::InputModalityIndependent);
            surface.interactivity().on_hover(move |over, _, cx| {
                let Some(state) = contacts.get().and_then(WeakEntity::upgrade) else {
                    return;
                };
                state.update(cx, |s, cx| {
                    if *over {
                        let contact = Contact {
                            send: notify.clone(),
                            enter,
                            exit: leave,
                        };
                        if s.active && !s.hovered.contains_key(&key) {
                            contact.hover(true, cx);
                        }
                        s.hovered.insert(key.clone(), contact);
                    } else if let Some(contact) = s.hovered.remove(&key) {
                        if s.active {
                            contact.hover(false, cx);
                        }
                    }
                });
            });
            if let Some(expanded) = expanded {
                el = el.child(expanded);
            }
        }
        let Some(index) = node.props["layout"]["tabIndex"].as_i64() else {
            return el;
        };
        if node.props["disabled"] == true {
            self.disabled.borrow_mut().push(Disabled {
                id: node.id.clone(),
                at: self.stops.borrow().len(),
                index,
                scope: self.scope.borrow().clone(),
            });
            return el;
        }
        if matches!(node.kind.as_str(), "Input" | "Textarea") {
            return el;
        }
        let stored =
            window.use_keyed_state(SharedString::from(format!("{key}:focus")), cx, |_, cx| {
                cx.focus_handle()
            });
        let focus = stored.read(cx).clone();
        el.interactivity().element_id = Some(key.clone().into());
        el = el.track_focus(&focus);
        if node.kind == "Select" {
            el = controls::bind_select(el, key, window, cx);
        }
        self.push(node, key, focus, None, send(), window, cx);
        el
    }

    fn push(
        &self,
        node: &Node,
        key: &SharedString,
        focus: FocusHandle,
        field: Option<FieldHandler>,
        send: SendEvent,
        window: &mut Window,
        cx: &mut App,
    ) {
        let layout = &node.props["layout"];
        let Some(index) = layout["tabIndex"].as_i64() else {
            return;
        };
        self.reveal.observe(node, &focus, window);
        let down = listens(node, "keydown");
        let up = listens(node, "keyup");
        let enter_click = node.kind == "Button"
            && node.props["variant"] == "plain"
            && node.props["loading"] != true
            && listens(node, "click");
        let enter = listens(node, "focusin");
        let exit = listens(node, "focusout");
        // The SDK bubbles the target's event up the React tree. A native
        // focus-within listener on each ancestor would deliver it twice.
        if (enter || exit) && focus.is_focused(window) {
            self.focused.replace(Some((
                focus.clone(),
                Contact {
                    send: send.clone(),
                    enter,
                    exit,
                },
            )));
        }
        let autofocus = layout["autoFocus"] == true;
        if autofocus && self.scope.borrow().dialog.is_none() {
            window.use_keyed_state(
                SharedString::from(format!("{key}:initial-focus")),
                cx,
                |w, _| {
                    let weak = focus.downgrade();
                    w.on_next_frame(move |w, cx| {
                        if w.is_window_active() {
                            if let Some(f) = weak.upgrade() {
                                w.focus(&f, cx);
                            }
                        }
                    });
                    false
                },
            );
        }
        self.stops.borrow_mut().push(Stop {
            id: Some(node.id.clone()),
            scope: self.scope.borrow().clone(),
            autofocus,
            request: match node.kind.as_str() {
                "Input" | "Textarea" | "Select" | "Checkbox" => layout["focusRequest"].as_u64(),
                _ => None,
            },
            anchor: node.props["anchorId"].as_str().map(str::to_owned),
            focus,
            index,
            down,
            up,
            enter_click,
            send: (down || up || enter_click).then_some(send),
            field,
        });
    }

    pub(super) fn attach(
        self,
        el: Stateful<Div>,
        scope: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        let stops = self.stops.into_inner();
        let live = self.hover_keys.into_inner();
        let focused = self.focused.into_inner();
        if focused.is_some() || !live.is_empty() {
            let state = window.use_keyed_state(
                SharedString::from(format!("plugin-contacts:{scope}")),
                cx,
                Contacts::new,
            );
            let weak = state.downgrade();
            self.contacts.set(weak.clone()).ok();
            window.defer(cx, move |w, cx| {
                let Some(state) = weak.upgrade() else {
                    return;
                };
                state.update(cx, |s, cx| {
                    s.hovered.retain(|key, contact| {
                        if live.contains(key) {
                            return true;
                        }
                        if s.active {
                            contact.hover(false, cx);
                        }
                        false
                    });
                    let next = focused.filter(|(f, _)| s.active && f.is_focused(w));
                    s.focus(next, w.last_input_was_keyboard(), cx);
                });
            });
        }
        if stops.is_empty() && self.popups.borrow().is_empty() {
            return el;
        }
        let dialogs = self.dialogs.into_inner();
        let modal = dialogs
            .iter()
            .enumerate()
            .filter(|(i, dialog)| dialog.modal == Some(*i))
            .max_by(|(_, a), (_, b)| a.path.cmp(&b.path))
            .map(|(i, _)| i);
        let popup = self
            .popups
            .into_inner()
            .into_iter()
            .filter(|popup| popup.modal == modal)
            .max_by(|a, b| a.path.cmp(&b.path))
            .map(|popup| (popup.anchor, popup.dismiss));
        let mut frame = Frame {
            reveal: self.reveal.pending,
            click: self.click,
            modal,
            dialogs,
            selection_pair: None,
            stops,
            popup,
        };
        // Editor actions and global Tab bindings run before GPUI's ordinary
        // key listeners. Route those keys before bindings without swallowing
        // normal text editing. A subscription must never keep a frame alive.
        let id = SharedString::from(format!("plugin-keys:{scope}"));
        let bindings = window.use_keyed_state(id, cx, |w, cx| {
            let target = w.window_handle();
            let frame = Rc::new(RefCell::new(std::rc::Weak::<Frame>::new()));
            let latest = frame.clone();
            let subscription = cx.intercept_keystrokes(move |e, w, cx| {
                if w.window_handle() != target || !early_key(&e.keystroke) {
                    return;
                }
                if let Some(keys) = latest.borrow().upgrade() {
                    route(&keys, &e.keystroke, true, false, w, cx);
                }
            });
            (frame, subscription)
        });
        let previous = bindings.read(cx).0.borrow().upgrade();
        let resume = previous
            .as_deref()
            .and_then(|old| frame.resume_page_focus(old, self.disabled.into_inner(), window));
        // Sort the page's return position together with enabled controls.
        // The page itself can never be a Tab destination.
        frame
            .stops
            .sort_by_key(|s| if s.index > 0 { s.index } else { i64::MAX });
        if let Some(root) = &resume {
            if let Some(stop) = frame.stops.iter_mut().find(|s| &s.focus == root) {
                stop.index = -1;
            }
        }
        if let Some(previous) = previous {
            frame.reconcile_label(&previous, self.acknowledged, window, cx);
            frame.reconcile_dialogs(&previous, resume.as_ref(), window, cx);
            frame.reconcile_selection(&previous, window, cx);
        }
        let stops = Rc::new(frame);
        bindings.read(cx).0.replace(Rc::downgrade(&stops));
        let keys = stops.clone();
        let fallback = stops.clone();
        el.capture_key_down(move |event, w, cx| {
            if !early_key(&event.keystroke) {
                route(&keys, &event.keystroke, true, event.is_held, w, cx);
            }
        })
        .on_key_down(move |event, w, cx| {
            // A native child such as an open select owns Escape first. Only
            // bubble an unhandled Escape from a non-focusable menu region.
            if event.keystroke.key == "escape"
                && w.is_window_active()
                && !w.default_prevented()
                && !fallback.stops.iter().any(|s| s.focus.is_focused(w))
            {
                dismiss_popup(&fallback, w, cx);
            }
        })
        .capture_key_up(move |event, w, cx| route(&stops, &event.keystroke, false, false, w, cx))
    }
}

fn early_key(k: &Keystroke) -> bool {
    let m = k.modifiers;
    matches!(
        k.key.as_str(),
        "tab" | "enter" | "return" | "escape" | "up" | "down" | "left" | "right"
    ) || (k.key == "space" && m.control && !m.shift && !m.platform && !m.alt)
        || (k.key == "f" && m.shift && (m.alt || m.control || m.platform))
}

fn dismiss_popup(frame: &Frame, w: &mut Window, cx: &mut App) -> bool {
    let Some((anchor, dismiss)) = &frame.popup else {
        return false;
    };
    if dismiss(json!({"type":"dismiss"}), cx).is_none() {
        return false;
    }
    w.refresh();
    if let Some(trigger) = frame
        .stops
        .iter()
        .find(|s| s.anchor.as_ref() == Some(anchor) && s.scope.modal == frame.modal)
    {
        w.focus(&trigger.focus, cx);
    }
    w.prevent_default();
    cx.stop_propagation();
    true
}

fn key_event(k: &Keystroke, down: bool, repeat: bool) -> Value {
    let m = &k.modifiers;
    json!({"type":if down {"keydown"} else {"keyup"},"key":key_name(&k.key),"repeat":repeat,
        "shiftKey":m.shift,"altKey":m.alt,"ctrlKey":m.control,"metaKey":m.platform})
}

fn route(frame: &Frame, k: &Keystroke, down: bool, repeat: bool, w: &mut Window, cx: &mut App) {
    if !w.is_window_active() {
        return;
    }
    let stops = &frame.stops;
    let Some(i) = stops.iter().position(|s| s.focus.is_focused(w)) else {
        return;
    };
    let current = &stops[i];
    if current
        .field
        .as_ref()
        .is_some_and(|handle| handle(FieldAction::IsComposing, cx))
    {
        // While the IME owns a marked range, only its text callbacks may
        // commit or cancel it. GPUI's ordinary bindings would unmark on
        // Escape, replace the candidate with a newline, or move focus.
        if down && matches!(k.key.as_str(), "escape" | "enter" | "return" | "tab") {
            w.prevent_default();
            cx.stop_propagation();
        }
        return;
    }
    if down && k.key == "escape" {
        // GPUI calls every interceptor, even after one stops propagation.
        // The capture may already have been released by its own interceptor.
        if w.captured_hitbox().is_some() || w.default_prevented() || dismiss_popup(frame, w, cx) {
            return;
        }
        // Send the same keydown -> input order as an ordinary search
        // field. Only a clear includes the pre-edit value in keydown.
        let before = |value: &str, cx: &mut App| {
            if let Some(send) = current.send.as_ref().filter(|_| current.down) {
                let mut key = key_event(k, true, repeat);
                key["value"] = json!(value);
                send(key, cx);
            }
        };
        if current.scope.modal == frame.modal
            && current.field.as_ref().is_some_and(|handle| {
                handle(
                    FieldAction::ClearSearch {
                        window: w,
                        before: &before,
                    },
                    cx,
                )
            })
        {
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
    }
    let m = &k.modifiers;
    if current.scope.modal == frame.modal && ((down && current.down) || (!down && current.up)) {
        if let Some(send) = &current.send {
            if key_name(&k.key).chars().count() <= 64 {
                let mut event = key_event(k, down, repeat);
                let retained = current
                    .field
                    .as_ref()
                    .is_some_and(|field| field(FieldAction::Key(k, &mut event), cx));
                if down && retained && w.default_prevented() {
                    return;
                }
                let sent = send(event, cx);
                // The SDK delivers an uncancelled Escape to the page after
                // its local handler. A second root event would close two layers.
                if sent.is_some() && down && (retained || k.key == "escape") {
                    w.prevent_default();
                    cx.stop_propagation();
                }
            }
        }
    }
    // Browser buttons activate on Enter press but Space release. Dispatch
    // after the subscribed keydown, then consume the press so GPUI does
    // not synthesize another click on release. Leave shortcuts untouched.
    if down
        && current.enter_click
        && current.scope.modal == frame.modal
        && matches!(k.key.as_str(), "enter" | "return")
        && !m.modified()
        && !w.default_prevented()
    {
        if let Some(send) = &current.send {
            send(json!({"type":"click"}), cx);
            w.prevent_default();
            cx.stop_propagation();
        }
        return;
    }
    if down && k.key == "tab" && !m.control && !m.alt && !m.platform {
        let modal = frame.modal;
        for step in 1..=stops.len() {
            let at = if m.shift {
                (i + stops.len() - step) % stops.len()
            } else {
                (i + step) % stops.len()
            };
            if stops[at].index >= 0 && (modal.is_none() || stops[at].scope.modal == modal) {
                frame.reveal.replace(Some(stops[at].focus.downgrade()));
                w.focus(&stops[at].focus, cx);
                w.refresh();
                w.prevent_default();
                cx.stop_propagation();
                return;
            }
        }
        if modal.is_some() {
            w.prevent_default();
            cx.stop_propagation();
        }
    }
}

#[cfg(test)]
mod menu_tests {
    use super::*;
    use gpui_kit::test::TestWindowExt;
    use std::{prelude::v1::test, time::Instant};

    struct Menu {
        root: FocusHandle,
        outside: FocusHandle,
        events: Rc<RefCell<Vec<String>>>,
        tree: SemanticView,
        draggable: bool,
    }

    impl Render for Menu {
        fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let order = Order::default();
            let mut root = div().id("surface").size_full().track_focus(&self.root);
            let events = self.events.clone();
            let send = || -> SendEvent {
                let events = events.clone();
                Rc::new(move |event, _| {
                    events.borrow_mut().push(string(&event, "type").to_string());
                    Some(1)
                })
            };
            if self.draggable {
                let node = self.tree.node("item").unwrap();
                let key = SharedString::from("item");
                let el = pointer::Tracking::default().bind(
                    div().size(px(50.)).debug_selector(|| "item".into()),
                    node,
                    &self.tree,
                    &Rc::new(Geometry::default()),
                    &key,
                    send,
                    w,
                    cx,
                );
                root = root.child(order.bind(el, node, &key, send, w, cx));
            }
            order.popup("", send());
            div()
                .size_full()
                .track_focus(&self.outside)
                .child(order.attach(root, "menu", w, cx))
        }
    }

    #[test]
    fn escape_dismisses_only_the_owning_surface_and_cancels_drag_first() {
        let mut app = TestAppContext::single();
        app.update(gpui_kit::init);
        let mut tree = SemanticView::new("menu".into());
        let frame = json!({"kind":"host-ui.v2.update","instanceId":"menu","sequence":1,
            "ops":[{"op":"insert","parentId":"~","index":0,"node":{"id":"item","kind":"Box",
            "props":{"layout":{"tabIndex":0}},
            "events":["pointerdown","pointercancel","pointerup","dblclick","keydown"]}}]});
        tree.apply(&serde_json::to_vec(&frame).unwrap(), Instant::now(), 0)
            .unwrap();
        let events = Rc::new(RefCell::new(Vec::new()));
        let (view, ui) = app.add_window_view(|_, cx| Menu {
            root: cx.focus_handle(),
            outside: cx.focus_handle(),
            events: events.clone(),
            tree,
            draggable: false,
        });
        ui.update(|w, _| w.activate_window());
        ui.run_until_parked();
        let render = |ui: &mut VisualTestContext| {
            ui.update(|w, cx| w.render_frame(cx));
            ui.run_until_parked();
        };
        render(ui);
        for inside in [false, true] {
            ui.update(|w, cx| {
                let menu = view.read(cx);
                let target = if inside { &menu.root } else { &menu.outside }.clone();
                w.focus(&target, cx);
            });
            render(ui);
            ui.simulate_keystrokes("escape");
            assert_eq!(events.borrow().len(), usize::from(inside));
        }
        assert_eq!(events.take(), ["dismiss"]);
        ui.update(|_, cx| {
            view.update(cx, |s, cx| {
                s.draggable = true;
                cx.notify();
            })
        });
        render(ui);
        let position = ui.debug_bounds("item").unwrap().center();
        ui.simulate_event(MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count: 2,
            ..Default::default()
        });
        render(ui);
        ui.update(|w, _| assert!(w.captured_hitbox().is_some()));
        ui.simulate_keystrokes("escape");
        ui.update(|w, _| assert!(w.captured_hitbox().is_none()));
        ui.simulate_event(MouseUpEvent {
            position,
            button: MouseButton::Left,
            click_count: 2,
            ..Default::default()
        });
        assert_eq!(events.take(), ["pointerdown", "pointercancel"]);
        ui.simulate_keystrokes("escape");
        assert_eq!(events.take(), ["dismiss"]);
    }
}
