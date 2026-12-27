use super::*;
use netcatty_ui::controls::NcTooltip;

gpui_kit::actions!(
    netcatty_ai_history,
    [NextControl, PreviousControl, DismissHint]
);
const HISTORY_KEYS: &str = "NetcattyAiScopedHistory";
struct Bindings;
impl Global for Bindings {}

pub(super) fn navigation(el: Stateful<Div>, hints: &Entity<Hints>, cx: &mut App) -> Stateful<Div> {
    if !cx.has_global::<Bindings>() {
        cx.bind_keys([
            KeyBinding::new("escape", DismissHint, Some("NetcattyAiHistoryHint")),
            KeyBinding::new("tab", NextControl, Some(HISTORY_KEYS)),
            KeyBinding::new("shift-tab", PreviousControl, Some(HISTORY_KEYS)),
        ]);
        cx.set_global(Bindings);
    }
    let next = hints.clone();
    let previous = hints.clone();
    el.key_context(HISTORY_KEYS)
        .on_action(move |_: &NextControl, w, cx| {
            w.focus_next(cx);
            let focus = w.focused(cx);
            next.update(cx, |s, cx| s.focus(focus, cx));
        })
        .on_action(move |_: &PreviousControl, w, cx| {
            w.focus_prev(cx);
            let focus = w.focused(cx);
            previous.update(cx, |s, cx| s.focus(focus, cx));
        })
}

pub(super) fn focus_outline(style: StyleRefinement, color: Hsla) -> StyleRefinement {
    style.shadow(vec![
        BoxShadow::new(px(0.), px(0.), color).spread_radius(px(1.))
    ])
}

#[derive(IntoElement)]
pub(super) struct Action {
    pub(super) session: SharedString,
    pub(super) group: SharedString,
    pub(super) name: &'static str,
    pub(super) label: &'static str,
    pub(super) icon: IconName,
    pub(super) index: usize,
    pub(super) callback: Rc<dyn Fn(SharedString, &mut Window, &mut App)>,
    pub(super) tokens: UiTokens,
    pub(super) hints: Entity<Hints>,
}

/// The drawer shares the hover delay between actions, as Radix TooltipProvider does.
#[derive(Default)]
pub(super) struct Hints {
    shown: Option<EntityId>,
    keyboard: Option<FocusHandle>,
    waiting: Option<(EntityId, Task<()>)>,
    cooldown: Option<Task<()>>,
}

impl Hints {
    fn focus(&mut self, target: Option<FocusHandle>, cx: &mut Context<Self>) {
        self.keyboard = target;
        self.waiting = None;
        self.shown = None;
        cx.notify();
    }

    fn show(&mut self, id: EntityId, instant: bool, cx: &mut Context<Self>) {
        self.waiting = None;
        if instant || self.shown.is_some() || self.cooldown.is_some() {
            self.cooldown = None;
            self.shown = Some(id);
            cx.notify();
            return;
        }
        self.waiting = Some((
            id,
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(300))
                    .await;
                let _ = this.update(cx, |s, cx| s.show(id, true, cx));
            }),
        ));
    }

    fn hide(&mut self, id: EntityId, cx: &mut Context<Self>) {
        if self
            .waiting
            .as_ref()
            .is_some_and(|(pending, _)| *pending == id)
        {
            self.waiting = None;
        }
        if self.shown == Some(id) {
            self.shown = None;
            self.cooldown = Some(cx.spawn(async |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(300))
                    .await;
                let _ = this.update(cx, |s, _| s.cooldown = None);
            }));
            cx.notify();
        }
    }
}

struct Trigger {
    focus: FocusHandle,
    rect: Rc<Cell<Bounds<Pixels>>>,
}

impl RenderOnce for Action {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            session,
            group,
            name,
            label,
            icon,
            index,
            callback,
            tokens,
            hints,
        } = self;
        let id = SharedString::from(format!("ai-history-{name}-{session}"));
        let trigger = window.use_keyed_state(id.clone(), cx, |_, cx: &mut Context<Trigger>| {
            let focus = cx.focus_handle().tab_stop(true).tab_index(0);
            let owner = cx.entity_id();
            let release = hints.downgrade();
            cx.on_release(move |_, cx| {
                let _ = release.update(cx, |s, cx| s.hide(owner, cx));
            })
            .detach();
            Trigger {
                focus,
                rect: Rc::default(),
            }
        });
        let state = trigger.read(cx);
        let rect = state.rect.clone();
        let target = rect.get();
        let owner = trigger.entity_id();
        let active = hints.read(cx);
        let open = match &active.keyboard {
            Some(focus) => *focus == state.focus && focus.is_focused(window),
            None => active.shown == Some(owner),
        };
        let hovering = hints.clone();
        let pressing = hints.clone();
        let escape = hints;
        let button = div()
            .id(id)
            .debug_selector(move || format!("ai-history-{name}-{index}"))
            .track_focus(&state.focus)
            .tab_index(0)
            .focus_visible(move |s| focus_outline(s, tokens.ring))
            .role(Role::Button)
            .aria_label(label)
            .size_full()
            .opacity(0.)
            .group_hover(group, |s| s.opacity(1.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |s| s.text_color(tokens.destructive))
            .on_hover(move |entered, w, cx| {
                hovering.update(cx, |s, cx| {
                    if *entered && !w.last_input_was_keyboard() {
                        s.keyboard = None;
                        s.show(owner, false, cx)
                    } else {
                        s.hide(owner, cx)
                    }
                });
            })
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                pressing.update(cx, |s, cx| {
                    s.keyboard = None;
                    s.hide(owner, cx);
                    cx.notify();
                });
            })
            .when(open, |button| {
                button.key_context("NetcattyAiHistoryHint").on_action(
                    move |_: &DismissHint, _, cx| {
                        escape.update(cx, |s, cx| {
                            s.keyboard = None;
                            s.hide(owner, cx);
                            cx.notify();
                        });
                    },
                )
            })
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                callback(session.clone(), window, cx);
            })
            .child(Icon::new(icon).size(px(12.)));
        div()
            .relative()
            .size(px(16.))
            .flex_shrink_0()
            .child(button)
            .child(
                canvas(move |bounds, _, _| rect.set(bounds), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .when(open, |el| {
                el.child(
                    deferred(
                        anchored()
                            .anchor(Anchor::BottomCenter)
                            .attach(target, Anchor::TopCenter)
                            .offset(point(px(0.), px(-4.)))
                            .snap_to_window()
                            .child(
                                div()
                                    .id("history-action-tooltip")
                                    .role(Role::Tooltip)
                                    .debug_selector(move || format!("ai-history-{name}-tooltip"))
                                    .line_height(px(16.))
                                    .child(NcTooltip::new(label, &tokens)),
                            ),
                    )
                    .with_priority(netcatty_ui::overlay::Z_CONTEXT_MENU),
                )
            })
    }
}
