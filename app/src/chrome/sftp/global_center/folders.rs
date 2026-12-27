use super::*;
use gpui_kit::base::SelectableText;
use gpui_kit::component::tooltip::Tooltip;

#[cfg(test)]
mod warning_tests;

fn warning_tip(text: SharedString, window: &mut Window, cx: &mut App) -> AnyView {
    let focus = cx.focus_handle();
    Tooltip::element(move |window, _| {
        div()
            .id("warning-full-text")
            .track_focus(&focus)
            .tab_stop(false)
            .debug_selector(|| "tc-warning-full-text".into())
            .max_w((window.viewport_size().width - px(64.)).clamp(px(1.), px(420.)))
            .text_size(px(12.))
            .line_height(px(18.))
            .whitespace_normal()
            .child(SelectableText::new("warning", text.clone()))
    }).build(window, cx)
}

#[derive(IntoElement)]
struct CompactWarning {
    id: SharedString,
    row: Stateful<Div>,
    text: SharedString,
}

impl RenderOnce for CompactWarning {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // A tracked handle owns the tab stop, overriding the element default.
        let focus = window.use_keyed_state(self.id, cx, |_, cx| cx.focus_handle().tab_stop(true));
        let handle = focus.read(cx).clone();
        let row = self.row.track_focus(&handle);
        if handle.is_focused(window) && window.last_input_was_keyboard() {
            row.child(deferred(
                anchored()
                    .anchor(Anchor::BottomLeft)
                    .snap_to_window_with_margin(px(8.))
                    .child(warning_tip(self.text, window, cx)),
            ).with_priority(Z_POPOVER + 1))
        } else {
            row.tooltip_show_delay(std::time::Duration::from_millis(300))
                .hoverable_tooltip(move |window, cx| warning_tip(self.text.clone(), window, cx))
        }
    }
}

#[derive(IntoElement)]
struct SelectableWarning {
    id: SharedString,
    row: Stateful<Div>,
}

impl RenderOnce for SelectableWarning {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Inherit the active window selection scope. A private inactive scope rejects drags.
        let focus = window.use_keyed_state(self.id, cx, |_, cx| cx.focus_handle());
        self.row.track_focus(focus.read(cx)).tab_stop(false)
    }
}

pub(in crate::chrome::sftp) fn warning(id: &str, message: &str, compact: bool, color: Hsla) -> AnyElement {
    let selector = format!("tc-warning-{id}");
    let text_selector = selector.clone();
    let tooltip = SharedString::from(message.to_owned());
    let row = div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .aria_label(message.to_owned())
        .min_w_0()
        .w_full()
        .flex()
        .items_start()
        .gap(px(4.))
        .text_size(px(10.))
        .text_color(color)
        .child(
            Icon::new(IconName::TriangleAlert)
                .size(px(12.))
                .mt(px(2.))
                .flex_shrink_0(),
        )
        .child(
            div()
                .debug_selector(move || format!("{text_selector}-text"))
                .min_w_0()
                .when(compact, |d| d.truncate().flex_1())
                .when(!compact, |d| d.flex_1().whitespace_normal())
                .when(compact, |d| d.child(tooltip.clone()))
                .when(!compact, |d| d.child(SelectableText::new("warning", tooltip.clone()))),
        );
    if compact {
        CompactWarning {
            id: SharedString::from(format!("tc-warning-focus-{id}")),
            row,
            text: tooltip,
        }.into_any_element()
    } else {
        SelectableWarning { id: SharedString::from(id.to_owned()), row }.into_any_element()
    }
}

fn child_detail(task: &SftpTransferItem, msg: Messages) -> String {
    byte_detail(task).unwrap_or_else(|| msg.text(status_key(task)).to_string())
}

// Only structural changes invalidate measured heights in the virtual parent list.
// Progress ticks move the fill without replacing the row or its scroll anchor.
#[derive(PartialEq)]
pub(super) enum ChildLayout {
    Expanded(usize, bool),
    Compact(usize, usize, bool),
}

pub(super) fn layout(
    tasks: &[SftpTransferItem],
    frozen: Option<&Vec<SftpTransferItem>>,
    open: bool,
    status: Status,
) -> ChildLayout {
    let warning = tasks.iter().any(has_warning);
    if open {
        return ChildLayout::Expanded(tasks.len().min(8), warning);
    }
    if matches!(status, Status::Active | Status::Pausing) {
        let current = summaries(frozen.map_or(tasks, Vec::as_slice));
        let bars = current.iter().filter(|t| t.total_bytes > 0).count();
        return ChildLayout::Compact(current.len(), bars, warning);
    }
    ChildLayout::Compact(0, 0, warning)
}

fn has_warning(t: &SftpTransferItem) -> bool {
    t.status == Status::Completed && t.details.warning.as_ref().is_some_and(|w| !w.is_empty())
}

fn compact_row(
    task: &SftpTransferItem,
    msg: Messages,
    muted: Hsla,
    track: Hsla,
    fill: Hsla,
) -> AnyElement {
    let id = format!("tc-compact-{}", task.id);
    let bar = format!("{id}-track");
    let progress = format!("{id}-fill");
    div()
        .debug_selector(move || id.clone())
        .min_w_0()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .text_size(px(10.))
                .line_height(px(15.))
                .text_color(muted)
                .child(row_text(format!("tc-compact-name-{}", task.id), task.file_name.clone()).flex_1())
                .child(div().flex_shrink_0().font_family(PROGRESS_FONT).child(child_detail(task, msg))),
        )
        .when(task.total_bytes > 0, |el| {
            el.child(
                div()
                    .debug_selector(move || bar.clone())
                    .mt(px(2.))
                    .h(px(4.))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(track)
                    .child(
                        div()
                            .debug_selector(move || progress.clone())
                            .h_full()
                            .w(relative(task.progress_ratio()))
                            .rounded_full()
                            .bg(fill.alpha(0.8)),
                    ),
            )
        })
        .into_any_element()
}

