use super::*;

pub(super) fn history_results<'a>(
    state: &'a HistoryPanelState,
    query: &str,
    labels: Messages,
) -> (Vec<&'a HistoryEntry>, Option<String>) {
    let source = state.rows();
    let total = (!source.is_empty()).then(|| {
        labels.format(
            "history.meta.count",
            &[("count", &source.len().to_string())],
        )
    });
    let query = if query.trim_matches(|c: char| c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}')).is_empty() {
        String::new()
    } else {
        query.to_lowercase()
    };
    let rows = source
        .iter()
        .filter(|e| {
            query.is_empty()
                || e.command.to_lowercase().contains(&query)
                || e.host_label.to_lowercase().contains(&query)
        })
        .collect();
    (rows, total)
}

pub(super) fn history_search_labels(
    state: &HistoryPanelState,
    labels: Messages,
) -> (&'static str, &'static str) {
    let empty = if state.rows().is_empty() {
        labels.text("history.empty.noHistory")
    } else {
        labels.text("common.noResultsFound")
    };
    (labels.text("history.searchPlaceholder"), empty)
}

// CSS white-space: nowrap collapses tabs, segment breaks and ordinary
// spaces. Keep non-breaking spaces, and never rewrite the command used by
// search, the pre-wrapped detail, the tooltip or terminal actions.
fn history_inline_text(value: &str) -> String {
    let mut text = String::with_capacity(value.len());
    for part in value.split([' ', '\t', '\r', '\n']).filter(|s| !s.is_empty()) {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(part);
    }
    text
}

fn history_button(element: Stateful<Div>, label: &'static str, disabled: bool) -> Stateful<Div> {
    element
        .role(Role::Button)
        .aria_label(label)
        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(label).build(w, cx))
        .when(!disabled, |el| el.focusable().tab_index(0))
}

// HistorySidePanel uses local civil time, including seconds, only in the detail strip.
fn history_time(ms: Option<i64>, locale: &str) -> Option<String> {
    use chrono::Timelike;
    let local = chrono::DateTime::from_timestamp_millis(ms.filter(|&ms| ms != 0)?)?
        .with_timezone(&chrono::Local);
    let morning = local.hour() < 12;
    let pattern = match locale {
        "zh-CN" => "%Y/%-m/%-d %H:%M:%S",
        "zh-TW" if morning => "%Y/%-m/%-d\u{2009}上午%-I:%M:%S",
        "zh-TW" => "%Y/%-m/%-d\u{2009}下午%-I:%M:%S",
        "ar" if morning => "%-d\u{200f}/%-m\u{200f}/%Y، %-I:%M:%S ص",
        "ar" => "%-d\u{200f}/%-m\u{200f}/%Y، %-I:%M:%S م",
        "es" => "%-d/%-m/%Y, %-H:%M:%S",
        "ru" => "%d.%m.%Y, %H:%M:%S",
        _ => "%-m/%-d/%Y, %-I:%M:%S %p",
    };
    Some(local.format(pattern).to_string())
}

fn refresh_icon(id: &'static str, size: f32, loading: bool) -> AnyElement {
    let icon = Icon::new(IconName::RefreshCw).size(px(size));
    if !loading {
        return icon.into_any_element();
    }
    icon.with_animation(
        id,
        Animation::new(std::time::Duration::from_secs(1)).repeat(),
        |icon, progress| icon.rotate(percentage(progress)),
    ).into_any_element()
}

