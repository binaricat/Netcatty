use super::dialog_focus::{Control, DialogDispatch, DialogFocus};
use super::{
    NcButtonVariant, NcCheckbox, NcDialog, NetcattyTokens, RADIUS_MD, SftpAction,
    confirmation_button,
};
use crate::chrome::i18n::Messages;
use crate::chrome::sftp::state::{SftpConflictItem, SftpConflictResolution, format_file_size};
use crate::chrome::sftp::transfer_center::{
    SftpConflictButtonVariant, SftpConflictExistingType, SftpConflictPreferredAction,
    can_replace_sftp_conflict, get_sftp_conflict_dialog_presentation, get_sftp_conflict_type_key,
    preferred_conflict_action,
};
use crate::ui_bridge::to_ui_tokens;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

#[derive(IntoElement)]
pub(super) struct ConflictDialog {
    tokens: NetcattyTokens,
    item: SftpConflictItem,
    apply_to_all: bool,
    same_type_count: usize,
    dispatch: DialogDispatch,
}

impl ConflictDialog {
    pub(super) fn new(
        tokens: NetcattyTokens,
        items: &[SftpConflictItem],
        apply_to_all: bool,
        dispatch: DialogDispatch,
    ) -> Option<Self> {
        let item = items.first()?.clone();
        let kind = get_sftp_conflict_type_key(item.is_directory, item.existing_type);
        let same_type_count = item.apply_to_all_count.unwrap_or(1).max(
            items
                .iter()
                .filter(|candidate| {
                    get_sftp_conflict_type_key(candidate.is_directory, candidate.existing_type)
                        == kind
                })
                .count(),
        );
        Some(Self {
            tokens,
            item,
            apply_to_all,
            same_type_count,
            dispatch,
        })
    }
}

