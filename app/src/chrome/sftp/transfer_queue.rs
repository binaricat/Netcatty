pub(super) mod target_link;
pub(super) const ROW_TOOLTIP_DELAY: std::time::Duration = std::time::Duration::from_millis(300);
#[cfg(test)]
mod cancel_tests;
mod visible;
mod footer;
mod progress;
mod indicator;
pub(super) use progress::pending_control;
use super::*;

/// Resizable & collapsible bottom `SftpTransferQueue` drawer.
pub(super) fn render_transfer_queue<V: 'static>(
    tokens: &NetcattyTokens,
    ui_tokens: &UiTokens,
    state: &SftpWorkspaceState,
    viewport_height: f32,
    resize: crate::ui_bridge::ResizeSnapshot,
    sidebar: Option<(&str, Vec<&SftpTransferItem>)>,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let muted = tokens.muted_foreground;
    let messages = netcatty_ui::i18n::Messages::current(cx);
    // Both the terminal sidebar and the dual pane use the window height.
    // Keep the stored preference intact while the viewport is smaller.
    let is_dragging = resize.active_drag.is_some_and(|d| d.target == ResizeTarget::SftpTransferQueue);
    let current_height = if is_dragging {
        resize.dims.sftp_transfer_height
    } else {
        state.transfer_queue_height
    }
    .clamp(SFTP_TRANSFER_MIN_H, SFTP_TRANSFER_MAX_H)
    .min((viewport_height * 0.6).floor().max(SFTP_TRANSFER_MIN_H));
    let scoped = sidebar.is_some();
    let collapsed = !scoped && state.transfer_queue_collapsed;
    let handle = if scoped { &state.sidebar_transfer_scroll } else { &state.transfer_scroll };
    let (mut filtered, clear) = if let Some((key, parents)) = sidebar {
        (parents, SftpAction::ClearSidebarCompleted(key.to_owned()))
    } else {
        (state.transfers.iter().filter(|t| t.details.parent_id.is_none() && t.in_main_queue()).collect(),
         SftpAction::ClearCompletedTransfers)
    };
    let (active_count, has_clearable) = visible::header(state, &filtered);
    let header_height = if has_clearable { 33.0 } else { 30.0 };
    // At most five parents are shown. Only their child rows need virtualization.
    // Keep each child list a direct sibling so bounds_for_item measures its
    // actual origin even when a warning or conflict changes a parent height.
    let mut rows = Vec::<AnyElement>::new();
    if !collapsed {
        let conflicts = state.conflict_index();
        if !scoped {
            filtered.retain(|t| state.transfer_filter.matches(t.status)
                || state.transfer_filter == SftpTransferFilter::Failed && conflicts.contains_key(t.id.as_str()));
        }
        visible::limit_parents(state, &mut filtered);
        let groups = queue_children::group(state, &filtered);
        for item in filtered {
            let children = groups.get(item.id.as_str()).map_or(&[][..], Vec::as_slice);
            let expanded = state.transfer_children_expanded(&item.id);
            let conflict = conflicts.get(item.id.as_str()).copied();
            let reveal = state.queue_target(item, scoped).map(|_| SftpAction::RevealTransferFolder {
                id: item.id.clone(), sidebar: scoped,
            });
            rows.push(render_transfer_row(
                tokens, item, reveal, conflict.is_some(),
                TransferChildrenState::new(children, expanded), on_action.clone(), cx,
            ).into_any_element());
            if let Some(pending) = conflict.filter(|_| scoped) {
                let owner = cx.weak_entity();
                let actions = on_action.clone();
                rows.push(div().flex_shrink_0().px(px(10.)).pb(px(6.)).child(
                    global_center::conflict_actions(
                        pending, ui_tokens, messages,
                        move |action, window, cx| {
                            let _ = owner.update(cx, |view, cx| actions(view, action, window, cx));
                        },
                    ),
                ).into_any_element());
            }
            if expanded && !children.is_empty() {
                rows.push(queue_children::render(
                    tokens, state, handle, &item.id, children, &conflicts,
                    rows.len(), on_action.clone(), cx,
                ));
            }
        }
    }

    let on_clear = on_action.clone();
    let weak_clear = cx.weak_entity();

    let panel_height = if collapsed {
        36.0
    } else {
        current_height
    };

    div()
        .id(if scoped { "sp-sftp-transfer-queue" } else { "sftp-transfer-queue" })
        .debug_selector(move || if scoped {"sp-sftp-transfer-queue".into()} else {"sftp-transfer-queue".into()})
        .w_full()
        .h(px(panel_height))
        .flex_shrink_0()
        .bg(tokens.secondary.alpha(0.80))
        .border_t_1()
        .border_color(tokens.border.alpha(0.70))
        .flex()
        .flex_col()
        .overflow_hidden()
        // Root-window-captured pointer-drag resize handle bar
        .when(!collapsed, |this| {
            let hover_bar = tokens.primary.alpha(0.16);
            this.child(
                div()
                    .id("sftp-transfer-resize-bar")
                    .debug_selector(|| "sftp-transfer-resize-bar".into())
                    .w_full()
                    .h(px(12.0))
                    .flex_shrink_0()
                    .when(is_dragging, |el| el.bg(tokens.primary.alpha(0.22)))
                    .border_b_1()
                    .border_color(if is_dragging {
                        tokens.primary.alpha(0.65)
                    } else {
                        tokens.border.alpha(0.35)
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .role(Role::Splitter)
                    .aria_orientation(Orientation::Horizontal)
                    .aria_label(messages.text("sftp.transfers.dragToResize"))
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(
                            messages.text("sftp.transfers.dragToResize"),
                        ).build(window, cx)
                    })
                    .cursor_row_resize()
                    .text_color(if is_dragging {
                        tokens.primary
                    } else {
                        muted.alpha(0.75)
                    })
                    .hover(move |s| s.bg(hover_bar))
                    .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        ResizeLayoutGlobal::begin_drag(
                            window.window_handle().window_id(),
                            ResizeTarget::SftpTransferQueue,
                            ev.position,
                            current_height,
                            window.viewport_size().height.as_f32(),
                            cx,
                        );
                    })
                    .child(Icon::new(IconName::GripHorizontal).size(px(14.0))),
            )
        })
        // Electron `SftpTransferQueue` header: 11px "Transfers", active count in primary, Clear completed.
        .child(
            div()
                .id("sftp-transfer-queue-header")
                .w_full()
                .h(px(header_height))
                .flex_shrink_0()
                .px(px(12.0))
                .border_b_1()
                .border_color(tokens.border.alpha(0.40))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .text_size(px(11.0))
                .text_color(muted)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .font_weight(FontWeight::MEDIUM)
                        .child(messages.text("sftp.transfers"))
                        .when(active_count > 0, |el| {
                            el.child(
                                div()
                                    .ml(px(8.0))
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(tokens.primary)
                                    .child(format!("({})", messages.format(
                                        "sftp.transfers.active", &[("count", &active_count.to_string())],
                                    ))),
                            )
                        }),
                )
                .when(has_clearable, |el| {
                    el.child(
                        NcButton::new("sftp-tx-clear-completed", ui_tokens)
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::Xs)
                            .accessibility_label(messages.text("sftp.transfers.clearCompleted"))
                            .label(messages.text("sftp.transfers.clearCompleted"))
                            .on_click(move |_, window, cx| {
                                let _ = weak_clear.update(cx, |view, cx| {
                                    on_clear(view, clear.clone(), window, cx);
                                });
                            }),
                    )
                }),
        )
        // Transfer list body
        .when(!collapsed, |this| {
            if rows.is_empty() {
                this.child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .child(
                            div()
                                .id("sftp-transfer-list")
                                .size_full()
                                .flex()
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .child(
                                    div()
                                        .py(px(18.0))
                                        .text_size(px(12.0))
                                        .text_color(muted)
                                        .child("No transfers in this view"),
                                ),
                        ),
                )
            } else {
                let overflow = handle.max_offset().y > px(0.);
                let measured = handle.clone();
                let thumb = muted.alpha(0.35);
                let list = div()
                    .id("sftp-transfer-list")
                    .debug_selector(|| "sftp-transfer-list".into())
                    .size_full()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(handle)
                    .when(overflow, |el| el.pr(px(10.)))
                    .children(rows);
                this.child(div()
                    .relative().flex_1().min_h_0().w_full()
                    .on_children_prepainted(move |_, window, _| {
                        if overflow != (measured.max_offset().y > px(0.)) {
                            window.on_next_frame(|w, _| w.refresh());
                        }
                    })
                    .child(list)
                    .when(overflow, |el| el.child(
                        Scrollbar::vertical(handle)
                            .id("sftp-transfer-scrollbar")
                            .mode(ScrollbarMode::Always)
                            .styles(move |styles| styles
                                .track(|s| s.bg(Hsla::transparent_black()))
                                .thumb(move |s| s.bg(thumb).width(px(4.)).inset(px(3.)).radius(px(2.)))
                            ),
                    )))
            }
        })
}