pub fn render_history_panel(
    tokens: &NetcattyTokens,
    state: &HistoryPanelState,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let input_owner = window.window_handle().window_id();
    use SidePanelAction as A;
    let ui = to_ui_tokens(tokens);
    let labels = crate::chrome::i18n::Messages::current(cx);
    let save_snippet_label = labels.text("history.action.saveAsSnippet");
    let run_label = labels.text("history.action.run");
    let paste_label = labels.text("history.action.paste");
    let delete_label = labels.text("history.action.delete");
    let search_key = state.search_key();
    let (placeholder, search_empty) = history_search_labels(state, labels);
    let input = UiInputRegistry::ensure(&search_key, &state.search_query, placeholder, window, cx);
    let query = UiInputRegistry::value(input_owner, &search_key, cx);
    let (rows, total) = history_results(state, &query, labels);
    let global = state.scope == HistoryScope::Global;
    let button = |id: &str, label: &'static str, action: A| {
        let dispatch = dispatch.clone();
        let selector = id.to_owned();
        history_button(
            div()
                .id(SharedString::from(id.to_owned()))
                .debug_selector(move || selector.clone())
                .flex_shrink_0()
                .px(px(6.))
                .py(px(3.))
                .rounded(px(4.))
                .cursor_pointer()
                .text_size(px(11.))
                .hover(|s| s.bg(tokens.host_tree_row_hover))
                .child(label.to_owned())
                .on_click(move |_, w, cx| dispatch(action.clone(), w, cx)),
            label,
            false,
        )
    };
    let scope_button = |id: &str, label: &str, icon: IconName, scope| {
        let tip = label.to_owned();
        let dispatch = dispatch.clone();
        let current = scope == state.scope;
        let selector = id.to_owned();
        div()
            .id(SharedString::from(id.to_owned()))
            .debug_selector(move || selector.clone())
            .min_w_0()
            .when(scope == HistoryScope::Host, |el| el.max_w(px(144.)))
            .px(px(8.))
            .py(px(2.))
            .rounded(px(4.))
            .cursor_pointer()
            .text_size(px(10.))
            .line_height(px(16.))
            .flex()
            .items_center()
            .gap(px(4.))
            .tooltip(move |w, cx| {
                gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
            })
            .role(Role::Tab)
            .aria_label(label.to_owned())
            .aria_selected(scope == state.scope)
            .focusable()
            .tab_index(0)
            .text_color(if scope == state.scope {
                tokens.foreground
            } else {
                tokens.muted_foreground
            })
            .when(scope == state.scope, |el| {
                el.bg(tokens.muted).font_weight(FontWeight::MEDIUM)
            })
            .when(!current, |el| el.hover(|s| s.text_color(tokens.foreground)))
            .child(Icon::new(icon).size(px(10.)).flex_shrink_0())
            .child(div().min_w_0().truncate().child(label.to_owned()))
            .on_click(move |_, w, cx| {
                if !current {
                    dispatch(A::HistorySetScope(scope), w, cx)
                }
            })
    };
    let count = rows.len();
    let is_remote_error = !global
        && state.session.is_some()
        && state.supported
        && !state.loading
        && state.status_notice.is_some();
    let no_matches = count == 0 && !state.rows().is_empty();
    let empty = if global && state.global_entries.is_empty() {
        labels.text("history.empty.noGlobalHistory")
    } else if !global && state.session.is_none() {
        labels.text("history.empty.noSession")
    } else if !global && !state.supported {
        labels.text("history.empty.unsupportedProtocol")
    } else if !global && state.loading && state.entries.is_empty() {
        labels.text("history.loading")
    } else {
        search_empty
    };
    let selected_id = state.selected_id.clone();
    // The list callback needs owned rows. Share only the current result across
    // scroll frames and replace it when the filter or command history changes.
    let viewport = window.use_keyed_state(
        SharedString::from(format!("sp-history-virtual.{}", state.workspace)),
        cx,
        |_, _| {
            (
                ListState::new(0, ListAlignment::Top, px(128.)),
                selected_id.clone(),
                query.clone(),
                std::rc::Rc::new(Vec::<HistoryEntry>::new()),
                state.scroll_anchor.get(),
            )
        },
    );
    let (list_state, rows, reveal) =
        viewport.update(cx, |(list, previous, previous_query, snapshot, parked), _| {
            let changed = snapshot.len() != count || !snapshot.iter().eq(rows.iter().copied());
            if changed {
                *snapshot = std::rc::Rc::new(rows.into_iter().cloned().collect());
            }
            let selection_changed = previous != &selected_id;
            let index_of = |id: &Option<String>| {
                let id = id.as_ref()?;
                snapshot.iter().position(|r| &r.id == id)
            };
            let reveal = selection_changed.then(|| index_of(&selected_id)).flatten();
            if changed || previous_query != &query {
                list.reset(count);
                if let Some((item_ix, offset_in_item)) = parked.take() {
                    list.scroll_to(ListOffset { item_ix, offset_in_item });
                }
                previous_query.clone_from(&query);
            } else if selection_changed {
                // Expansion only changes two row heights. Resetting the list
                // also discards the scroll anchor, even on collapse.
                for index in [index_of(previous), reveal].into_iter().flatten() {
                    list.remeasure_items(index..index + 1);
                }
            }
            previous.clone_from(&selected_id);
            (list.clone(), snapshot.clone(), reveal)
        });
    if let Some(index) = reveal {
        // Wait for the wrapped command and actions to be measured. Do not
        // scroll a new selection or a filtered list on a stale callback.
        let selected = selected_id.clone();
        let snapshot = std::rc::Rc::downgrade(&rows);
        window.on_next_frame(move |window, cx| {
            let (list, current, _, rows, _) = viewport.read(cx);
            if current != &selected || snapshot.as_ptr() != std::rc::Rc::as_ptr(rows) {
                return;
            }
            if let Some(item) = list.bounds_for_item(index) {
                let overflow = item.bottom() - list.viewport_bounds().bottom();
                if overflow > px(0.) {
                    list.scroll_by(overflow);
                    window.refresh();
                }
            }
        });
    }
    let anchor = state.scroll_anchor.clone();
    let scroll = list_state.clone();
    let list = if no_matches {
        div()
            .id("sp-history-no-matches")
            .debug_selector(|| "sp-history-no-matches".into())
            .px(px(12.))
            .py(px(16.))
            .text_size(px(12.))
            .text_color(tokens.muted_foreground)
            .text_center()
            .italic()
            .child(empty)
            .into_any_element()
    } else if count == 0 && is_remote_error {
        // Refresh errors have their own retry block above the cached list.
        div().into_any_element()
    } else if count == 0 {
        let loading = !global && state.supported && state.session.is_some() && state.loading;
        div()
            .flex()
            .flex_col()
            .items_center()
            .px(px(16.))
            .py(px(40.))
            .text_size(px(12.))
            .text_color(tokens.muted_foreground)
            .child(div().mb(px(8.)).opacity(if loading { 0.6 } else { 0.4 }).child(
                if loading {
                    refresh_icon("history-loading", 20., true)
                } else {
                    Icon::new(IconName::Terminal).size(px(24.)).into_any_element()
                }
            ))
            .child(div().text_center().child(empty))
            .into_any_element()
    } else {
        let dispatch = dispatch.clone();
        let palette = *tokens;
        let workspace = state.workspace.clone();
        list(list_state, move |index, window, cx| {
            let tokens = &palette;
            let entry = &rows[index];
            let select = dispatch.clone();
            let id = entry.id.clone();
            let active = selected_id.as_deref() == Some(id.as_str());
            let row_focus = window
                .use_keyed_state(
                    SharedString::from(format!("sp-history-row-focus.{workspace}.{}", entry.id)),
                    cx,
                    |_, cx| cx.focus_handle(),
                )
                .read(cx)
                .clone();
            let focus_within = row_focus.contains_focused(window, cx);
            let action = |suffix: &'static str, icon, action: A| {
                let label = match &action {
                    A::HistoryRunEntry(_) => run_label,
                    A::HistoryInsertEntry(_) => paste_label,
                    A::HistoryDelete(_) => delete_label,
                    _ => save_snippet_label,
                };
                history_button(
                    mini_icon_btn_dispatch_sized(
                        suffix,
                        icon,
                        12.0,
                        false,
                        false,
                        tokens,
                        action,
                        dispatch.clone(),
                    )
                    .debug_selector(move || format!("sp-history-{suffix}-{index}")),
                    label,
                    false,
                )
            };
            let mut info = div()
                .id("sp-history-row")
                .debug_selector(move || format!("sp-history-select-{index}"))
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .justify_center()
                .when(!active, |el| {
                    let command = crate::chrome::vault::snippets::preview::tooltip(&entry.command);
                    let label = (global && !entry.host_label.is_empty()).then(|| entry.host_label.clone());
                    el.tooltip(move |w, cx| {
                        let command = command.clone();
                        let label = label.clone();
                        gpui_kit::component::tooltip::Tooltip::element(move |_, _| {
                            div()
                                .max_w(px(384.))
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .when_some(label.clone(), |el, label| {
                                    el.child(div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).child(label))
                                })
                                .child(
                                    div()
                                        .font_family(MONO_FONT_FAMILY)
                                        .text_size(px(11.))
                                        .line_height(px(15.))
                                        .max_h(px(144.))
                                        .overflow_hidden()
                                        .child(if command.is_empty() { "—".to_owned() } else { command.clone() }),
                                )
                        }).build(w, cx)
                    })
                })
                .child(
                    div()
                        .truncate()
                        .font_family(MONO_FONT_FAMILY)
                        .text_size(px(11.))
                        .line_height(px(16.))
                        .child(history_inline_text(&entry.command)),
                );
            if global && !entry.host_label.is_empty() {
                info = info.child(
                    div()
                        .truncate()
                        .text_size(px(10.))
                        .line_height(px(14.))
                        .text_color(tokens.muted_foreground)
                        .child(history_inline_text(&entry.host_label)),
                );
            }
            let group = SharedString::from(format!("sp-history-row-hover-{index}"));
            let actions = div()
                .id("history-actions")
                .when(focus_within, |el| {
                    el.debug_selector(move || format!("sp-history-actions-focused-{index}"))
                })
                .on_click(|_, _, cx| cx.stop_propagation())
                .in_focus(|s| s.opacity(1.))
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(2.))
                .opacity(if focus_within { 1. } else { 0. })
                .group_hover(group.clone(), |s| s.opacity(1.))
                .child(action(
                    "run",
                    IconName::Play,
                    A::HistoryRunEntry(entry.id.clone()),
                ))
                .child(action(
                    "paste",
                    IconName::Clipboard,
                    A::HistoryInsertEntry(entry.id.clone()),
                ))
                .child(action(
                    "save",
                    IconName::FileCode,
                    A::HistorySaveSnippet(entry.id.clone()),
                ))
                .when(global, |el| {
                    el.child(action(
                        "delete",
                        IconName::Trash,
                        A::HistoryDelete(entry.id.clone()),
                    ))
                });
            let row_h = if global && !entry.host_label.is_empty() {
                46.
            } else {
                36.
            };
            let entry_selector = format!("sp-history-entry-{index}");
            let row = div()
                .id("history-hover")
                .debug_selector(move || entry_selector.clone())
                .cursor_pointer()
                .role(Role::Button)
                .aria_expanded(active)
                .aria_label(entry.command.clone())
                .track_focus(&row_focus)
                .tab_index(0)
                .on_click(move |_, w, cx| select(A::HistorySelectEntry(id.clone()), w, cx))
                .group(group)
                .w_full()
                .min_w_0()
                .px(px(12.))
                .h(px(row_h))
                .max_h(px(row_h))
                .overflow_hidden()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .hover(|s| s.bg(tokens.accent.alpha(0.50)))
                .when(active, |el| el.bg(tokens.accent.alpha(0.30)))
                .child(info)
                .child(actions);
            // Keep focus on the same command when new history arrives. Index-based
            // button IDs could otherwise make Enter run a different command.
            let mut item = div()
                .id(SharedString::from(format!(
                    "history-item-{}:{workspace}:{global}:{}",
                    workspace.len(), entry.id
                )))
                .flex()
                .flex_col()
                .w_full()
                .min_w_0()
                .child(row);
            if active {
                let timestamp = history_time(entry.timestamp, labels.locale());
                let detail_actions = div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(action(
                        "detail-run",
                        IconName::Play,
                        A::HistoryRunEntry(entry.id.clone()),
                    ))
                    .child(action(
                        "detail-paste",
                        IconName::Clipboard,
                        A::HistoryInsertEntry(entry.id.clone()),
                    ))
                    .child(action(
                        "detail-save",
                        IconName::FileCode,
                        A::HistorySaveSnippet(entry.id.clone()),
                    ))
                    .when(global, |el| {
                        el.child(action(
                            "detail-delete",
                            IconName::Trash,
                            A::HistoryDelete(entry.id.clone()),
                        ))
                    });
                let meta_row = div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(4.))
                    .mt(px(4.))
                    .min_h(px(24.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .line_height(px(14.))
                            .text_size(px(10.))
                            .text_color(tokens.muted_foreground)
                            .when(global && !entry.host_label.is_empty(), |el| {
                                el.child(div().truncate().child(history_inline_text(&entry.host_label)))
                            })
                            .when_some(timestamp, |el, t| el.child(div().truncate().child(t))),
                    )
                    .child(detail_actions);
                item = item.child(
                    div()
                        .id(("history-detail", index))
                        .debug_selector(move || format!("sp-history-detail-{index}"))
                        .border_b_1()
                        .border_color(tokens.border.alpha(0.4))
                        .bg(tokens.muted.alpha(0.2))
                        .px(px(12.))
                        .py(px(6.))
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .font_family(MONO_FONT_FAMILY)
                                .text_size(px(11.))
                                .line_height(px(16.))
                                .line_clamp(3)
                                .max_h(px(48.))
                                .overflow_hidden()
                                .child(entry.command.clone()),
                        )
                        .child(meta_row),
                );
            }
            item.into_any_element()
        })
        .flex_1()
        .w_full()
        .min_w_0()
        .min_h_0()
        .into_any_element()
    };
    div()
        .id("sp-history-root")
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .min_h_0()
        .text_color(tokens.foreground)
        .child(
            div()
                .id("sp-history-search-bar")
                .debug_selector(|| "sp-history-search-bar".into())
                .w_full()
                .flex_shrink_0()
                .h(px(32.))
                .px(px(8.))
                .gap(px(6.))
                .flex()
                .items_center()
                .border_b_1()
                .border_color(tokens.border.alpha(0.5))
                .child(
                    div()
                        .id("sp-history-search")
                        .debug_selector(|| "sp-history-search".into())
                        .min_w_0()
                        .flex_1()
                        .h(px(24.))
                        .rounded(px(6.))
                        .bg(tokens.muted.alpha(0.3))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            Icon::new(IconName::Search)
                                .size(px(12.))
                                .text_color(tokens.muted_foreground),
                        )
                        .child(
                            div().flex_1().min_w_0().child(
                                Input::new(&input)
                                    .appearance(false)
                                    .p_0()
                                    .text_size(px(12.)),
                            ),
                        ),
                )
                .when(global, |el| {
                    el.child(history_button(
                        div()
                            .id("sp-history-clear")
                            .debug_selector(|| "sp-history-clear".into())
                            .size(px(24.))
                            .flex_shrink_0()
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(tokens.muted_foreground)
                            .hover(|s| s.bg(tokens.destructive.alpha(0.1)).text_color(tokens.destructive))
                            .on_click({
                                let clear = dispatch.clone();
                                move |_, w, cx| clear(A::HistoryConfirmClear(true), w, cx)
                            })
                            .child(Icon::new(IconName::Trash).size(px(14.))),
                        labels.text("history.action.clearAll"),
                        false,
                    ))
                })
                .when(!global, |el| {
                    let disabled = state.session.is_none() || !state.supported || state.loading;
                    el.child(history_button(
                        div()
                            .id("sp-history-refresh")
                            .debug_selector(|| "sp-history-refresh".into())
                            .size(px(24.))
                            .flex_shrink_0()
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(tokens.muted_foreground)
                            .when(disabled, |el| el.opacity(0.4))
                            .when(!disabled, |el| {
                                let refresh = dispatch.clone();
                                el.cursor_pointer()
                                    .hover(|s| s.bg(tokens.muted.alpha(0.6)).text_color(tokens.foreground))
                                    .on_click(move |_, w, cx| refresh(A::HistoryRefresh, w, cx))
                            })
                            .child(refresh_icon("history-refresh", 14., state.loading)),
                        labels.text("history.action.refresh"),
                        disabled,
                    ))
                }),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .px(px(12.))
                .py(px(6.))
                .min_h(px(28.))
                .gap(px(8.))
                .text_size(px(11.))
                .text_color(tokens.muted_foreground)
                .border_b_1()
                .border_color(tokens.border.alpha(0.3))
                .child(
                    div()
                        .id("sp-history-scopes")
                        .role(Role::TabList)
                        .aria_label(labels.text("history.scope.label"))
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap(px(2.))
                        .child(scope_button(
                            "sp-history-host",
                            if state.host_label.is_empty() {
                                labels.text("history.tab.host")
                            } else {
                                &state.host_label
                            },
                            IconName::Terminal,
                            HistoryScope::Host,
                        ))
                        .child(scope_button(
                            "sp-history-global",
                            labels.text("history.tab.global"),
                            IconName::Globe,
                            HistoryScope::Global,
                        )),
                )
                .child(
                    div()
                        .min_w(px(48.))
                        .flex_1()
                        .flex()
                        .justify_end()
                        .when_some(total, |el, label| {
                            el.child(div().flex_shrink_0().opacity(0.7).child(label))
                        }),
                ),
        )
        .when(is_remote_error, |el| {
            let retry = dispatch.clone();
            let label = labels.text("history.action.retry");
            el.child(
                div().px(px(12.)).py(px(16.)).flex_shrink_0()
                    .flex().flex_col().items_center().text_size(px(12.))
                    .child(div().mb(px(8.)).text_center().text_color(tokens.destructive)
                        .child(state.status_notice.clone().unwrap_or_default()))
                    .child(history_button(
                        div().id("sp-history-retry")
                            .debug_selector(|| "sp-history-retry".into())
                            .cursor_pointer()
                            .text_color(tokens.primary)
                            .hover(|s| s.underline())
                            .child(label)
                            .on_click(move |_, w, cx| retry(A::HistoryRefresh, w, cx)),
                        label, false,
                    )),
            )
        })
        .child(list)
        .child(
            canvas(
                |_, _, _| {},
                move |_, _, _, _| {
                    let top = scroll.logical_scroll_top();
                    anchor.set((count > 0).then_some((top.item_ix, top.offset_in_item)));
                },
            )
            .absolute()
            .inset_0(),
        )
        .when(state.confirm_clear, |el| {
            let dismiss = dispatch.clone();
            el.child(
                netcatty_ui::prelude::NcDialog::new(
                    "sp-history-confirm",
                    labels.text("history.clearAll.dialog.title"),
                    &ui,
                )
                .description(labels.text("history.clearAll.dialog.desc"))
                .on_close(move |_, w, cx| dismiss(A::HistoryConfirmClear(false), w, cx))
                .footer(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(6.))
                        .child(button(
                            "sp-history-cancel-clear",
                            labels.text("common.cancel"),
                            A::HistoryConfirmClear(false),
                        ))
                        .child(button(
                            "sp-history-confirm-clear",
                            labels.text("history.clearAll.dialog.confirm"),
                            A::HistoryClear,
                        )),
                ),
            )
        })
        .into_any_element()
}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "history_panel_tests.rs"]
mod tests;
