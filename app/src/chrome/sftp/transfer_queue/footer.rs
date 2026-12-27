use super::*;

pub(super) fn render(
    item: &SftpTransferItem,
    tokens: &NetcattyTokens,
    messages: crate::chrome::i18n::Messages,
    cleanup_warning_text: Option<String>,
) -> Option<AnyElement> {
    let muted = tokens.muted_foreground;
    let footer_error = progress::error(item).map(str::to_owned);
    let warning = parent_warning(item, messages);
    let calculating = progress::calculating(item);
    let has_footer = calculating
        || footer_error.is_some()
        || warning.is_some()
        || cleanup_warning_text.is_some();
    let amber: Hsla = if tokens.resolved_mode == crate::theme::ResolvedThemeMode::Dark {
        rgb(AMBER_400)
    } else {
        rgb(0xd97706)
    }
    .into();
    if !has_footer {
        return None;
    }
    let footer = div()
        .mt(px(6.))
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(8.))
        .gap_y(px(4.))
        .text_size(px(10.))
        .line_height(px(15.))
        .when(calculating, |el| {
            let selector = format!("sftp-tx-calculating-{}", item.id);
            el.child(
                div()
                    .debug_selector(move || selector.clone())
                    .text_color(muted)
                    .child(messages.text("sftp.transfers.calculatingTotal")),
            )
        })
        .when_some(footer_error, |el, err| {
            let selector = format!("sftp-tx-error-{}", item.id);
            let color = if item.status == SftpTransferStatus::Failed {
                tokens.destructive
            } else {
                amber
            };
            el.child(
                div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector.clone())
                    .role(Role::Label)
                    .aria_label(err.clone())
                    .min_w_0()
                    .whitespace_normal()
                    .text_color(color)
                    .child(err),
            )
        })
        .when_some(warning, |el, message| {
            el.child(global_center::transfer_warning(
                &item.id, &message, false, amber,
            ))
        })
        .when_some(cleanup_warning_text, |el, text| {
            el.child(
                div()
                    .id(SharedString::from(format!(
                        "sftp-tx-cleanup-warnings-{}",
                        item.id
                    )))
                    .text_color(amber)
                    .child(text),
            )
        });
    Some(footer.into_any_element())
}
