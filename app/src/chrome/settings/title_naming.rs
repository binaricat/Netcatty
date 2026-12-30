//! Local-only naming template for explicit historical title regeneration.
use super::*;
use gpui_kit::component::input::{InputEvent, TextareaState};
const KEY: &str = "netcatty_ai_title_naming_preference_v1";
pub(crate) const DEFAULT: &str = concat!(
    "Aim for 30 characters or fewer. Name the problem or task, not just its status.\n",
    "Keep explicit repository, product, or technology names in their original spelling.\n",
    "Use Project@Environment: task only if it distinguishes the problem; omit missing fields and their separators.\n",
    "Include the fix or a confirmed follow-up if it adds useful detail, such as an opened PR."
);

struct Form {
    input: Entity<TextareaState>,
    _sub: Subscription,
    saved: String,
    status: Option<&'static str>,
    height: f32,
    start: (f32, f32),
}
struct Resize(Entity<Form>);
fn prefix(text: &str, limit: usize) -> &str {
    let mut count = 0;
    for (i, ch) in text.char_indices() {
        count += ch.len_utf16();
        if count > limit {
            return &text[..i];
        }
    }
    text
}
fn normalized(draft: &str) -> String {
    if draft == DEFAULT {
        String::new()
    } else {
        prefix(draft, 480).trim().into()
    }
}
fn display(saved: &str) -> &str {
    if saved.is_empty() { DEFAULT } else { saved }
}

pub(super) fn render(
    view: &SettingsWindowView,
    w: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let t = to_ui_tokens(&view.tokens(cx));
    let Some(runtime) = view.settings_runtime.as_ref() else {
        return div().into_any_element();
    };
    let dir = runtime.root_dir().to_owned();
    let state = w.use_keyed_state("ai-history-naming-form", cx, |w, cx| {
        let saved = runtime
            .local_ui::<String>(KEY)
            .map(|s| normalized(&s))
            .unwrap_or_default();
        let input = cx.new(|cx| {
            TextareaState::new(w, cx)
                .soft_wrap(true)
                .placeholder(DEFAULT)
                .default_value(display(&saved).to_owned())
        });
        let sub = cx.subscribe_in(&input, w, |form: &mut Form, input, event, w, cx| {
            if !matches!(event, InputEvent::Change) || input.read(cx).is_composing() {
                return;
            }
            form.status = None;
            if input.read(cx).text().len_utf16() > 480 {
                input.update(cx, |field, cx| {
                    let value = field.value();
                    let caret = field.cursor();
                    let tail = prefix(&value[caret..], 480);
                    let head = prefix(&value[..caret], 480 - tail.encode_utf16().count());
                    let next = head.len();
                    field.set_value(format!("{head}{tail}"), w, cx);
                    field.set_selected_range(next..next, cx);
                });
            }
            cx.notify();
            cx.refresh_windows();
        });
        Form {
            input,
            _sub: sub,
            saved,
            status: None,
            height: 118.,
            start: (0., 118.),
        }
    });
    let form = state.read(cx);
    let input = form.input.clone();
    let draft = input.read(cx).value().to_string();
    let mut actions = div().flex().flex_wrap().items_center().gap(px(8.));
    for (id, reset, label, disabled) in [
        (
            "ai-naming-save",
            false,
            "ai.chatHistory.namingPreference.save",
            normalized(&draft) == form.saved,
        ),
        (
            "ai-naming-reset",
            true,
            "ai.chatHistory.namingPreference.reset",
            form.saved.is_empty() && draft == DEFAULT,
        ),
    ] {
        let state = state.clone();
        let dir = dir.clone();
        actions = actions.child(
            NcButton::new(id, &t)
                .accessibility_label(labels.text(label))
                .font_size(px(14.))
                .label(labels.text(label))
                .size(NcButtonSize::Sm)
                .variant(if reset {
                    NcButtonVariant::Outline
                } else {
                    NcButtonVariant::Default
                })
                .disabled(disabled)
                .on_click(move |_, w, cx| {
                    state.update(cx, |form, cx| {
                        let next = if reset {
                            String::new()
                        } else {
                            normalized(&form.input.read(cx).value())
                        };
                        let result =
                            SettingsRuntime::open_in_dir(dir.clone()).and_then(|mut rt| {
                                rt.update_local_ui::<String>(KEY, |s| *s = next.clone())
                            });
                        if result.is_err() {
                            form.status = Some("ai.chatHistory.namingPreference.failed");
                        } else {
                            form.saved = next;
                            form.status = Some(if reset {
                                "ai.chatHistory.namingPreference.resetDone"
                            } else {
                                "ai.chatHistory.namingPreference.saved"
                            });
                            form.input.update(cx, |input, cx| {
                                input.set_value(display(&form.saved).to_owned(), w, cx)
                            });
                        }
                        cx.notify();
                        cx.refresh_windows();
                    });
                }),
        );
    }
    if let Some(status) = form.status {
        actions = actions.child(
            div()
                .id("ai-naming-status")
                .role(Role::Status)
                .debug_selector(|| "ai-naming-status".into())
                .text_size(px(12.))
                .text_color(if status.ends_with("failed") {
                    t.destructive
                } else {
                    t.muted_foreground
                })
                .child(labels.text(status)),
        );
    }
    let pressed = state.clone();
    let moved = state.clone();
    let resize = div()
        .id("ai-naming-resize")
        .debug_selector(|| "ai-naming-resize".into())
        .absolute()
        .bottom_0()
        .right_0()
        .size(px(12.))
        .cursor_row_resize()
        .child(super::ai_prompt_input::grip(t.muted_foreground))
        .on_mouse_down(MouseButton::Left, move |e, _, cx| {
            pressed.update(cx, |form, _| {
                form.start = (e.position.y.as_f32(), form.height)
            })
        })
        .on_drag(Resize(state.clone()), |_, _, _, cx| cx.new(|_| EmptyView))
        .on_drag_move(move |e: &DragMoveEvent<Resize>, _, cx| {
            if e.drag(cx).0 == moved {
                moved.update(cx, |form, cx| {
                    form.height =
                        (form.start.1 + e.event.position.y.as_f32() - form.start.0).max(64.);
                    cx.notify();
                    cx.refresh_windows();
                });
            }
        });
    div()
        .border_t_1()
        .border_color(t.border)
        .py(px(12.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .line_height(px(20.))
                .id("ai-naming-label")
                .debug_selector(|| "ai-naming-label".into())
                .on_click({
                    let focus = input.read(cx).focus_handle(cx);
                    move |_, w, cx| focus.focus(w, cx)
                })
                .child(labels.text("ai.chatHistory.namingPreference")),
        )
        .child(
            div()
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(t.muted_foreground)
                .mt(px(-8.))
                .child(labels.text("ai.chatHistory.namingPreference.help")),
        )
        .child(
            div()
                .id("ai-naming-input")
                .debug_selector(|| "ai-naming-input".into())
                .aria_label(labels.text("ai.chatHistory.namingPreference"))
                .relative()
                .w_full()
                .max_w(px(672.))
                .h(px(form.height))
                .on_mouse_down(MouseButton::Left, {
                    let input = input.clone();
                    move |_, w, cx| input.read(cx).focus_handle(cx).focus(w, cx)
                })
                .child(super::ai_prompt_input::textarea(
                    &input, labels.text("ai.chatHistory.namingPreference"), false, &t,
                ))
                .child(resize)
                .test_support(),
        )
        .child(actions)
        .into_any_element()
}