/// Embedded transfer queue drawer for `SftpSidePanel` (`SftpSidePanel.tsx:2131-2139`, `sftp-183`).
pub(crate) fn render_scoped_transfer_queue<V: 'static>(
    tokens: &NetcattyTokens,
    state: &SftpWorkspaceState,
    key: &str,
    viewport_height: f32,
    resize: crate::ui_bridge::ResizeSnapshot,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Option<AnyElement> {
    let parents = state.sidebar_transfers(key);
    if parents.is_empty() {
        return None;
    }
    Some(render_transfer_queue(
        tokens, &to_ui_tokens(tokens), state, viewport_height, resize,
        Some((key, parents)), on_action, cx,
    ).into_any_element())
}

pub(crate) const ARCHIVE_CLEANUP_WARNING: &str = "sftp.transfers.archiveCleanupUnconfirmed";
pub(crate) const EXTRACTION_WARNING: &str = "sftp.transfers.extractionUnconfirmed";

pub(crate) const INTERRUPTED_EXTRACTION: &str = "sftp.transfers.extractionInterrupted";
pub(crate) fn publication_unknown(warning: Option<&str>) -> bool {
    matches!(warning.and_then(|w| w.split_once(':')), Some((PUBLICATION_UNKNOWN, _)))
}

pub(crate) const PUBLICATION_UNKNOWN: &str = "sftp.transfers.publicationUnknown";
pub(crate) const RETAINED_STAGE: &str = "sftp.transfers.stageRetained";
pub(crate) const UNKNOWN_EXTRACTION: &str = "sftp.transfers.extractionUnknown";
pub(crate) const UNPUBLISHED_STAGE: &str = "sftp.transfers.stageUnpublished";

