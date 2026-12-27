use super::*;

#[derive(Debug, Clone)]
pub struct AiSessionSummary {
    pub id: SharedString,
    pub title: SharedString,
    pub relative_time: SharedString,
    pub active: bool,
}

/// Official Zed-style empty state pinned directly above the composer (`"Recent"` + `"View all"`, up to 3 rows).
pub fn ai_recent_empty_state(
    id: impl Into<ElementId>,
    recent_sessions: &[AiSessionSummary],
    labels: netcatty_ui::i18n::Messages,
    on_select: Option<Rc<dyn Fn(SharedString, &mut Window, &mut App) + 'static>>,
    on_view_all: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    tokens: &UiTokens,
) -> AnyElement {
    let t = *tokens;
    let base_id: ElementId = id.into();

    let rows: Vec<AnyElement> = recent_sessions
        .iter()
        .take(3)
        .enumerate()
        .map(|(idx, sess)| {
            let sid = sess.id.clone();
            let cb = on_select.clone();
            let row_group = SharedString::from(format!("ai-recent-row-group-{idx}"));
            let mut row = div()
                .id((base_id.clone(), SharedString::from(format!("rec-{idx}"))))
                .group(row_group.clone())
                .debug_selector(move || format!("ai-recent-row-{idx}"))
                .focusable()
                .tab_index(0)
                .role(Role::Button)
                .w_full()
                .py(px(6.))
                .cursor_pointer()
                .flex()
                .flex_row()
                .items_baseline()
                .justify_between()
                .gap(px(16.0))
                .child(
                    div()
                        .id((
                            base_id.clone(),
                            SharedString::from(format!("recent-title-{idx}")),
                        ))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.0))
                        .text_color(t.foreground.alpha(0.60))
                        .group_hover(row_group, move |s| s.text_color(t.foreground))
                        .debug_selector({
                            let untitled = sess.title.is_empty();
                            move || {
                                format!(
                                    "ai-recent-title-{idx}-{}",
                                    if untitled { "untitled" } else { "named" }
                                )
                            }
                        })
                        .child(if sess.title.is_empty() {
                            labels.text("ai.chat.untitled").into()
                        } else {
                            sess.title.clone()
                        }),
                )
                .child(
                    div()
                        .id((
                            base_id.clone(),
                            SharedString::from(format!("recent-time-{idx}")),
                        ))
                        .flex_shrink_0()
                        .text_size(px(11.0))
                        .text_color(t.muted_foreground.alpha(0.25))
                        .debug_selector({
                            let time = sess.relative_time.clone();
                            move || format!("ai-recent-time-{idx}-{time}")
                        })
                        .child(sess.relative_time.clone()),
                );
            if let Some(handler) = cb {
                row=row.on_click(move|_,w,cx|handler(sid.clone(),w,cx));
            }
            row.into_any_element()
        })
        .collect();

    let mut view_all_btn = div()
        .id((base_id.clone(), "view-all"))
        .debug_selector(|| "ai-recent-view-all".into())
        .focusable()
        .tab_index(0)
        .role(Role::Button)
        .cursor_pointer()
        .text_size(px(11.0))
        .text_color(t.muted_foreground.alpha(0.30))
        .hover(move |s| s.text_color(t.muted_foreground.alpha(0.50)))
        .child(labels.text("ai.chat.viewAll"));
    if let Some(cb) = on_view_all {
        view_all_btn=view_all_btn.on_click(move|_,w,cx|cb(w,cx));
    }

    div()
        .id(base_id)
        .flex_shrink_0()
        .w_full()
        .flex()
        .flex_col()
        .justify_end()
        .when(!rows.is_empty(), |this| {
            this.child(
                div()
                    .w_full()
                    .px(px(16.0))
                    .pb(px(4.0))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .w_full()
                            .mb(px(8.0))
                            .flex()
                            .flex_row()
                            .items_baseline()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(t.muted_foreground.alpha(0.30))
                                    .child(labels.text("ai.chat.recent")),
                            )
                            .child(view_all_btn),
                    )
                    .children(rows),
            )
        })
        .into_any_element()
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiHistoryScopeTab {
    Scoped,
    Global,
}

