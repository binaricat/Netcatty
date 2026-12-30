use super::*;

#[derive(Clone)]
struct RuleDrag {
    after: std::rc::Rc<std::cell::Cell<bool>>,
    preview: std::rc::Rc<std::cell::RefCell<Option<(String, bool, Point<Pixels>)>>>,
    id: String,
    label: String,
    ui: UiTokens,
}
// Tie Escape to the drag view rather than the row. Virtualization can
// remove the original row, and the focused element can be outside the list.
struct DragLabel {
    _escape: Subscription,
    label: String,
    ui: UiTokens,
}

impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.))
            .py(px(5.))
            .rounded(px(RADIUS_SM))
            .bg(self.ui.background)
            .text_color(self.ui.foreground)
            .text_sm()
            .child(self.label.clone())
    }
}
pub(super) fn row<V: 'static>(
    id: &str,
    label: &str,
    generation: u64,
    ui: &UiTokens,
    reorder: bool,
    grid: bool,
    prepare: impl Fn(Size<Pixels>) + 'static,
    weak: &WeakEntity<V>,
    action: impl Fn(&mut V, PortForwardAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> Stateful<Div> {
    let context_id = id.to_string();
    let context_view = weak.clone();
    let context_action = action.clone();
    let target_id = id.to_string();
    let drag_id = id.to_string();
    let move_id = id.to_string();
    let move_view = weak.clone();
    let move_action = action.clone();
    let color = ui.primary;
    let hovered = id.to_owned();
    let drag_label = label.to_string();
    let weak = weak.clone();
    // Retire both the button and its parent click when a listener is replaced mid-press.
    div()
        .id(SharedString::from(format!("pf-row-{id}-{generation}")))
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            cx.stop_propagation();
            if let Some(view) = context_view.upgrade() {
                view.update(cx, |v, cx| {
                    context_action(
                        v,
                        PortForwardAction::OpenRuleMenu(context_id.clone(), event.position),
                        window,
                        cx,
                    );
                });
            }
        })
        .when(reorder, |row| {
            row.on_drag(
                RuleDrag {
                    after: Default::default(),
                    preview: Default::default(),
                    id: drag_id,
                    label: drag_label,
                    ui: *ui,
                },
                |d, _, window, cx| {
                    let owner = window.window_handle();
                    cx.new(|cx| DragLabel {
                        _escape: cx.intercept_keystrokes(move |event, window, cx| {
                            if window.window_handle() == owner
                                && event.keystroke.key == "escape"
                                && cx.stop_active_drag(window)
                            {
                                window.prevent_default();
                                cx.stop_propagation();
                            }
                        }),
                        label: d.label.clone(),
                        ui: d.ui,
                    })
                },
            )
            .on_drag_move::<RuleDrag>(move |event, w, cx| {
                let point = event.event.position;
                if !event.bounds.contains(&point) {
                    return;
                }
                let d = event.drag(cx);
                let center = event.bounds.center();
                if !grid {
                    d.after.set(point.y >= center.y);
                    return;
                }
                let after = point.x >= center.x;
                if d.id == move_id || d.preview.borrow().as_ref().is_some_and(|(id, side, last)| {
                    // A reflow may put a different card under a stationary pointer.
                    (*side == after && *id == move_id)
                        || (*id != move_id && (point - *last).magnitude() < 3.0)
                }) {
                    return;
                }
                if !cx.reduce_motion() {
                    prepare(event.bounds.size);
                }
                d.preview.replace(Some((move_id.clone(), after, point)));
                let reorder = PortForwardAction::MoveRule {
                    source: d.id.clone(),
                    target: move_id.clone(),
                    after,
                };
                if let Some(view) = move_view.upgrade() {
                    view.update(cx, |v, cx| move_action(v, reorder, w, cx));
                }
            })
            .drag_over::<RuleDrag>(move |el, drag, _, _| {
                if grid || drag.id == hovered {
                    return el;
                }
                if drag.after.get() {
                    el.border_b_2()
                } else {
                    el.border_t_2()
                }.border_color(color)
            })
            .on_drop(move |d: &RuleDrag, w, cx| {
                cx.stop_propagation();
                // As in useVaultItemReorder, preview is already committed.
                if d.id == target_id || (grid && d.preview.borrow().is_some()) {
                    return;
                }
                if let Some(view) = weak.upgrade() {
                    let action = action.clone();
                    view.update(cx, |v, cx| {
                        action(v, PortForwardAction::MoveRule {
                            source: d.id.clone(),
                            target: target_id.clone(),
                            after: d.after.get(),
                        }, w, cx);
                    });
                }
            })
        })
}
pub(super) fn menu<V: 'static>(
    view: bool,
    state: &PortForwardingState,
    ui: &UiTokens,
    action: impl Fn(&mut V, PortForwardAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> NcPopover {
    let m = crate::chrome::i18n::Messages::current(cx);
    let options = if view {
        vec![
            (
                "pf.view.grid",
                !state.list_mode,
                PortForwardAction::SelectView(false),
            ),
            (
                "pf.view.list",
                state.list_mode,
                PortForwardAction::SelectView(true),
            ),
        ]
    } else {
        use PortForwardSortMode::*;
        [
            (Manual, "sort.manual"),
            (Az, "sort.az"),
            (Za, "sort.za"),
            (Newest, "sort.newest"),
            (Oldest, "sort.oldest"),
        ]
        .into_iter()
        .map(|(s, k)| (k, s == state.sort_mode, PortForwardAction::SelectSort(s)))
        .collect()
    };
    let rows = options
        .into_iter()
        .map(|(key, selected, pick)| {
            let cb = action.clone();
            NcButton::new(SharedString::from(format!("pf-choice-{key}")), ui)
                .variant(NcButtonVariant::Ghost)
                .full_width()
                .active(selected)
                .label(m.text(key))
                .when(selected, |b| b.trailing_icon(IconName::Check))
                .on_click(cx.listener(move |v, _, w, cx| cb(v, pick.clone(), w, cx)))
                .into_any_element()
        })
        .collect::<Vec<_>>();
    NcPopover::new("pf-list-menu", ui)
        .width(if view { 128. } else { 180. })
        .children(rows)
}

pub(super) fn rule_menu<V: 'static>(
    id: &str,
    position: Point<Pixels>,
    state: &PortForwardingState,
    ui: &UiTokens,
    action: impl Fn(&mut V, PortForwardAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    use PortForwardAction::*;
    let m = crate::chrome::i18n::Messages::current(cx);
    let mut entries = Vec::new();
    let item = |key: &'static str, label: &'static str, icon, command: PortForwardAction| {
        let action = action.clone();
        NcContextMenuEntry::item(key, m.text(label))
            .with_icon(icon)
            .on_click(cx.listener(move |v, _, w, cx| {
                if matches!(command, EditFromMenu(_)) {
                    UiInputRegistry::remove_prefix(
                        w.window_handle().window_id(),
                        PF_FORM_PREFIX,
                        cx,
                    );
                }
                action(v, command.clone(), w, cx);
            }))
    };
    entries.push(item(
        "pf-ctx-edit",
        "action.edit",
        IconName::Pencil,
        EditFromMenu(id.into()),
    ));
    entries.push(item(
        "pf-ctx-duplicate",
        "action.duplicate",
        IconName::Copy,
        Duplicate(id.into()),
    ));
    let stop = state.stoppable(id);
    let generation = state.live.get(id).map(|r| r.generation);
    entries.push(NcContextMenuEntry::Separator);
    entries.push(
        item(
            "pf-ctx-toggle",
            if stop { "action.stop" } else { "action.start" },
            if stop {
                IconName::Square
            } else {
                IconName::Play
            },
            ToggleFromMenu(id.into(), generation, stop),
        )
        .disabled(state.pending(id)),
    );
    entries.push(NcContextMenuEntry::Separator);
    entries.push(
        item(
            "pf-aside-delete",
            "action.delete",
            IconName::Trash,
            RequestDelete(id.into()),
        )
        .destructive(),
    );
    let weak = cx.entity().downgrade();
    deferred(
        anchored()
            .position(position)
            .snap_to_window_with_margin(px(10.))
            .child(
                NcContextMenu::new("pf-rule-menu", entries, ui)
                    .min_w(130.)
                    .on_close(move |window, cx| {
                        if let Some(view) = weak.upgrade() {
                            view.update(cx, |v, cx| action(v, ClosePopovers, window, cx));
                        }
                    }),
            ),
    )
    .with_priority(netcatty_ui::overlay::Z_CONTEXT_MENU)
}
