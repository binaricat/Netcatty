use super::*;
use super::transfer_queue::{ROW_TOOLTIP_DELAY, target_link::TransferTextTip};
use netcatty_ui::i18n::Messages;
use std::ops::Range;

#[derive(Clone, Copy)]
pub(super) struct TransferChildrenState {
    pub(super) can_toggle: bool,
    pub(super) expanded: bool,
    pub(super) cleanup_warnings: usize,
}

impl TransferChildrenState {
    pub(super) fn new(children: &[&SftpTransferItem], expanded: bool) -> Self {
        Self {
            can_toggle: !children.is_empty(),
            expanded,
            cleanup_warnings: children
                .iter()
                .filter(|c| {
                    c.status == SftpTransferStatus::Completed
                        && c.details.warning.as_deref().is_some_and(|w| !w.is_empty())
                })
                .count(),
        }
    }
}

const CHILD_ROW_H: f32 = 28.0;
const CHILD_VIRTUALIZE_THRESHOLD: usize = 80;

pub(super) fn group<'a>(
    state: &'a SftpWorkspaceState,
    parents: &[&'a SftpTransferItem],
) -> HashMap<&'a str, Vec<&'a SftpTransferItem>> {
    let mut groups: HashMap<_, Vec<_>> = HashMap::new();
    let parents: HashMap<_, _> = parents.iter().map(|t| (t.id.as_str(), *t)).collect();
    for child in &state.transfers {
        let Some(id) = child.details.parent_id.as_deref() else {
            continue;
        };
        let Some(parent) = parents.get(id) else {
            continue;
        };
        if child.status == SftpTransferStatus::Cancelled || child.details.dismissed_child {
            continue;
        }
        if child.status == SftpTransferStatus::Completed
            && child.details.warning.as_deref().is_none_or(str::is_empty)
            && parent.details.is_directory
            && parent.details.progress_mode.as_deref() == Some("files")
            && parent.status.is_in_flight()
        {
            continue;
        }
        groups.entry(id).or_default().push(child);
    }
    state
        .collapsed_transfer_parents
        .borrow_mut()
        .retain(|id| !parents.contains_key(id.as_str()) || groups.contains_key(id.as_str()));
    for (id, children) in &mut groups {
        if state.transfer_children_expanded(id) {
            children.sort_by_key(|t| std::cmp::Reverse(t.details.start_time));
        }
    }
    groups
}

pub(super) fn transfer_children_toggle<V: 'static>(
    id: String,
    file_name: &str,
    expanded: bool,
    tokens: &NetcattyTokens,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.secondary;
    let label = netcatty_ui::i18n::Messages::current(cx).text(if expanded {
        "sftp.transfers.collapseChildList"
    } else {
        "sftp.transfers.expandChildList"
    });
    div()
        .id(SharedString::from(format!("sftp-tx-children-toggle-{id}")))
        .debug_selector(|| format!("sftp-tx-children-toggle-{id}"))
        .role(Role::Button)
        .aria_label(format!("{label}: {file_name}"))
        .focusable().tab_index(0)
        .focus_visible(move |s| s.bg(hover_bg).text_color(fg))
        .aria_expanded(expanded)
        .tooltip_show_delay(ROW_TOOLTIP_DELAY)
        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(label).build(w, cx))
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(tokens.border.alpha(0.6))
        .bg(tokens.secondary.alpha(0.6))
        .px(px(6.0))
        .py(px(2.0))
        .text_size(px(10.0))
        .line_height(px(15.0))
        .text_color(muted)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg).text_color(fg))
        .on_click(cx.listener(move |view, _, window, cx| {
            cx.stop_propagation();
            on_action(
                view,
                SftpAction::ToggleTransferChildren(id.clone()),
                window,
                cx,
            );
        }))
        .child(label)
        .child(
            Icon::new(if expanded {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            })
            .size(px(10.0)),
        )
}

