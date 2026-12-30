//! Linux GPUI windows use an in-window prompt when the platform has no native prompt backend.
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

pub fn init(cx: &mut App) {
    cx.set_prompt_builder(|_, message, detail, actions, handle, window, cx| {
        let view = cx.new(|cx| LinuxPrompt {
            width: px(400.),
            title: message.to_owned().into(),
            detail: detail.map(|s| s.to_owned().into()),
            actions: actions.to_vec(),
            // Each choice owns real keyboard focus. GPUI restores the caller's focus on response.
            choices: actions
                .iter()
                .map(|_| cx.focus_handle().tab_stop(true))
                .collect(),
            fallback_focus: cx.focus_handle(),
        });
        handle.with_view(view, window, cx)
    });
}

struct LinuxPrompt {
    width: Pixels,
    title: SharedString,
    detail: Option<SharedString>,
    actions: Vec<PromptButton>,
    choices: Vec<FocusHandle>,
    fallback_focus: FocusHandle,
}

impl EventEmitter<PromptResponse> for LinuxPrompt {}

impl Focusable for LinuxPrompt {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.choices.first().unwrap_or(&self.fallback_focus).clone()
    }
}

impl Render for LinuxPrompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = &gpui_kit::component::Theme::global(cx).colors;
        let focus_color = colors.primary;
        let hover_color = colors.accent;
        let mut buttons = div().flex().justify_end().gap(px(8.));
        for (index, (action, focus)) in self.actions.iter().zip(&self.choices).enumerate() {
            buttons = buttons.child(
                div()
                    .id(("prompt-choice", index))
                    .role(Role::Button)
                    .aria_label(action.label().clone())
                    .track_focus(focus)
                    .h(px(36.))
                    .px(px(16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .border_1()
                    .border_color(colors.border)
                    .cursor_pointer()
                    .focus(move |s| s.border_color(focus_color))
                    .hover(move |s| s.bg(hover_color))
                    .child(action.label().clone())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(PromptResponse(index));
                    })),
            );
        }
        let card = div()
            .id("linux-prompt")
            .role(Role::AlertDialog)
            .aria_label(self.title.clone())
            .when_some(self.detail.clone(), |d, detail| d.aria_description(detail))
            .w(self.width)
            .max_w_full()
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .rounded_lg()
            .border_1()
            .border_color(colors.border)
            .bg(colors.background)
            .text_color(colors.foreground)
            .shadow_lg()
            .occlude()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.title.clone()),
            )
            .children(
                self.detail
                    .clone()
                    .map(|detail| div().text_sm().child(detail)),
            )
            .child(buttons)
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.actions.is_empty() {
                    return;
                }
                let index = this
                    .choices
                    .iter()
                    .position(|choice| choice.is_focused(window))
                    .unwrap_or(0);
                match event.keystroke.key.as_str() {
                    "escape" => {
                        let cancel = this
                            .actions
                            .iter()
                            .position(PromptButton::is_cancel)
                            .or_else(|| (this.actions.len() == 1).then_some(0));
                        if let Some(cancel) = cancel {
                            cx.emit(PromptResponse(cancel));
                        }
                    }
                    "enter" | "space" => cx.emit(PromptResponse(index)),
                    "tab" => {
                        let len = this.choices.len();
                        let next = if event.keystroke.modifiers.shift {
                            (index + len - 1) % len
                        } else {
                            (index + 1) % len
                        };
                        window.focus(&this.choices[next], cx);
                    }
                    _ => return,
                }
                window.prevent_default();
                cx.stop_propagation();
            }));
        div()
            .size_full()
            .p(px(16.))
            .occlude()
            .bg(black().opacity(0.4))
            .flex()
            .items_center()
            .justify_center()
            .child(card)
    }
}
