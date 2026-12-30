use super::*;
use gpui_kit::component::input::InputEvent;

struct AnswerState {
    input: Entity<InputState>,
    _changes: Subscription,
}

// Keep editable values with the mounted form only, never in the composer or persistent history.
#[derive(IntoElement)]
pub(super) struct AnswerInput {
    pub(super) runtime: std::sync::Weak<Mutex<LiveAiPanelRuntime>>,
    pub(super) form: String,
    pub(super) field: String,
    pub(super) initial: String,
    pub(super) title: String,
}

impl RenderOnce for AnswerInput {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = SharedString::from(format!("ai-answer-{}-{}", self.form, self.field));
        let state = w.use_keyed_state(id.clone(), cx, |w, cx| {
            let input = cx.new(|cx| {
                let mut input = InputState::new(w, cx);
                if !self.initial.is_empty() {
                    input.set_value(self.initial, w, cx);
                }
                input
            });
            let changes = cx.subscribe(&input, move |_: &mut AnswerState, entity, event, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let Some(panel) = self.runtime.upgrade() else {
                    return;
                };
                let text = entity.read(cx).value().to_string();
                let mut rt = panel.lock();
                let Some(pending) = rt
                    .reply
                    .pending_elicitations
                    .iter_mut()
                    .find(|p| p.elicitation_id == self.form)
                else {
                    return;
                };
                pending.values.insert(self.field.clone(), vec![text]);
                drop(rt);
                cx.refresh_windows();
            });
            AnswerState {
                input,
                _changes: changes,
            }
        });
        div()
            .id(id.clone())
            .debug_selector(move || id.to_string())
            .w_full()
            .aria_label(self.title)
            .child(Input::new(&state.read(cx).input).text_size(px(12.)))
    }
}
