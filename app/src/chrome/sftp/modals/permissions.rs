use super::dialog_focus::{Control, DialogDispatch, DialogFocus};
use super::{
    NcButtonSize, NcButtonVariant, NcCheckbox, NcDialog, NetcattyTokens, SftpAction,
    confirmation_button, error_banner,
};
use crate::chrome::i18n::Messages;
use crate::chrome::sftp::state::{chmod_mode_to_octal, chmod_mode_to_symbolic};
use crate::ui_bridge::to_ui_tokens;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

#[derive(IntoElement)]
pub(super) struct PermissionsDialog {
    pub request: uuid::Uuid,
    pub tokens: NetcattyTokens,
    pub file_name: String,
    pub mode: u16,
    pub loaded: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub dispatch: DialogDispatch,
}

impl RenderOnce for PermissionsDialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        const PERMISSION_ROWS: [&str; 3] = [
            "sftp.permissions.owner",
            "sftp.permissions.group",
            "sftp.permissions.others",
        ];
        const BIT_LABELS: [&str; 3] = ["R", "W", "X"];
        let messages = Messages::current(cx);
        let ui = to_ui_tokens(&self.tokens);
        let focus = DialogFocus::<12>::open(
            SharedString::from(format!("sftp-permissions-focus-{}", self.request)),
            0,
            None,
            window,
            cx,
        );
        let enabled = self.loaded && !self.busy;
        let cancel_action = SftpAction::CloseModal;
        let apply_action = if self.loaded {
            SftpAction::ApplyChmod
        } else {
            SftpAction::ReadChmod
        };
        let controls = std::array::from_fn(|index| match index {
            9 | 11 => Control::Button(cancel_action.clone()),
            10 if !self.busy => Control::Button(apply_action.clone()),
            0..=8 if enabled => Control::Checkbox(SftpAction::ToggleChmodBit(1u16 << (8 - index))),
            _ => Control::Disabled,
        });
        let matrix = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .flex_shrink_0()
            .children(PERMISSION_ROWS.into_iter().enumerate().map(|(row, role)| {
                let role = messages.text(role);
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.0))
                    .child(
                        div()
                            .w(px(64.0))
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .flex_shrink_0()
                            .font_weight(FontWeight::MEDIUM)
                            .child(role),
                    )
                    .child(div().flex().gap(px(12.)).children(
                        BIT_LABELS.into_iter().enumerate().map(|(column, label)| {
                            let index = row * 3 + column;
                            let bit = 1u16 << (8 - index);
                            let dispatch = self.dispatch.clone();
                            div()
                                .debug_selector(move || format!("sftp-chmod-bit-{bit:o}"))
                                .child(
                                    NcCheckbox::new(
                                        SharedString::from(format!("sftp-chmod-bit-{bit:o}")),
                                        self.mode & bit != 0,
                                        &ui,
                                    )
                                    .native_checkbox(13., ui.primary)
                                    .label_metrics(px(12.), px(16.))
                                    .label(label)
                                    .labelled_focus(focus.control(index), format!("{role} {label}"))
                                    .disabled(!enabled)
                                    .on_change(
                                        move |_, window, cx| {
                                            dispatch(SftpAction::ToggleChmodBit(bit), window, cx);
                                        },
                                    ),
                                )
                        }),
                    ))
            }));
        let preview = |id: &'static str, label: &'static str, value: String| {
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .text_color(self.tokens.muted_foreground)
                .child(format!("{}:", messages.text(label)))
                .child(
                    div()
                        .debug_selector(move || id.into())
                        .text_color(self.tokens.foreground)
                        .font_family(crate::theme::MONO_FONT_FAMILY)
                        .child(value),
                )
        };
        let body = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .py(px(16.))
            .child(matrix)
            .child(
                div()
                    .border_t_1()
                    .border_color(self.tokens.border.alpha(0.6))
                    .pt(px(8.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .child(preview(
                        "sftp-chmod-octal",
                        "sftp.permissions.octal",
                        chmod_mode_to_octal(self.mode),
                    ))
                    .child(preview(
                        "sftp-chmod-symbolic",
                        "sftp.permissions.symbolic",
                        chmod_mode_to_symbolic(self.mode),
                    )),
            )
            .when_some(self.error, |body, error| {
                body.child(error_banner(&self.tokens, &error))
            });

        let cancel = self.dispatch.clone();
        let apply = self.dispatch.clone();
        let compact = window.viewport_size().width < px(640.);
        let heading = messages.text("sftp.permissions.title");
        let name = div()
            .debug_selector(|| "sftp-chmod-name".into())
            .min_w_0()
            .truncate()
            .when(compact, |label| label.text_center())
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(self.tokens.muted_foreground)
            .child(self.file_name.clone());
        let dialog = NcDialog::new(
            "sftp-chmod-dialog",
            heading,
            &ui,
        )
        .shadcn_layout()
        .title_line_height(24.75)
        .backdrop_alpha(0.)
        .width(if compact { 512. } else { 400. })
        .horizontal_inset(0.)
        .accessibility_description(self.file_name)
        .map(|dialog| {
            if compact {
                // DialogHeader is centered below sm. The card is square and
                // occupies the whole window width up to max-w-lg.
                dialog.radius(0.).title_in_body().content_gap(16.).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .pt(px(24.))
                        .child(
                            div()
                                .text_center()
                                .text_size(px(18.))
                                .line_height(px(24.75))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(self.tokens.foreground)
                                .child(heading),
                        )
                        .child(name),
                )
            } else {
                dialog.header_padding(24., 24., 0., 24.).header_note(name)
            }
        })
        .child(body)
        .footer(
            div()
                .flex()
                .when(compact, |footer| footer.w_full().flex_col_reverse())
                .when(!compact, |footer| footer.gap(px(8.)))
                .child(
                    confirmation_button(
                        "sftp-chmod-cancel",
                        messages.text("common.cancel"),
                        NcButtonVariant::Outline,
                        &ui,
                    )
                    .size(NcButtonSize::Default)
                    .font_size(px(14.))
                    .when(compact, |button| button.full_width())
                    .track_focus(focus.control(9))
                    .on_click(move |_, window, cx| {
                        cancel(cancel_action.clone(), window, cx);
                    }),
                )
                .child(
                    confirmation_button(
                        "sftp-chmod-apply",
                        messages.text(if self.loaded {
                            "common.apply"
                        } else {
                            "sftp.retry"
                        }),
                        NcButtonVariant::Default,
                        &ui,
                    )
                    .size(NcButtonSize::Default)
                    .font_size(px(14.))
                    .when(compact, |button| button.full_width())
                    .track_focus(focus.control(10))
                    .disabled(self.busy)
                    .on_click(move |_, window, cx| {
                        apply(apply_action.clone(), window, cx);
                    }),
                ),
        );
        focus.bind(dialog, controls, self.dispatch)
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests;
