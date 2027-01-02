use super::*;

mod icons;

const TREE_CHEVRON_WIDTH: f32 = 16.;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_file_row<V: 'static>(
    tokens: &NetcattyTokens,
    side: SftpPaneSide,
    tab: &SftpTabState,
    entry: &SftpFileEntry,
    depth: usize,
    parent_dir: &str,
    row_idx: usize,
    row_height: f32,
    show_selection: bool,
    menu_open: bool,
    selected_paths:&std::sync::Arc<[String]>,
    column_visibility: super::super::column_layout::SftpColumnVisibility,
    widths: ColumnWidths,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let p = side.id_prefix();
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.accent.alpha(0.5);
    let selected_bg = tokens.accent;
    let is_tree = tab.view_mode == SftpViewMode::Tree;
    let full_path = join_posix_path(parent_dir, &entry.name);
    let selected = if is_tree { tab.selected_tree_paths.contains(&full_path) }
        else { tab.selected_names.contains(&entry.name) };
    let highlighted = selected && show_selection;
    let parent_entry = entry.name == "..";
    let row_selector = if side == SftpPaneSide::Sidebar {
        format!("sp-sftp-entry-{}", entry.name)
    } else if parent_entry {
        if is_tree { format!("sftp-tree-parent-{p}") } else { format!("sftp-parent-{p}") }
    } else {
        format!("sftp-row-{p}-{row_idx}")
    };
    let fg = if highlighted { tokens.accent_foreground } else { tokens.foreground };
    let muted = if highlighted && !is_tree { fg.alpha(0.85) } else { muted };
    let list = !is_tree;
    let compact = tab.density == SftpListDensity::Compact;
    let (icon_size, gap, font) = match (list, compact) {
        (true, false) => (28., 12., 14.),
        (true, true) => (20., 8., 12.),
        _ if is_tree && side != SftpPaneSide::Sidebar => (14., 4., 14.),
        _ => (16., 6., 12.),
    };
    let file_drag = (!parent_entry).then(|| FileDrag::new(side, tab, &full_path, selected.then(|| selected_paths.clone()), tokens));
    let receive_files=on_action.clone();
    let folder_target=(tab.id.clone(),tab.fs_key.clone(),full_path.clone());
    let row_path = full_path.clone();
    let menu_path = is_tree.then(|| full_path.clone());
    let context_path = menu_path.clone();
    let select = {
        let name = entry.name.clone();
        let path = full_path.clone();
        move |additive, range| if is_tree { SftpAction::SelectTreePath {
            side, entry_path: path.clone(), additive, range,
        }} else { SftpAction::ClickListRow { side, name: name.clone(), additive, range } }
    };
    let select_mouse = select.clone();
    let expanded = is_tree
        && entry.is_navigable_dir()
        && tab.expanded_tree_paths.contains(&full_path);
    let loading = tab.loading_tree_paths.contains(&full_path);
    let select_loading = loading.then(|| select.clone());
    let (icon_name, icon_color) = icons::entry_icon(entry, is_tree, expanded, highlighted, tokens);
    let list_symlink = list && entry.kind == SftpEntryKind::Symlink;

    let name_click = entry.name.clone();
    let name_rclick = entry.name.clone();
    let on_row_click = on_action.clone();
    let on_row_rclick = on_action.clone();
    let drop_action=on_action.clone();
    let drop_highlight=tokens.primary.alpha(if is_tree{0.10}else{0.25});
    let drop_border=tokens.primary.alpha(0.5);
    let drop_dir=full_path.clone();
    let target_hint = tab.drop_hint.clone();
    let external_hint = target_hint.clone();
    let file_hint = target_hint.clone();
    let file_drop_hint = target_hint.clone();
    let external_path = full_path.clone();
    let file_path = full_path.clone();
    let on_tree_toggle = on_action;
    let tree_dir_path = full_path.clone();

    let size_text = if entry.is_navigable_dir() {
        "--".to_string()
    } else if is_tree {
        format_bytes(entry.size)
    } else {
        format_file_size(entry.size)
    };
    let dual_tree = is_tree && side != SftpPaneSide::Sidebar;
    let indent_px = depth as f32 * SFTP_TREE_INDENT_STEP + if dual_tree { 8. } else { 0. };

    div()
        .id(SharedString::from(format!("sftp-row-{p}-{full_path}")))
        .role(if is_tree { Role::TreeItem } else { Role::ListBoxOption })
        .aria_label(if list_symlink {
            format!("{} (symbolic link)", entry.name)
        } else {
            entry.name.clone()
        })
        .aria_selected(selected)
        .when(is_tree && !parent_entry && entry.is_navigable_dir(), |row| row.aria_expanded(expanded))
        .debug_selector(move || row_selector.clone())
        .w_full()
        .h(px(row_height))
        .flex_shrink_0()
        .px(if dual_tree { px(8.) } else { column_padding(side, column_visibility.size, tab.density) })
        .when(dual_tree, |row| row.gap(px(4.)))
        .flex()
        .flex_row()
        .items_center()
        .cursor_pointer()
        .map(|row| {
            #[cfg(all(feature = "ui-tests", target_os = "macos"))]
            if std::env::var_os("NETCATTY_UI_TEST_FINDER_DRAG").is_some() {
                if let Some(root) = std::env::var_os("NETCATTY_UI_TEST_PROFILE").map(std::path::PathBuf::from) {
                    if std::path::Path::new(&full_path) == root.join("drag-source/drag-receipt.txt") {
                        return row.relative().child(canvas(move |bounds, _, _| {
                            let point = bounds.center();
                            let _ = std::fs::write(root.join("drag-row.position"), format!("{} {}", f32::from(point.x), f32::from(point.y)));
                        }, |_,_,_,_|{}).absolute().inset_0());
                    }
                }
            }
            row
        })
        .when_some(file_drag, |row, payload| row.on_drag(payload, |drag,_,w,cx| file_drag::FileDragImage::start(drag,w,cx)))
        .when(!parent_entry && tab.is_local,|el|el.external_drag_payload(|drag:&FileDrag,_,_|drag.local_payload()))
        .when(!parent_entry && entry.is_navigable_dir(), |el| {
            el.on_drag_move::<ExternalPaths>(move |event, window, _| {
                if external_hint.row(&external_path, event.bounds, event.event.position) { window.refresh(); }
            })
            .on_drag_move::<FileDrag>(move |event, window, _| {
                if file_hint.row(&file_path, event.bounds, event.event.position) { window.refresh(); }
            })
        })
        .when(!parent_entry && entry.is_navigable_dir(),|el| el.drag_over::<FileDrag>(move|s,_,_,_|s.bg(drop_highlight).border_color(drop_border).border(px(if is_tree{2.}else{1.}))).on_drop(cx.listener(move|view,drag:&FileDrag,w,cx|{
            cx.stop_propagation();
            file_drop_hint.clear();
            receive_files(view,drag.drop_on(side,&folder_target.0,&folder_target.1,&folder_target.2),w,cx)
        })))
        .when(!parent_entry && entry.is_navigable_dir(), |el|el.drag_over::<ExternalPaths>(move |s,_,_,_|s.bg(drop_highlight).border_color(drop_border).border(px(if is_tree{2.}else{1.}))).on_drop(cx.listener(move |view,files:&ExternalPaths,w,cx|{
            cx.stop_propagation();target_hint.clear();drop_action(view,SftpAction::DropLocalPaths{side,directory:drop_dir.clone(),paths:files.0.to_vec()},w,cx);
        })))
        .when(highlighted, |el| el.bg(selected_bg))
        .when(!highlighted && !menu_open, |el| el.hover(move |s| s.bg(hover_bg)))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |view, _, window, cx| {
                cx.stop_propagation();
                if parent_entry {
                    on_row_rclick(view, SftpAction::ClosePopover, window, cx);
                    return;
                }
                // The dual-pane list and tree keep the menu target separate from the
                // selection and its Shift anchor. The terminal sidebar selects on right-click.
                if side == SftpPaneSide::Sidebar && !selected {
                    on_row_rclick(
                        view,
                        select(false, false),
                        window,
                        cx,
                    );
                }
                on_row_rclick(
                    view,
                    SftpAction::TogglePopover(SftpPopover::ContextMenu {
                        side,
                        entry_name: name_rclick.clone(),
                        entry_path: context_path.clone(),
                    }),
                    window,
                    cx,
                );
            }),
        )
        .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
            cx.stop_propagation();
            // Chromium dispatches click(1), click(2), dblclick, then click(3).
            // Both clicks toggle additive selections, but only the second opens.
            let mods = event.modifiers();
            if parent_entry {
                if is_tree && !mods.control && !mods.platform {
                    on_row_click(view, SftpAction::ClearSelection(side), window, cx);
                }
            } else {
                on_row_click(
                    view,
                    select_mouse(mods.platform || mods.control, mods.shift),
                    window,
                    cx,
                );
            }
            if event.click_count() == 2 {
                let action = if parent_entry {
                    SftpAction::NavigateUp(side)
                } else if is_tree {
                    SftpAction::ActivateTreePath { side, entry_path: row_path.clone() }
                } else {
                    SftpAction::ActivateEntry { side, name: name_click.clone() }
                };
                on_row_click(view, action, window, cx);
            }
        }))
        // Name column (with optional tree chevron + indent + icon + symlink target badge)
        .child({
            let contents = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(gap))
                .overflow_hidden()
                .when(parent_entry && !list, |el| {
                    el.child(
                        div()
                            .w(px(16.0))
                            .h(px(16.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(IconName::CornerUpLeft).size(px(14.0)).text_color(muted)),
                    )
                })
                .when(is_tree && !parent_entry, |el| {
                    if entry.is_navigable_dir() {
                        el.child(
                            div()
                                .id(SharedString::from(format!("sftp-tree-exp-{p}-{row_idx}"))).debug_selector(move||format!("sftp-tree-exp-{p}-{row_idx}"))
                                .w(px(TREE_CHEVRON_WIDTH))
                                .h(px(16.0))
                                .flex_shrink_0()
                                .rounded(px(3.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(muted)
                                .when(!loading, |el| el.hover(move |s| s.text_color(fg)))
                                .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
                                    cx.stop_propagation();
                                    // The spinner is part of the row, not a collapse button.
                                    // Select it without cancelling or restarting the listing.
                                    let action = if let Some(select) = &select_loading {
                                        let mods = event.modifiers();
                                        select(mods.platform || mods.control, mods.shift)
                                    } else {
                                        SftpAction::ToggleTreeDir {
                                            side,
                                            dir_path: tree_dir_path.clone(),
                                        }
                                    };
                                    on_tree_toggle(view, action, window, cx);
                                }))
                                .child(if loading {
                                    directory_spinner(12., muted).into_any_element()
                                } else {
                                    Icon::new(if expanded {
                                        IconName::ChevronDown
                                    } else {
                                        IconName::ChevronRight
                                    })
                                    .size(px(if dual_tree { 14. } else { 11. }))
                                    .into_any_element()
                                }),
                        )
                    } else {
                        el.child(div().w(px(TREE_CHEVRON_WIDTH)).flex_shrink_0())
                    }
                })
                .when(list || !parent_entry, |el| {
                    let icon_core = div()
                        .relative()
                        .w(px(icon_size))
                        .h(px(icon_size))
                        .when(list, |el| el.rounded(px(4.)).bg(if highlighted {
                            fg.alpha(0.10)
                        } else if entry.is_navigable_dir() {
                            tokens.primary.alpha(0.10)
                        } else {
                            tokens.secondary.alpha(0.60)
                        }))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Icon::new(icon_name).size(px(14.)).text_color(icon_color));
                    el.child(icon_core.when(list_symlink, |icon_el| {
                        let badge_color = if highlighted { fg.alpha(0.8) } else { muted };
                        icon_el.child(
                            div()
                                .absolute()
                                .right(px(-2.))
                                .bottom(px(-2.))
                                .size(px(8.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Icon::new(IconName::Link).size(px(8.)).text_color(badge_color)),
                        )
                    }))
                })
                .child(
                    div()
                        .min_w_0()
                        .when(list && column_visibility.modified, |el| el.mr(px(8.)))
                        .truncate()
                        .id("sftp-file-name")
                        .debug_selector(|| format!("sftp-row-name-{p}-{full_path}"))
                        .text_size(px(font))
                        .when(list && highlighted, |el| el.font_weight(FontWeight::MEDIUM))
                        .when(list_symlink, |el| el.italic().pr(px(4.)))
                        .when(list, |el| el.cursor_default().tooltip(netcatty_ui::controls::nc_tooltip_builder(
                            entry.name.clone(), to_ui_tokens(tokens),
                        )))
                        .text_color(fg)
                        .child(entry.name.clone()),
                );
            if is_tree && side == SftpPaneSide::Sidebar {
                // Shrink the indentation inside the track once it would leave
                // fewer than 32px for the filename after the chevron and icon.
                let min_content_width = TREE_CHEVRON_WIDTH + icon_size + 2. * gap + 32.;
                column_track(div(), side, widths, SftpColumnKey::Name)
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .child(div().w(px(indent_px)).flex_shrink(1.).min_w_0())
                    .child(
                        contents
                            .flex_basis(px(min_content_width))
                            .flex_grow(1.)
                            .flex_shrink_0(),
                    )
            } else {
                column_track(contents.pl(px(indent_px)), side, widths, SftpColumnKey::Name)
            }
        })
        // Modified column
        .when(column_visibility.modified, |el| el.child(
            column_track(div(), side, widths, SftpColumnKey::Modified)
                .truncate()
                .text_size(px(12.0))
                .text_color(muted)
                .child(if !parent_entry { entry.modified_label.clone() } else if is_tree { String::new() } else { "--".into() }),
        ))
        // Size column
        .when(column_visibility.size, |el| el.child(
            column_track(div(), side, widths, SftpColumnKey::Size)
                .debug_selector(|| format!("sftp-row-size-{p}-{full_path}"))
                .flex()
                .justify_end()
                .overflow_hidden()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.0))
                        .text_color(muted)
                        .child(if parent_entry && !list { String::new() } else { size_text }),
                ),
        ))
        // Align text inside the bounded track itself. An
        // end-aligned flex child can clip the beginning of a long owner or
        // file type instead of ellipsizing the end.
        // Kind column
        .when(column_visibility.file_type, |el| el.child(
            column_track(div(), side, widths, SftpColumnKey::Type)
                .text_right()
                .truncate()
                .text_size(px(12.0))
                .text_color(muted)
                .child(if parent_entry && !list {
                    String::new()
                } else if is_tree && entry.is_navigable_dir() {
                    netcatty_ui::i18n::Messages::current(cx).text("sftp.kind.folder").to_owned()
                } else if is_tree {
                    entry.name.rsplit('.').next().unwrap_or("--").to_uppercase()
                } else {
                    entry.kind_label()
                }),
        ))
        // Owner column
        .when(column_visibility.owner, |el| el.child(
            column_track(div(), side, widths, SftpColumnKey::Owner)
                .text_right()
                .truncate()
                .text_size(px(12.0))
                .text_color(muted)
                .child(if parent_entry { String::new() } else { entry.owner_label().to_owned() }),
        ))
}
