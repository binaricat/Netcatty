use super::*;

fn match_status(index: usize, count: usize) -> String {
    let limit = search_matches::HIGHLIGHT_LIMIT;
    if count == 0 {
        return "No results".into();
    }
    let current = if index >= limit {
        "?".into()
    } else {
        (index.min(count - 1) + 1).to_string()
    };
    if count >= limit {
        format!("{current} of {limit}+")
    } else {
        format!("{current} of {count}")
    }
}

pub(super) fn render_editor_find_bar<V: 'static>(
    tokens: &NetcattyTokens,
    state: &CodeEditorState,
    tab: &EditorTab,
    match_count: usize,
    on_action: impl Fn(&mut V, EditorAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let mut ui_tokens = to_ui_tokens(tokens);
    ui_tokens.background = tokens.card;
    ui_tokens.input = tokens.border;
    let muted = tokens.foreground;
    let on_query = on_action.clone();
    let on_enter_next = on_action.clone();
    let on_replace_query = on_action.clone();
    let on_enter_replace = on_action.clone();
    let on_replace_one = on_action.clone();
    let on_replace_all = on_action.clone();
    let on_case = on_action.clone();
    let on_word = on_action.clone();
    let on_regex = on_action.clone();
    let on_prev = on_action.clone();
    let on_next = on_action.clone();
    let on_toggle_rep = on_action.clone();
    let on_preserve_case = on_action.clone();
    let on_scope = on_action.clone();
    let scoped = tab.find_scope.is_some();
    let document_key = search_matches::document_key(state, tab);
    let layout = find_layout::current(&document_key, tab.find.width, cx);
    let resize = find_layout::resize_handle(
        document_key.clone(),
        layout,
        tab.find.width,
        on_action.clone(),
        cx,
    );
    let scope_key = document_key.clone();
    let can_scope = scoped || search_matches::mounted_selection(&scope_key, cx).is_some();
    let can_navigate = !tab.find.find_query.is_empty() && match_count > 0;
    let close_key = document_key.clone();
    let on_close = on_action;
    let weak_query = cx.weak_entity();
    let weak_enter = cx.weak_entity();
    let weak_rep_q = cx.weak_entity();
    let weak_rep_enter = cx.weak_entity();
    let weak_all = cx.weak_entity();
    let replace_all_key = on_replace_all.clone();
    let extra_height = query_field_height(&tab.find.find_query) - 25.
        + if tab.find.replace_open { query_field_height(&tab.find.replace_query) - 25. } else { 0. };

    let bar_height = extra_height + if tab.find.replace_open { 62.0 } else { 33.0 };
    let status = match_status(tab.find.find_match_index, match_count);
    let announce = if tab.find.find_query.is_empty() {
        format!("{status} found")
    } else {
        format!("{status} found for '{}'", tab.find.find_query)
    };

    // Monaco measures the find input and reuses its width for replace.
    // An invisible copy of the count keeps both fields aligned even when
    // the match label grows beyond its 69px minimum.
    let count_cell = || {
        div()
            .h(px(25.))
            .line_height(px(23.))
            .ml(px(3.))
            .pt(px(2.))
            .min_w(px(find_layout::COUNT_WIDTH))
            .pl(px(2.0))
            .flex_shrink_0()
            .text_size(px(12.0))
            .child(status.clone())
    };

    div()
        .id("editor-find-bar")
        .debug_selector(|| "editor-find-bar".into())
        .occlude()
        .absolute()
        .top_0()
        .right(px(layout.right))
        .w(px(layout.width))
        .max_w_full()
        .h(px(bar_height))
        .py(px(3.0))
        .px(px(4.0))
        .gap(px(3.0))
        .bg(tokens.card)
        .text_color(tokens.foreground)
        .border_x_1()
        .border_b_1()
        .border_color(tokens.border)
        .rounded_b(px(4.0))
        .shadow_md()
        .overflow_hidden()
        .flex()
        .flex_col()
        // Row 1: Find input + Match Case (`Aa`) + Whole Word (`Ab`) + Regex (`.*`) + Prev/Next + Close (`sftp-075`)
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_start()
                .pl(px(17.))
                .pr(px(25.))
                .child(div().flex_1().min_w_0().child(EditorBoundQueryInput {
                    replace_open: tab.find.replace_open,
                    registry_key: "editor.find",
                    on_replace_all: None,
                    controls: layout.show_controls.then(|| {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .child(find_toggle_chip(
                                "editor-find-case",
                                "Aa",
                                tab.find.find_case_sensitive,
                                tokens,
                                EditorAction::ToggleFindCaseSensitive,
                                on_case,
                                cx,
                            ))
                            .child(find_toggle_chip(
                                "editor-find-whole-word",
                                "Ab",
                                tab.find.find_whole_word,
                                tokens,
                                EditorAction::ToggleFindWholeWord,
                                on_word,
                                cx,
                            ))
                            .child(find_toggle_chip(
                                "editor-find-regex",
                                ".*",
                                tab.find.find_regex,
                                tokens,
                                EditorAction::ToggleFindRegex,
                                on_regex,
                                cx,
                            ))
                            .into_any_element()
                    }),
                    placeholder: "Find",
                    document_key: document_key.clone(),
                    focus_revision:
                        (!tab.find.focus_replace && !tab.find.keep_document_focus).then_some(tab.find.find_focus_revision),
                    query: tab.find.find_query.clone(),
                    tokens: ui_tokens,
                    on_change: Rc::new(move |q, window, cx| {
                        let _ = weak_query.update(cx, |view, cx| {
                            on_query(view, EditorAction::SetFindQuery(q), window, cx);
                        });
                    }),
                    on_enter: Rc::new(move |shift, window, cx| {
                        let _ = weak_enter.update(cx, |view, cx| {
                            let direction = if shift {
                                EditorAction::FindPrev
                            } else {
                                EditorAction::FindNext
                            };
                            on_enter_next(view, direction, window, cx);
                        });
                    }),
                }))
                .when(layout.show_count, |row| {
                    row.child(
                        count_cell()
                            .debug_selector(|| "editor-find-count".into())
                            .id("editor-find-count")
                            .role(Role::Status)
                            .aria_label(announce)
                            .when(match_count >= search_matches::HIGHLIGHT_LIMIT, |el| {
                                el.tooltip(|w, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(format!(
                                        "Only the first {} results are highlighted, but all find operations work on the entire text.",
                                        search_matches::HIGHLIGHT_LIMIT,
                                    )).build(w, cx)
                                })
                            })
                            .text_color(if !tab.find.find_query.is_empty() && match_count == 0 {
                                tokens.destructive
                            } else {
                                muted
                            }),
                    )
                })
                .child(editor_icon_btn(
                    "editor-find-prev",
                    IconName::ArrowUp,
                    false,
                    !can_navigate,
                    tokens,
                    EditorAction::FindPrev,
                    on_prev,
                    cx,
                ))
                .child(editor_icon_btn(
                    "editor-find-next",
                    IconName::ArrowDown,
                    false,
                    !can_navigate,
                    tokens,
                    EditorAction::FindNext,
                    on_next,
                    cx,
                ))
                .child(editor_icon_btn(
                    "editor-find-selection",
                    IconName::ListFilter,
                    scoped,
                    !can_scope,
                    tokens,
                    EditorAction::SetFindScope(None),
                    move |v, _, w, cx| {
                        let scope = if scoped {
                            None
                        } else {
                            search_matches::mounted_selection(&scope_key, cx)
                        };
                        on_scope(v, EditorAction::SetFindScope(scope), w, cx);
                    },
                    cx,
                )),
        )
        .when(!tab.is_read_only(), |bar| {
            bar.child(
                div().absolute().top_0().left(px(3.)).h(px(bar_height - 1.)).child(editor_icon_btn(
                    "editor-find-toggle-rep",
                    if tab.find.replace_open { IconName::ChevronDown } else { IconName::ChevronRight },
                    false,
                    false,
                    tokens,
                    EditorAction::ToggleReplace,
                    on_toggle_rep,
                    cx,
                )),
            )
        })
        .child(
            div().absolute().top(px(5.)).right(px(4.)).child(editor_icon_btn(
                "editor-find-close",
                IconName::X,
                false,
                false,
                tokens,
                EditorAction::ToggleFind,
                move |view, action, window, cx| {
                    on_close(view, action, window, cx);
                    search_matches::focus_document(&close_key, window, cx);
                },
                cx,
            )),
        )
        // Row 2: Replace input + Replace + Replace All
        .when(tab.find.replace_open, |el| {
            let can_replace = !tab.is_read_only() && !tab.find.find_query.is_empty();
            el.child(
                div()
                    .w_full()
                    .pl(px(17.))
                    // Close gutter and selection toggle.
                    .pr(px(25. + 24.))
                    .flex()
                    .flex_row()
                    .items_start()
                    .child(
                        div().flex_1().min_w_0().child(EditorBoundQueryInput {
                            replace_open: true,
                            registry_key: "editor.replace",
                            on_replace_all: Some(Rc::new(move |_, window, cx| {
                                let _ = weak_all.update(cx, |view, cx| {
                                    replace_all_key(view, EditorAction::ReplaceAll, window, cx);
                                });
                            })),
                            controls: Some(
                                find_toggle_chip(
                                    "editor-replace-preserve-case",
                                    "AB",
                                    tab.find.preserve_case,
                                    tokens,
                                    EditorAction::ToggleReplacePreserveCase,
                                    on_preserve_case,
                                    cx,
                                )
                                .into_any_element(),
                            ),
                            placeholder: "Replace",
                            document_key: document_key.clone(),
                            focus_revision: tab
                                .find
                                .focus_replace
                                .then_some(tab.find.find_focus_revision),
                            query: tab.find.replace_query.clone(),
                            tokens: ui_tokens,
                            on_change: Rc::new(move |q, window, cx| {
                                let _ = weak_rep_q.update(cx, |view, cx| {
                                    on_replace_query(
                                        view,
                                        EditorAction::SetReplaceQuery(q),
                                        window,
                                        cx,
                                    );
                                });
                            }),
                            on_enter: Rc::new(move |_, window, cx| {
                                let _ = weak_rep_enter.update(cx, |view, cx| {
                                    on_enter_replace(
                                        view,
                                        EditorAction::ReplaceCurrent,
                                        window,
                                        cx,
                                    );
                                });
                            }),
                        }),
                    )
                    .child(editor_icon_btn(
                        "editor-btn-replace-one",
                        IconName::Replace,
                        false,
                        !can_replace,
                        tokens,
                        EditorAction::ReplaceCurrent,
                        on_replace_one,
                        cx,
                    ))
                    .child(editor_icon_btn(
                        "editor-btn-replace-all",
                        IconName::ReplaceAll,
                        false,
                        !can_replace,
                        tokens,
                        EditorAction::ReplaceAll,
                        on_replace_all,
                        cx,
                    ))
                    .when(layout.show_count, |row| row.child(count_cell().invisible())),
            )
        })
        .child(resize)
}

