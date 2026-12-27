use super::*;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

struct SnippetSnapshot {
    id: String,
    name: String,
    preview: String,
    tooltip: String,
    is_automation: bool,
    well_bg: Hsla,
    well_fg: Hsla,
    is_checked: bool,
    shortkey: Option<String>,
}

enum SnippetVisualRow {
    PackagesHeader,
    PackageRow {
        start: usize,
        end: usize,
        is_last: bool,
    },
    ScriptsHeader {
        top_gap: bool,
    },
    ScriptsEmpty,
    ScriptRow {
        start: usize,
        end: usize,
        is_last: bool,
    },
}

impl SnippetVisualRow {
    fn kind_tag(&self) -> u8 {
        match self {
            Self::PackagesHeader => 1,
            Self::PackageRow { is_last: false, .. } => 2,
            Self::PackageRow { is_last: true, .. } => 3,
            Self::ScriptsHeader { top_gap: false } => 4,
            Self::ScriptsHeader { top_gap: true } => 5,
            Self::ScriptsEmpty => 6,
            Self::ScriptRow { is_last: false, .. } => 7,
            Self::ScriptRow { is_last: true, .. } => 8,
        }
    }
}

fn render_package_card<V: 'static>(
    name: &str,
    full_path: &str,
    count: usize,
    messages: Messages,
    is_grid: bool,
    ui: UiTokens,
    fg: Hsla,
    muted: Hsla,
    list_hover_bg: Hsla,
    motion: &motion::Motion,
    weak: &WeakEntity<V>,
    on_action: &(impl Fn(&mut V, SnippetsAction, &mut Window, &mut Context<V>) + Clone + 'static),
) -> AnyElement {
    let cb_pkg = on_action.clone();
    let cb_pkg_ctx = on_action.clone();
    let weak_pkg = weak.clone();
    let weak_ctx = weak.clone();
    let path_c = full_path.to_string();
    let path_ctx = full_path.to_string();
    let pkg_dbg = full_path.to_string();

    let inner = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        // Official `VaultEntityIcon`: `bg-primary text-primary-foreground` + `<Package size={18} />`
        .child(NcVaultEntityIcon::new(
            IconName::Package,
            NcEntityIconTone::Primary,
            &ui,
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .child(name.to_string()),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(muted)
                        .child(messages.format("snippets.package.count", &[("count", &count.to_string())])),
                ),
        );

    let on_right_click = move |ev: &MouseDownEvent, w: &mut Window, cx: &mut App| {
        cx.stop_propagation();
        if let Some(view) = weak_ctx.upgrade() {
            let cb = cb_pkg_ctx.clone();
            let path = path_ctx.clone();
            let pos = ev.position;
            view.update(cx, |v, cx| {
                cb(
                    v,
                    SnippetsAction::OpenContextMenu(SnippetsContextTarget::Package(path), pos),
                    w,
                    cx,
                );
            });
        }
    };
    let on_left_click = move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
        if let Some(view) = weak_pkg.upgrade() {
            let cb = cb_pkg.clone();
            let path = path_c.clone();
            view.update(cx, |v, cx| {
                cb(v, SnippetsAction::SelectPackage(Some(path)), w, cx);
            });
        }
    };

    let row = library_drag::card(
        motion,
        div().id(SharedString::from(format!("snip-pkg-{full_path}")))
            .debug_selector(move || format!("snip-pkg-{pkg_dbg}")),
        LibraryEntry::Package(full_path.into()), name, is_grid, ui, weak, on_action,
    );
    if is_grid {
        row
            .h(px(VAULT_GRID_CARD_HEIGHT))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Right, on_right_click)
            .on_click(on_left_click)
            .child(motion.slide(
                LibraryEntry::Package(full_path.into()),
                NcSoftCard::new(&ui)
                    .grid_hover_lift(format!("snip-pkg-lift-{full_path}"))
                    .p(12.0)
                    .gap(0.0)
                    .child(inner),
            ))
            .children(motion.indicator(&LibraryEntry::Package(full_path.into()), true, ui))
            .into_any_element()
    } else {
        row
            .w_full()
            .h(px(VAULT_LIST_ROW_HEIGHT))
            .px(px(12.0))
            .py(px(8.0))
            .rounded(px(VAULT_LIST_ROW_RADIUS))
            .cursor_pointer()
            .flex()
            .items_center()
            .hover(move |s| s.bg(list_hover_bg))
            .on_mouse_down(MouseButton::Right, on_right_click)
            .on_click(on_left_click)
            .child(inner)
            .children(motion.indicator(&LibraryEntry::Package(full_path.into()), false, ui))
            .into_any_element()
    }
}