pub fn ai_history_search_field(
    scope: AiHistoryScopeTab,
    input: &Entity<InputState>,
    clear_search: Option<ClickHandler>,
    labels: netcatty_ui::i18n::Messages,
    ui: &UiTokens,
) -> AnyElement {
    let t = *ui;
    let search_field = input.clone();
    let (frame, field, icon, clear_id) = match scope {
        AiHistoryScopeTab::Scoped => (
            "ai-history-search-frame",
            "ai-history-search",
            "ai-history-search-icon",
            "ai-history-clear",
        ),
        AiHistoryScopeTab::Global => (
            "ai-manager-search-frame",
            "ai-manager-search",
            "ai-manager-search-icon",
            "ai-manager-clear",
        ),
    };
    div()
        .relative()
        .id(frame)
        .debug_selector(move || frame.into())
        .w_full()
        .h(px(32.))
        .rounded(px(RADIUS_MD))
        .border_1()
        .border_color(t.input)
        .bg(t.background)
        .child(
            div()
                .size_full()
                .pl(px(32.))
                .pr(px(28.))
                .id(field)
                .debug_selector(move || field.into())
                .child(
                    Input::new(input)
                        .appearance(false)
                        .h_full()
                        .p_0()
                        .text_size(px(12.)),
                ),
        )
        .child(
            div()
                .absolute()
                .left(px(9.))
                .top(px(8.5))
                .size(px(13.))
                .id(icon)
                .debug_selector(move || icon.into())
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    search_field.update(cx, |field, cx| field.focus(w, cx));
                    w.prevent_default();
                    cx.stop_propagation();
                })
                .child(
                    Icon::new(IconName::Search)
                        .size(px(13.))
                        .text_color(t.muted_foreground.alpha(0.5)),
                ),
        )
        .when_some(clear_search, |bar, clear| {
            bar.child(
                div()
                    .id(clear_id)
                    .debug_selector(move || clear_id.into())
                    .focusable()
                    .tab_index(0)
                    .role(Role::Button)
                    .aria_label(labels.text("ai.chat.clearSessionSearch"))
                    .absolute()
                    .right(px(7.))
                    .top(px(9.))
                    .size(px(12.))
                    .cursor_pointer()
                    .text_color(t.muted_foreground.alpha(0.5))
                    .hover(move |s| s.text_color(t.muted_foreground))
                    .on_click(move |e, w, cx| clear(e, w, cx))
                    .child(Icon::new(IconName::X).size(px(12.))),
            )
        })
        .into_any_element()
}