fn child_row(
    task: &SftpTransferItem,
    msg: Messages,
    muted: Hsla,
    hover: Hsla,
    accent: Hsla,
    amber: Hsla,
) -> AnyElement {
    let id = format!("tc-child-{}", task.id);
    let tip = SharedString::from(if task.target_path.is_empty() {
        task.file_name.clone()
    } else {
        task.target_path.clone()
    });
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .flex()
        .h(px(24.))
        .max_h(px(24.))
        .w_full()
        .min_w_0()
        .items_center()
        .gap(px(8.))
        .px(px(4.))
        .rounded(px(4.))
        .text_size(px(10.))
        .text_color(muted)
        .hover(move |row| row.bg(hover.alpha(0.4)))
        .child(
            div()
                .id(SharedString::from(format!("tc-child-name-{}", task.id)))
                .flex_1()
                .min_w_0()
                .truncate()
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
                })
                .child(task.file_name.clone()),
        )
        .child(
            match task
                .details
                .warning
                .as_ref()
                .filter(|text| !text.is_empty() && task.status == Status::Completed)
            {
                Some(notice) => div()
                    .flex_1()
                    .min_w_0()
                    .child(warning(&task.id, notice, true, amber))
                    .into_any_element(),
                None => {
                    div()
                        .flex_shrink_0()
                        .font_family(PROGRESS_FONT)
                        .child(child_detail(task, msg))
                        .into_any_element()
                }
            },
        )
        .when(task.status == Status::Active, |row| {
            let spinner = format!("tc-child-spinner-{}", task.id);
            row.child(
                div()
                    .debug_selector(move || spinner.clone())
                    .flex_shrink_0()
                    .child(progress::spinner(10., accent)),
            )
        })
        .into_any_element()
}

pub(super) fn children(
    id: &str,
    tasks: &[SftpTransferItem],
    frozen: Option<&Vec<SftpTransferItem>>,
    open: bool,
    parent_status: Status,
    msg: Messages,
    muted: Hsla,
    hover: Hsla,
    accent: Hsla,
    amber: Hsla,
    border: Hsla,
    secondary: Hsla,
) -> AnyElement {
    let warnings = tasks
        .iter()
        .filter(|t| has_warning(t))
        .count();
    let mut container = div().min_w_0().when(warnings > 0, |d| {
        let selector = format!("tc-folder-warnings-{id}");
        d.child(
            div()
                .debug_selector(move || selector.clone())
                .mt(px(4.))
                .text_size(px(10.))
                .text_color(amber)
                .child(msg.format(
                    "sftp.transfers.cleanupWarnings",
                    &[("count", &warnings.to_string())],
                )),
        )
    });
    if open {
        let height = px(tasks.len().min(8) as f32 * 24.);
        let list_id = SharedString::from(format!("tc-folder-list-{id}"));
        let selector = list_id.to_string();
        let mut list = div()
            .id(list_id.clone())
            .debug_selector(move || selector.clone())
            .h(height)
            .min_w_0();
        if tasks.len() > 20 {
            let tasks = tasks.to_vec();
            list = list.child(
                uniform_list(list_id, tasks.len(), move |range, _, _| {
                    range
                        .map(|i| child_row(&tasks[i], msg, muted, hover, accent, amber))
                        .collect()
                })
                .h_full()
                .w_full(),
            );
        } else {
            list = list
                .overflow_y_scroll()
                .children(tasks.iter().map(|t| child_row(t, msg, muted, hover, accent, amber)));
        }
        container = container.child(
            div()
                .mt(px(8.))
                .pt(px(8.))
                .border_t_1()
                .border_color(border.opacity(0.4))
                .child(list),
        );
    } else if matches!(parent_status, Status::Active | Status::Pausing) {
        let rows = summaries(frozen.map_or(tasks, Vec::as_slice));
        let pause_color: Hsla = rgb(0xf59e0b).into();
        if !rows.is_empty() {
            container = container.child(
                div()
                    .mt(px(6.))
                    .pl(px(8.))
                    .border_l_2()
                    .border_color(if frozen.is_some() { pause_color.alpha(0.4) } else { accent.alpha(0.3) })
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .children(rows.into_iter().map(|task| {
                        let paused = frozen.is_some() || matches!(task.status, Status::Pausing | Status::Paused);
                        compact_row(task, msg, muted, secondary, if paused { pause_color } else { accent })
                    })),
            );
        }
    }
    container.into_any_element()
}

pub(super) fn summaries(tasks: &[SftpTransferItem]) -> Vec<&SftpTransferItem> {
    let mut live = tasks
        .iter()
        .filter(|t| matches!(t.status, Status::Active | Status::Pausing))
        .peekable();
    if live.peek().is_some() {
        live.take(2).collect()
    } else {
        tasks.iter().filter(|t| t.status == Status::Queued).take(2).collect()
    }
}
