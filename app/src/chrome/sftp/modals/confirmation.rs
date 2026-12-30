use super::dialog_focus::{Control, DialogDispatch, DialogFocus};
use super::{NcButton, NcDialog, SftpAction};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

#[derive(IntoElement)]
pub(super) struct FileConfirmation {
    focus_key: ElementId,
    dialog: NcDialog,
    cancel: NcButton,
    confirm: NcButton,
    cancel_action: SftpAction,
    confirm_action: SftpAction,
    focus_confirm: bool,
    busy: bool,
    inline_error: Option<SharedString>,
    expand_on_narrow_windows: bool,
    dispatch: DialogDispatch,
}

impl FileConfirmation {
    pub(super) fn new(
        focus_key: impl Into<ElementId>,
        dialog: NcDialog,
        cancel: NcButton,
        confirm: NcButton,
        cancel_action: SftpAction,
        confirm_action: SftpAction,
        dispatch: DialogDispatch,
    ) -> Self {
        Self {
            focus_key: focus_key.into(),
            dialog,
            cancel,
            confirm,
            cancel_action,
            confirm_action,
            focus_confirm: true,
            busy: false,
            inline_error: None,
            expand_on_narrow_windows: false,
            dispatch,
        }
    }

    pub(super) fn focus_cancel(mut self) -> Self {
        self.focus_confirm = false;
        self
    }

    pub(super) fn reveal_error(mut self, message: Option<&str>) -> Self {
        self.inline_error = message.map(|m| m.to_owned().into());
        self
    }

    pub(super) fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }

    pub(super) fn expand_on_narrow_windows(mut self) -> Self {
        self.expand_on_narrow_windows = true;
        self
    }
}

impl RenderOnce for FileConfirmation {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // The close button follows the footer in the released dialog's tab order.
        let focus = DialogFocus::<3>::open(
            self.focus_key,
            usize::from(self.focus_confirm),
            None,
            window,
            cx,
        );
        let busy = self.busy;
        let controls = if busy {
            [Control::Disabled, Control::Disabled, Control::Disabled]
        } else {
            [
                Control::Button(self.cancel_action.clone()),
                Control::Button(self.confirm_action.clone()),
                Control::Button(self.cancel_action.clone()),
            ]
        };
        let cancel = self.dispatch.clone();
        let confirm = self.dispatch.clone();
        // Delete and clipboard dialogs use max-w-[calc(100vw-2rem)] until sm.
        // Reverse the visual order without changing keyboard focus or Tab order.
        let width = window.viewport_size().width;
        let compact = self.expand_on_narrow_windows && width < px(640.);
        let dialog = self.dialog.when(compact, |dialog| dialog.width(f32::from(width)));
        let dialog = dialog.when_some(self.inline_error, |dialog, message| {
            // Reveal a new failure once. Redraws must still allow scrolling back to the path.
            let state = window.use_keyed_state("sftp-confirm-error-scroll", cx, |_, _| {
                (ScrollHandle::new(), None::<SharedString>)
            });
            let (scroll, previous) = state.read(cx).clone();
            if previous.as_ref() != Some(&message) {
                state.update(cx, |(_, last), _| *last = Some(message));
                scroll.scroll_to_bottom();
            }
            dialog.track_body_scroll(&scroll)
        });
        focus.bind(dialog, controls, self.dispatch).footer(
            div()
                .flex()
                .when(compact, |row| row.w_full().flex_col_reverse())
                .when(!compact, |row| row.items_center().gap(px(8.0)))
                .child(
                    self.cancel
                        .track_focus(focus.control(0))
                        .when(compact, |button| button.full_width())
                        .disabled(busy)
                        .on_click(move |_, window, cx| {
                            cancel(self.cancel_action.clone(), window, cx);
                        }),
                )
                .child(
                    self.confirm
                        .track_focus(focus.control(1))
                        .when(compact, |button| button.full_width())
                        .disabled(busy)
                        .on_click(move |_, window, cx| {
                            confirm(self.confirm_action.clone(), window, cx);
                        }),
                ),
        )
    }
}