fn row_range(count: usize, offset: f32, height: f32) -> Range<usize> {
    if count <= CHILD_VIRTUALIZE_THRESHOLD {
        return 0..count;
    }
    let first = (offset.max(0.) / CHILD_ROW_H).floor() as usize;
    let last = ((offset + height).max(0.) / CHILD_ROW_H).ceil() as usize;
    first.saturating_sub(8).min(count)..(last + 9).min(count)
}

fn visible(scroll: &ScrollHandle, index: usize, count: usize) -> Range<usize> {
    let bounds = scroll.bounds();
    let offset = scroll.bounds_for_item(index).map_or(0., |item| {
        (bounds.top() - item.top() - scroll.offset().y).as_f32()
    });
    let h = bounds.size.height.as_f32();
    row_range(
        count,
        offset,
        if h > 0. {
            h
        } else {
            state::SFTP_TRANSFER_QUEUE_MAX_HEIGHT
        },
    )
}

pub(super) fn render<V: 'static>(
    tokens: &NetcattyTokens,
    state: &SftpWorkspaceState,
    scroll: &ScrollHandle,
    parent_id: &str,
    children: &[&SftpTransferItem],
    conflicts: &HashMap<&str, &state::SftpConflictItem>,
    index: usize,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let scroll = scroll.clone();
    let count = children.len();
    let range = visible(&scroll, index, count);
    div()
        .on_children_prepainted({
            let previous = range.clone();
            move |_, window, _| {
                if previous != visible(&scroll, index, count) {
                    window.on_next_frame(|w, _| w.refresh());
                }
            }
        })
        .id(SharedString::from(format!("sftp-tx-children-{parent_id}")))
        .w_full()
        .flex_shrink_0()
        .border_t_1()
        .border_color(tokens.border.alpha(0.30))
        .bg(tokens.background.alpha(0.30))
        .h(px(1. + count as f32 * CHILD_ROW_H))
        .pt(px(range.start as f32 * CHILD_ROW_H))
        .children(children[range].iter().enumerate().map(|(i, child)| {
            render_transfer_child_row(
                tokens,
                child,
                state.transfer_child_name_width,
                i == 0,
                conflicts.contains_key(child.id.as_str()),
                child.details.confirm_pause && state.user_paused.contains(parent_id),
                on_action.clone(),
                cx,
            )
        }))
        .into_any_element()
}

