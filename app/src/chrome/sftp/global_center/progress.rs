use super::*;

pub(super) fn spinner(size: f32, color: Hsla) -> impl IntoElement {
    Icon::new(IconName::LoaderCircle)
        .size(px(size))
        .text_color(color)
        .with_animation(
            "tc-spinner",
            Animation::new(std::time::Duration::from_secs(1)).repeat(),
            |icon, phase| icon.transform(Transformation::rotate(percentage(phase))),
        )
}

pub(super) fn pending_control(
    task: &SftpTransferItem,
    accent: Hsla,
    msg: Messages,
) -> Option<AnyElement> {
    let (key, color) = if task.reconnecting() {
        ("sftp.transferCenter.status.resuming", accent)
    } else if task.status == Status::Pausing && !task.pause_failed() {
        ("sftp.transferCenter.status.pausing", rgb(0xf59e0b).into())
    } else {
        return None;
    };
    let id = format!("tc-pending-{}", task.id);
    Some(
        div()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id.clone())
            .role(Role::Status)
            .aria_label(msg.text(key))
            .size(px(32.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(spinner(13., color))
            .into_any_element(),
    )
}

pub(in crate::chrome::sftp) fn counts_files(task: &SftpTransferItem) -> bool {
    task.details.is_directory
        && task.details.parent_id.is_none()
        && task.details.progress_mode.as_deref() != Some("bytes")
}

pub(in crate::chrome::sftp) fn unknown_size(task: &SftpTransferItem) -> bool {
    task.status == Status::Active && task.total_bytes == 0
        && !(task.details.known_empty && task.transferred_bytes == 0)
}

// A late phase must never override a paused or finished transfer.
pub(in crate::chrome::sftp) fn phase_key(item: &SftpTransferItem) -> Option<&'static str> {
    if item.reconnecting() { return None; }
    let phase = item.details.phase.as_deref();
    if matches!(item.status, Status::Active | Status::Queued) && phase == Some("scanning") {
        return Some("sftp.transferCenter.phase.scanning");
    }
    if item.status != Status::Active { return None; }
    if item.details.packed_download() {
        return Some(if phase == Some("extracting") {
            "sftp.packedDownload.extracting"
        } else {
            "sftp.packedDownload.receiving"
        });
    }
    match phase? {
        "compressing" => Some("sftp.transferCenter.phase.compressing"),
        "extracting" => Some("sftp.transferCenter.phase.extracting"),
        "uploading" => Some("sftp.transferCenter.phase.uploading"),
        "transferring" => Some("sftp.transferCenter.phase.transferring"),
        "verifying" => Some("sftp.transferCenter.phase.verifying"),
        _ => None,
    }
}

pub(in crate::chrome::sftp) fn status_key(item: &SftpTransferItem) -> &'static str {
    if item.reconnecting() { return "sftp.transferCenter.status.resuming"; }
    if let Some(label) = phase_key(item) { return label; }
    match item.status {
        Status::Active => "sftp.transferCenter.status.transferring",
        Status::Queued => "sftp.transferCenter.status.queued",
        Status::Pausing => "sftp.transferCenter.status.pausing",
        Status::Paused => "sftp.transferCenter.status.paused",
        Status::Interrupted if item.is_imported_history() => "terminal.browser.interrupted",
        Status::Interrupted => "sftp.transferCenter.status.interrupted",
        Status::Attention => "sftp.transferCenter.status.attention",
        Status::Failed => "sftp.transferCenter.status.failed",
        Status::Cancelled => "sftp.transferCenter.status.cancelled",
        Status::Completed => "sftp.transferCenter.status.completed",
    }
}


pub(in crate::chrome::sftp) struct Display {
    pub detail: String,
    pub ratio: f32,
    pub indeterminate: bool,
}

pub(in crate::chrome::sftp) fn display(task: &SftpTransferItem, msg: Messages) -> Display {
    if !counts_files(task) {
        return Display {
            detail: progress_detail(task),
            ratio: task.progress_ratio(),
            indeterminate: unknown_size(task),
        };
    }
    let found = task.total_bytes.max(task.transferred_bytes);
    let complete = task.status == Status::Completed;
    let detail = if complete && task.total_bytes > 0 {
        msg.format(
            "sftp.transfers.filesCount",
            &[("count", &task.total_bytes.to_string())],
        )
    } else if found > 0 {
        msg.format(
            "sftp.transfers.filesDiscoveredProgress",
            &[
                ("completed", &task.transferred_bytes.to_string()),
                ("discovered", &found.to_string()),
            ],
        )
    } else {
        String::new()
    };
    let ratio = if complete {
        1.
    } else if found > 0 {
        task.transferred_bytes as f32 / found as f32
    } else {
        0.
    };
    let indeterminate = matches!(task.status, Status::Active | Status::Queued | Status::Pausing)
        && (task.details.phase.as_deref() == Some("scanning")
            || task.total_bytes == 0
            || task.transferred_bytes == 0);
    Display {
        detail,
        ratio,
        indeterminate,
    }
}

