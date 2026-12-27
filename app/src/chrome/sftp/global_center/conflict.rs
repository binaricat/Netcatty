use crate::chrome::i18n::Messages;
use crate::chrome::sftp::state::{
    SftpAction, SftpConflictItem, SftpConflictResolution as Resolution,
};
use crate::chrome::sftp::transfer_center::{can_replace_sftp_conflict, SftpConflictExistingType};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use gpui_kit::{assets::IconName, component::Icon};
use netcatty_ui::prelude::{NcButton, NcButtonSize, NcButtonVariant, UiTokens};

pub(in crate::chrome::sftp) fn render(
    item: &SftpConflictItem,
    tokens: &UiTokens,
    msg: Messages,
    dispatch: impl Fn(SftpAction, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let id = &item.transfer_id;
    let merge =
        item.is_directory && item.existing_type == Some(SftpConflictExistingType::Directory);
    let replace = can_replace_sftp_conflict(item.is_directory, item.existing_type);
    let hint = msg.text("sftp.conflict.folderMergeHint");
    let warning = msg.text("sftp.conflict.folderReplaceWarning");
    let button = |choice, key, variant, all| {
        let action = SftpAction::ResolveTransferConflict {
            id: id.clone(),
            resolution: choice,
            apply_to_all: all,
        };
        let callback = dispatch.clone();
        let label = if all {
            format!(
                "{} · {}",
                msg.text(key),
                msg.text("sftp.transferCenter.applyAll")
            )
        } else {
            msg.text(key).to_owned()
        };
        let button = NcButton::new(
            SharedString::from(format!("tc-conflict-{id}-{choice:?}-{all}")),
            tokens,
        )
        .variant(variant)
        .size(NcButtonSize::Xs)
        .height(px(24.))
        .accessibility_label(label.clone())
        .content(div().text_size(px(10.)).child(label))
        .on_click(move |_, window, cx| callback(action.clone(), window, cx));
        if merge && choice == Resolution::Overwrite {
            button.aria_description(format!("{hint} {warning}"))
        } else {
            button
        }
    };
    let choices = [
        (
            Resolution::Stop,
            "sftp.conflict.action.stop",
            NcButtonVariant::Outline,
            true,
        ),
        (
            Resolution::Skip,
            "sftp.conflict.action.skip",
            NcButtonVariant::Outline,
            true,
        ),
        (
            Resolution::Rename,
            "sftp.conflict.action.duplicate",
            NcButtonVariant::Outline,
            true,
        ),
        (
            Resolution::Merge,
            "sftp.conflict.action.merge",
            NcButtonVariant::Default,
            merge,
        ),
        (
            Resolution::Overwrite,
            "sftp.conflict.action.replace",
            if merge {
                NcButtonVariant::OutlineDestructive
            } else {
                NcButtonVariant::Default
            },
            replace,
        ),
    ];
    let unknown = item.is_directory && item.existing_type.is_none();
    div()
        .mt(px(8.))
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(8.))
        .when(merge || unknown, |layout| {
            let selector = format!("tc-conflict-warning-{id}");
            let color = if merge { tokens.destructive } else { rgb(0xf59e0b).into() };
            let message = if merge {
                let text = format!("{hint} {warning}");
                let range = hint.len() + 1..text.len();
                StyledText::new(text).with_highlights([(
                    range,
                    HighlightStyle {
                        color: Some(color),
                        font_weight: Some(FontWeight::MEDIUM),
                        ..Default::default()
                    },
                )])
            } else {
                StyledText::new(msg.text("sftp.conflict.folderUnknownDesc"))
            };
            layout.child(
                div()
                    .debug_selector(move || selector.clone())
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(color.alpha(0.40))
                    .bg(color.alpha(0.10))
                    .px(px(8.))
                    .py(px(6.))
                    .text_size(px(10.))
                    .line_height(px(16.))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(tokens.foreground)
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .size(px(12.))
                            .mt(px(2.))
                            .flex_shrink_0()
                            .text_color(if merge { color } else { rgb(0xd97706).into() }),
                    )
                    .child(div().flex_1().min_w_0().whitespace_normal().child(message)),
            )
        })
        .child(
            div()
                .flex()
                .flex_wrap()
                .justify_end()
                .gap(px(4.))
                .children(
                    choices
                        .into_iter()
                        .filter(|choice| choice.3)
                        .map(|(choice, key, variant, _)| button(choice, key, variant, false)),
                )
                .when(item.apply_to_all_count.unwrap_or_default() > 1, |actions| {
                    actions.children(
                        choices
                            .into_iter()
                            .filter(|choice| choice.3 && choice.0 != Resolution::Stop)
                            .map(|(choice, key, variant, _)| button(choice, key, variant, true)),
                    )
                }),
        )
}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "conflict_tests.rs"]
mod tests;
