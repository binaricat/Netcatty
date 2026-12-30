use super::*;
struct MoveDirectoryBindings;
impl Global for MoveDirectoryBindings {}
gpui_kit::actions!(
    sftp_move,
    [
        NextMoveDirectory,
        PreviousMoveDirectory,
        ConfirmMoveDirectory
    ]
);

/// 4. Move / Copy target modal (real editable `NcInput` target path + directory suggestions).
#[allow(clippy::too_many_arguments)]
pub(super) fn render_move_copy_modal<V: 'static>(
    tokens: &NetcattyTokens,
    ui_tokens: &UiTokens,
    suggestions: &[String],
    selected: Option<usize>,
    mutation: &super::super::state::EntryMutation,
    target_dir: &str,
    is_copy: bool,
    error: Option<&str>,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let selected = selected.filter(|i| *i < suggestions.len());
    let chosen = selected.map(|i| suggestions[i].clone());
    let move_label = messages.text("sftp.moveTo.confirm");
    let copy_label = messages.text("action.copy");
    let next = on_action.clone();
    let previous = on_action.clone();
    let buttons = on_action.clone();
    let len = suggestions.len();
    if !cx.has_global::<MoveDirectoryBindings>() {
        let context = Some("SftpMoveDirectory > Input");
        cx.bind_keys([
            // Electron checks event.key even while Shift is held. The handlers
            // propagate to text selection or focus traversal without a candidate.
            KeyBinding::new("down", NextMoveDirectory, context),
            KeyBinding::new("shift-down", NextMoveDirectory, context),
            KeyBinding::new("up", PreviousMoveDirectory, context),
            KeyBinding::new("shift-up", PreviousMoveDirectory, context),
            KeyBinding::new("enter", ConfirmMoveDirectory, context),
            KeyBinding::new("shift-enter", ConfirmMoveDirectory, context),
        ]);
        cx.set_global(MoveDirectoryBindings);
    }
    let busy = mutation.busy;
    let on_close = on_action.clone();
    let on_target = on_action.clone();
    let on_enter = on_action.clone();
    let weak_close = cx.weak_entity();
    let cancel = dialog_button(
        "sftp-mc-cancel",
        messages.text("common.cancel"),
        NcButtonVariant::Outline,
        ui_tokens,
        SftpAction::CloseModal,
        on_action.clone(),
        cx,
    )
    .font_size(px(14.))
    .disabled(busy && is_copy);
    let submit = dialog_button(
        "sftp-mc-submit",
        if is_copy { copy_label } else { move_label },
        NcButtonVariant::Default,
        ui_tokens,
        SftpAction::SubmitMoveCopy,
        on_action.clone(),
        cx,
    )
    .font_size(px(14.))
    .gap_px(px(8.))
    .loading(busy)
    .disabled(busy || crate::chrome::sftp::state::trim_path_input(target_dir).is_empty());
    let dialog = NcDialog::new(
        "sftp-move-copy-dialog",
        if is_copy {
            copy_label
        } else {
            messages.text("sftp.moveTo.title")
        },
        ui_tokens,
    )
    .title_line_height(24.75)
    .content_gap(16.)
    .shadcn_layout()
    .on_close(move |_, window, cx| {
        let _ = weak_close.update(cx, |view, cx| {
            on_close(view, SftpAction::CloseModal, window, cx);
        });
    })
    .child(
        div()
            .id("sftp-mc-anchor")
            .debug_selector(|| "sftp-mc-anchor".to_owned())
            .relative()
            .w_full()
            .key_context("SftpMoveDirectory")
            .on_action(cx.listener(move |view, _: &ConfirmMoveDirectory, w, cx| {
                let value = crate::ui_bridge::UiInputRegistry::value(
                    w.window_handle().window_id(),
                    "sftp.modal.move_copy",
                    cx,
                );
                on_enter(view, SftpAction::ConfirmMoveInput(value), w, cx);
            }))
            .on_action(cx.listener(move |view, _: &NextMoveDirectory, w, cx| {
                if len == 0 {
                    cx.propagate();
                    return;
                }
                next(
                    view,
                    SftpAction::CycleMoveDirectory { reverse: false },
                    w,
                    cx,
                );
            }))
            .on_action(cx.listener(move |view, _: &PreviousMoveDirectory, w, cx| {
                if len == 0 {
                    cx.propagate();
                    return;
                }
                previous(
                    view,
                    SftpAction::CycleMoveDirectory { reverse: true },
                    w,
                    cx,
                );
            }))
            .child(
                SftpBoundInput::new(
                    "sftp.modal.move_copy",
                    target_dir,
                    messages.text("sftp.moveTo.placeholder"),
                    ui_tokens,
                    cx,
                    move |view, val, window, cx| {
                        on_target(view, SftpAction::SetMoveCopyTarget(val), window, cx);
                    },
                )
                .size(NcInputSize::Default)
                .disabled(busy)
                .error(error.is_some())
                .focus_request(Some(mutation.id)),
            )
            .when(!busy && !suggestions.is_empty(), |el| {
                // Float over the footer without resizing or recentering
                // the dialog as async listings arrive.
                el.child(
                    deferred(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(relative(1.))
                            .mt(px(4.))
                            .occlude()
                            .shadow_md()
                            .rounded(px(RADIUS_MD))
                            .child(render_dir_suggestions(
                                tokens,
                                "sftp-mc-dir",
                                chosen.as_deref().unwrap_or(""),
                                suggestions,
                                SftpAction::ChooseMoveDirectory,
                                on_action,
                                cx,
                            )),
                    )
                    .with_priority(netcatty_ui::overlay::Z_DIALOG_POPOVER),
                )
            }),
    )
    .when_some(error, |el, msg| {
        el.child(
            div()
                .debug_selector(|| "sftp-mc-error".to_owned())
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(tokens.destructive)
                .child(msg.to_owned()),
        )
    });
    let owner = cx.weak_entity();
    MoveControls {
        content: DirectoryActionDialog { dialog, cancel, submit },
        complete: selected.is_some(),
        copy: is_copy,
        busy,
        can_submit: !busy && !crate::chrome::sftp::state::trim_path_input(target_dir).is_empty(),
        dispatch: std::rc::Rc::new(move |action, w, cx| {
            let _ = owner.update(cx, |v, cx| buttons(v, action, w, cx));
        }),
    }
}

