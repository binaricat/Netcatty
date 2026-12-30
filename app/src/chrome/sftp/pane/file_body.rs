use super::*;
#[path = "connection_overlay.rs"]
mod connection_overlay;

pub(crate) fn render_sidebar_browser<V: 'static>(
    tokens: &NetcattyTokens,
    state: &SftpWorkspaceState,
    width: f32,
    editor_label: &str,
    allow_terminal_paths: bool,
    act: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Option<(AnyElement, AnyElement)> {
    let side = SftpPaneSide::Sidebar;
    let pane = state.pane(side);
    let tab = pane.active_tab()?;
    let menu = state.active_popover.as_ref().filter(|p| {
        matches!(
            p,
            SftpPopover::ContextMenu {
                side: SftpPaneSide::Sidebar,
                ..
            }
        )
    });
    let path_editor = render_path_row(tokens, state, side, tab, act.clone(), cx).into_any_element();
    // Keep a usable name track plus the row insets and the pane border.
    let narrow = width < 120. + COL_MODIFIED_W + COL_SIZE_W + COL_KIND_W + COL_OWNER_W + 34.;
    let columns = SftpColumnVisibility {
        modified: !narrow,
        file_type: !narrow,
        owner: !narrow,
        ..Default::default()
    };
    let header = render_column_header(tokens, state, side, tab, narrow, act.clone(), cx);
    let (files, overlay) = render_file_body(tokens, state, side, tab, columns, act.clone(), cx);
    Some((
        path_editor,
        div()
            .id("sftp-sidebar-file-body")
            .map(|body| file_filter_scope(body, side, state, act.clone(), cx))
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .when(tab.filter_focus.is_some(), |el| {
                el.child(render_filter_bar(tokens, side, tab, act.clone(), cx))
            })
            .child(header)
            .map(|body| {
                if tab.view_mode == SftpViewMode::Tree {
                    body.child(tree_region().child(files).children(overlay))
                } else {
                    body.child(files).children(overlay)
                }
            })
            .when_some(menu, |el, p| {
                el.child(sidebar_menu::render(
                    tokens,
                    state,
                    tab,
                    p,
                    editor_label,
                    allow_terminal_paths,
                    act,
                    cx,
                ))
            })
            .into_any_element(),
    ))
}

// SftpPaneTreeView owns its positioned root below the toolbar and filter.
// SftpPaneFileList is a fragment, so its overlays use the pane itself.
pub(super) fn tree_region() -> Div {
    div().relative().flex_1().min_h_0().flex().flex_col()
}