pub(super) fn find_toggle_chip<V: 'static>(
    id: &'static str,
    label: &'static str,
    active: bool,
    tokens: &NetcattyTokens,
    action: EditorAction,
    on_action: impl Fn(&mut V, EditorAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let name = find_layout::label(id, cfg!(target_os = "macos")).unwrap_or(label);
    let muted = tokens.foreground;
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(name)
        .aria_toggled(active.into())
        .tab_index(0)
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, window, _| window.prevent_default())
        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(name).build(w, cx))
        .debug_selector(move || id.into())
        .size(px(20.0))
        .flex_shrink_0()
        .justify_center()
        .rounded(px(RADIUS_SM))
        .border_1()
        .flex()
        .items_center()
        .cursor_pointer()
        .font_family(MONO_FONT_FAMILY)
        .text_size(px(12.0))
        .when(id == "editor-find-whole-word", |el| el.underline())
        .when(active, |el| {
            el.bg(tokens.primary.alpha(0.16))
                .border_color(tokens.primary)
                .text_color(tokens.primary)
        })
        .when(!active, |el| {
            el.border_color(transparent_black())
                .text_color(muted)
                .hover(move |s| s.bg(muted.alpha(0.08)))
        })
        .on_click(cx.listener(move |view, _, window, cx| {
            on_action(view, action.clone(), window, cx);
        }))
        .child(label)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_editor_surface<V: 'static>(
    tokens: &NetcattyTokens,
    state: &CodeEditorState,
    tab: &EditorTab,
    chrome: EditorChromeMode,
    focus_scope: FocusHandle,
    matches: search_matches::Matches,
    on_action: impl Fn(&mut V, EditorAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let weak = cx.weak_entity();
    let tab_id = tab.id.clone();
    let is_modal = chrome == EditorChromeMode::Modal;
    let on_edit = on_action.clone();
    div()
        .id("editor-surface-wrapper")
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(EditorBoundSurface {
            focus_scope,
            owner: cx.entity_id(),
            tab_id: search_matches::document_key(state, tab),
            content: tab.content.clone(),
            line_ending: tab.line_ending,
            language_id: tab.language_id.clone(),
            font_size_px: state.font_size as f32,
            show_line_numbers: state.show_line_numbers,
            word_wrap: tab.word_wrap,
            readonly: tab.is_read_only(),
            show_whitespace: state.show_whitespace,
            find_edit_revision: tab.find_edit_revision,
            replacement_selection: tab.find.replacement_selection.clone(),
            find_marks: matches,
            initial_view_state: tab.view_state.clone(),
            ui_tokens: to_ui_tokens(tokens),
            on_change: Rc::new(move |updated_text, view_state, window, cx| {
                let id_for_edit = tab_id.clone();
                let _ = weak.update(cx, |view, cx| {
                    if is_modal {
                        on_edit(
                            view,
                            EditorAction::UpdateModalContent {
                                content: updated_text,
                                view_state: Some(view_state),
                            },
                            window,
                            cx,
                        );
                    } else {
                        on_edit(
                            view,
                            EditorAction::UpdateContent {
                                tab_id: id_for_edit.clone(),
                                content: updated_text,
                            },
                            window,
                            cx,
                        );
                        on_edit(
                            view,
                            EditorAction::UpdateViewState {
                                tab_id: id_for_edit,
                                view_state,
                            },
                            window,
                            cx,
                        );
                    }
                });
            }),
        })
}