#[derive(IntoElement)]
struct MoveControls {
    content: DirectoryActionDialog,
    complete: bool,
    copy: bool,
    busy: bool,
    can_submit: bool,
    dispatch: super::dialog_focus::DialogDispatch,
}

impl RenderOnce for MoveControls {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state("sftp-move-buttons", cx, |_, cx| {
            [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()]
        });
        let handles = state.read(cx).clone();
        let DirectoryActionDialog { dialog, cancel, submit } = self.content;
        let cancel = cancel.track_focus(&handles[0]);
        let submit = submit.track_focus(&handles[1]);
        let close = handles[2].clone();
        let dialog = dialog.confirm_keyboard(&close, move |event, window, cx| {
            let key = &event.keystroke;
            if key.modifiers.control || key.modifiers.alt || key.modifiers.platform {
                return;
            }
            let button = handles.iter().position(|h| h.is_focused(window));
            match key.key.as_str() {
                "tab" => {
                    if button.is_none() && self.complete && !self.busy {
                        (self.dispatch)(SftpAction::CompleteMoveInput, window, cx);
                        // Radix loops backwards from the first input to Close even
                        // when the input also consumes Shift+Tab for completion.
                        if !key.modifiers.shift || self.copy {
                            window.prevent_default();
                            cx.stop_propagation();
                            return;
                        }
                    }
                    let enabled = [!self.busy, !self.busy || !self.copy,
                        self.can_submit, !self.busy || !self.copy];
                    let current = button.map_or(0, |i| i + 1);
                    let next = (1..=4).map(|n| {
                        if key.modifiers.shift { (current + 4 - n) % 4 } else { (current + n) % 4 }
                    }).find(|&i| enabled[i]);
                    match next {
                        Some(0) => crate::ui_bridge::UiInputRegistry::focus("sftp.modal.move_copy", window, cx),
                        Some(i) => handles[i - 1].focus(window, cx),
                        None => {}
                    }
                }
                "enter" | "space" if button.is_some() => match button {
                    Some(1) if self.can_submit => (self.dispatch)(SftpAction::SubmitMoveCopy, window, cx),
                    Some(0 | 2) if !self.busy || !self.copy => (self.dispatch)(SftpAction::CloseModal, window, cx),
                    _ => {}
                },
                _ => return,
            }
            window.prevent_default();
            cx.stop_propagation();
        });
        DirectoryActionDialog { dialog, cancel, submit }
    }
}