pub struct AiSessionHistoryDrawerProps {
    pub global_content: Option<AnyElement>,
    pub scope: AiHistoryScopeTab,
    pub show_scope_tabs: bool,
    pub rename_editor: Option<(SharedString, AnyElement)>,
    pub on_files: Option<(FocusHandle, MenuTrigger)>,
    pub search_input: Entity<InputState>,
    pub labels: netcatty_ui::i18n::Messages,
    pub status: Option<(&'static str, bool)>,
    pub load_more: Option<(String, ClickHandler)>,
    pub clear_search: Option<ClickHandler>,
    pub sessions: Vec<AiSessionSummary>,
    pub on_scope_change: Option<Rc<dyn Fn(AiHistoryScopeTab, &mut Window, &mut App) + 'static>>,
    pub on_select: Option<Rc<dyn Fn(SharedString, &mut Window, &mut App) + 'static>>,
    pub on_rename: Option<Rc<dyn Fn(SharedString, &mut Window, &mut App) + 'static>>,
    pub on_delete: Option<Rc<dyn Fn(SharedString, &mut Window, &mut App) + 'static>>,
    pub on_close: Option<ClickHandler>,
}

const HISTORY_ROW_HEIGHT: f32 = 41.0;
const HISTORY_LOAD_MORE_HEIGHT: f32 = 34.0;
const HISTORY_OVERSCAN: usize = 6;

struct HistoryListViewport {
    scroll: ScrollHandle,
    renaming_id: Option<SharedString>,
}

/// Official `AIChatSessionHistoryDrawer.tsx` full-panel drawer with scope tabs,
/// real searchable `InputState`, relative time, rename, and delete actions.
pub fn ai_session_history_drawer(
    id: impl Into<ElementId>,
    props: AiSessionHistoryDrawerProps,
    tokens: &UiTokens,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let t = *tokens;
    let base_id: ElementId = id.into();

    let hints = window.use_keyed_state((base_id.clone(), "action-hints"), cx, |_, _| history_action::Hints::default());

    let mut close_btn = div()
        .id((base_id.clone(), "close"))
        .debug_selector(|| "ai-history-close".into())
        .focusable().tab_index(0).role(Role::Button)
        .aria_label(props.labels.text("common.close"))
        .size(px(14.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_color(t.muted_foreground.alpha(0.6))
        .hover(move |s| s.text_color(t.muted_foreground))
        .child(Icon::new(IconName::X).size(px(14.0)));
    if let Some(cb) = props.on_close {
        close_btn = close_btn.on_click(move |ev, window, cx| cb(ev, window, cx));
    }

    let make_scope_tab = |tab: AiHistoryScopeTab, label: &'static str| {
        let active = props.scope == tab;
        let cb = props.on_scope_change.clone();
        let mut btn = div()
            .id((base_id.clone(), label)).debug_selector(move || if tab == AiHistoryScopeTab::Global { "ai-history-global".into() } else { "ai-history-scoped".into() })
            .focusable().tab_index(0).role(Role::Tab).aria_selected(active).aria_label(label)
            .px(px(6.0))
            .py(px(2.0))
            .line_height(px(16.5))
            .rounded(px(4.0))
            .cursor_pointer()
            .text_size(px(11.0))
            .when(active, |this| this.bg(t.muted).text_color(t.foreground))
            .when(!active, |this| {
                this.text_color(t.muted_foreground.alpha(0.6))
                    .hover(move |s| s.text_color(t.muted_foreground))
            })
            .child(label);
        if let Some(handler) = cb {
            btn = btn.on_click(move |_, window, cx| handler(tab, window, cx));
        }
        btn
    };

    let shell = history_action::navigation(div().id(base_id.clone()), &hints, cx)
        .flex_1()
        .min_h_0()
        .w_full()
        .bg(t.background)
        .flex()
        .flex_col()
        // Drawer header
        .child(
            div()
                .w_full()
                .debug_selector(|| "ai-history-head".into())
                .px(px(16.0))
                .py(px(10.0))
                .flex_shrink_0()
                .border_b_1()
                .border_color(t.border.alpha(0.3))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(if props.show_scope_tabs {
                    div().id((base_id.clone(), "scope-tabs")).role(Role::TabList)
                        .p(px(2.0))
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(t.border.alpha(0.4))
                        .flex()
                        .flex_row()
                        .items_center()
                        .child(make_scope_tab(
                            AiHistoryScopeTab::Scoped,
                            props.labels.text("ai.chat.managerScopeTab"),
                        ))
                        .child(make_scope_tab(
                            AiHistoryScopeTab::Global,
                            props.labels.text("ai.chat.managerAllChatsTab"),
                        ))
                        .into_any_element()
                } else {
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.foreground.alpha(0.8))
                        .child(props.labels.text("ai.chat.allSessions"))
                        .into_any_element()
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .when_some(props.on_files, |bar, (focus, action)| {
                            bar.child(bind_menu_trigger(
                                div()
                                    .id("ai-history-files")
                                    .track_focus(&focus)
                                    .tab_index(0)
                                    .debug_selector(|| "ai-history-files".into())
                                    .aria_label(props.labels.text("ai.chat.managerMoreActions"))
                                    .size(px(14.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_color(t.muted_foreground.alpha(0.6))
                                    .hover(|s| s.text_color(t.muted_foreground))
                                    .child(Icon::new(IconName::Ellipsis).size(px(14.))),
                                action,
                            ))
                        })
                        .child(close_btn),
                ),
        )
        ;
    if let Some(global) = props.global_content { return shell.child(global).into_any_element(); }
    let sessions = props.sessions;
    let load_more = props.load_more;
    let has_load_more = load_more.is_some();
    let renaming_id = props.rename_editor.as_ref().map(|(id, _)| id.clone());
    let base_offset = if has_load_more { HISTORY_LOAD_MORE_HEIGHT } else { 0.0 };
    let total_height = base_offset + sessions.len() as f32 * HISTORY_ROW_HEIGHT;
    let viewport = window.use_keyed_state(
        (base_id.clone(), "session-list-viewport"),
        cx,
        |_, _| HistoryListViewport {
            scroll: ScrollHandle::new(),
            renaming_id: None,
        },
    );
    let fallback_h = f32::from(window.viewport_size().height);
    let (scroll, measured_height) = viewport.update(cx, |state, _| {
        let measured = state.scroll.bounds().size.height;
        let view_h = if measured > px(0.) {
            f32::from(measured)
        } else {
            fallback_h
        };
        if sessions.is_empty() && !has_load_more {
            state.scroll.set_offset(point(px(0.), px(0.)));
        } else if state.renaming_id != renaming_id {
            if let Some(new_id) = &renaming_id {
                if let Some(idx) = sessions.iter().position(|s| &s.id == new_id) {
                    let row_top = base_offset + idx as f32 * HISTORY_ROW_HEIGHT;
                    let row_bottom = row_top + HISTORY_ROW_HEIGHT;
                    let cur_top = f32::from(-state.scroll.offset().y);
                    let max_top = (total_height - view_h).max(0.0);
                    let target = if row_top < cur_top {
                        Some(row_top)
                    } else if row_bottom > cur_top + view_h {
                        Some((row_bottom - view_h).max(0.0))
                    } else {
                        None
                    };
                    if let Some(y) = target {
                        state
                            .scroll
                            .set_offset(point(px(0.), px(-y.clamp(0.0, max_top))));
                    }
                }
            }
            state.renaming_id = renaming_id.clone();
        }
        (state.scroll.clone(), measured)
    });
    let view_h = if measured_height > px(0.) {
        f32::from(measured_height)
    } else {
        fallback_h
    };
    let scroll_top = f32::from(-scroll.offset().y).clamp(0.0, (total_height - view_h).max(0.0));
    let start_idx = if sessions.is_empty() {
        0
    } else {
        let first = (((scroll_top - base_offset).max(0.0)) / HISTORY_ROW_HEIGHT).floor() as usize;
        first.min(sessions.len()).saturating_sub(HISTORY_OVERSCAN)
    };
    let end_idx = if sessions.is_empty() {
        0
    } else {
        let last = (((scroll_top + view_h - base_offset).max(0.0)) / HISTORY_ROW_HEIGHT).ceil()
            as usize;
        (last + HISTORY_OVERSCAN).min(sessions.len())
    };
    let show_load_more = has_load_more && scroll_top < base_offset + HISTORY_OVERSCAN as f32 * HISTORY_ROW_HEIGHT;
    let mut rename_editor = props.rename_editor;
    let on_select = props.on_select;
    let on_rename = props.on_rename;
    let on_delete = props.on_delete;
    let labels = props.labels;
    let visible_rows: Vec<AnyElement> = sessions
        .into_iter()
        .enumerate()
        .skip(start_idx)
        .take(end_idx.saturating_sub(start_idx))
        .map(|(idx, sess)| {
            let sid_sel = sess.id.clone();
            let cb_sel = on_select.clone();
            let is_editing = renaming_id.as_ref() == Some(&sess.id);
            let editor = if is_editing
                && rename_editor.as_ref().is_some_and(|(id, _)| id == &sess.id)
            {
                rename_editor.take().map(|(_, el)| el)
            } else {
                None
            };
            let group = SharedString::from(format!("ai-history-actions-{}", sess.id));
            let action = |name, hint, icon, callback| history_action::Action {
                session: sess.id.clone(),
                group: group.clone(),
                name,
                label: labels.text(hint),
                icon,
                index: idx,
                callback,
                tokens: t,
                hints: hints.clone(),
            };
            let mut row = div()
                .id((base_id.clone(), sess.id.clone()))
                .group(group.clone())
                .focusable()
                .tab_index(0)
                .focus_visible(move |s| history_action::focus_outline(s, t.ring))
                .role(Role::Button)
                .aria_label(sess.title.clone())
                .debug_selector(move || format!("ai-history-row-{idx}"))
                .w_full()
                .h(px(HISTORY_ROW_HEIGHT))
                .py(px(10.0))
                .border_b_1()
                .border_color(t.border.alpha(0.2))
                .cursor_pointer()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .text_color(if sess.active { t.foreground } else { t.foreground.alpha(0.7) })
                .hover(move |s| s.text_color(t.foreground))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.0))
                        .debug_selector(move || format!("ai-history-title-{idx}"))
                        .line_height(px(19.5))
                        .child(editor.unwrap_or_else(|| {
                            div().truncate().child(sess.title).into_any_element()
                        })),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .flex_shrink_0()
                        .child(
                            div()
                                .text_size(px(12.0))
                                .debug_selector(move || format!("ai-history-time-{idx}"))
                                .line_height(px(18.))
                                .whitespace_nowrap()
                                .text_color(t.muted_foreground.alpha(0.5))
                                .child(sess.relative_time),
                        )
                        .when_some(on_rename.clone().filter(|_| !is_editing), |meta, cb| {
                            meta.child(action("rename", "ai.chat.renameChat", IconName::Pencil, cb))
                        })
                        .when_some(on_delete.clone(), |meta, cb| {
                            meta.child(action("delete", "common.delete", IconName::Trash, cb))
                        }),
                );

            if let Some(sel) = cb_sel {
                let hotkey = sel.clone();
                let session_id = sid_sel.clone();
                row = row
                    .on_click(move |_, window, cx| sel(sid_sel.clone(), window, cx))
                    .on_key_down(move |e, w, cx| {
                        if !is_editing && matches!(e.keystroke.key.as_str(), "enter" | "space") {
                            cx.stop_propagation();
                            hotkey(session_id.clone(), w, cx);
                        }
                    });
            }
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(base_offset + idx as f32 * HISTORY_ROW_HEIGHT))
                .h(px(HISTORY_ROW_HEIGHT))
                .child(row)
                .into_any_element()
        })
        .collect();
    let owner = window.current_view();
    let measured_scroll = scroll.clone();