/// Keep keyboard navigation on the whole connected pane when a toolbar
/// action moves focus off the list. The terminal sidebar owns only its list.
pub(super) fn file_keyboard_scope<V: 'static>(
    element: Stateful<Div>,
    side: SftpPaneSide,
    state: &SftpWorkspaceState,
    tab: &SftpTabState,
    on_shortcut: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let paths = state.shortcut_paths(side);
    let has_modal = state.visible_modal().is_some();
    let has_menu = state.active_popover.is_some();
    let first = paths.last().cloned();
    let tree = tab.view_mode == SftpViewMode::Tree;
    let keyboard_directory = paths.len() == 1
        && first.as_ref().is_some_and(|path| {
            let parent = super::super::state::parent_posix_path(path);
            state.raw_entries(&tab.fs_key, &parent).iter().any(|e| {
                Some(e.name.as_str()) == netcatty_sftp_core::path::path_leaf(&path)
                    && e.is_navigable_dir()
            })
        });
    element
        .key_context("SftpFileScope")
        .on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
        use super::super::interactions::SftpShortcutCommand as Cmd;
        if has_modal || has_menu {
            return;
        }
        // The pane also contains path and filter inputs. Even unhandled
        // text editing keys must never fall through to file operations.
        if window
            .context_stack()
            .iter()
            .any(|ctx| ctx.contains("Input"))
        {
            return;
        }
        let key = &event.keystroke;
        if !key.modifiers.platform
            && !key.modifiers.control
            && !key.modifiers.alt
            && !key.modifiers.function
        {
            let value = key.key_char.as_deref().unwrap_or(&key.key);
            // KeyboardEvent.key.length counts UTF-16 code units. Emoji,
            // composed sequences and JS whitespace must not seed the query.
            if let Some(ch) = value.chars().next().filter(|ch| {
                value.len() == ch.len_utf8() && ch.len_utf16() == 1
                    && !ch.is_control() && !ch.is_whitespace() && *ch != '\u{feff}'
            }) {
                cx.stop_propagation();
                window.prevent_default();
                on_shortcut(view, SftpAction::Typeahead { side, key: ch }, window, cx);
                return;
            }
        }
        let chord =
            netcatty_terminal::input::shortcut_chord::shortcut_event(key, window.modifiers().shift);
        let Some(command) = super::super::shortcuts::command_for_event(&chord, cx) else {
            return;
        };
        // A matched file shortcut belongs to this pane even if the selection
        // cannot perform it. Do not fall through to an outer window binding.
        cx.stop_propagation();
        window.prevent_default();
        let action = match command {
            Cmd::MoveSelectionUp { extend } => SftpAction::MoveSelection {
                side,
                delta: -1,
                extend,
            },
            Cmd::MoveSelectionDown { extend } => SftpAction::MoveSelection {
                side,
                delta: 1,
                extend,
            },
            Cmd::SelectAll => SftpAction::SelectAllVisible(side),
            Cmd::Open => {
                // The terminal sidebar and main pane share Electron's list
                // shortcut. Enter navigates directories only, even when
                // double-click is configured to transfer files.
                if paths.len() != 1 || (!tree && !keyboard_directory) {
                    return;
                }
                let Some(path) = first.clone() else { return };
                if tree && keyboard_directory {
                    SftpAction::ToggleTreeDir {
                        side,
                        dir_path: path,
                    }
                } else if tree {
                    SftpAction::ActivateTreePath {
                        side,
                        entry_path: path,
                    }
                } else {
                    SftpAction::ActivateEntry {
                        side,
                        name: netcatty_sftp_core::path::path_leaf(&path)
                            .unwrap_or_default()
                            .into(),
                    }
                }
            }
            Cmd::Copy => SftpAction::CopySelected(side),
            Cmd::Cut => SftpAction::CutSelected(side),
            Cmd::Paste if super::super::shortcuts::is_native_paste(&event.keystroke) => {
                SftpAction::PasteNativeClipboard(side)
            }
            Cmd::Paste => SftpAction::PasteClipboard(side),
            Cmd::EnterSelectedDirectory if keyboard_directory => SftpAction::NavigateTo {
                side,
                path: first.clone().unwrap(),
            },
            Cmd::GoParent => SftpAction::NavigateUp(side),
            Cmd::NewFolder => SftpAction::OpenNewEntryModal {
                side,
                is_folder: true,
                tree_directory: None,
            },
            Cmd::Delete if !paths.is_empty() => SftpAction::OpenDeleteConfirm {
                side,
                targets: paths.clone(),
            },
            Cmd::Rename if paths.len() == 1 => SftpAction::OpenRenameModal {
                side,
                name: paths[0].clone(),
            },
            Cmd::FocusFilter => filter_shortcut_action(side, &chord, window, cx),
            Cmd::Refresh => SftpAction::RefreshPane(side),
            _ => return,
        };
        on_shortcut(view, action, window, cx);
    }))
}