pub(crate) fn cancelled_stage_warning(warning: &str) -> bool {
    matches!(warning.split_once(':'), Some((UNKNOWN_EXTRACTION | UNPUBLISHED_STAGE, _)))
}

pub(super) fn parent_warning(item: &SftpTransferItem, msg: crate::chrome::i18n::Messages) -> Option<String> {
    match (item.status, item.details.warning.as_deref()) {
        (SftpTransferStatus::Completed, Some(warning)) if !warning.is_empty() && !warning.starts_with(RETAINED_STAGE) => Some(warning.to_owned()),
        (SftpTransferStatus::Cancelled | SftpTransferStatus::Failed | SftpTransferStatus::Interrupted, Some(ARCHIVE_CLEANUP_WARNING)) => Some(msg.text(ARCHIVE_CLEANUP_WARNING).into()),
        (SftpTransferStatus::Cancelled, Some(EXTRACTION_WARNING)) => Some(msg.text(EXTRACTION_WARNING).into()),
        (status, Some(warning)) => {
            let (key, id) = warning.split_once(':')?;
            let key = match (status, key) {
                (SftpTransferStatus::Completed, RETAINED_STAGE) => RETAINED_STAGE,
                (SftpTransferStatus::Failed | SftpTransferStatus::Interrupted, INTERRUPTED_EXTRACTION) => INTERRUPTED_EXTRACTION,
                (SftpTransferStatus::Failed | SftpTransferStatus::Interrupted, PUBLICATION_UNKNOWN) => PUBLICATION_UNKNOWN,
                (SftpTransferStatus::Cancelled, UNKNOWN_EXTRACTION) => UNKNOWN_EXTRACTION,
                (SftpTransferStatus::Cancelled, UNPUBLISHED_STAGE) => UNPUBLISHED_STAGE,
                _ => return None,
            };
            let attempt = uuid::Uuid::parse_str(id).ok()?.simple();
            let stage = format!(".netcatty-compress-{attempt}.stage");
            Some(msg.format(key, &[("stage", &stage)]))
        }
        (SftpTransferStatus::Failed, None)
            if item.direction == SftpTransferDirection::Download
                && item.details.is_directory
                && item.details.parent_id.is_none()
                && item.transferred_bytes > 0 =>
        {
            Some(msg.text("sftp.transfers.childProgressHistory").into())
        }
        _ => None,
    }
}