#[allow(clippy::too_many_arguments)]
fn render_snippet_card<V: 'static>(
    item: &SnippetSnapshot,
    is_grid: bool,
    multi_mode: bool,
    is_search: bool,
    ui: UiTokens,
    fg: Hsla,
    muted: Hsla,
    list_hover_bg: Hsla,
    motion: &motion::Motion,
    weak: &WeakEntity<V>,
    on_action: &(impl Fn(&mut V, SnippetsAction, &mut Window, &mut Context<V>) + Clone + 'static),
) -> AnyElement {
    let is_checked = item.is_checked;
    let preview_id = item.id.clone();
    let preview_tooltip = item.tooltip.clone();
    let id_open = item.id.clone();
    let id_ctx = item.id.clone();
    let id_dbg = item.id.clone();
    let id_edit_btn = item.id.clone();
    let id_chk = item.id.clone();
    let cb_open = on_action.clone();
    let cb_ctx = on_action.clone();
    let cb_edit_btn = on_action.clone();
    let cb_chk = on_action.clone();
    let weak_open = weak.clone();
    let weak_ctx = weak.clone();
    let weak_edit_btn = weak.clone();
    let weak_chk = weak.clone();
    let card_grp = SharedString::from(format!("snip-card-grp-{}", item.id));

    // Exact `SnippetsManager.tsx:1875-1930` DOM:
    // [Checkbox?] [44x44 VaultEntityIcon (sky Zap / violet Play)]
    // [Label + mono command preview] [shortkey?] [List-only hover Edit2]
    let inner = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .when(multi_mode, |r| {
            let weak_c = weak_chk.clone();
            let cb_c = cb_chk.clone();
            let id_c = id_chk.clone();
            r.child(
                NcCheckbox::new(
                    SharedString::from(format!("snip-chk-{}", item.id)),
                    is_checked,
                    &ui,
                )
                .on_change(move |_, window, cx| {
                    if let Some(view) = weak_c.upgrade() {
                        let cb = cb_c.clone();
                        let id = id_c.clone();
                        view.update(cx, |v, cx| {
                            cb(v, SnippetsAction::ToggleSelectItem(id), window, cx);
                        });
                    }
                }),
            )
        })
        .child(
            div()
                .w(px(44.0))
                .h(px(44.0))
                .flex_shrink_0()
                .rounded(px(RADIUS_XL))
                .bg(item.well_bg)
                .text_color(item.well_fg)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(if item.is_automation {
                        IconName::Play
                    } else {
                        IconName::Zap
                    })
                    .size(px(18.0))
                    .text_color(item.well_fg),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(2.0))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .child(item.name.clone()),
                )
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .font_family(MONO_FONT_FAMILY)
                        .text_size(px(11.0))
                        .line_height(px(16.0))
                        .text_color(muted)
                        .id(SharedString::from(format!("snip-preview-{}", item.id)))
                        .debug_selector(move || format!("snip-preview-{preview_id}"))
                        .tooltip(move |w,cx| {
                            let command = preview_tooltip.clone();
                            gpui_kit::component::tooltip::Tooltip::element(move |_, _| {
                                div().max_w(px(384.)).max_h(px(144.)).overflow_hidden()
                                    .debug_selector(|| "snippet-command-tooltip".into())
                                    .font_family(MONO_FONT_FAMILY).text_size(px(11.)).line_height(px(15.))
                                    .child(command.clone())
                            }).build(w,cx)
                        })
                        .child(item.preview.clone()),
                ),
        )
        .when_some(item.shortkey.clone(), |row, sk| {
            row.child(
                div()
                    .flex_shrink_0()
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(ui.border)
                    .bg(ui.muted.alpha(0.50))
                    .font_family(MONO_FONT_FAMILY)
                    .text_size(px(10.0))
                    .text_color(muted)
                    .child(sk),
            )
        })
        .when(!is_grid && !multi_mode, |row| {
            let grp = card_grp.clone();
            row.child(
                div()
                    .flex_shrink_0()
                    .opacity(0.0)
                    .group_hover(grp, |s| s.opacity(1.0))
                    .child(
                        NcButton::new(SharedString::from(format!("snip-edit-{}", item.id)), &ui)
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::IconSm)
                            .icon(IconName::Pencil)
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                UiInputRegistry::remove_prefix(
                                    window.window_handle().window_id(),
                                    SNIPPETS_EDIT_PREFIX,
                                    cx,
                                );
                                if let Some(view) = weak_edit_btn.upgrade() {
                                    let cb = cb_edit_btn.clone();
                                    let id = id_edit_btn.clone();
                                    view.update(cx, |v, cx| {
                                        cb(v, SnippetsAction::OpenEditor(id), window, cx);
                                    });
                                }
                            }),
                    ),
            )
        });

    let on_right_click = move |ev: &MouseDownEvent, w: &mut Window, cx: &mut App| {
        cx.stop_propagation();
        if let Some(view) = weak_ctx.upgrade() {
            let cb = cb_ctx.clone();
            let id = id_ctx.clone();
            let pos = ev.position;
            view.update(cx, |v, cx| {
                cb(
                    v,
                    SnippetsAction::OpenContextMenu(SnippetsContextTarget::Snippet(id), pos),
                    w,
                    cx,
                );
            });
        }
    };
    let on_left_click = move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
        if let Some(view) = weak_open.upgrade() {
            let cb = cb_open.clone();
            let id = id_open.clone();
            if multi_mode {
                view.update(cx, |v, cx| {
                    cb(v, SnippetsAction::ToggleSelectItem(id), w, cx);
                });
            } else {
                UiInputRegistry::remove_prefix(
                    w.window_handle().window_id(),
                    SNIPPETS_EDIT_PREFIX,
                    cx,
                );
                view.update(cx, |v, cx| {
                    cb(v, SnippetsAction::OpenEditor(id), w, cx);
                });
            }
        }
    };

    if is_grid {
        div()
            .id(SharedString::from(format!("snip-item-{}", item.id)))
            .debug_selector(move || format!("snip-item-{id_dbg}"))
            .when(!multi_mode && !is_search, |row| library_drag::card(motion, row, LibraryEntry::Item(item.id.clone()), &item.name, is_grid, ui, weak, on_action))
            .group(card_grp)
            .h(px(VAULT_GRID_CARD_HEIGHT))
            .rounded(px(RADIUS_XL))
            .cursor_pointer()
            .when(is_checked && multi_mode, |el| {
                el.bg(ui.primary.alpha(0.05))
                    .border_2()
                    .border_color(ui.primary.alpha(0.55))
            })
            .on_mouse_down(MouseButton::Right, on_right_click)
            .on_click(on_left_click)
            .child(motion.slide(
                LibraryEntry::Item(item.id.clone()),
                NcSoftCard::new(&ui)
                    .grid_hover_lift(format!("snip-item-lift-{}", item.id))
                    .p(12.0)
                    .gap(0.0)
                    .child(inner),
            ))
            .children(motion.indicator(&LibraryEntry::Item(item.id.clone()), true, ui))
            .into_any_element()
    } else {
        div()
            .id(SharedString::from(format!("snip-item-{}", item.id)))
            .debug_selector(move || format!("snip-item-{id_dbg}"))
            .when(!multi_mode && !is_search, |row| library_drag::card(motion, row, LibraryEntry::Item(item.id.clone()), &item.name, is_grid, ui, weak, on_action))
            .group(card_grp)
            .w_full()
            .h(px(VAULT_LIST_ROW_HEIGHT))
            .px(px(12.0))
            .py(px(8.0))
            .rounded(px(VAULT_LIST_ROW_RADIUS))
            .cursor_pointer()
            .flex()
            .items_center()
            .when(is_checked && multi_mode, |el| {
                el.bg(ui.primary.alpha(0.08))
            })
            .when(!(is_checked && multi_mode), |el| {
                el.hover(move |s| s.bg(list_hover_bg))
            })
            .on_mouse_down(MouseButton::Right, on_right_click)
            .on_click(on_left_click)
            .child(inner)
            .children(motion.indicator(&LibraryEntry::Item(item.id.clone()), false, ui))
            .into_any_element()
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_snippets_scroll_body<V: 'static>(
    tokens: &NetcattyTokens,
    ui: &UiTokens,
    state: &SnippetsState,
    fg: Hsla,
    muted: Hsla,
    list_hover_bg: Hsla,
    grid_cols: u16,
    is_grid: bool,
    live_query: &str,
    displayed_packages: Vec<(String, String, usize)>,
    visible_items: Vec<&SnippetItem>,
    on_action: impl Fn(&mut V, SnippetsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let cols = if is_grid {
        (grid_cols.max(1)) as usize
    } else {
        1
    };
    let query = live_query.trim_matches(netcatty_domain::collation::js_whitespace);
    let show_packages = !displayed_packages.is_empty() && query.is_empty();
    let multi_mode = state.multi_select_mode;

    let fallback = Messages::current(cx).text("snippets.commandFallback");
    let items: Vec<SnippetSnapshot> = visible_items
        .into_iter()
        .map(|item| {
            let (well_bg, well_fg) = snippet_icon_colors(tokens, item.kind);
            let preview = preview::summary(&item.code);
            let (preview, tooltip) = if preview.is_empty() {
                (fallback.to_owned(), fallback.to_owned())
            } else {
                (preview, preview::tooltip(&item.code))
            };
            SnippetSnapshot {
                id: item.id.clone(),
                name: item.name.clone(),
                preview,
                tooltip,
                is_automation: item.kind.is_automation_script(),
                well_bg,
                well_fg,
                is_checked: state.selected_item_ids.contains(&item.id),
                shortkey: state
                    .item_options
                    .get(&item.id)
                    .and_then(|o| o.shortkey.clone()),
            }
        })
        .collect();

    let mut rows: Vec<SnippetVisualRow> = Vec::new();
    if show_packages {
        rows.push(SnippetVisualRow::PackagesHeader);
        let pkg_rows = displayed_packages.len().div_ceil(cols);
        for row_ix in 0..pkg_rows {
            let start = row_ix * cols;
            let end = (start + cols).min(displayed_packages.len());
            rows.push(SnippetVisualRow::PackageRow {
                start,
                end,
                is_last: row_ix + 1 == pkg_rows,
            });
        }
    }
    if items.is_empty() {
        if !show_packages {
            rows.push(SnippetVisualRow::ScriptsEmpty);
        }
    } else {
        rows.push(SnippetVisualRow::ScriptsHeader {
            top_gap: show_packages,
        });
        let item_rows = items.len().div_ceil(cols);
        for row_ix in 0..item_rows {
            let start = row_ix * cols;
            let end = (start + cols).min(items.len());
            rows.push(SnippetVisualRow::ScriptRow {
                start,
                end,
                is_last: row_ix + 1 == item_rows,
            });
        }
    }

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for row in &rows {
        row.kind_tag().hash(&mut hasher);
    }
    let layout_sig = (rows.len(), grid_cols, is_grid, hasher.finish());
    let est_row_h = if is_grid {
        VAULT_GRID_CARD_HEIGHT + 12.0
    } else {
        VAULT_LIST_ROW_HEIGHT
    };
    if state.body_scroll.item_count() != rows.len()
        || state.body_list_layout.get() != layout_sig
    {
        state
            .body_scroll
            .reset_with_uniform_height(rows.len(), px(est_row_h));
        state.body_list_layout.set(layout_sig);
    }

    let messages = Messages::current(cx);
    let is_search = !query.is_empty();
    let empty_desc = if is_search {
        messages.format("snippets.search.noResults.desc", &[("query", query)])
    } else {
        messages.text("snippets.empty.desc").to_owned()
    };
    let ui_copy = *ui;
    let rows = Rc::new(rows);
    let packages = Rc::new(displayed_packages);
    let items = Rc::new(items);
    let weak = cx.entity().downgrade();
    let list_state = state.body_scroll.clone();
    let motion = state.motion.clone();
    let fading = motion.frame(is_grid, cx);

    div()
        .id("snippets-main-scroll")
        .when(fading, |d| {
            d.child(canvas(|_, w, _| w.request_animation_frame(), |_, _, _, _| {}).absolute().size_0())
        })
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_hidden()
        .child(
            gpui_kit::list(list_state.clone(), move |ix, _, _| match &rows[ix] {
                SnippetVisualRow::PackagesHeader => div()
                    .w_full()
                    // Packages are direct siblings in space-y-3. Scripts use their own space-y-2.
                    .pb(px(12.0))
                    .line_height(px(24.0))
                    .text_size(px(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(muted)
                    .child(messages.text("snippets.section.packages"))
                    .into_any_element(),
                SnippetVisualRow::PackageRow {
                    start,
                    end,
                    is_last,
                } => {
                    let row_pb = if *is_last || !is_grid { 0.0 } else { 12.0 };
                    if is_grid {
                        div()
                            .w_full()
                            .pb(px(row_pb))
                            .grid()
                            .grid_cols(grid_cols)
                            .gap(px(12.0))
                            .children(packages[*start..*end].iter().map(
                                |(name, full_path, count)| {
                                    render_package_card(
                                        name,
                                        full_path,
                                        *count,
                                        messages,
                                        true,
                                        ui_copy,
                                        fg,
                                        muted,
                                        list_hover_bg,
                                        &motion,
                                        &weak,
                                        &on_action,
                                    )
                                },
                            ))
                            .into_any_element()
                    } else {
                        let (name, full_path, count) = &packages[*start];
                        render_package_card(
                            name,
                            full_path,
                            *count,
                            messages,
                            false,
                            ui_copy,
                            fg,
                            muted,
                            list_hover_bg,
                            &motion,
                            &weak,
                            &on_action,
                        )
                    }
                }
                SnippetVisualRow::ScriptsHeader { top_gap } => div()
                    .w_full()
                    .when(*top_gap, |el| el.pt(px(12.0)))
                    .pb(px(8.0))
                    .line_height(px(24.0))
                    .text_size(px(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(muted)
                    .child(messages.text("snippets.section.snippets"))
                    .into_any_element(),
                SnippetVisualRow::ScriptsEmpty => div()
                    .w_full()
                    .py(px(64.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.0))
                    .text_color(muted)
                    .child(
                        div()
                            .size(px(56.0))
                            .rounded(px(16.0))
                            .bg(ui_copy.secondary)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(if is_search { IconName::Search } else { IconName::FileCode })
                                    .size(px(24.0))
                                    .text_color(muted.alpha(0.60)),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child(messages.text(if is_search { "snippets.search.noResults.title" } else { "snippets.empty.title" })),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .line_height(px(16.0))
                            .max_w(px(380.0))
                            .text_center()
                            .child(empty_desc.clone()),
                    )
                    .into_any_element(),
                SnippetVisualRow::ScriptRow {
                    start,
                    end,
                    is_last,
                } => {
                    let row_pb = if *is_last || !is_grid { 0.0 } else { 12.0 };
                    if is_grid {
                        div()
                            .w_full()
                            .pb(px(row_pb))
                            .grid()
                            .grid_cols(grid_cols)
                            .gap(px(12.0))
                            .children(items[*start..*end].iter().map(|item| {
                                render_snippet_card(
                                    item,
                                    true,
                                    multi_mode,
                                    is_search,
                                    ui_copy,
                                    fg,
                                    muted,
                                    list_hover_bg,
                                    &motion,
                                    &weak,
                                    &on_action,
                                )
                            }))
                            .into_any_element()
                    } else {
                        render_snippet_card(
                            &items[*start],
                            false,
                            multi_mode,
                            is_search,
                            ui_copy,
                            fg,
                            muted,
                            list_hover_bg,
                            &motion,
                            &weak,
                            &on_action,
                        )
                    }
                }
            })
            .size_full()
            .px(px(16.0))
            .pb(px(16.0)),
        )
        .child(
            Scrollbar::vertical(&list_state)
                .id("snippets-main-scrollbar")
                .mode(ScrollbarMode::Always)
                .styles(move |styles| {
                    styles
                        .track(|s| s.bg(Hsla::transparent_black()))
                        .thumb(move |s| {
                            s.bg(muted.alpha(0.32))
                                .width(px(4.0))
                                .inset(px(3.0))
                                .radius(px(2.0))
                        })
                }),
        )
        .into_any_element()
}