/// Scrollable file table body for the list and directory tree.
pub(super) fn render_file_body<V: 'static>(
    tokens: &NetcattyTokens,
    state: &SftpWorkspaceState,
    side: SftpPaneSide,
    tab: &SftpTabState,
    column_visibility: SftpColumnVisibility,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> (AnyElement, Option<AnyElement>) {
    // Keep the last confirmed listing on screen during navigation, without
    // mutating the live request or letting an older response take ownership.
    let previous = (tab.loading && tab.toolbar_display_path() != tab.current_path).then(|| {
        let mut snapshot = tab.clone();
        snapshot.restore_directory();
        snapshot
    });
    let tab = previous.as_ref().unwrap_or(tab);
    let p = side.id_prefix();
    let menu_open = matches!(&state.active_popover, Some(SftpPopover::ContextMenu { side: owner, .. }) if *owner == side);
    let show_selection = tab.view_mode == SftpViewMode::Tree || side == SftpPaneSide::Sidebar || state.focused_side == side;
    let tree_rows = state.visible_tree_rows(tab);
    let parent_offset = usize::from(matches!(
        tree_rows.first(),
        Some(SftpVisibleRow::Entry { entry, .. }) if entry.name == ".."
    ));
    // Locate the single selection in the existing physical row pass. Loading,
    // error and parent rows consume space but are not keyboard targets.
    let target = if tab.view_mode == SftpViewMode::Tree && tab.selected_tree_paths.len() == 1 {
        use crate::chrome::sftp::state::{parent_posix_path, path_leaf};
        tab.selected_tree_paths.first().and_then(|path| {
            Some((parent_posix_path(path), path_leaf(path)?))
        })
    } else {
        None
    };
    let mut selected_row = None;
    let mut next_entry_idx = 0usize;
    let indexed_rows: Vec<(SftpVisibleRow, usize)> = tree_rows
        .into_iter()
        .enumerate()
        .map(|(raw_idx, row)| {
            let entry_idx = match &row {
                SftpVisibleRow::Entry { entry, parent_dir, .. } => {
                    if target.as_ref().is_some_and(|(parent, name)| {
                        entry.name == *name && parent_dir.as_ref() == parent.as_str()
                    }) {
                        selected_row = Some(raw_idx);
                    }
                    let idx = if raw_idx == 0 && parent_offset == 1 {
                        0
                    } else {
                        let out = next_entry_idx;
                        next_entry_idx += 1;
                        out
                    };
                    idx
                }
                SftpVisibleRow::TreeLoading { .. } | SftpVisibleRow::TreeError { .. } => raw_idx,
            };
            (row, entry_idx)
        })
        .collect();
    tab.reveal_tree_reflow(selected_row, indexed_rows.len());
    // A single tree drag has no click order to reconstruct. Reuse visibility
    // from the row pass instead of sorting and flattening the entire tree again.
    let selected_paths: std::sync::Arc<[String]> = if tab.view_mode != SftpViewMode::Tree {
        state.selected_paths_for_tab(tab).into()
    } else if tab.selected_tree_paths.len() > 1 {
        state.action_paths_for_tab(tab).into()
    } else if let (Some(_), Some(path)) = (selected_row, tab.selected_tree_paths.first()) {
        std::sync::Arc::from([path.clone()])
    } else {
        std::sync::Arc::default()
    };
    let error = tab.error.as_deref().filter(|_| !tab.reconnecting);
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let retry_label = messages.text("sftp.retry");
    // Filtering all rows out does not discard a cached listing on a failed refresh.
    let full_error = error.is_some() && state.raw_entries(&tab.fs_key, &tab.current_path).is_empty();
    let is_empty = indexed_rows.is_empty() || full_error;
    let initial_loading = is_empty && tab.loading && !tab.reconnecting && tab.view_mode == SftpViewMode::List;
    let overlay = connection_overlay::overlay(
        tab, p, initial_loading,
        previous.is_none() && side != SftpPaneSide::Sidebar,
        tokens, messages,
    );
    let widths = tab.column_widths;
    let row_height = if tab.view_mode == SftpViewMode::Tree {
        SFTP_TREE_ROW_HEIGHT
    } else {
        tab.density.row_height()
    };
    let on_clear = on_action.clone();

    let tree = tab.view_mode == SftpViewMode::Tree;
    let drag_active = cx.has_active_drag();
    if !drag_active { tab.drop_hint.clear(); }
    let drop_target = tab.drop_hint.path().unwrap_or_else(|| tab.toolbar_display_path().to_owned());
    let drop_label = crate::chrome::i18n::Messages::current(cx)
        .format("sftp.dropFilesToTarget", &[("path", &drop_target)]);
    let background_menu=on_action.clone();
    // Keep the retry banner and drop prompt fixed. Only rows participate
    // in short_scroll item indices, just as they do in the virtual list.
    let on_action_for_rows = on_action.clone();
    let rows = div()
        .id(SharedString::from(format!("sftp-rows-{p}")))
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .overflow_y_scroll()
        .when(indexed_rows.len() <= 50, |el| el.track_scroll(&tab.short_scroll))
        .when(is_empty, |el| {
            if initial_loading {
                el.items_center().justify_center().child(
                    connection_overlay::loading(tab, p, tokens.muted_foreground),
                )
            } else if tab.loading || tab.reconnecting {
                el
            } else if let Some(err_msg) = error.filter(|_| full_error) {
                let on_retry = on_action_for_rows.clone();
                let on_toggle_logs = on_action_for_rows.clone();
                let ui_tokens = to_ui_tokens(tokens);
                let weak_retry = cx.weak_entity();
                let weak_logs = cx.weak_entity();
                let has_logs = !tree && !tab.connection_logs.is_empty();
                let show_logs = has_logs && tab.show_error_logs;
                let logs = tab.connection_logs.clone();
                el.items_center().justify_center().child(
                    div()
                        .id(SharedString::from(format!("sftp-error-{p}")))
                        .debug_selector(move || format!("sftp-error-{p}"))
                        .max_w(px(384.0))
                        .w_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(12.0))
                        .text_color(tokens.muted_foreground)
                        .child(
                            Icon::new(if tree { IconName::CircleAlert } else { IconName::Unplug })
                                .size(px(28.0))
                                .text_color(tokens.destructive.alpha(0.7)),
                        )
                        .child(
                            div()
                                .max_w(px(320.0))
                                .px(px(24.0))
                                .line_height(px(19.5))
                                .text_size(px(12.0))
                                .text_center()
                                .text_color(tokens.muted_foreground)
                                .child(messages.lookup(err_msg).unwrap_or(err_msg).to_owned()),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    NcButton::new(
                                        SharedString::from(format!("sftp-error-retry-{p}")),
                                        &ui_tokens,
                                    )
                                    .variant(NcButtonVariant::Outline)
                                    .size(NcButtonSize::DialogSm)
                                    .font_size(px(12.0))
                                    .when(tree, |button| button.icon(IconName::RefreshCw).icon_size(px(14.)))
                                    .label(retry_label)
                                    .on_click(move |_, window, cx| {
                                        let _ = weak_retry.update(cx, |view, cx| {
                                            on_retry(
                                                view,
                                                SftpAction::RefreshPane(side),
                                                window,
                                                cx,
                                            );
                                        });
                                    }),
                                )
                                .when(has_logs, |row| {
                                    row.child(
                                        NcButton::new(
                                            SharedString::from(format!("sftp-error-logs-toggle-{p}")),
                                            &ui_tokens,
                                        )
                                        .variant(NcButtonVariant::Ghost)
                                        .size(NcButtonSize::DialogSm)
                                        .font_size(px(12.0))
                                        .icon_size(px(14.0))
                                        .gap_px(px(4.0))
                                        .text_colors(tokens.muted_foreground, tokens.foreground)
                                        .icon(if show_logs {
                                            IconName::ChevronUp
                                        } else {
                                            IconName::ChevronDown
                                        })
                                        .label(if show_logs { "Hide logs" } else { "Show logs" })
                                        .on_click(move |_, window, cx| {
                                            let _ = weak_logs.update(cx, |view, cx| {
                                                on_toggle_logs(
                                                    view,
                                                    SftpAction::ToggleErrorLogs(side),
                                                    window,
                                                    cx,
                                                );
                                            });
                                        }),
                                    )
                                }),
                        )
                        .when(show_logs, |box_el| {
                            box_el.child(
                                div()
                                    .id(SharedString::from(format!("sftp-error-logs-{p}")))
                                    .debug_selector(move || format!("sftp-error-logs-{p}"))
                                    .w_full()
                                    .mt(px(4.0))
                                    .max_h(px(160.0))
                                    .overflow_y_scroll()
                                    .rounded(px(RADIUS_MD))
                                    .border_1()
                                    .border_color(tokens.border.alpha(0.6))
                                    .bg(tokens.secondary.alpha(0.5))
                                    .p(px(8.0))
                                    .font_family(MONO_FONT_FAMILY)
                                    .text_size(px(11.0))
                                    .line_height(px(16.5))
                                    .text_color(tokens.muted_foreground)
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .children(logs.into_iter().map(|line| div().flex_shrink_0().truncate().child(line))),
                            )
                        }),
                )
            } else if tree {
                el
            } else {
                el.child(
                    div()
                        .flex_1()
                        .w_full()
                        .flex()
                        .justify_center()
                        .flex_col()
                        .items_center()
                        .gap(px(8.0))
                        .text_color(tokens.muted_foreground)
                        .debug_selector(move || format!("sftp-empty-{p}"))
                        .child(Icon::new(IconName::Folder).size(px(32.)).opacity(0.5))
                        .child(div().text_size(px(14.)).line_height(px(20.))
                            .child(messages.text("sftp.emptyDirectory"))),
                )
            }
        })
        .when(!is_empty, |el| {
            let vis = column_visibility;
            if indexed_rows.len()>50 {
                let theme=tokens.clone();
                let tab=tab.clone();
                let count=indexed_rows.len();
                let scroll=tab.scroll.clone();
                let draw=cx.processor(move |_,range:std::ops::Range<usize>,_,cx|{
                    range.map(|idx|{
                        match &indexed_rows[idx] {
                            (SftpVisibleRow::Entry { entry, depth, parent_dir }, entry_idx) => {
                                render_file_row(&theme,side,&tab,entry,*depth,parent_dir,*entry_idx,row_height,show_selection,menu_open,&selected_paths,vis,widths,on_action_for_rows.clone(),cx).into_any_element()
                            }
                            (SftpVisibleRow::TreeLoading { parent_path, depth }, _) => {
                                render_tree_status_row(&theme, side, parent_path, *depth, row_height, false, cx).into_any_element()
                            }
                            (SftpVisibleRow::TreeError { parent_path, depth }, _) => {
                                render_tree_status_row(&theme, side, parent_path, *depth, row_height, true, cx).into_any_element()
                            }
                        }
                    }).collect::<Vec<_>>()
                });
                let virtual_sel = if tree {
                    format!("sftp-tree-virtual-{p}")
                } else {
                    format!("sftp-list-virtual-{p}")
                };
                el.child(
                    div()
                        .relative()
                        .debug_selector(move || virtual_sel.clone())
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .flex()
                        .flex_col()
                        .child(
                            uniform_list(SharedString::from(format!("sftp-windowed-list-{p}")), count, draw)
                                .track_scroll(&scroll)
                                .flex_1()
                                .min_h_0()
                                .w_full(),
                        ),
                )
            } else {
                el.children(indexed_rows.into_iter().map(|(row, entry_idx)|{
                    match row {
                        SftpVisibleRow::Entry { entry, depth, parent_dir } => {
                            render_file_row(tokens,side,tab,&entry,depth,&parent_dir,entry_idx,row_height,show_selection,menu_open,&selected_paths,vis,widths,on_action_for_rows.clone(),cx).into_any_element()
                        }
                        SftpVisibleRow::TreeLoading { parent_path, depth } => {
                            render_tree_status_row(tokens, side, &parent_path, depth, row_height, false, cx).into_any_element()
                        }
                        SftpVisibleRow::TreeError { parent_path, depth } => {
                            render_tree_status_row(tokens, side, &parent_path, depth, row_height, true, cx).into_any_element()
                        }
                    }
                }))
            }
        });
    let files = div()
        .id(SharedString::from(format!("sftp-file-list-{p}"))).relative().debug_selector(move||format!("sftp-file-list-{p}"))
        .role(if tree { Role::Tree } else { Role::ListBox })
        .when(side == SftpPaneSide::Sidebar, |list| {
            pane_drop_target(list, tokens, side, tab, on_action.clone(), cx)
        })
        .on_mouse_down(MouseButton::Right, cx.listener(move |view, _, window, cx| {
            cx.stop_propagation();
            background_menu(view, SftpAction::TogglePopover(SftpPopover::ContextMenu {
                side, entry_name: String::new(), entry_path: None,
            }), window, cx);
        }))
        .focusable().tab_index(0)
        .when(side == SftpPaneSide::Sidebar, |list| {
            file_keyboard_scope(list, side, state, tab, on_action.clone(), cx)
        })
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_hidden()
        .flex()
        .flex_col()
        .on_click(cx.listener(move |view, _, window, cx| {
            on_clear(view, SftpAction::ClearSelection(side), window, cx);
        }))
        .when_some(error.filter(|_| !tree && !full_error && !initial_loading), |root, message| {
            let retry = on_action.clone();
            root.child(div().w_full().flex_shrink_0().flex().items_center().gap(px(8.))
                .px(px(12.)).py(px(6.)).bg(tokens.destructive.alpha(0.1))
                .border_b_1().border_color(tokens.destructive.alpha(0.3)).text_size(px(12.))
                .text_color(tokens.destructive)
                .child(div().flex_1().min_w_0().child(messages.lookup(message).unwrap_or(message).to_owned()))
                .child(div().id(SharedString::from(format!("sftp-listing-retry-{p}")))
                    .debug_selector(move || format!("sftp-listing-retry-{p}"))
                    .role(Role::Button).aria_label(retry_label).flex_shrink_0().h(px(24.)).px(px(8.))
                    .flex().items_center().cursor_pointer()
                    .on_click(cx.listener(move |view, _, window, cx| {
                        cx.stop_propagation();
                        retry(view, SftpAction::RefreshPane(side), window, cx);
                    })).child(retry_label)))
        })
        .child(rows)
        .when(!tab.reconnecting && (!tree || drag_active), |files| {
            let tint = tokens.primary.alpha(0.05);
            let ring = tokens.primary.alpha(0.30);
            // The inset ring is an overlay so it cannot move the rows or
            // change the directory under the pointer when dragging starts.
            files.child(
                div()
                    .absolute()
                    .inset_0()
                    .border_2()
                    .border_color(Hsla::transparent_black())
                    .can_drop(move |value, _, _| {
                        value.downcast_ref::<FileDrag>().is_none_or(|drag| drag.source != side)
                    })
                    .group_drag_over::<ExternalPaths>(DROP_GROUP, move |style| style.border_color(ring))
                    .group_drag_over::<FileDrag>(DROP_GROUP, move |style| style.border_color(ring))
                    .drag_over::<ExternalPaths>(move |style, _, _, _| style.border_color(ring))
                    .child(
                        div()
                            .size_full()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .items_center()
                            .justify_center()
                            .text_color(tokens.primary)
                            .bg(tint)
                            .opacity(0.)
                            .can_drop(move |value, _, _| {
                                value.is::<ExternalPaths>() || value.downcast_ref::<FileDrag>().is_some_and(|drag| drag.source != side)
                            })
                            .group_drag_over::<ExternalPaths>(DROP_GROUP, |style| style.opacity(1.))
                            .drag_over::<ExternalPaths>(|style, _, _, _| style.opacity(1.))
                            .group_drag_over::<FileDrag>(DROP_GROUP, |style| style.opacity(1.))
                            .drag_over::<FileDrag>(|style, _, _, _| style.opacity(1.))
                            .child(Icon::new(IconName::ArrowDown).size(px(32.)))
                            .child(div().max_w_full().px(px(12.)).truncate().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child(drop_label)),
                    ),
            )
        });
    (files.into_any_element(), overlay)
}