pub(super) fn bar_frozen(task: &SftpTransferItem) -> bool {
    matches!(task.status, Status::Pausing | Status::Paused | Status::Interrupted)
        || task.details.phase.as_deref() == Some("pausing")
}

pub(super) fn fill_color(
    task: &SftpTransferItem,
    indeterminate: bool,
    accent: Hsla,
    danger: Hsla,
) -> Hsla {
    if task.status == Status::Failed {
        danger
    } else if bar_frozen(task) {
        rgb(0xf59e0b).into()
    } else if indeterminate {
        accent.opacity(0.6)
    } else {
        accent
    }
}

pub(super) fn bar(
    task: &SftpTransferItem,
    progress: &Display,
    accent: Hsla,
    secondary: Hsla,
    muted: Hsla,
    danger: Hsla,
) -> AnyElement {
    let selector = format!("tc-progress-{}", task.id);
    let fill_id = SharedString::from(format!("tc-progress-fill-{}", task.id));
    let fill_color = fill_color(task, progress.indeterminate, accent, danger);
    let fill =
        div()
            .h_full()
            .rounded_full()
            .bg(fill_color)
            .w(relative(if progress.indeterminate {
                1.
            } else {
                progress.ratio
            }));
    let painted = if progress.indeterminate && !bar_frozen(task) {
        fill.with_animation(
            fill_id,
            Animation::new(std::time::Duration::from_secs(2)).repeat(),
            |el, t| el.opacity(1. - 0.5 * (1. - (2. * t - 1.).abs())),
        )
        .into_any_element()
    } else {
        fill.into_any_element()
    };
    let percent = if progress.indeterminate {
        "…".into()
    } else if task.total_bytes > 0 || task.details.known_empty || task.status == Status::Completed {
        format!("{:.1}%", progress.ratio * 100.)
    } else {
        "—".into()
    };
    div()
        .mt(px(8.))
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .id(SharedString::from(selector.clone()))
                .debug_selector(move || selector.clone())
                .role(Role::ProgressIndicator)
                .aria_label(task.file_name.clone())
                .aria_min_numeric_value(0.)
                .aria_max_numeric_value(100.)
                .when(!progress.indeterminate, |d| {
                    d.aria_numeric_value((progress.ratio as f64 * 100.).round())
                })
                .h(px(6.))
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .rounded_full()
                .bg(secondary)
                .child(painted),
        )
        .child(
            div()
                .w(px(48.))
                .flex_shrink_0()
                .text_right()
                .font_family(PROGRESS_FONT)
                .text_size(px(10.))
                .line_height(px(15.))
                .text_color(muted)
                .child(percent),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::sftp::state::{SftpTransferDirection, TransferDetails};

    #[::core::prelude::v1::test]
    fn discovery_uses_file_counts_and_unknown_totals_pulse_only_while_active() {
        let msg = Messages::for_locale("en");
        let mut task = SftpTransferItem {
            id: "folder".into(),
            file_name: "folder".into(),
            source_path: "/a".into(),
            target_path: "/b".into(),
            source_label: String::new(),
            target_label: String::new(),
            direction: SftpTransferDirection::Upload,
            status: Status::Active,
            total_bytes: 40,
            transferred_bytes: 0,
            speed_bytes_per_sec: 0,
            error: None,
            details: TransferDetails {
                is_directory: true,
                progress_mode: Some("files".into()),
                phase: Some("scanning".into()),
                ..Default::default()
            },
        };
        let scanned = display(&task, msg);
        assert_eq!(scanned.detail, "0 done · 40 found");
        assert!(scanned.indeterminate);
        task.details.phase = None;
        task.transferred_bytes = 3;
        let moving = display(&task, msg);
        assert_eq!(moving.detail, "3 done · 40 found");
        assert_eq!(moving.ratio, 3. / 40.);
        assert!(!moving.indeterminate);
        task.status = Status::Completed;
        assert_eq!(display(&task, msg).detail, "40 files");
        assert_eq!(display(&task, msg).ratio, 1.);
        task.details.progress_mode = Some("bytes".into());
        assert_eq!(display(&task, msg).detail, "3 Bytes / 40 Bytes");
        task.status = Status::Active;
        task.total_bytes = 0;
        assert!(display(&task, msg).indeterminate);
        task.status = Status::Interrupted;
        assert!(!display(&task, msg).indeterminate);
        let accent = rgb(0x3b82f6).into();
        let danger = rgb(0xef4444).into();
        assert_eq!(fill_color(&task, false, accent, danger), rgb(0xf59e0b).into());
        task.status = Status::Paused;
        task.details.phase = Some("pausing".into());
        assert!(bar_frozen(&task));
        assert_eq!(fill_color(&task, false, accent, danger), rgb(0xf59e0b).into());
        task.status = Status::Active;
        task.details.phase = None;
        task.total_bytes = 0;
        assert_eq!(
            fill_color(&task, true, accent, danger),
            accent.opacity(0.6)
        );
        task.status = Status::Failed;
        assert_eq!(fill_color(&task, false, accent, danger), danger);
        task.status = Status::Completed;
        task.total_bytes = 40;
        task.transferred_bytes = 40;
        assert_eq!(fill_color(&task, false, accent, danger), accent);
    }
}
