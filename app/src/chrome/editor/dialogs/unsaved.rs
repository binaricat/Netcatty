use super::*;
use netcatty_ui::prelude::NcDialog;
use std::rc::Rc;

type Dispatch = Rc<dyn Fn(UnsavedChoice, &mut Window, &mut App)>;

#[derive(IntoElement)]
struct UnsavedDialog {
    id: u64,
    file_name: String,
    reloading: bool,
    ui: UiTokens,
    dispatch: Dispatch,
}

pub fn render_unsaved_changes_dialog<V: 'static>(
    tokens: &NetcattyTokens,
    prompt: &PendingUnsavedPrompt,
    on_choice: impl Fn(&mut V, UnsavedChoice, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let view = cx.weak_entity();
    UnsavedDialog {
        id: prompt.id,
        file_name: prompt.file_name.clone(),
        reloading: matches!(prompt.target, PendingCloseTarget::ReloadTab(_)),
        ui: to_ui_tokens(tokens),
        dispatch: Rc::new(move |choice, window, cx| {
            let _ = view.update(cx, |view, cx| on_choice(view, choice, window, cx));
        }),
    }
}

struct DialogFocus {
    id: u64,
    controls: [FocusHandle; 4],
}

impl RenderOnce for UnsavedDialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            file_name,
            reloading,
            ui,
            dispatch,
        } = self;
        let messages = Messages::current(cx);
        let message = if reloading {
            format!("Discard changes to \"{}\" and reload the file?", file_name)
        } else {
            messages.format("sftp.editor.unsavedMessage", &[("fileName", &file_name)])
        };

        let focus = window.use_keyed_state("editor-unsaved-focus", cx, |window, cx| {
            let previous = window.focused(cx);
            let controls: [FocusHandle; 4] = std::array::from_fn(|_| cx.focus_handle());
            controls[0].focus(window, cx);
            cx.on_release_in(window, move |state: &mut DialogFocus, window, cx| {
                if let Some(previous) = &previous {
                    if previous.is_rendered(window)
                        && (window.focused(cx).is_none()
                            || state.controls.iter().any(|f| f.is_focused(window)))
                    {
                        previous.focus(window, cx);
                    }
                }
            })
            .detach();
            DialogFocus { id, controls }
        });
        let controls = focus.read(cx).controls.clone();
        if focus.read(cx).id != id {
            focus.update(cx, |state, _| state.id = id);
            controls[0].focus(window, cx);
        }

        let narrow = window.viewport_size().width < px(640.);
        let button = |index: usize, key: &'static str, label: &'static str, variant, choice| {
            let send = dispatch.clone();
            NcButton::new(key, &ui)
                .variant(variant)
                .track_focus(&controls[index])
                .label(label)
                .accessibility_label(label)
                .when(narrow, |button| button.full_width())
                .on_click(move |_, window, cx| send(choice, window, cx))
        };
        let footer = div()
            .flex()
            .w_full()
            .gap(px(8.))
            .when(narrow, |el| el.flex_col_reverse())
            .when(!narrow, |el| el.flex_row().justify_end())
            .child(button(
                0,
                "editor-unsaved-cancel",
                messages.text("common.cancel"),
                NcButtonVariant::Ghost,
                UnsavedChoice::Cancel,
            ))
            .child(button(
                1,
                "editor-unsaved-discard",
                if reloading {
                    "Discard & Reload"
                } else {
                    messages.text("sftp.editor.discardChanges")
                },
                NcButtonVariant::Outline,
                UnsavedChoice::Discard,
            ))
            .when(!reloading, |el| {
                el.child(button(
                    2,
                    "editor-unsaved-save",
                    messages.text("sftp.editor.saveAndClose"),
                    NcButtonVariant::Default,
                    UnsavedChoice::Save,
                ))
            });

        let close_index = if reloading { 2 } else { 3 };
        let close = controls[close_index].clone();
        let keyboard = dispatch.clone();
        let dialog = NcDialog::new(
            "editor-unsaved-changes-dialog",
            messages.text("sftp.editor.unsavedTitle"),
            &ui,
        )
        .shadcn_layout()
        .horizontal_inset(0.)
        .width(448.)
        .backdrop_alpha(0.)
        .description(message)
        .footer(footer)
        .confirm_keyboard(&close, move |event, window, cx| {
            let key = &event.keystroke;
            if key.modifiers.control || key.modifiers.alt || key.modifiers.platform {
                return;
            }
            let index = controls
                .iter()
                .position(|f| f.is_focused(window))
                .unwrap_or(0);
            match key.key.as_str() {
                "tab" => {
                    let step = if key.modifiers.shift { close_index } else { 1 };
                    controls[(index + step) % (close_index + 1)].focus(window, cx);
                }
                "enter" | "space" => {
                    let choice = match index {
                        1 => UnsavedChoice::Discard,
                        2 if !reloading => UnsavedChoice::Save,
                        _ => UnsavedChoice::Cancel,
                    };
                    keyboard(choice, window, cx);
                }
                "escape" => keyboard(UnsavedChoice::Cancel, window, cx),
                _ => return,
            }
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_dismiss(move |window, cx| dispatch(UnsavedChoice::Cancel, window, cx));
        div()
            .absolute()
            .inset_0()
            .debug_selector(|| "editor-unsaved-backdrop".into())
            .child(dialog)
    }
}

#[cfg(test)]
mod tests;