const DROP_GROUP: &str = "sftp-connected-pane";

/// Electron binds the default destination to the connected pane, including
/// the toolbar, column headings and footer. Directory rows consume drops
/// first. The terminal sidebar only owns its file browser.
pub(super) fn pane_drop_target<V: 'static>(
    element: Stateful<Div>,
    tokens: &NetcattyTokens,
    side: SftpPaneSide,
    tab: &SftpTabState,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    if tab.reconnecting {
        return element;
    }
    let tint = tokens.primary.alpha(0.05);
    let id = tab.id.clone();
    let key = tab.fs_key.clone();
    let directory = tab.toolbar_display_path().to_owned();
    let destination = directory.clone();
    let receive = on_action.clone();
    let external_move_hint = tab.drop_hint.clone();
    let file_move_hint = tab.drop_hint.clone();
    let exit_hint = tab.drop_hint.clone();
    let file_drop_hint = tab.drop_hint.clone();
    let external_drop_hint = tab.drop_hint.clone();
    element
        .group(DROP_GROUP)
        .on_drag_move::<ExternalPaths>(move |event, window, _| {
            if external_move_hint.clear_outside(event.event.position) { window.refresh(); }
        })
        .on_drag_move::<FileDrag>(move |event, window, _| {
            if file_move_hint.clear_outside(event.event.position) { window.refresh(); }
        })
        .on_file_drop_exit(move |_, window, _| { exit_hint.clear(); window.refresh(); })
        .drag_over::<FileDrag>(move |style, drag, _, _| {
            if drag.source != side { style.bg(tint) } else { style }
        })
        .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(tint))
        .on_drop(cx.listener(move |view, drag: &FileDrag, w, cx| {
            cx.stop_propagation();
            file_drop_hint.clear();
            if drag.source != side {
                receive(view, drag.drop_on(side, &id, &key, &directory), w, cx);
            }
        }))
        .on_drop(cx.listener(move |view, files: &ExternalPaths, w, cx| {
            cx.stop_propagation();
            external_drop_hint.clear();
            on_action(view, SftpAction::DropLocalPaths {
                side,
                directory: destination.clone(),
                paths: files.0.to_vec(),
            }, w, cx);
        }))
}