pub(super) fn file_progress_summary(item: &SftpTransferItem) -> String {
    netcatty_sftp_core::bytes::file_progress_summary(
        item.transferred_bytes,
        item.total_bytes,
        item.details.known_empty,
        item.progress_percent(),
        item.status == SftpTransferStatus::Active,
        item.speed_bytes_per_sec,
    )
}

pub(super) fn render_transfer_row<V: 'static>(
    tokens: &NetcattyTokens,
    item: &SftpTransferItem,
    reveal: Option<SftpAction>,
    pending_conflict: bool,
    children: TransferChildrenState,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.foreground.alpha(0.05);
    let messages=crate::chrome::i18n::Messages::current(cx);
    let progress = progress::progress(item, messages);

    let pause = global_center::Command::Pause.action(item, pending_conflict)
        .filter(|_| item.status == SftpTransferStatus::Active || item.pause_failed());
    let cancel = global_center::Command::Cancel.action(item, pending_conflict);
    let id_dismiss = item.id.clone();
    let id_copy = item.id.clone();
    // The global center can also resume attention rows and failed checkpoints.
    // SftpTransferItem offers neither shortcut in the embedded queue.
    let resume = global_center::Command::Resume.action(item, pending_conflict)
        .filter(|_| matches!(item.status, SftpTransferStatus::Paused | SftpTransferStatus::Interrupted)
            || item.pause_failed());
    let retry = global_center::Command::Retry.action(item, pending_conflict);
    let on_pause = on_action.clone();
    let on_resume = on_action.clone();
    let on_cancel = on_action.clone();
    let on_retry = on_action.clone();
    let on_title = on_action.clone();
    let on_reveal = on_action.clone();
    let on_dismiss = on_action;
    let on_copy = on_dismiss.clone();
    let on_toggle_children = on_dismiss.clone();
    let cleanup_warning_text = (children.cleanup_warnings > 0).then(|| {
        crate::chrome::i18n::Messages::current(cx).format(
            "sftp.transfers.cleanupWarnings",
            &[("count", &children.cleanup_warnings.to_string())],
        )
    });

    let in_progress = matches!(
        item.status,
        SftpTransferStatus::Queued
            | SftpTransferStatus::Active
            | SftpTransferStatus::Pausing
            | SftpTransferStatus::Paused
            | SftpTransferStatus::Interrupted
    );
    let fill = in_progress.then(|| indicator::bar(item, &progress, tokens));

    let actions = div()
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .children(pending_control(item, tokens, messages))
        .when_some(pause, |el, action| {
            el.child(tx_ctrl_btn(
                format!("sftp-tx-pause-{}", item.id),
                IconName::Pause,
                &item.file_name,
                "sftp.transferCenter.pause",
                tokens,
                action,
                on_pause,
                cx,
            ))
        })
        .when_some(resume, |el, action| {
            el.child(tx_ctrl_btn(
                format!("sftp-tx-resume-{}", item.id),
                IconName::Play,
                &item.file_name,
                "sftp.transferCenter.resume",
                tokens,
                action,
                on_resume,
                cx,
            ))
        })
        .when_some(cancel, |el, action| {
            el.child(tx_ctrl_btn_tone(
                format!("sftp-tx-cancel-{}", item.id),
                IconName::X,
                &item.file_name,
                "common.cancel",
                tokens.destructive,
                tokens,
                action,
                on_cancel,
                cx,
            ))
        })
        .when_some(retry, |el, action| {
            el.child(tx_ctrl_btn(
                format!("sftp-tx-retry-{}", item.id),
                IconName::RotateCcw,
                &item.file_name,
                "sftp.transfers.retryAction",
                tokens,
                action,
                on_retry,
                cx,
            ))
        })
        .when_some(reveal.clone(), |el, action| {
            el.child(tx_ctrl_btn(
                format!("sftp-tx-open-{}", item.id),
                IconName::FolderOpen,
                &item.file_name,
                "sftp.transfers.openTargetFolder",
                tokens, action, on_reveal, cx,
            ))
        })
        .when(item.can_copy_target_path(), |el| {
            el.child(tx_ctrl_btn(
                format!("sftp-tx-copy-{}", item.id),
                IconName::ClipboardCopy,
                &item.file_name,
                "sftp.transfers.copyTargetPath",
                tokens,
                SftpAction::CopyTransferPath(id_copy),
                on_copy,
                cx,
            ))
        })
        .when(item.can_dismiss(), |el| {
            el.child(tx_ctrl_btn(
                format!("sftp-tx-dismiss-{}", item.id),
                IconName::X,
                &item.file_name,
                "sftp.transfers.dismissAction",
                tokens,
                SftpAction::DismissTransfer(id_dismiss),
                on_dismiss,
                cx,
            ))
        });

    div()
        .id(SharedString::from(format!("sftp-tx-row-{}", item.id)))
        .debug_selector(|| format!("sftp-tx-row-{}", item.id))
        .w_full()
        .flex_shrink_0()
        .border_t_1()
        .border_color(tokens.border.alpha(0.40))
        .bg(tokens.background.alpha(0.6))
        .px(px(12.0))
        .py(px(10.0))
        .flex()
        .flex_col()
        .hover(move |s| s.bg(hover_bg))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(
                    div()
                        .w(px(20.0))
                        .h(px(20.0))
                        .flex_shrink_0()
                        .relative()
                        .top(px(-1.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(indicator::icon(item, tokens)),
                )
                .child(target_link::title(item, reveal, tokens, on_title, cx))
                .when(children.can_toggle, |el| {
                    el.child(transfer_children_toggle(
                        item.id.clone(),
                        &item.file_name,
                        children.expanded,
                        tokens,
                        on_toggle_children,
                        cx,
                    ))
                })
                .when_some(progress.summary, |el, text| {
                    let selector = format!("sftp-tx-summary-{}", item.id);
                    el.child(
                        div()
                            .id(SharedString::from(selector.clone()))
                            .debug_selector(move || selector.clone())
                            .role(Role::Label)
                            .aria_label(text.clone())
                            .min_w_0()
                            .max_w(relative(0.5))
                            .truncate()
                            .text_right()
                            .text_size(px(10.0))
                            .font_family(MONO_FONT_FAMILY)
                            .text_color(muted)
                            .child(text),
                    )
                })
                .child(div().ml(px(4.0)).child(actions)),
        )
        .when_some(fill, |col, fill| {
            col.child(
                div()
                    .mt(px(8.0))
                    .ml(px(28.0))
                    .h(px(6.0))
                    .overflow_hidden()
                    .bg(tokens.secondary.alpha(0.8))
                    .child(fill),
            )
        })
        .children(footer::render(item, tokens, messages, cleanup_warning_text))
}