impl RenderOnce for ConflictDialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        const APPLY_ALL: usize = 0;
        const STOP: usize = 1;
        const SKIP: usize = 2;
        const DUPLICATE: usize = 3;
        const MERGE: usize = 4;
        const REPLACE: usize = 5;

        let tokens = &self.tokens;
        let ui_tokens = &to_ui_tokens(tokens);
        let messages = Messages::current(cx);
        let item = &self.item;
        let same_type_count = self.same_type_count;
        let apply_to_all = self.apply_to_all;
        let presentation =
            get_sftp_conflict_dialog_presentation(item.is_directory, item.existing_type);
        let can_merge =
            item.is_directory && item.existing_type == Some(SftpConflictExistingType::Directory);
        let can_replace = can_replace_sftp_conflict(item.is_directory, item.existing_type);
        let initial = match preferred_conflict_action(item.is_directory, item.existing_type) {
            SftpConflictPreferredAction::Merge => MERGE,
            SftpConflictPreferredAction::Replace => REPLACE,
            SftpConflictPreferredAction::Duplicate => DUPLICATE,
        };
        let focus = DialogFocus::<7>::open(
            "sftp-transfer-conflict-focus",
            initial,
            Some(item.transfer_id.clone().into()),
            window,
            cx,
        );
        let resolve = SftpAction::ResolveConflict;
        let controls = [
            if same_type_count > 1 {
                Control::Checkbox(SftpAction::ToggleConflictApplyAll)
            } else {
                Control::Disabled
            },
            Control::Button(resolve(SftpConflictResolution::Stop)),
            Control::Button(resolve(SftpConflictResolution::Skip)),
            Control::Button(resolve(SftpConflictResolution::Rename)),
            if can_merge {
                Control::Button(resolve(SftpConflictResolution::Merge))
            } else {
                Control::Disabled
            },
            if can_replace {
                Control::Button(resolve(SftpConflictResolution::Overwrite))
            } else {
                Control::Disabled
            },
            Control::Button(resolve(SftpConflictResolution::Skip)),
        ];
        let button = |id, label, variant, index, resolution| {
            let dispatch = self.dispatch.clone();
            confirmation_button(id, messages.text(label), variant, ui_tokens)
                .min_width(px(96.0))
                .track_focus(focus.control(index))
                .on_click(move |_, window, cx| dispatch(resolve(resolution), window, cx))
        };
        let variant = |variant| match variant {
            SftpConflictButtonVariant::Default => NcButtonVariant::Default,
            SftpConflictButtonVariant::Outline => NcButtonVariant::Outline,
        };
        let replace_variant = if presentation.show_directory_replace_warning {
            NcButtonVariant::OutlineDestructive
        } else {
            variant(presentation.replace_variant)
        };
        let hint = messages.text("sftp.conflict.folderMergeHint");
        let warning = messages.text("sftp.conflict.folderReplaceWarning");
        let checkbox = self.dispatch.clone();
        let label_click = self.dispatch.clone();
        let checkbox_focus = focus.control(APPLY_ALL).clone();
        let title = format!(
            "{} {}",
            item.file_name,
            messages.text("sftp.conflict.alreadyExistsSuffix")
        );
        let accessible_title = format!("{}: {title}", messages.text(presentation.title_key));
        let compact = window.viewport_size().width < px(640.0);
        let padding = if compact { 20. } else { 24. };
        let dialog = NcDialog::new(
            "sftp-conflict-dialog",
            item.file_name.clone(),
            ui_tokens,
        )
        .shadcn_layout()
        .header_padding(padding, padding + 32., 0., padding)
        .content_padding(0., padding, 0., padding)
        .footer_padding(0., padding, 0., padding)
        .bottom_padding(padding)
        .when(compact, |dialog| dialog.horizontal_inset(0.).radius(0.))
        .backdrop_alpha(0.0)
        .title_suffix(messages.text("sftp.conflict.alreadyExistsSuffix"))
        .accessibility_label(accessible_title)
        .when(!presentation.show_directory_replace_warning, |dialog| {
            dialog.description(messages.text(presentation.description_key))
        })
        .when(presentation.show_directory_replace_warning, |dialog| {
            // Electron keeps the general description visually hidden and links
            // both warning lines to the dialog, even when Merge has focus.
            let description = messages.text(presentation.description_key);
            dialog.accessibility_description(format!("{description} {hint} {warning}"))
        })
        .width(if compact { 512. } else { 600. })
        .footer(
            div().w_full().flex().gap(px(12.0))
                .border_t_1().border_color(tokens.border.alpha(0.5)).pt(px(16.0))
                .when(compact, |footer| footer.flex_col_reverse().items_start())
                .when(!compact, |footer| footer.items_center().justify_between())
                .child(button("sftp-conflict-stop", "sftp.conflict.action.stop", NcButtonVariant::Outline, STOP, SftpConflictResolution::Stop)
                    .border_color(tokens.border.alpha(0.7))
                    .text_colors(tokens.muted_foreground, tokens.destructive))
                .child(
                    div().flex().flex_wrap().justify_end().items_center().gap(px(8.0))
                        .when(compact, |actions| actions.w_full())
                        .child(button("sftp-conflict-skip", "sftp.conflict.action.skip", NcButtonVariant::Outline, SKIP, SftpConflictResolution::Skip)
                            .border_color(tokens.border.alpha(0.7)))
                        .child(button("sftp-conflict-rename", "sftp.conflict.action.duplicate", NcButtonVariant::Outline, DUPLICATE, SftpConflictResolution::Rename)
                            .border_color(tokens.border.alpha(0.7)))
                        .when(item.is_directory, |footer| {
                            let merge_btn = button(
                                "sftp-conflict-merge",
                                "sftp.conflict.action.merge",
                                variant(presentation.merge_variant),
                                MERGE,
                                SftpConflictResolution::Merge,
                            )
                            .disabled(!can_merge);
                            footer.child(if can_merge {
                                merge_btn.border_color(tokens.primary)
                            } else {
                                merge_btn
                            })
                        })
                        .when(can_replace, |footer| {
                            let replace_btn = button(
                                "sftp-conflict-overwrite",
                                "sftp.conflict.action.replace",
                                replace_variant,
                                REPLACE,
                                SftpConflictResolution::Overwrite,
                            );
                            footer.child(if presentation.show_directory_replace_warning {
                                replace_btn.aria_description(format!("{hint} {warning}"))
                            } else {
                                replace_btn
                            })
                        }),
                ),
        )
    .when(presentation.show_file_metadata, |dlg| {
        dlg.child(
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(conflict_summary_card(
                    tokens,
                    "sftp-conflict-existing-card",
                    messages.text("sftp.conflict.existingFile"),
                    messages.text("sftp.conflict.size"),
                    messages.text("sftp.conflict.modified"),
                    &format_file_size(item.existing_size),
                    &item.existing_modified,
                ))
                .child(conflict_summary_card(
                    tokens,
                    "sftp-conflict-new-card",
                    messages.text("sftp.conflict.newFile"),
                    messages.text("sftp.conflict.size"),
                    messages.text("sftp.conflict.modified"),
                    &format_file_size(item.new_size),
                    &item.new_modified,
                )),
        )
    })
    .when(presentation.show_directory_replace_warning, |dlg| {
        let row = |icon: IconName, text: &'static str, color: Hsla| {
            div()
                .flex()
                .items_start()
                .gap(px(8.))
                .text_size(px(14.))
                .line_height(px(20.))
                .text_color(color)
                .child(Icon::new(icon).size(px(16.)).mt(px(2.)).flex_none())
                .child(div().min_w_0().flex_1().whitespace_normal().child(text))
        };
        dlg.child(
            div()
                .id("sftp-conflict-dir-warning")
                .debug_selector(|| "sftp-conflict-dir-warning".into())
                .role(Role::Group)
                .aria_label(messages.text(presentation.description_key))
                .aria_description(format!("{hint} {warning}"))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(row(IconName::GitMerge, hint, tokens.muted_foreground))
                .child(row(IconName::TriangleAlert, warning, tokens.destructive.alpha(0.9))),
        )
    })
    .when(same_type_count > 1, |dlg| {
        let apply_label = messages.format(
            "sftp.conflict.applyToAll",
            &[("count", &same_type_count.to_string())],
        );
        let mut checkbox_tokens = *ui_tokens;
        checkbox_tokens.foreground = tokens.muted_foreground;
        dlg.child(
            div()
                .id("sftp-conflict-apply-row")
                .debug_selector(|| "sftp-conflict-apply-row".into())
                .cursor_pointer()
                // The Electron label wraps the padding as well as the checkbox.
                // The checkbox stops its own clicks before they reach this row.
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    checkbox_focus.focus(window, cx);
                    label_click(SftpAction::ToggleConflictApplyAll, window, cx);
                })
                .px(px(12.0))
                .py(px(8.0))
                .line_height(px(16.0))
                .rounded(px(RADIUS_MD))
                .bg(tokens.muted.alpha(0.2))
                .border_1()
                .border_color(tokens.border.alpha(0.6))
                .child(
                    NcCheckbox::new("sftp-conflict-apply-all", apply_to_all, &checkbox_tokens)
                        .label_metrics(px(12.), px(16.))
                        .native_checkbox(13.0, tokens.primary)
                        .label(apply_label.clone())
                        .labelled_focus(focus.control(APPLY_ALL), apply_label)
                        .on_change(move |_, window, cx| {
                            checkbox(SftpAction::ToggleConflictApplyAll, window, cx);
                        }),
                ),
        )
    })
    ;
        focus.bind(dialog, controls, self.dispatch)
    }
}

