use super::*;

pub(super) fn flatten_command_preview(code: &str) -> String {
    let collapsed: String = code
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("  ");
    if collapsed.is_empty() {
        "Command".to_string()
    } else {
        collapsed
    }
}

pub(super) fn snippet_icon_colors(tokens: &NetcattyTokens, kind: SnippetKind) -> (Hsla, Hsla) {
    let is_dark = tokens.resolved_mode == ResolvedThemeMode::Dark;
    if kind.is_automation_script() {
        automation_icon_colors(is_dark)
    } else if is_dark {
        (rgb(SKY_400).into(), rgb(SLATE_950).into())
    } else {
        (rgb(SKY_700).into(), white())
    }
}

fn snippet_grid_columns(viewport_width: f32, panel_content_width: Option<f32>) -> u16 {
    if let Some(width) = panel_content_width {
        ((width - 32.0 + 12.0) / (220.0 + 12.0)).floor().max(1.0) as u16
    } else if viewport_width >= 1280.0 {
        3
    } else if viewport_width >= 768.0 {
        2
    } else {
        1
    }
}

pub fn render_snippets_view<V: 'static>(
    input_owner: gpui_kit::WindowId,
    viewport_width: f32,
    content_width: f32,
    tokens: &NetcattyTokens,
    state: &SnippetsState,
    host_editor_open: bool,
    custom_groups: &[String],
    groups: &[HostGroup],
    ungrouped: &[HostEntry],
    on_action: impl Fn(&mut V, SnippetsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    crate::assets::ensure_mono_fonts_registered(cx);
    let ui = to_ui_tokens(tokens);
    let fg = ui.foreground;
    let muted = ui.muted_foreground;
    let list_hover_bg = ui.secondary.alpha(0.60);

    let has_right_panel = state.editing_id.is_some() || state.show_history_panel;
    let messages = Messages::current(cx);
    let resize_snap = ResizeLayoutGlobal::snapshot(input_owner, cx);
    // Reserve one 220px card plus the two 16px margins. Never persist this viewport cap.
    let aside_w = resize_snap.dims.snippets_aside_width.min((content_width - 252.).max(0.));
    let grid_cols = snippet_grid_columns(viewport_width, has_right_panel.then_some(content_width - aside_w));
    let is_grid = state.view_mode == SnippetsViewMode::Grid;

    let search_key = format!("{SNIPPETS_SEARCH_PREFIX}{}", state.search_rev);
    let live_query = live_input_value(input_owner, &search_key, &state.search_query, cx);

    let displayed_packages = state.displayed_packages();
    let visible_items = state.visible_items_for_query(&live_query);

    let search_on_change =
        view_text_callback(cx, on_action.clone(), SnippetsAction::SetSearchQuery);

    let weak_toggle_new = cx.entity().downgrade();
    let on_toggle_new = on_action.clone();
    let weak_import = cx.entity().downgrade();
    let on_import = on_action.clone();
    let weak_history = cx.entity().downgrade();
    let on_history = on_action.clone();
    let weak_view = cx.entity().downgrade();
    let on_view_mode = on_action.clone();
    let weak_sort = cx.entity().downgrade();
    let on_sort = on_action.clone();
    let weak_multi = cx.entity().downgrade();
    let on_multi = on_action.clone();
    let on_all_pkg = on_action.clone();
    let on_dismiss = on_action.clone();

    let on_esc = on_action.clone();
    let esc_ctx_menu = state.context_menu.is_some();
    let esc_delete = state.delete_target.is_some();
    let esc_rename_pkg = state.rename_package_path.is_some();
    let esc_import_dlg = state.import_dialog_open;
    let esc_new_menu = state.new_menu_open || state.library_menu.is_some();
    let esc_command = state.command_expanded;
    let esc_run_modal = state.run_modal_item_id.is_some();
    let esc_pkg_dlg = state.new_package_dialog_open;
    let esc_editing = state.editing_id.is_some();
    let esc_targets = state.target_picker.is_some();
    let picker_menu_open = state.target_picker.as_ref().is_some_and(TargetPicker::has_open_menu);
    let esc_history = state.show_history_panel;

    let root = div()
        .id("vault-snippets-view")
        .debug_selector(|| "vault-snippets-view".into())
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_row()
        .overflow_hidden()
        .on_key_down(cx.listener(move |v, ev: &KeyDownEvent, w, cx| {
            if ev.keystroke.key == "escape" {
                if esc_ctx_menu {
                    on_esc(v, SnippetsAction::CloseContextMenu, w, cx);
                    w.prevent_default();
                    cx.stop_propagation();
                } else if esc_delete {
                    on_esc(v, SnippetsAction::CancelDelete, w, cx);
                    w.prevent_default();
                    cx.stop_propagation();
                } else if esc_rename_pkg {
                    UiInputRegistry::remove_prefix(w.window_handle().window_id(), SNIPPETS_RENAMEPKG_PREFIX, cx);
                    on_esc(v, SnippetsAction::CloseRenamePackageDialog, w, cx);
                    w.prevent_default();
                    cx.stop_propagation();
                } else if esc_import_dlg {
                    on_esc(v, SnippetsAction::CloseImportDialog, w, cx);
                    w.prevent_default();
                    cx.stop_propagation();
                } else if esc_targets && !host_editor_open {
                    let action = if picker_menu_open {TargetAction::DismissMenu} else {TargetAction::Close};
                    on_esc(v,SnippetsAction::Target(action),w,cx);
                    w.prevent_default();
                    cx.stop_propagation();
                }
                else if esc_new_menu {
                    on_esc(v, SnippetsAction::ClosePopovers, w, cx);
                    w.prevent_default();
                } else if esc_run_modal {
                    UiInputRegistry::remove_prefix(w.window_handle().window_id(), SNIPPETS_RUNVAR_PREFIX, cx);
                    on_esc(v, SnippetsAction::CloseRunModal, w, cx);
                    w.prevent_default();
                } else if esc_pkg_dlg {
                    UiInputRegistry::remove_prefix(w.window_handle().window_id(), SNIPPETS_NEWPKG_PREFIX, cx);
                    on_esc(v, SnippetsAction::CloseNewPackageDialog, w, cx);
                    w.prevent_default();
                } else if esc_command {
                    on_esc(v, SnippetsAction::SetCommandExpanded(false), w, cx);
                    w.prevent_default();
                    cx.stop_propagation();
                } else if esc_editing {
                    UiInputRegistry::remove_prefix(w.window_handle().window_id(), SNIPPETS_EDIT_PREFIX, cx);
                    on_esc(v, SnippetsAction::CloseEditor, w, cx);
                    w.prevent_default();
                } else if esc_history {
                    on_esc(v, SnippetsAction::ToggleHistoryPanel, w, cx);
                    w.prevent_default();
                }
            }
        }))
        // Main column
        .child(
            div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .overflow_hidden()
                .relative()
                // 1. Unified VaultPageHeader (`SnippetsManager.tsx:1493-1639`)
                .child(
                    netcatty_ui::vault::vault_toolbar(ui.border)
                        .id("snippets-page-header")
                        .when(has_right_panel, |bar| bar.gap_x(px(7.)))
                        .child(
                            div()
                                .id("snippets-search-box")
                                .w(px(if has_right_panel { 134.0 } else { 256.0 }))
                                .min_w(px(120.0))
                                .flex_shrink_0()
                                .child(
                                    VaultLiveInput::new(
                                        search_key,
                                        state.search_query.clone(),
                                        messages.text("snippets.searchPlaceholder"),
                                        &ui,
                                    )
                                    .size(NcInputSize::VaultSearch)
                                    .cleanable(true)
                                    .on_change(search_on_change),
                                ),
                        )
                        .child(
                            NcButton::new("snippets-new-dropdown-btn", &ui)
                                .variant(NcButtonVariant::VaultHeader)
                                .size(NcButtonSize::Default)
                                .icon(IconName::Plus)
                                .label(messages.text("snippets.action.new"))
                                .trailing_icon(IconName::ChevronDown)
                                .active(state.new_menu_open)
                                .on_click(move |_, window, cx| {
                                    if let Some(view) = weak_toggle_new.upgrade() {
                                        let cb = on_toggle_new.clone();
                                        view.update(cx, |v, cx| {
                                            cb(v, SnippetsAction::ToggleNewMenu, window, cx);
                                        });
                                    }
                                }),
                        )
                        .child(
                            NcButton::new("snippets-import-btn", &ui)
                                .variant(NcButtonVariant::VaultHeader)
                                .size(NcButtonSize::Default)
                                .icon(IconName::Upload)
                                .label(messages.text("snippets.action.import"))
                                .on_click(move |_, window, cx| {
                                    if let Some(view) = weak_import.upgrade() {
                                        let cb = on_import.clone();
                                        view.update(cx, |v, cx| {
                                            cb(v, SnippetsAction::TriggerImport, window, cx);
                                        });
                                    }
                                }),
                        )
                        .child(
                            NcButton::new("snippets-history-btn", &ui)
                                .variant(NcButtonVariant::VaultHeader)
                                .size(NcButtonSize::Default)
                                .icon(IconName::Clock)
                                .label(messages.text("snippets.history.title"))
                                .active(state.show_history_panel)
                                .on_click(move |_, window, cx| {
                                    if let Some(view) = weak_history.upgrade() {
                                        let cb = on_history.clone();
                                        view.update(cx, |v, cx| {
                                            cb(v, SnippetsAction::ToggleHistoryPanel, window, cx);
                                        });
                                    }
                                }),
                        )
                        .child(
                            div()
                                .ml_auto()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .flex_shrink_0()
                                .child(div().debug_selector(|| "snippets-view-mode-btn".into())
                                    .child(super::super::known_hosts::vault_header_icon_chevron_btn(
                                    "snippets-view-mode-btn",
                                    if is_grid {
                                        IconName::LayoutGrid
                                    } else {
                                        IconName::List
                                    },
                                    &ui,
                                    move |_, window, cx| {
                                        if let Some(view) = weak_view.upgrade() {
                                            let cb = on_view_mode.clone();
                                            view.update(cx, |v, cx| {
                                                cb(
                                                    v,
                                                    SnippetsAction::OpenLibraryMenu(LibraryMenu::View),
                                                    window,
                                                    cx,
                                                );
                                            });
                                        }
                                    },
                                )))
                                .child(div().debug_selector(|| "snippets-sort-btn".into())
                                    .child(super::super::known_hosts::vault_header_icon_chevron_btn(
                                    "snippets-sort-btn",
                                    state.sort_mode.icon(),
                                    &ui,
                                    move |_, window, cx| {
                                        if let Some(view) = weak_sort.upgrade() {
                                            let cb = on_sort.clone();
                                            view.update(cx, |v, cx| {
                                                cb(
                                                    v,
                                                    SnippetsAction::OpenLibraryMenu(LibraryMenu::Sort),
                                                    window,
                                                    cx,
                                                );
                                            });
                                        }
                                    },
                                )))
                                .child({
                                    let hover_bg = netcatty_ui::vault::toolbar_fill(fg, true);
                                    let active_bg = hover_bg;
                                    let fg = ui.foreground;
                                    div()
                                        .id("snippets-multiselect-btn")
                                        .w(px(40.0))
                                        .h(px(40.0))
                                        .rounded(px(RADIUS_MD))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .when(state.multi_select_mode, |el| {
                                            el.bg(active_bg).text_color(fg)
                                        })
                                        .when(!state.multi_select_mode, |el| {
                                            el.text_color(ui.muted_foreground)
                                                .hover(move |s| s.bg(hover_bg).text_color(fg))
                                        })
                                        .on_click(move |_, window, cx| {
                                            if let Some(view) = weak_multi.upgrade() {
                                                let cb = on_multi.clone();
                                                view.update(cx, |v, cx| {
                                                    cb(
                                                        v,
                                                        SnippetsAction::ToggleMultiSelect,
                                                        window,
                                                        cx,
                                                    );
                                                });
                                            }
                                        })
                                        .child(Icon::new(IconName::SquareCheck).size(px(16.0)))
                                }),
                        ),
                )
                .when_some(state.library_menu, |host, menu| {
                    let cb = on_action.clone();
                    let weak = cx.weak_entity();
                    host.child(render_popover_dismiss_backdrop("snippets-list-dismiss", move |w, cx| {
                        let _ = weak.update(cx, |v, cx| cb(v, SnippetsAction::ClosePopovers, w, cx));
                    }))
                    .child(div().absolute().right(px(if menu == LibraryMenu::View { 104. } else { 60. }))
                        .top(px(56.)).child(library::menu(menu, state, &ui, on_action.clone(), cx)))
                })
                // 2. Multi-select bar
                .when(state.multi_select_mode, |this| {
                    let messages = Messages::current(cx);
                    let count = state.selected_item_ids.len();
                    let weak_sel = cx.entity().downgrade();
                    let on_sel_vis = on_action.clone();
                    let weak_clr = cx.entity().downgrade();
                    let on_clear_sel = on_action.clone();
                    let weak_exp = cx.entity().downgrade();
                    let on_exp_sel = on_action.clone();
                    let weak_del = cx.entity().downgrade();
                    let on_del_sel = on_action.clone();
                    let weak_close_bar = cx.entity().downgrade();
                    let on_close_bar = on_action.clone();
                    this.child(
                        div()
                            .w_full()
                            .px(px(16.0))
                            .py(px(6.0))
                            .border_b_1()
                            .border_color(ui.border.alpha(0.40))
                            .bg(ui.background)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child(messages.format(
                                        "snippets.selection.selected",
                                        &[("count", &count.to_string())],
                                    )),
                            )
                            .child(div().flex_1())
                            .child(
                                NcButton::new("snippets-sel-visible", &ui)
                                    .variant(NcButtonVariant::Ghost)
                                    .size(NcButtonSize::Xs)
                                    .label(messages.text("snippets.selection.selectVisible"))
                                    .on_click(move |_, window, cx| {
                                        if let Some(view) = weak_sel.upgrade() {
                                            let cb = on_sel_vis.clone();
                                            view.update(cx, |v, cx| {
                                                cb(v, SnippetsAction::SelectAllVisible, window, cx);
                                            });
                                        }
                                    }),
                            )
                            .child(
                                NcButton::new("snippets-deselect-all", &ui)
                                    .variant(NcButtonVariant::Ghost)
                                    .size(NcButtonSize::Xs)
                                    .label(messages.text("snippets.selection.deselectAll"))
                                    .on_click(move |_, window, cx| {
                                        if let Some(view) = weak_clr.upgrade() {
                                            let cb = on_clear_sel.clone();
                                            view.update(cx, |v, cx| {
                                                cb(v, SnippetsAction::ClearSelection, window, cx);
                                            });
                                        }
                                    }),
                            )
                            .child(
                                NcButton::new("snippets-export-selected", &ui)
                                    .variant(NcButtonVariant::Default)
                                    .size(NcButtonSize::Xs)
                                    .icon(IconName::Download)
                                    .label(messages.format(
                                        "snippets.selection.exportSelected",
                                        &[("count", &count.to_string())],
                                    ))
                                    .disabled(count == 0)
                                    .on_click(move |_, window, cx| {
                                        if let Some(view) = weak_exp.upgrade() {
                                            let cb = on_exp_sel.clone();
                                            view.update(cx, |v, cx| {
                                                cb(v, SnippetsAction::ExportSelected, window, cx);
                                            });
                                        }
                                    }),
                            )
                            .child(
                                NcButton::new("snippets-delete-selected", &ui)
                                    .variant(NcButtonVariant::Destructive)
                                    .size(NcButtonSize::Xs)
                                    .icon(IconName::Trash)
                                    .label(messages.format(
                                        "snippets.selection.deleteSelected",
                                        &[("count", &count.to_string())],
                                    ))
                                    .disabled(count == 0)
                                    .on_click(move |_, window, cx| {
                                        if let Some(view) = weak_del.upgrade() {
                                            let cb = on_del_sel.clone();
                                            view.update(cx, |v, cx| {
                                                cb(v, SnippetsAction::RequestDeleteSelected, window, cx);
                                            });
                                        }
                                    }),
                            )
                            .child(
                                NcButton::new("snippets-multiselect-close", &ui)
                                    .variant(NcButtonVariant::Ghost)
                                    .size(NcButtonSize::IconXs)
                                    .icon(IconName::X)
                                    .on_click(move |_, window, cx| {
                                        if let Some(view) = weak_close_bar.upgrade() {
                                            let cb = on_close_bar.clone();
                                            view.update(cx, |v, cx| {
                                                cb(v, SnippetsAction::ClearSelection, window, cx);
                                            });
                                        }
                                    }),
                            ),
                    )
                })
                // 3. Breadcrumb bar (Electron `SnippetsManager.tsx:1686-1689`: no bottom border, 14px semibold)
                .child(
                    div()
                        .w_full()
                        .px(px(16.0))
                        .py(px(8.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(14.)).line_height(px(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ui.primary)
                        .flex_shrink_0()
                        .child(
                            div()
                                .id("snippets-crumb-all")
                                .debug_selector(|| "snippets-crumb-all".into())
                                .cursor_pointer()
                                .hover(|style| style.underline())
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    on_all_pkg(v, SnippetsAction::SelectPackage(None), w, cx);
                                }))
                                .child(messages.text("snippets.breadcrumb.allPackages")),
                        )
                        .when_some(state.selected_package.as_ref(), |row, pkg| {
                            let crumbs: Vec<AnyElement> = get_snippet_package_ancestors(pkg)
                                .into_iter()
                                .enumerate()
                                .map(|(idx, target)| {
                                    let part = target.rsplit('/').next().unwrap_or_default().to_owned();
                                    let cb = on_action.clone();
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.))
                                        .child(div().text_color(muted).child(messages.text("snippets.breadcrumb.separator")))
                                        .child(
                                            div()
                                                .id(SharedString::from(format!(
                                                    "snippets-crumb-{idx}"
                                                )))
                                                .debug_selector(move || format!("snippets-crumb-{idx}"))
                                                .cursor_pointer()
                                                .hover(|style| style.underline())
                                                .on_click(cx.listener(move |v, _, w, cx| {
                                                    cb(
                                                        v,
                                                        SnippetsAction::SelectPackage(Some(
                                                            target.clone(),
                                                        )),
                                                        w,
                                                        cx,
                                                    );
                                                }))
                                                .child(part),
                                        )
                                        .into_any_element()
                                })
                                .collect();
                            row.children(crumbs)
                        }),
                )
                // Optional status notice banner
                .when_some(state.last_run_notice.as_ref(), |el, msg| {
                    el.child(
                        div()
                            .mx(px(16.0))
                            .mt(px(8.0))
                            .px(px(12.0))
                            .py(px(7.0))
                            .rounded(px(RADIUS_MD))
                            .bg(ui.primary.alpha(0.10))
                            .border_1()
                            .border_color(ui.primary.alpha(0.28))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(div().text_size(px(12.0)).text_color(fg).child(msg.clone()))
                            .child(
                                div()
                                    .id("snippets-dismiss-notice")
                                    .cursor_pointer()
                                    .text_color(muted)
                                    .on_click(cx.listener(move |v, _, w, cx| {
                                        on_dismiss(v, SnippetsAction::DismissNotice, w, cx);
                                    }))
                                    .child(Icon::new(IconName::X).size(px(13.0))),
                            ),
                    )
                })
                // 4. Scrollable Packages + Scripts sections
                .child(
                    render_snippets_scroll_body(
                        tokens, &ui, state, fg, muted, list_hover_bg,
                        grid_cols, is_grid, &live_query, displayed_packages, visible_items,
                        on_action.clone(), cx,
                    ),
                ),
        )
        // The native host picker occupies the same inline slot as its editor.
        .when_some(
            state
                .editing_id
                .as_deref()
                .filter(|_| !state.target_picker.as_ref().is_some_and(TargetPicker::is_inline))
                .and_then(|id| state.draft_for(id).map(|d| &d.item)),
            |this, item| {
                let dragging = resize_snap
                    .active_drag
                    .is_some_and(|d| d.target == ResizeTarget::SnippetsAside);
                this.child(render_vertical_resize_handle(
                    "snippets-editor-aside-resize-handle",
                    ResizeTarget::SnippetsAside,
                    aside_w,
                    0.0,
                    dragging,
                    tokens.border,
                    tokens.primary,
                ))
                .child(render_snippet_editor_aside(input_owner,
                    &ui,
                    aside_w,
                    state,
                    item,
                    groups,
                    ungrouped,
                    on_action.clone(),
                    cx,
                ))
            },
        )
        .when(state.show_history_panel && state.editing_id.is_none(), |this| {
            let dragging = resize_snap
                .active_drag
                .is_some_and(|d| d.target == ResizeTarget::SnippetsAside);
            this.child(render_vertical_resize_handle(
                "snippets-history-aside-resize-handle",
                ResizeTarget::SnippetsAside,
                aside_w,
                0.0,
                dragging,
                tokens.border,
                tokens.primary,
            ))
            .child(render_shell_history_aside(
                input_owner, &ui,
                aside_w,
                state,
                on_action.clone(),
                cx,
            ))
        })
        // Floating `+ New` Popover (`SnippetsManager.tsx:1519-1557` — EXACTLY 3 items, ZERO Python!)
        .when(state.new_menu_open, |this| {
            let hover_bg = ui.accent;
            let menu_rows = [
                (
                    "snippets-menu-new-snip",
                    IconName::Zap,
                    rgb(SKY_500).into(),
                    messages.text("snippets.action.newSnippet"),
                    SnippetsAction::CreateNew(SnippetKind::Snippet),
                ),
                (
                    "snippets-menu-new-script",
                    IconName::Play,
                    rgb(VIOLET_500).into(),
                    messages.text("snippets.action.newScript"),
                    SnippetsAction::CreateNew(SnippetKind::ScriptJs),
                ),
                (
                    "snippets-menu-new-pkg",
                    IconName::FolderPlus,
                    ui.primary,
                    messages.text("snippets.action.newPackage"),
                    SnippetsAction::OpenNewPackageDialog,
                ),
            ];
            let items: Vec<AnyElement> = menu_rows
                .into_iter()
                .map(|(id, icon, ic_col, label, action)| {
                    let cb = on_action.clone();
                    let weak = cx.entity().downgrade();
                    div()
                        .id(id)
                        .debug_selector(move || id.into())
                        .w_full()
                        .h(px(40.0))
                        .px(px(12.0))
                        .rounded(px(RADIUS_SM))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.0))
                        .cursor_pointer()
                        .text_size(px(13.0))
                        .text_color(fg)
                        .hover(move |s| s.bg(hover_bg))
                        .on_click(move |_, window, cx| {
                            UiInputRegistry::remove_prefix(window.window_handle().window_id(), SNIPPETS_EDIT_PREFIX, cx);
                            UiInputRegistry::remove_prefix(window.window_handle().window_id(), SNIPPETS_NEWPKG_PREFIX, cx);
                            if let Some(view) = weak.upgrade() {
                                let cb = cb.clone();
                                let a = action.clone();
                                view.update(cx, |v, cx| cb(v, a, window, cx));
                            }
                        })
                        .child(Icon::new(icon).size(px(16.0)).text_color(ic_col))
                        .child(label)
                        .into_any_element()
                })
                .collect();

            let weak_dismiss = cx.entity().downgrade();
            let cb_dismiss = on_action.clone();
            this.child(render_popover_dismiss_backdrop(
                "snippets-new-popover-backdrop",
                move |window, cx| {
                    if let Some(view) = weak_dismiss.upgrade() {
                        let cb = cb_dismiss.clone();
                        view.update(cx, |v, cx| {
                            cb(v, SnippetsAction::ClosePopovers, window, cx);
                        });
                    }
                },
            ))
            .child(
                deferred(
                    div()
                        .absolute()
                        .left(px(if has_right_panel { 164.0 } else { 280.0 }))
                        .top(px(52.0))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            NcPopover::new("snippets-new-popover", &ui)
                                .non_deferred()
                                .width(232.0)
                                .children(items),
                        ),
                )
                .with_priority(Z_POPOVER),
            )
        })
    ;
    attach_snippets_dialogs(
        root, input_owner, tokens, &ui, state, fg, muted, groups, ungrouped, on_action.clone(), cx,
    )
        .children(command_editor::expanded_command(state, viewport_width, &ui, on_action.clone(), cx))
        .when(!host_editor_open, |view| view.children(render_target_picker(input_owner,aside_w,&ui,state,custom_groups,groups,ungrouped,on_action,cx)))
}

