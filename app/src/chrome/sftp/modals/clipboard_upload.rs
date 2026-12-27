use super::confirmation::FileConfirmation;
use super::{MONO_FONT_FAMILY, NcButton, NcButtonVariant, NcDialog, SftpAction, UiTokens};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::Path;
use std::rc::Rc;
use uuid::Uuid;

const PREVIEW_LIMIT: usize = 5;

type Dispatch = Rc<dyn Fn(SftpAction, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub(super) struct ClipboardUploadDialog {
    request: Uuid,
    directory: String,
    count: usize,
    filenames: Vec<String>,
    tokens: UiTokens,
    dispatch: Dispatch,
}

impl ClipboardUploadDialog {
    pub(super) fn new(
        request: Uuid,
        directory: String,
        paths: &[String],
        tokens: UiTokens,
        dispatch: impl Fn(SftpAction, &mut Window, &mut App) + 'static,
    ) -> Self {
        let filenames = paths
            .iter()
            .take(PREVIEW_LIMIT)
            .map(|path| {
                Path::new(path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(path)
                    .to_owned()
            })
            .collect();
        Self {
            request,
            directory,
            count: paths.len(),
            filenames,
            tokens,
            dispatch: Rc::new(dispatch),
        }
    }
}

impl RenderOnce for ClipboardUploadDialog {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let request = self.request;
        let count = self.count;
        let more = count - self.filenames.len();
        let description = format!(
            "Upload {count} item{} to:",
            if count == 1 { "" } else { "s" }
        );
        let tokens = self.tokens;
        let row = || {
            div()
                .flex_shrink_0()
                .min_w_0()
                .px(px(12.))
                .py(px(8.))
                .text_size(px(14.))
                .line_height(px(20.))
        };
        let preview = div()
            .id("sftp-clipboard-preview")
            .debug_selector(|| "sftp-clipboard-preview".into())
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .max_h(px(160.))
            .overflow_y_scroll()
            .rounded(px(6.))
            .border_1()
            .border_color(tokens.border.alpha(0.6))
            .children(
                self.filenames
                    .into_iter()
                    .enumerate()
                    .map(|(index, name)| {
                        row()
                            .id(("sftp-clipboard-file", index))
                            .debug_selector(move || format!("sftp-clipboard-file-{index}"))
                            .role(Role::Label)
                            .aria_value(name.clone())
                            .when(index + 1 < count, |row| {
                                row.border_b_1().border_color(tokens.border.alpha(0.4))
                            })
                            .truncate()
                            .child(name.clone())
                            .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(name.clone()).build(w, cx))
                    }),
            )
            .when(more > 0, |list| {
                list.child(
                    row()
                        .debug_selector(|| "sftp-clipboard-more".into())
                        .text_color(tokens.muted_foreground)
                        .child(format!("and {more} more...")),
                )
            });

        let dialog = NcDialog::new("sftp-clipboard-upload", "Upload clipboard files?", &tokens)
            .shadcn_layout()
            .title_line_height(24.75)
            .header_padding(24., 48., 0., 24.)
            .width(448.)
            .description(description)
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        div()
                            .id("sftp-clipboard-target")
                            .debug_selector(|| "sftp-clipboard-target".into())
                            .flex_shrink_0()
                            .role(Role::Label)
                            .aria_value(self.directory.clone())
                            .min_w_0()
                            .px(px(12.))
                            .py(px(8.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(tokens.border.alpha(0.6))
                            .bg(tokens.muted.alpha(0.3))
                            .font_family(MONO_FONT_FAMILY)
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .whitespace_normal()
                            .child(self.directory),
                    )
                    .when(count > 0, |body| body.child(preview)),
            );

        FileConfirmation::new(
            SharedString::from(format!("sftp-clipboard-focus-{request}")),
            dialog,
            NcButton::new("sftp-clipboard-cancel", &tokens)
                .variant(NcButtonVariant::Outline)
                .accessibility_label("Cancel")
                .label("Cancel"),
            NcButton::new("sftp-clipboard-confirm", &tokens)
                .accessibility_label("Upload")
                .label("Upload"),
            SftpAction::CancelClipboardUpload(request),
            SftpAction::ConfirmClipboardUpload(request),
            self.dispatch,
        )
        .focus_cancel()
        .expand_on_narrow_windows()
    }
}