fn render_transfer_child_row<V: 'static>(
    tokens: &NetcattyTokens,
    item: &SftpTransferItem,
    name_width: f32,
    first: bool,
    conflict: bool,
    parent_paused: bool,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let messages = Messages::current(cx);
    let has_known_total = item.total_bytes > 0 || (item.details.known_empty && item.transferred_bytes == 0);
    let indeterminate = item.status == SftpTransferStatus::Active && !has_known_total;
    let ratio = item.progress_ratio();
    let percent = (ratio * 100.0).round().clamp(0.0, 100.0) as u8;
    let in_flight = matches!(
        item.status,
        SftpTransferStatus::Queued | SftpTransferStatus::Active
    );
    let active_like = item.status == SftpTransferStatus::Active;
    let paused_like = matches!(
        item.status,
        SftpTransferStatus::Pausing | SftpTransferStatus::Paused | SftpTransferStatus::Interrupted
    );
    let resuming = item.reconnecting();
    let scanning = item.details.phase.as_deref() == Some("scanning") && in_flight;
    let bytes_display = if (active_like || paused_like) && has_known_total {
        Some(format!(
            "{} / {}",
            format_transfer_bytes(item.transferred_bytes),
            format_transfer_bytes(item.total_bytes)
        ))
    } else if active_like || paused_like {
        Some(format_transfer_bytes(item.transferred_bytes))
    } else if item.status == SftpTransferStatus::Completed && has_known_total {
        Some(format_transfer_bytes(item.total_bytes))
    } else {
        None
    };
    let overlay = if item.status == SftpTransferStatus::Pausing && !item.pause_failed() {
        messages.text("sftp.transferCenter.status.pausing").to_owned()
    } else if resuming {
        messages
            .text("sftp.transferCenter.status.resuming")
            .to_owned()
    } else if scanning {
        messages
            .text("sftp.transferCenter.phase.scanning")
            .to_owned()
    } else if indeterminate {
        messages.text("sftp.transfer.preparing").to_owned()
    } else if let Some(bytes) = bytes_display {
        if has_known_total {
            format!("{bytes} • {percent}%")
        } else {
            bytes
        }
    } else if has_known_total {
        format!("{percent}%")
    } else {
        "...".to_owned()
    };
    let (fill, width) = if indeterminate {
        (muted.alpha(0.35), 1.0)
    } else {
        let color: Hsla = match item.status {
            SftpTransferStatus::Completed => Hsla::from(rgb(0x10b981)).alpha(0.8),
            SftpTransferStatus::Failed => tokens.destructive.alpha(0.7),
            SftpTransferStatus::Cancelled => muted.alpha(0.45),
            SftpTransferStatus::Pausing | SftpTransferStatus::Paused | SftpTransferStatus::Interrupted => {
                Hsla::from(rgb(0xf59e0b)).alpha(0.8)
            }
            _ => tokens.primary,
        };
        (color, ratio)
    };
    let progress_cell = match item
        .details
        .warning
        .as_deref()
        .filter(|text| !text.is_empty() && item.status == SftpTransferStatus::Completed)
    {
        Some(message) => {
            let color = if tokens.resolved_mode == crate::theme::ResolvedThemeMode::Dark {
                rgb(0xfbbf24)
            } else {
                rgb(0xd97706)
            };
            global_center::transfer_warning(&item.id, message, true, color.into())
        }
        None => div()
            .relative()
            .h_full()
            .overflow_hidden()
            .border_1()
            .border_color(tokens.border.alpha(0.6))
            .bg(tokens.secondary.alpha(0.7))
            .child(div().h_full().w(relative(width)).bg(fill))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(8.0))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .whitespace_nowrap()
                            .text_size(px(10.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(fg)
                            .child(overlay),
                    ),
            )
            .into_any_element(),
    };

    let id = item.id.clone();
    use global_center::Command;
    let pause = Command::Pause.action(item, conflict)
        .filter(|_| active_like || item.pause_failed());
    let resume = Command::Resume.action(item, conflict)
        .filter(|_| paused_like && !parent_paused);
    let mut actions = div()
        .w(px(if pause.is_some() && resume.is_some() { 84. } else { 56. }))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(4.0))
        .children(transfer_queue::pending_control(item, tokens, messages));
    let mut button = |name: &str, icon, label: &'static str, tone, action| {
        tx_ctrl_btn_tone(
            format!("sftp-tx-child-{name}-{id}"),
            icon,
            &item.file_name,
            label,
            tone,
            tokens,
            action,
            on_action.clone(),
            cx,
        )
        .into_any_element()
    };
    if let Some(action) = pause {
        actions = actions.child(button(
            "pause",
            IconName::Pause,
            "sftp.transferCenter.pause",
            muted,
            action,
        ));
    }
    if let Some(action) = resume {
        actions = actions.child(button(
            "resume",
            IconName::Play,
            "sftp.transferCenter.resume",
            muted,
            action,
        ));
    }
    if let Some(action) = Command::Retry.action(item, conflict) {
        actions = actions.child(button(
            "retry",
            IconName::RefreshCw,
            "sftp.transfers.retryAction",
            muted,
            action,
        ));
    }
    if let Some(action) = Command::Cancel.action(item, conflict) {
        actions = actions.child(button(
            "cancel",
            IconName::X,
            "common.cancel",
            tokens.destructive,
            action,
        ));
    } else if item.can_dismiss() {
        actions = actions.child(button(
            "dismiss",
            IconName::X,
            "sftp.transfers.dismissAction",
            muted,
            SftpAction::DismissTransfer(id.clone()),
        ));
    }
    let name_tooltip = SharedString::from(item.file_name.clone());
    let ui = to_ui_tokens(tokens);
    let resize = messages.text("sftp.transfers.resizeNameColumn");
    let resize_id = format!("sftp-tx-child-resize-{id}");
    let focus = tokens.primary.alpha(0.5);
    div()
        .id(SharedString::from(format!("sftp-tx-child-{id}")))
        .w_full()
        .h(px(CHILD_ROW_H))
        .flex_shrink_0()
        .border_t_1()
        .border_color(tokens.border.alpha(0.20))
        .bg(tokens.background.alpha(0.20))
        .px(px(12.0))
        .flex()
        .flex_row()
        .items_stretch()
        .child(
            div()
                .w(px(24.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .text_color(muted)
                .child(
                    Icon::new(if item.details.is_directory {
                        IconName::FolderUp
                    } else {
                        IconName::File
                    })
                    .size(px(12.0)),
                ),
        )
        .child(
            div()
                .w(px(name_width))
                .flex_shrink_0()
                .min_w_0()
                .flex()
                .items_center()
                .pr(px(8.0))
                .child(
                    div()
                        .id(SharedString::from(format!("sftp-tx-child-name-{id}")))
                        .min_w_0()
                        .truncate()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(fg.alpha(0.9))
                        .debug_selector(|| format!("sftp-tx-child-name-{id}"))
                        .tooltip_show_delay(ROW_TOOLTIP_DELAY)
                        .tooltip(move |_, cx| {
                            cx.new(|_| TransferTextTip { field: "sftp-tx-child-name", text: name_tooltip.clone(), ui }).into()
                        })
                        .child(item.file_name.clone()),
                ),
        )
        .child(
            div()
                .id(SharedString::from(resize_id.clone()))
                .debug_selector(move || resize_id.clone())
                .role(Role::Splitter)
                .aria_orientation(Orientation::Vertical)
                .aria_label(resize)
                .aria_min_numeric_value(f64::from(SFTP_TRANSFER_CHILD_NAME_MIN_W))
                .aria_max_numeric_value(f64::from(SFTP_TRANSFER_CHILD_NAME_MAX_W))
                .aria_numeric_value(f64::from(name_width))
                .aria_numeric_value_step(10.)
                .w(px(10.0))
                .h_full()
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .cursor_col_resize()
                .text_color(muted.alpha(0.35))
                .hover(move |s| s.text_color(fg.alpha(0.70)))
                .focusable()
                .tab_stop(first)
                .focus_visible(move |s| s.border_1().border_color(focus).text_color(fg))
                .tooltip_show_delay(ROW_TOOLTIP_DELAY)
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(resize).build(w, cx)
                })
                .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                    ResizeLayoutGlobal::begin_drag(
                        window.window_handle().window_id(),
                        ResizeTarget::SftpTransferChildName,
                        ev.position,
                        name_width,
                        0.0,
                        cx,
                    );
                })
                .on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
                    let step = if event.keystroke.modifiers.shift {
                        40.0
                    } else {
                        10.0
                    };
                    let next = match event.keystroke.key.as_str() {
                        "left" => Some(name_width - step),
                        "right" => Some(name_width + step),
                        "home" => Some(SFTP_TRANSFER_CHILD_NAME_MIN_W),
                        "end" => Some(SFTP_TRANSFER_CHILD_NAME_MAX_W),
                        _ => None,
                    };
                    if let Some(width) = next {
                        cx.stop_propagation();
                        window.prevent_default();
                        on_action(
                            view,
                            SftpAction::SetTransferChildNameWidth(width),
                            window,
                            cx,
                        );
                    }
                }))
                .child(Icon::new(IconName::GripVertical).size(px(10.0))),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .child(progress_cell),
        )
        .child(actions)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::row_range;

    #[test]
    fn queue_virtualization_uses_the_parent_viewport_with_overscan() {
        assert_eq!(row_range(80, 500., 168.), 0..80);
        assert_eq!(row_range(81, 0., 168.), 0..15);
        assert_eq!(row_range(20_000, 28_000., 168.), 992..1015);
        assert_eq!(row_range(8_000, 28. * 7999., 168.), 7991..8000);
        assert_eq!(row_range(81, 28000., 168.), 81..81);
    }
}