    shell
        .child(
            div()
                .w_full()
                .px(px(12.0))
                .py(px(8.0))
                .flex_shrink_0()
                .border_b_1()
                .border_color(t.border.alpha(0.3))
                .child(
                    ai_history_search_field(AiHistoryScopeTab::Scoped, &props.search_input, props.clear_search, props.labels, &t),
                ),
        )
        // Session list
        .child(
            div()
                .id((base_id.clone(), "list"))
                .flex_1()
                .min_h_0()
                .w_full()
                .track_scroll(&scroll)
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .px(px(12.0))
                .when_some(props.status, |list, (status, busy)| {
                    list.child(
                        div()
                            .id("ai-history-status")
                            .flex_shrink_0()
                            .debug_selector(move || {
                                if busy {
                                    "ai-history-searching".into()
                                } else {
                                    "ai-history-empty".into()
                                }
                            })
                            .w_full()
                            .flex()
                            .when(busy, |s| s.role(Role::Status).px(px(4.)).py(px(8.))
                                .text_size(px(12.)).line_height(px(18.)).text_color(t.muted_foreground.alpha(0.6)))
                            .when(!busy, |s| s.py(px(48.)).justify_center().text_size(px(13.))
                                .line_height(px(19.5)).text_color(t.muted_foreground.alpha(0.4)))
                            .child(status),
                    )
                })
                .when(total_height > 0.0, |container| {
                    container.child(
                        div()
                            .relative()
                            .w_full()
                            .h(px(total_height))
                            .flex_shrink_0()
                            .child(
                                canvas(
                                    move |_, w, _| {
                                        let measured = measured_scroll.bounds().size.height;
                                        if measured_height != measured {
                                            w.on_next_frame(move |_, cx| cx.notify(owner));
                                        }
                                    },
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .inset_0(),
                            )
                            .when_some(
                                load_more.filter(|_| show_load_more),
                                |el, (label, load)| {
                                    el.child(
                                        div()
                                            .absolute()
                                            .left_0()
                                            .right_0()
                                            .top_0()
                                            .h(px(HISTORY_LOAD_MORE_HEIGHT))
                                            .child(
                                                div()
                                                    .id("ai-history-more")
                                                    .debug_selector(|| "ai-history-more".into())
                                                    .focusable()
                                                    .tab_index(0)
                                                    .role(Role::Button)
                                                    .aria_label(label.clone())
                                                    .w_full()
                                                    .h_full()
                                                    .py(px(8.))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .text_size(px(12.))
                                                    .text_color(t.muted_foreground.alpha(0.5))
                                                    .hover(move |s| s.text_color(t.muted_foreground))
                                                    .on_click(move |e, w, cx| load(e, w, cx))
                                                    .child(label),
                                            ),
                                    )
                                },
                            )
                            .children(visible_rows),
                    )
                }),
        )
        .into_any_element()
}

