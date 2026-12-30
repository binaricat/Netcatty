use super::*;
use std::cell::{Cell, RefCell};

/// KnownHostsManager keeps the first insertion slot and the most recently
/// discovered key for each exact hostname. Filtering happens after deduplication.
pub(super) fn visible<'a>(all: &'a [KnownHostItem], query: &str) -> Vec<&'a KnownHostItem> {
    let mut slots = HashMap::new();
    let mut rows: Vec<&KnownHostItem> = Vec::new();
    for key in all {
        let index = *slots.entry(key.hostname.as_str()).or_insert(rows.len());
        if index == rows.len() {
            rows.push(key);
        } else if key.discovered_at > rows[index].discovered_at {
            rows[index] = key;
        }
    }
    rows.retain(|h| ssh_host_matches(h, query));
    rows
}

#[derive(Clone)]
struct Drag {
    id: String,
    label: String,
    after: Rc<Cell<bool>>,
    preview: Rc<RefCell<Option<(String, bool, Point<Pixels>)>>>,
}
struct Label {
    name: String,
    ui: UiTokens,
    _escape: Subscription,
}
impl Render for Label {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.))
            .py(px(5.))
            .rounded_md()
            .bg(self.ui.background)
            .border_1()
            .border_color(self.ui.border)
            .text_sm()
            .text_color(self.ui.foreground)
            .child(self.name.clone())
    }
}

pub(super) fn attach<V: 'static>(
    row: Stateful<Div>,
    key: &SshRowSnapshot,
    grid: bool,
    ui: UiTokens,
    weak: &WeakEntity<V>,
    action: &(impl Fn(&mut V, KnownHostsAction, &mut Window, &mut Context<V>) + Clone + 'static),
) -> Stateful<Div> {
    let target = key.id.clone();
    let hover = target.clone();
    let mark = target.clone();
    let key_id = target.clone();
    let weak = weak.clone();
    let action = action.clone();
    let send = move |drag: &Drag, w: &mut Window, cx: &mut App| {
        if let Some(view) = weak.upgrade() {
            let event = KnownHostsAction::ReorderSsh {
                source: drag.id.clone(),
                target: target.clone(),
                after: drag.after.get(),
            };
            view.update(cx, |v, cx| action(v, event, w, cx));
        }
    };
    let preview = send.clone();
    row.on_drag(
        Drag {
            id: key.id.clone(),
            label: key.hostname.clone(),
            after: Default::default(),
            preview: Default::default(),
        },
        move |drag, _, w, cx| {
            let owner = w.window_handle();
            cx.new(|cx| Label {
                name: drag.label.clone(),
                ui,
                _escape: cx.intercept_keystrokes(move |event, w, cx| {
                    if w.window_handle() == owner
                        && event.keystroke.key == "escape"
                        && cx.stop_active_drag(w)
                    {
                        w.prevent_default();
                        cx.stop_propagation();
                    }
                }),
            })
        },
    )
    .on_drag_move::<Drag>(move |event, w, cx| {
        let point = event.event.position;
        if !event.bounds.contains(&point) {
            return;
        }
        let drag = event.drag(cx).clone();
        if drag.id == hover {
            return;
        }
        let center = event.bounds.center();
        if !grid {
            drag.after.set(point.y >= center.y);
            return;
        }
        // The grid commits during hover. Ignore jitter caused by the reflow itself.
        let after = point.x >= center.x;
        if drag
            .preview
            .borrow()
            .as_ref()
            .is_some_and(|(last, side, pos)| {
                (*last == hover && *side == after)
                    || (*last != hover && (point - *pos).magnitude() < 3.)
            })
        {
            return;
        }
        drag.after.set(after);
        drag.preview.replace(Some((hover.clone(), after, point)));
        preview(&drag, w, cx);
    })
    .drag_over::<Drag>(move |style, drag, _, _| {
        if grid || drag.id == mark {
            return style;
        }
        if drag.after.get() {
            style.border_b_2()
        } else {
            style.border_t_2()
        }
        .border_color(ui.primary)
    })
    .on_drop(move |drag: &Drag, w, cx| {
        cx.stop_propagation();
        if drag.id != key_id && !(grid && drag.preview.borrow().is_some()) {
            send(drag, w, cx);
        }
    })
}
