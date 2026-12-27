//! GlobalSftpTransferCenter.tsx, for transfers reported by the live controller.
#[cfg(target_os = "macos")]
const PROGRESS_FONT: &str = "Menlo";
#[cfg(not(target_os = "macos"))]
const PROGRESS_FONT: &str = crate::theme::MONO_FONT_FAMILY;
mod cache;
mod commands;
mod conflict;
mod folders;
mod pause_display;
pub(super) use conflict::render as conflict_actions;
pub(super) use folders::warning as transfer_warning;
pub(super) mod progress;
use progress::status_key;
use super::state::{
    SftpAction, SftpConflictResolution as Resolution, SftpTransferDirection, SftpTransferItem,
    SftpTransferStatus as Status, SftpWorkspaceState,
};
use crate::chrome::{i18n::Messages, overlays::OverlayAction};
use crate::theme::NetcattyTokens;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_ui::prelude::Z_POPOVER;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bucket {
    All,
    Active,
    Queued,
    Paused,
    Attention,
    Completed,
}
impl Bucket {
    const TABS: [(Self, &'static str); 6] = [
        (Self::All, "sftp.transferCenter.bucket.all"),
        (Self::Active, "sftp.transferCenter.bucket.active"),
        (Self::Queued, "sftp.transferCenter.bucket.queued"),
        (Self::Paused, "sftp.transferCenter.bucket.paused"),
        (Self::Attention, "sftp.transferCenter.bucket.attention"),
        (Self::Completed, "sftp.transferCenter.bucket.completed"),
    ];
    pub fn includes(self, status: Status) -> bool {
        self == Self::All || self == Self::for_status(status)
    }

    fn for_status(status: Status) -> Self {
        match status {
            Status::Active | Status::Pausing => Self::Active,
            Status::Queued => Self::Queued,
            Status::Paused => Self::Paused,
            Status::Failed | Status::Attention | Status::Interrupted => Self::Attention,
            Status::Completed | Status::Cancelled => Self::Completed,
        }
    }
}

#[derive(PartialEq, Eq)]
pub struct Badge {
    pub count: usize,
    pub attention: bool,
}

fn bucket_for(t: &SftpTransferItem) -> Bucket {
    if t.status == Status::Queued && t.details.reconnect_required {
        Bucket::Attention
    } else {
        Bucket::for_status(t.status)
    }
}
pub fn badge(items: &[SftpTransferItem]) -> Badge {
    Badge {
        count: items
            .iter()
            .filter(|t| t.details.parent_id.is_none())
            .filter(|t| {
                matches!(
                    t.status,
                    Status::Queued | Status::Active | Status::Pausing | Status::Paused | Status::Interrupted
                )
            })
            .count(),
        attention: items.iter().any(|t| {
            t.details.parent_id.is_none()
                && ((t.details.reconnect_required
                    && !matches!(t.status, Status::Completed | Status::Cancelled))
                    || bucket_for(t) == Bucket::Attention)
        }),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Prioritize,
    Pause,
    Resume,
    Retry,
    Cancel,
    CancelAll,
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn completed_and_cancelled_transfers_clear_stale_reconnect_badges() {
    let mut row = SftpWorkspaceState::seeded_for_test().transfers.remove(0);
    row.details.parent_id = None;
    row.details.reconnect_required = true;
    row.status = Status::Queued;
    let queued = badge(&[row.clone()]);
    assert_eq!(queued.count, 1);
    assert!(queued.attention);
    for status in [Status::Completed, Status::Cancelled] {
        row.status = status;
        let finished = badge(&[row.clone()]);
        assert_eq!(finished.count, 0);
        assert!(!finished.attention, "terminal status must not retain a reconnect badge");
    }
    row.status = Status::Failed;
    row.details.reconnect_required = false;
    assert!(badge(&[row]).attention);
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn reconnect_paused_download_distinguishes_fresh_retry_from_resume() {
    let mut row = SftpWorkspaceState::seeded_for_test().transfers.remove(0);
    row.direction = SftpTransferDirection::Download;
    row.details.is_directory = false;
    row.details.parent_id = None;
    row.details.checkpoint_bytes = Some(1024);
    row.status = Status::Interrupted;
    assert!(Command::Retry.action(&row, false).is_none());
    assert!(matches!(Command::Resume.action(&row, false), Some(SftpAction::RetryTransfer(_))));
    row.status = Status::Failed;
    assert!(matches!(Command::Retry.action(&row, false), Some(SftpAction::RestartFailedFile(_))));
    assert!(matches!(Command::Resume.action(&row, false), Some(SftpAction::RetryTransfer(_))));
    row.status = Status::Paused;
    row.details.is_directory = true;
    row.details.reconnect_required = false;
    assert!(matches!(Command::Resume.action(&row, false), Some(SftpAction::ResumeTransfer(_))));
    row.details.reconnect_required = true;
    assert!(row.can_retry());
    assert!(matches!(Command::Resume.action(&row, false), Some(SftpAction::RetryTransfer(_))));
    row.status = Status::Failed;
    row.direction = SftpTransferDirection::Upload;
    assert!(matches!(Command::Retry.action(&row, false), Some(SftpAction::RetryTransfer(_))));
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn reconnecting_task_allows_cancel_before_the_first_queued_progress() {
    let mut row = SftpWorkspaceState::seeded_for_test().transfers.remove(0);
    row.details.reconnect_required = true;
    row.status = Status::Queued;
    row.error = None;
    row.details.is_directory = false;
    assert_eq!(status_key(&row), "sftp.transferCenter.status.resuming");
    assert!(Command::Pause.action(&row, false).is_none());
    assert!(Command::Prioritize.action(&row, false).is_none());
    assert!(Command::Cancel.action(&row, false).is_some());
    row.details.reconnect_required = false;
    assert!(Command::Pause.action(&row, false).is_some());
    assert!(Command::Prioritize.action(&row, false).is_some());
}

// Electron retryFromCheckpoint.ts: only a lost upload session keeps the
// previous checkpoint on Retry. Explicit Resume still validates the prefix.
fn upload_lost_session(item: &SftpTransferItem) -> bool {
    if item.direction != SftpTransferDirection::Upload {
        return false;
    }
    let error = item.error.as_deref().unwrap_or_default().to_ascii_lowercase();
    [
        "sftp channel closed", "sftp session lost", "err_sftp_channel_closed",
        "econnreset", "econnaborted", "epipe", "not connected", "no response from server",
        "keepalive timeout", "socket hang up", "client-socket",
        "connection lost", "connection closed", "connection reset",
    ].iter().any(|pattern| error.contains(pattern))
}

use netcatty_sftp_core::bytes::format_file_size as file_size;

fn byte_detail(task: &SftpTransferItem) -> Option<String> {
    if task.total_bytes > 0 {
        Some(format!(
            "{} / {}",
            file_size(task.transferred_bytes),
            file_size(task.total_bytes)
        ))
    } else if task.transferred_bytes > 0 {
        Some(file_size(task.transferred_bytes))
    } else {
        None
    }
}

fn progress_detail(task: &SftpTransferItem) -> String {
    let mut parts: Vec<_> = byte_detail(task).into_iter().collect();
    if task.status == Status::Active && task.speed_bytes_per_sec > 0 {
        parts.push(format!("{}/s", file_size(task.speed_bytes_per_sec)));
        let remaining = task.total_bytes.saturating_sub(task.transferred_bytes);
        let seconds = remaining.div_ceil(task.speed_bytes_per_sec);
        if task.speed_bytes_per_sec >= 1024 && (1..=48 * 3600).contains(&seconds) {
            parts.push(if seconds >= 3600 {
                format!("{}h {}m", seconds / 3600, (seconds / 60) % 60)
            } else if seconds >= 60 {
                format!("{}m {}s", seconds / 60, seconds % 60)
            } else {
                format!("{seconds}s")
            });
        }
    }
    parts.join(" · ")
}
// Parent rows share the narrow popover with several action buttons. Keep the
// full error, path and progress available even when a column is truncated.
fn row_text(id: String, text: String) -> Stateful<Div> {
    let text = SharedString::from(text);
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .min_w_0()
        .truncate()
        .role(Role::Label)
        .aria_label(text.clone())
        .child(text.clone())
        .tooltip(move |w, cx| {
            let text = text.clone();
            gpui_kit::component::tooltip::Tooltip::element(move |_, _| {
                div()
                    .max_w(px(384.))
                    .whitespace_normal()
                    .debug_selector(|| "tc-row-text-tooltip".into())
                    .child(text.clone())
            }).build(w, cx)
        })
}

struct TransferListState {
    layout: ListState,
    ids: Vec<(String, bool, bool, folders::ChildLayout, bool)>,
}
impl TransferListState {
    fn update(&mut self, next: Vec<(String, bool, bool, folders::ChildLayout, bool)>) {
        let prefix = self
            .ids
            .iter()
            .zip(&next)
            .take_while(|(a, b)| a == b)
            .count();
        let suffix = self.ids[prefix..]
            .iter()
            .rev()
            .zip(next[prefix..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        if prefix + suffix != self.ids.len() || prefix + suffix != next.len() {
            self.layout.splice(
                prefix..self.ids.len() - suffix,
                next.len() - prefix - suffix,
            );
            self.ids = next;
        }
    }
}

fn display_label<'a>(
    label: &str,
    key: &str,
    local: &str,
    host_label: &impl Fn(&str) -> Option<&'a str>,
) -> String {
    let value = if label.is_empty() { key } else { label };
    if value == super::state::LOCAL_FS_KEY {
        return local.to_owned();
    }
    if value.starts_with("host:") || value.starts_with("dedicated-resume:") {
        return crate::runtime::sftp_runtime::transfer_host_id(value)
            .as_deref().and_then(host_label).unwrap_or_default().to_owned();
    }
    label.to_owned()
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn transfer_display_labels_hide_endpoint_ids_and_keep_existing_friendly_names() {
    let lookup = |id: &str| (id == "alpha").then_some("Alpha Lab");
    let key = "host:alpha#sftp=abc#sidebar=one#drop=two";
    assert_eq!(display_label(key, "", "Local", &lookup), "Alpha Lab");
    assert_eq!(display_label("", key, "Local", &lookup), "Alpha Lab");
    assert_eq!(display_label(&format!("dedicated-resume:id:{key}"), "", "Local", &lookup), "Alpha Lab");
    assert_eq!(display_label("host:missing#sftp=abc", "", "Local", &lookup), "");
    assert_eq!(display_label("Old name", key, "Local", &lookup), "Old name");
    assert_eq!(display_label("local", "", "Local", &lookup), "Local");
}

pub fn render<'a, V: 'static>(
    tokens: &NetcattyTokens,
    state: &SftpWorkspaceState,
    host_label: impl Fn(&str) -> Option<&'a str>,
    selected: Bucket,
    expanded: &HashSet<String>,
    show_background: bool,
    trigger: Option<Bounds<Pixels>>,
    window: &mut Window,
    on_action: impl Fn(&mut V, OverlayAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let items = &state.transfers;
    let conflicts: HashMap<_, _> = state.conflict_index().into_iter()
        .map(|(id, item)| (id.to_owned(), item.clone())).collect();
    let msg = Messages::current(cx);
    let muted = tokens.muted_foreground;
    let accent = tokens.primary;
    let fg = tokens.foreground;
    let danger = tokens.destructive;
    let hover = tokens.muted;
    let secondary = tokens.secondary;
    let width = px(460.).min((window.viewport_size().width - px(24.)).max(px(1.)));
    let action_owner = cx.weak_entity();
    let dispatch = on_action.clone();
    let batch_dispatch = on_action.clone();
    let batch_owner = action_owner.clone();
    let footer_button = move |id: &'static str, label: String, action: OverlayAction| {
        let cb = dispatch.clone();
        let owner = action_owner.clone();
        let clear = matches!(action, OverlayAction::ClearTransferHistory);
        div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Button)
            .aria_label(label.clone())
            .h(px(24.))
            .px(px(12.))
            .flex()
            .items_center()
            .rounded(px(4.))
            .text_size(px(10.))
            .text_color(fg)
            .cursor_pointer()
            .focusable()
            .tab_index(0)
            .focus_visible(move |s| s.bg(hover))
            .hover(move |s| s.bg(hover))
            .on_click(move |_, w, cx| {
                let _ = owner.update(cx, |v, cx| cb(v, action.clone(), w, cx));
            })
            .when(clear, |b| {
                b.child(Icon::new(IconName::Trash).size(px(11.)).mr(px(4.)))
            })
            .child(div().min_w_0().truncate().child(label))
    };
    let batch_button = move |id: String,
                             label: &'static str,
                             icon: IconName,
                             available: bool,
                             color: Hsla,
                             action: OverlayAction| {
        let cb = batch_dispatch.clone();
        let owner = batch_owner.clone();
        div()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id.clone())
            .role(Role::Button)
            .aria_label(msg.text(label))
            .h(px(28.))
            .px(px(12.))
            .flex()
            .items_center()
            .rounded(px(6.))
            .text_size(px(12.))
            .text_color(color)
            .when(!available, |b| b.opacity(0.5))
            .when(available, |b| {
                b.cursor_pointer().focusable().tab_index(0)
                    .focus_visible(move |s| s.bg(hover))
                    .hover(move |s| s.bg(hover))
                    .on_click(move |_, w, cx| {
                        let _ = owner.update(cx, |v, cx| cb(v, action.clone(), w, cx));
                    })
            })
            .child(Icon::new(icon).size(px(12.)).mr(px(4.)))
            .child(msg.text(label))
    };
    let mut header = div()
        .flex()
        .items_center()
        .justify_between()
        .px(px(16.))
        .py(px(12.))
        .border_b_1()
        .border_color(tokens.border.opacity(0.6))
        .child(
            div()
                .flex_1()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(msg.text("sftp.transferCenter.title")),
        );
    let mut commands = div().flex().flex_wrap().justify_end().gap(px(4.));
    for (cmd, id, key, icon, color) in [
        (Command::Pause, "tc-batch-Pause", "sftp.transferCenter.pauseAll", IconName::Pause, fg),
        (Command::Resume, "tc-batch-Resume", "sftp.transferCenter.resumeAll", IconName::Play, fg),
        (Command::CancelAll, "tc-batch-Cancel", "sftp.transferCenter.cancelAll", IconName::X, danger),
    ] {
        commands = commands.child(batch_button(
            id.to_owned(),
            key,
            icon,
            items
                .iter()
                .any(|t| cmd.batch_eligible(t, conflicts.contains_key(&t.id))),
            color,
            OverlayAction::TransferCommand(cmd, None),
        ));
    }
    header = header.child(commands);
    let mut tabs = div()
        .id("tc-buckets")
        .role(Role::TabList)
        .aria_label(msg.text("sftp.transferCenter.title"))
        .flex()
        .w_full()
        .px(px(8.))
        .pt(px(4.));
    for (bucket, key) in Bucket::TABS {
        let cb = on_action.clone();
        let count = items
            .iter()
            .filter(|t| {
                t.details.parent_id.is_none() && (bucket == Bucket::All || bucket_for(t) == bucket)
            })
            .count();
        let id = format!("tc-bucket-{bucket:?}");
        tabs = tabs.child(
            div()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id.clone())
                .role(Role::Tab)
                .focusable()
                .tab_index(0)
                .focus_visible(move |s| s.bg(hover))
                .when(bucket != selected, |b| b.hover(move |s| s.text_color(fg.alpha(0.80))))
                .aria_selected(bucket == selected)
                .aria_label(msg.text(key))
                .relative()
                .flex_1()
                .min_w_0()
                .flex()
                .justify_center()
                .items_center()
                .gap(px(4.))
                .px(px(6.))
                .py(px(8.))
                .text_size(px(11.))
                .line_height(px(16.5))
                .cursor_pointer()
                .text_color(if bucket == selected { accent } else { muted })
                .when(bucket == selected, |b| {
                    let underline = format!("tc-bucket-underline-{bucket:?}");
                    b.font_weight(FontWeight::MEDIUM).child(
                        div()
                            .debug_selector(move || underline.clone())
                            .absolute()
                            .left(px(4.))
                            .right(px(4.))
                            .bottom_0()
                            .h(px(2.))
                            .rounded_full()
                            .bg(accent),
                    )
                })
                .on_click(cx.listener(move |v, _, w, cx| {
                    cb(v, OverlayAction::TransferBucket(bucket), w, cx)
                }))
                .child(div().min_w_0().truncate().child(msg.text(key)))
                .when(count > 0, |b| {
                    b.child(
                        div()
                            .text_size(px(10.))
                            .opacity(0.8)
                            .child(count.to_string()),
                    )
                }),
        );
    }
    let height = px(460.).min((window.viewport_size().height - px(170.)).max(px(64.)));
    let group_cache = window.use_keyed_state("sftp-tc-group-cache", cx, |_, _| {
        cache::TransferCenterGroupingCache::default()
    });
    let grouped = group_cache.update(cx, |c, _| {
        c.resolve(items, selected, show_background).clone()
    });
    let mut children: HashMap<String, Vec<SftpTransferItem>> =
        HashMap::with_capacity(grouped.child_indices.len());
    for (parent, idxs) in &grouped.child_indices {
        children.insert(
            parent.clone(),
            idxs.iter().map(|&i| items[i].clone()).collect(),
        );
    }
    let local = msg.text("sftp.pane.local");
    let mut filtered: Vec<SftpTransferItem> = grouped
        .parent_indices
        .iter()
        .map(|&idx| {
            let mut task = items[idx].clone();
            let conflict = conflicts.get(&task.id);
            task.source_label = display_label(
                &task.source_label,
                conflict.map_or("", |c| &c.source_fs_key),
                local,
                &host_label,
            );
            task.target_label = display_label(
                &task.target_label,
                conflict.map_or_else(
                    || task.details.target_connection_id.as_deref().unwrap_or_default(),
                    |c| &c.target_fs_key,
                ),
                local,
                &host_label,
            );
            task
        })
        .collect();
    let frozen = pause_display::freeze(&mut filtered, &children, window, cx);
    let background_count = grouped.background_count;
    let completed_count = if show_background {
        filtered.len()
    } else {
        filtered.len() + background_count
    };
    let empty = filtered.is_empty();
    let expanded = expanded.clone();
    let warning_color = if tokens.resolved_mode == crate::theme::ResolvedThemeMode::Dark {
        rgb(0xfbbf24)
    } else {
        rgb(0xd97706)
    }
    .into();
    let owner = cx.weak_entity();
    let conflict_owner = owner.clone();
    let conflict_dispatch = on_action.clone();
    let conflict_tokens = crate::ui_bridge::to_ui_tokens(tokens);
    let title_owner = owner.clone();
    let title_dispatch = on_action.clone();
    let row_dispatch = on_action.clone();
    let row_button = move |id: String,
                           label: &'static str,
                           icon: IconName,
                           color: Hsla,
                           action: OverlayAction| {
        let cb = row_dispatch.clone();
        let owner = owner.clone();
        let name = msg.text(label);
        div()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id.clone())
            .role(Role::Button)
            .aria_label(name)
            .focusable()
            .tab_index(0)
            .focus_visible(move |s| s.bg(hover))
            .size(px(32.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .rounded(px(4.))
            .text_color(color)
            .hover(move |s| s.bg(hover))
            .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(name).build(w, cx))
            .child(Icon::new(icon).size(px(13.)))
            .on_click(move |_, w, cx| {
                let _ = owner.update(cx, |v, cx| cb(v, action.clone(), w, cx));
            })
    };
    let border = tokens.border;
    let row_sizes = if filtered.len() > 20 {
        filtered
            .iter()
            .map(|t| {
                let child_layout = folders::layout(
                    children.get(&t.id).map_or(&[], Vec::as_slice),
                    frozen.get(&t.id),
                    expanded.contains(&t.id),
                    t.status,
                );
                (
                    t.id.clone(),
                    t.error.is_some(),
                    super::parent_warning(t, msg).is_some(),
                    child_layout,
                    conflicts.contains_key(&t.id),
                )
            })
            .collect()
    } else {
        Vec::new()
    };
    let row = move |t: &SftpTransferItem| {
        let id = format!("tc-row-{}", t.id);
        let conflict = conflicts.get(&t.id);
        let child_tasks = children.get(&t.id).filter(|_| t.details.is_directory);
        let open = expanded.contains(&t.id);
        let mut controls = div().flex_shrink_0().flex().items_center().gap(px(2.));
        if child_tasks.is_some() {
            controls = controls.child(row_button(
                format!("tc-expand-{}", t.id),
                if open {
                    "sftp.transfers.collapseChildren"
                } else {
                    "sftp.transfers.expandChildren"
                },
                if open {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                },
                muted,
                OverlayAction::ToggleTransferChildren(t.id.clone()),
            ));
        }
        controls = controls.children(progress::pending_control(t, accent, msg));
        for (cmd, key, icon) in [
            (Command::Pause, "sftp.transferCenter.pause", IconName::Pause),
            (
                Command::Resume,
                "sftp.transferCenter.resume",
                IconName::Play,
            ),
            (Command::Prioritize, "sftp.transferCenter.prioritize", IconName::ArrowUp),
            (Command::Retry, "sftp.transfers.retryAction", IconName::RefreshCw),
            (Command::Cancel, "common.cancel", IconName::X),
        ] {
            // Queued files can be moved to the next slot, without pausing the active writer.
            if matches!(cmd, Command::Pause) && t.status == Status::Queued {
                continue;
            }
            if cmd.action(t, conflict.is_some()).is_some() {
                controls = controls.child(row_button(
                    format!("tc-{cmd:?}-{}", t.id),
                    key,
                    icon,
                    if matches!(cmd, Command::Cancel) {
                        danger
                    } else {
                        fg
                    },
                    OverlayAction::TransferCommand(cmd, Some(t.id.clone())),
                ));
            }
        }
        if t.can_dismiss() {
            controls = controls.child(row_button(
                format!("tc-dismiss-{}", t.id),
                "sftp.transfers.dismissAction",
                IconName::Trash,
                fg,
                OverlayAction::DismissTransfer(t.id.clone()),
            ));
        }
        controls = controls.child(row_button(
            format!("tc-copy-{}", t.id),
            "sftp.transfers.copyTargetPath",
            IconName::ClipboardCopy,
            fg,
            OverlayAction::CopyTransferPath(t.target_path.clone()),
        ));
        if !t.is_imported_history() {
        controls = controls.child(row_button(
            format!("tc-open-{}", t.id),
            "sftp.transfers.openTargetFolder",
            IconName::FolderOpen,
            fg,
            OverlayAction::OpenTransferTarget(t.id.clone()),
        ));
        }
        let title_owner = title_owner.clone();
        let title_dispatch = title_dispatch.clone();
        let title_task = t.id.clone();
        let title_selector = format!("tc-title-{}", t.id);
        let progress = progress::display(t, msg);
        let endpoint = |label: &str, path: &str| {
            if label.is_empty() { path.to_owned() } else { format!("{label}: {path}") }
        };
        let path_line = format!("{} → {}", endpoint(&t.source_label, &t.source_path), endpoint(&t.target_label, &t.target_path));
        div()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id.clone())
            .px(px(12.))
            .py(px(10.))
            .border_b_1()
            .border_color(border.opacity(0.4))
            .hover(move |row| row.bg(hover.opacity(0.3)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .size(px(28.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.))
                            .bg(hover)
                            .text_color(muted)
                            .child(
                                Icon::new(if t.details.is_directory {
                                    IconName::FolderUp
                                } else if matches!(
                                    t.direction,
                                    super::state::SftpTransferDirection::Download
                                ) {
                                    IconName::Download
                                } else {
                                    IconName::Upload
                                })
                                .size(px(15.)),
                            ),
                    )
                    .child(
                        div()
                            .id(SharedString::from(title_selector.clone()))
                            .debug_selector(move || title_selector.clone())
                            .when(!t.is_imported_history(), |el|el.role(Role::Button)
                            .focusable()
                            .tab_index(0)
                            .aria_label(format!("{}: {}", msg.text("sftp.transfers.openTargetFolder"), t.file_name))
                            .focus_visible(move |s| s.bg(hover))
                            .cursor_pointer()
                            .on_click(move |_, w, cx| {
                                let _ = title_owner.update(cx, |v, cx| {
                                    title_dispatch(
                                        v,
                                        OverlayAction::OpenTransferTarget(title_task.clone()),
                                        w,
                                        cx,
                                    )
                                });
                            }))
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().flex().min_w_0().items_center().gap(px(6.))
                                .child(row_text(format!("tc-name-{}", t.id), t.file_name.clone())
                                    .text_size(px(12.)).line_height(px(16.)).font_weight(FontWeight::MEDIUM))
                                .when(t.details.background, |line| line.child(
                                    div().flex_shrink_0().rounded(px(4.)).bg(hover).text_color(muted)
                                        .px(px(4.)).py(px(2.)).text_size(px(9.)).line_height(px(12.))
                                        .debug_selector(|| "tc-background-badge".into())
                                        .child(msg.text("sftp.transferCenter.background")),
                                )))
                            .child(row_text(format!("tc-path-{}", t.id), path_line)
                                .mt(px(2.)).text_size(px(10.)).line_height(px(15.)).text_color(muted)),
                    )
                    .child(controls),
            )
            .child(progress::bar(t, &progress, accent, secondary, muted, danger))
            .child(
                div()
                    .mt(px(4.))
                    .flex()
                    .min_w_0()
                    .justify_between()
                    .gap(px(12.))
                    .text_size(px(10.))
                    .line_height(px(15.))
                    .text_color(muted)
                    .child(
                        row_text(format!("tc-status-{}", t.id),
                            t.error.as_ref().filter(|e| !e.is_empty())
                                .or_else(|| t.details.pause_failure.as_ref().filter(|e| !e.is_empty()))
                                .cloned().unwrap_or_else(|| msg.text(status_key(t)).to_string()))
                            .flex_1()
                            .when(
                                matches!(t.status, Status::Failed | Status::Attention) || t.pause_failed(),
                                |d| d.text_color(danger),
                            ),
                    )
                    .when(!progress.detail.is_empty(), |d| {
                        d.child(row_text(format!("tc-detail-{}", t.id), progress.detail)
                            .font_family(PROGRESS_FONT))
                    }),
            )
            .when_some(
                super::parent_warning(t, msg),
                |b, warning| b.child(folders::warning(&t.id, &warning, false, warning_color)),
            )
            .when_some(child_tasks, |b, tasks| {
                b.child(folders::children(
                    &t.id,
                    tasks, frozen.get(&t.id),
                    open,
                    t.status,
                    msg,
                    muted,
                    hover,
                    accent,
                    warning_color,
                    border,
                    secondary,
                ))
            })
            .when_some(conflict, |row, item| {
                let prompt = t.details.prompt.clone();
                let owner = conflict_owner.clone();
                let dispatch = conflict_dispatch.clone();
                row.child(conflict_actions(item, &conflict_tokens, msg, move |action, window, cx| {
                    let _ = owner.update(cx, |view, cx| {
                        let action = if let Some(p) = &prompt { SftpAction::ForConflict(p.clone(), Box::new(action)) } else { action };
                        dispatch(view, OverlayAction::TransferConflict(action), window, cx);
                    });
                }))
            })
            .into_any_element()
    };
    let mut list = div()
        .id(SharedString::from(format!("global-sftp-transfer-list-{selected:?}-{show_background}")))
        .debug_selector(|| "global-sftp-transfer-list".into())
        .max_h(height);
    if filtered.len() > 20 {
        let saved = window.use_keyed_state(
            SharedString::from(format!("global-transfers-{selected:?}-{show_background}")),
            cx,
            |_, _| TransferListState {
                layout: ListState::new(0, ListAlignment::Top, px(448.)),
                ids: Vec::new(),
            },
        );
        let layout = saved.update(cx, |s, _| {
            s.update(row_sizes);
            s.layout.clone()
        });
        list = list.child(
            gpui_kit::list(layout, move |i, _, _| row(&filtered[i]))
                .h(height)
                .w_full(),
        );
    } else {
        list = list.overflow_y_scroll().children(filtered.iter().map(row));
    }
    if empty {
        let icon = if badge(items).attention && !matches!(selected, Bucket::All | Bucket::Attention)
        {
            IconName::CircleAlert
        } else {
            IconName::ArrowDownUp
        };
        list = list.child(
            div()
                .id("tc-empty")
                .debug_selector(|| "tc-empty".into())
                .h(px(160.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .text_size(px(12.))
                .text_color(muted)
                .child(Icon::new(icon).size(px(22.)))
                .child(msg.text("sftp.transferCenter.empty")),
        );
    }
    let show_clear = selected == Bucket::Completed && completed_count > 0;
    let footer = (background_count > 0 || show_clear).then(|| {
        div()
            .debug_selector(|| "tc-footer".into())
            .flex()
            .items_center()
            .px(px(12.))
            .py(px(8.))
            .when(background_count > 0, |row| {
                let label = if show_background {
                    msg.text("sftp.transferCenter.hideBackground").to_string()
                } else {
                    msg.format(
                        "sftp.transferCenter.showBackground",
                        &[("count", &background_count.to_string())],
                    )
                };
                row.child(
                    footer_button("tc-background", label, OverlayAction::ToggleBackgroundTransfers)
                        .min_w_0()
                        .aria_expanded(show_background),
                )
            })
            .child(div().flex_1())
            .when(show_clear, |row| {
                row.child(
                    footer_button(
                        "tc-clear",
                        msg.text("sftp.transferCenter.clear").to_owned(),
                        OverlayAction::ClearTransferHistory,
                    )
                    .flex_shrink_0(),
                )
            })
    });
    let close = on_action.clone();
    let close_context = on_action.clone();
    let target = trigger
        .map(|b| b.bottom_right())
        .unwrap_or(point(window.viewport_size().width - px(12.), px(32.)));
    deferred(
        div()
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, _, w, cx| close(v, OverlayAction::CloseAll, w, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |v, _, w, cx| close_context(v, OverlayAction::CloseAll, w, cx)),
            )
            .child(
                anchored()
                    .anchor(Anchor::TopRight)
                    .position(point(target.x, target.y + px(5.)))
                    .snap_to_window_with_margin(px(12.))
                    .child(
                        div()
                            .id("global-sftp-transfer-center")
                            .debug_selector(|| "global-sftp-transfer-center".into())
                            .w(width)
                            .rounded(px(8.))
                            .overflow_hidden()
                            .border_1()
                            .border_color(tokens.border.opacity(0.6))
                            .shadow_md()
                            .bg(tokens.popover)
                            .text_color(fg)
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .child(header)
                            .child(tabs)
                            .child(list)
                            .children(footer),
                    ),
            ),
    )
    .with_priority(Z_POPOVER)
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn retry_preserves_only_upload_session_loss_checkpoints_and_resume_is_explicit() {
    let mut row = SftpWorkspaceState::seeded_for_test().transfers.remove(0);
    row.status = Status::Failed;
    row.direction = SftpTransferDirection::Upload;
    row.details.is_directory = false;
    row.details.parent_id = None;
    row.details.checkpoint_bytes = Some(40);
    for text in ["SFTP channel closed", "read ECONNABORTED", "ERR_SFTP_CHANNEL_CLOSED",
                 "SFTP pipelined upload failed: socket hang up", "client-socket", "read ECONNRESET",
                 "connection lost"] {
        row.error = Some(text.into());
        assert!(matches!(Command::Retry.action(&row, false), Some(SftpAction::RetryTransfer(_))));
    }
    assert!(Command::Retry.action(&row, true).is_none());
    row.details.retryable = Some(false);
    assert!(Command::Retry.action(&row, false).is_none());
    assert!(Command::Resume.action(&row, false).is_some());
    row.details.retryable = None;
    for direction in [SftpTransferDirection::RemoteToRemote, SftpTransferDirection::LocalCopy, SftpTransferDirection::Download] {
        row.direction = direction;
        assert!(matches!(Command::Retry.action(&row, false), Some(SftpAction::RestartFailedFile(_))));
    }
    row.direction = SftpTransferDirection::Upload;
    row.error = Some("permission denied".into());
    assert!(matches!(Command::Retry.action(&row, false), Some(SftpAction::RestartFailedFile(_))));
    assert!(matches!(Command::Resume.action(&row, false), Some(SftpAction::RetryTransfer(_))));
    row.status = Status::Pausing;
    assert!(Command::Resume.action(&row, false).is_none());
}
