use super::global_center::progress::{counts_files, display, phase_key, unknown_size};
use super::*;
use netcatty_ui::i18n::Messages;
use SftpTransferStatus as Status;

pub(super) fn calculating(item: &SftpTransferItem) -> bool {
    !item.details.packed_download() && !counts_files(item) && unknown_size(item)
}

pub(super) fn error(item: &SftpTransferItem) -> Option<&str> {
    if matches!(item.status, Status::Completed | Status::Cancelled) {
        return None;
    }
    item.error.as_deref().or(item.details.pause_failure.as_deref()).filter(|text| !text.is_empty())
}

/// Like SftpTransferItem, reserve the action slot until the writer responds.
/// A refused pause is actionable again and must not keep showing a spinner.
pub(in crate::chrome::sftp) fn pending_control(
    item: &SftpTransferItem,
    tokens: &NetcattyTokens,
    messages: Messages,
) -> Option<AnyElement> {
    use gpui_kit::base::A11yDisabledExt as _;
    let (key, color) = if item.reconnecting() {
        ("sftp.transferCenter.status.resuming", tokens.primary)
    } else if item.status == Status::Pausing && !item.pause_failed() {
        ("sftp.transferCenter.status.pausing", rgb(0xf59e0b).into())
    } else {
        return None;
    };
    let text = messages.text(key);
    let id = format!("sftp-tx-pending-{}", item.id);
    Some(
        div()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id.clone())
            .role(Role::Button)
            .aria_label(format!("{text}: {}", item.file_name))
            .tooltip_show_delay(ROW_TOOLTIP_DELAY)
            .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(text).build(w, cx))
            .size(px(24.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .opacity(0.5)
            .child(Icon::new(IconName::LoaderCircle).size(px(12.)).text_color(color)
                .with_animation(
                    "sftp-tx-control-spinner",
                    Animation::new(std::time::Duration::from_secs(1)).repeat(),
                    |icon, phase| icon.transform(Transformation::rotate(percentage(phase))),
                ))
            .test_support()
            .a11y_disabled(true)
            .into_any_element(),
    )
}

pub(super) struct Progress {
    pub summary: Option<String>,
    pub fraction: f32,
    pub pulse: bool,
}

pub(super) fn progress(item: &SftpTransferItem, messages: Messages) -> Progress {
    let folder = counts_files(item).then(|| display(item, messages));
    let indeterminate = folder
        .as_ref()
        .map_or_else(|| unknown_size(item), |p| p.indeterminate);
    let pending_file = folder.is_none() && item.status == Status::Queued;
    let fraction = if indeterminate || pending_file {
        1.
    } else {
        folder
            .as_ref()
            .map_or_else(|| item.progress_ratio(), |p| p.ratio)
    };
    let pulse = pending_file || (indeterminate && item.status != Status::Pausing);
    let text = if item.reconnecting() {
        Some(
            messages
                .text("sftp.transferCenter.status.resuming")
                .to_owned(),
        )
    } else if item.status == Status::Pausing && !item.pause_failed() {
        Some(
            messages
                .text("sftp.transferCenter.status.pausing")
                .to_owned(),
        )
    } else if item.details.packed_download() && item.status == Status::Active {
        phase_key(item).map(|key| messages.text(key).to_owned())
    } else if phase_key(item) == Some("sftp.transferCenter.phase.scanning") {
        let scanning = messages.text("sftp.transferCenter.phase.scanning");
        Some(match folder.as_ref().filter(|p| !p.detail.is_empty()) {
            Some(p) => format!("{scanning} · {}", p.detail),
            None => scanning.to_owned(),
        })
    } else if let Some(p) = folder.filter(|p| !p.detail.is_empty()) {
        Some(p.detail)
    } else if item.status == Status::Queued {
        Some(messages.text("sftp.task.waiting").to_owned())
    } else if counts_files(item) {
        match item.status {
            Status::Active => Some("...".into()),
            Status::Paused | Status::Interrupted => Some(format!("{}%", item.progress_percent())),
            _ => None,
        }
    } else if indeterminate {
        Some(messages.text("sftp.transfer.preparing").into())
    } else if matches!(
        item.status,
        Status::Active | Status::Paused | Status::Interrupted | Status::Pausing
    ) {
        // This helper already includes the throughput when active.
        return Progress {
            summary: Some(file_progress_summary(item)),
            fraction,
            pulse,
        };
    } else {
        None
    };
    let summary = text.map(|label| {
        if item.status == Status::Active && !item.reconnecting() && item.speed_bytes_per_sec > 0 {
            format!(
                "{} • {label}",
                netcatty_sftp_core::bytes::format_speed(item.speed_bytes_per_sec)
            )
        } else {
            label
        }
    });
    Progress {
        summary,
        fraction,
        pulse,
    }
}

#[cfg(test)]
#[path = "progress_tests.rs"]
mod tests;