/// Cover editor controls including the find widget, leaving the footer visible.
pub(super) fn render_editor_loading(tokens: &NetcattyTokens) -> impl IntoElement {
    div()
        .id("editor-loading-overlay")
        .debug_selector(|| "editor-loading-overlay".into())
        .absolute()
        .inset_0()
        .occlude()
        .bg(tokens.background)
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .debug_selector(|| "editor-loading-spinner".into())
                .size(px(32.0))
                .child(
                    Icon::new(IconName::LoaderCircle)
                        .size(px(32.0))
                        .text_color(tokens.muted_foreground)
                        .with_animation(
                            "editor-loading-rotation",
                            Animation::new(std::time::Duration::from_secs(1)).repeat(),
                            |icon, phase| icon.transform(Transformation::rotate(percentage(phase))),
                        ),
                ),
        )
}

/// Official `TextEditorPane.tsx:650-658` status footer (`sftp-095`):
/// `px-4 py-2 border-t border-border/60 flex items-center justify-between text-xs text-muted-foreground bg-muted/30`
/// Left: `{languageName}` (+ clickable encoding/EOL/BOM toggles); Right: `{lineCount} lines • {charCount} characters`.
pub(super) fn render_editor_footer<V: 'static>(
    tokens: &NetcattyTokens,
    is_modal: bool,
    state: &CodeEditorState,
    tab: &EditorTab,
    on_action: impl Fn(&mut V, EditorAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let muted = tokens.muted_foreground;
    let fg = tokens.foreground;
    let stats = get_text_editor_content_stats(&tab.content);
    let on_enc_toggle = on_action.clone();
    let on_eol = on_action.clone();
    let next_eol = match tab.line_ending {
        LineEnding::Lf => LineEnding::CrLf,
        LineEnding::CrLf => LineEnding::Lf,
    };

    div()
        .id("editor-status-footer")
        .debug_selector(|| "editor-status-footer".into())
        .w_full()
        .h(px(EDITOR_FOOTER_HEIGHT))
        .flex_shrink_0()
        .px(px(16.0))
        .py(px(8.0))
        .gap(px(12.0))
        .bg(tokens.muted.alpha(0.30))
        .border_t_1()
        .border_color(tokens.border.alpha(0.6))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .overflow_hidden()
        .text_size(px(12.0))
        .line_height(px(16.0))
        .text_color(muted)
        .whitespace_nowrap()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .min_w_0()
                .overflow_hidden()
                .gap(px(10.0))
                .child(
                    div()
                        .debug_selector(|| "editor-status-language".into())
                        .flex_shrink_0()
                        .child(get_language_name(&tab.language_id)),
                )
                .child(
                    div()
                        .id("editor-btn-encoding")
                        .debug_selector(|| "editor-btn-encoding".into())
                        .cursor_pointer()
                        .hover(move |s| s.text_color(fg))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            cx.stop_propagation();
                            on_enc_toggle(view, EditorAction::ToggleEncodingPicker, window, cx);
                        }))
                        .child(if tab.has_bom {
                            format!("{} BOM", tab.encoding)
                        } else {
                            tab.encoding.clone()
                        }),
                )
                .child(
                    div()
                        .id("editor-btn-line-ending")
                        .debug_selector(|| "editor-btn-line-ending".into())
                        .cursor_pointer()
                        .hover(move |s| s.text_color(fg))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            cx.stop_propagation();
                            let action = if is_modal {
                                EditorAction::SetModalLineEnding(next_eol)
                            } else {
                                EditorAction::SetLineEnding(next_eol)
                            };
                            on_eol(view, action, window, cx);
                        }))
                        .child(tab.line_ending.label()),
                )
                .when_some(state.status_notice.as_deref(), |el, notice| {
                    el.child(div().text_color(tokens.primary).child(notice.to_string()))
                }),
        )
        .child(
            div()
                .debug_selector(|| "editor-status-stats".into())
                .flex_shrink_0()
                .child(format!(
                    "{} lines \u{2022} {} characters",
                    stats.line_count, stats.char_count
                )),
        )
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests;