pub(super) fn directory_spinner(size: f32, color: Hsla) -> impl IntoElement {
    Icon::new(IconName::LoaderCircle)
        .size(px(size))
        .text_color(color)
        .with_animation(
            "sftp-directory-spinner",
            Animation::new(std::time::Duration::from_secs(1)).repeat(),
            |icon, phase| icon.transform(Transformation::rotate(percentage(phase))),
        )
}

pub(super) fn render_tree_status_row<V: 'static>(
    tokens: &NetcattyTokens,
    side: SftpPaneSide,
    parent_path: &str,
    depth: usize,
    row_height: f32,
    is_error: bool,
    cx: &Context<V>,
) -> impl IntoElement {
    let p = side.id_prefix();
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let indent_px = depth as f32 * SFTP_TREE_INDENT_STEP + 8.0;
    let kind = if is_error { "error" } else { "loading" };
    let selector = format!("sftp-tree-{kind}-{p}-{parent_path}");
    let text_color = if is_error {
        tokens.destructive
    } else {
        tokens.muted_foreground
    };

    div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .w_full()
        .h(px(row_height))
        .flex_shrink_0()
        .pl(px(indent_px))
        .gap(px(4.0))
        .flex()
        .flex_row()
        .items_center()
        .text_size(px(12.0))
        .text_color(text_color)
        .child(if is_error {
            Icon::new(IconName::CircleAlert)
                .size(px(12.0))
                .text_color(tokens.destructive)
                .into_any_element()
        } else {
            directory_spinner(12., tokens.muted_foreground).into_any_element()
        })
        .child(messages.text(if is_error {
            "sftp.tree.loadError"
        } else {
            "sftp.tree.loading"
        }))
}