fn conflict_summary_card(
    tokens: &NetcattyTokens,
    selector: &'static str,
    title: &'static str,
    size_label: &'static str,
    modified_label: &'static str,
    size: &str,
    modified: &str,
) -> impl IntoElement {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let row = |label: &'static str, value: String, line_height: f32| {
        div()
            .flex()
            .flex_row()
            .items_start()
            .gap(px(12.0))
            .text_size(px(14.0))
            .line_height(px(line_height))
            .child(div().w(px(88.0)).flex_shrink_0().text_color(muted).child(label))
            .child(div().min_w_0().flex_1().text_color(fg).child(value))
    };
    div()
        .debug_selector(move || selector.to_string())
        .w_full()
        .flex_shrink_0()
        .px(px(16.0))
        .py(px(12.0))
        .rounded(px(RADIUS_MD))
        .bg(tokens.secondary.alpha(0.25))
        .border_1()
        .border_color(tokens.border.alpha(0.6))
        .flex()
        .flex_col()
        .child(
            div()
                .mb(px(12.0))
                .text_size(px(14.0))
                .line_height(px(20.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(fg)
                .child(title),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(row(size_label, size.to_string(), 20.0))
                .child(row(modified_label, modified.to_string(), 22.75)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn folder_vs_folder_conflict_presentation_matches_electron_hierarchy() {
        let dir_pres = get_sftp_conflict_dialog_presentation(
            true,
            Some(SftpConflictExistingType::Directory),
        );
        assert!(dir_pres.show_directory_replace_warning);
        assert!(!dir_pres.show_file_metadata);
        assert_eq!(dir_pres.merge_variant, SftpConflictButtonVariant::Default);
        assert_eq!(dir_pres.replace_variant, SftpConflictButtonVariant::Outline);

        let file_pres = get_sftp_conflict_dialog_presentation(
            false,
            Some(SftpConflictExistingType::File),
        );
        assert!(!file_pres.show_directory_replace_warning);
        assert!(file_pres.show_file_metadata);
        assert_eq!(file_pres.merge_variant, SftpConflictButtonVariant::Outline);
        assert_eq!(file_pres.replace_variant, SftpConflictButtonVariant::Default);
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "conflict_tests.rs"]
mod layout_tests;