pub(super) fn tx_ctrl_btn<V: 'static>(
    id: String,
    icon: IconName,
    file_name: &str,
    label: &'static str,
    tokens: &NetcattyTokens,
    action: SftpAction,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    tx_ctrl_btn_tone(id, icon, file_name, label, tokens.muted_foreground, tokens, action, on_action, cx)
}

pub(super) fn tx_ctrl_btn_tone<V: 'static>(
    id: String,
    icon: IconName,
    file_name: &str,
    label: &'static str,
    tone: Hsla,
    tokens: &NetcattyTokens,
    action: SftpAction,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let ring = tokens.primary.alpha(0.5);
    let is_cancel = label == "common.cancel";
    let fg = if is_cancel { tokens.destructive } else { tokens.foreground };
    let hover_bg = tokens.foreground.alpha(0.08);
    let text = netcatty_ui::i18n::Messages::current(cx).text(label);
    // Interrupted transfers resume via RetryTransfer, so use the control role
    // rather than the transport command to distinguish Resume from Retry.
    let on_press = matches!(label, "sftp.transferCenter.pause" | "sftp.transferCenter.resume");
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .role(Role::Button)
        .aria_label(format!("{text}: {file_name}"))
        .focusable().tab_index(0)
        .focus_visible(move |s| s.text_color(fg).shadow(vec![
            BoxShadow::new(px(0.), px(0.), ring).spread_radius(px(1.))
        ]))
        .tooltip_show_delay(ROW_TOOLTIP_DELAY)
        .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(text).build(window, cx))
        .w(px(24.0))
        .h(px(24.0))
        .flex_shrink_0()
        .rounded(px(RADIUS_MD))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_color(tone)
        .hover(move |s| s.bg(hover_bg).text_color(fg))
        .when(on_press, |button| {
            let press = on_action.clone();
            let command = action.clone();
            button.on_mouse_down(MouseButton::Left, cx.listener(move |view, _, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                press(view, command.clone(), window, cx);
            }))
        })
        .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
            if on_press || is_cancel {
                window.prevent_default();
                cx.stop_propagation();
                if on_press && !event.is_keyboard() { return; }
            }
            on_action(view, action.clone(), window, cx);
        }))
        .child(Icon::new(icon).size(px(12.0)))
}

