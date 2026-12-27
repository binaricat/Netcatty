use super::*;

gpui_kit::actions!(editor_pane, [CloseFocusedEditor]);

pub(crate) fn editor_close_shortcut(key: &Keystroke, cx: &App) -> bool {
    cx.try_global::<netcatty_terminal::input::font_zoom::Bindings>().map_or_else(
        || key.modifiers == Modifiers::secondary_key(cx) && key.key.eq_ignore_ascii_case("w"),
        |bindings| !bindings.disabled && bindings.matching_application_actions(key)
            .any(|action| action == "close-tab"),
    )
}

/// Render the built-in code editor view for top-level in-app `EditorTopTab`
/// (`TextEditorTabView` parity: `chrome = Tab`, NO duplicate inner tab bar, `sftp-060`, `sftp-105`, `sftp-112`).
pub fn render_editor_view<V: 'static>(
    tokens: &NetcattyTokens,
    state: &CodeEditorState,
    on_action: impl Fn(&mut V, EditorAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    render_editor_view_with_chrome(tokens, state, EditorChromeMode::Tab, on_action, cx)
}

/// Render `TextEditorTabView` positioned shell (`components/editor/TextEditorTabView.tsx:36-47,123-126`, `sftp-105`):
/// `absolute top-0 right-0 bottom-0 min-h-0 flex flex-col bg-background` offset by `host_tree_layout_width`,
/// keeping the host tree sidebar visible alongside editor tabs and hiding inactive tabs non-interactively.
pub fn render_editor_tab_shell<V: 'static>(
    tokens: &NetcattyTokens,
    state: &CodeEditorState,
    is_visible: bool,
    host_tree_layout_width: f32,
    animate_layout: bool,
    on_action: impl Fn(&mut V, EditorAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let shell = get_text_editor_tab_shell_style(is_visible, host_tree_layout_width, animate_layout);
    div()
        .id("text-editor-tab-shell")
        .debug_selector(|| "text-editor-tab-shell".into())
        .absolute()
        .top_0()
        .right_0()
        .bottom_0()
        .left(px(shell.left_px))
        .min_h_0()
        .flex()
        .flex_col()
        .bg(tokens.background)
        .when(shell.hidden, |el| el.invisible())
        .child(render_editor_view_with_chrome(
            tokens,
            state,
            EditorChromeMode::Tab,
            on_action,
            cx,
        ))
}

/// Render the editor view with an explicit `EditorChromeMode` (`Tab`, `Modal`, or `Window`).
pub fn render_editor_view_with_chrome<V: 'static>(
    tokens: &NetcattyTokens,
    state: &CodeEditorState,
    chrome: EditorChromeMode,
    on_action: impl Fn(&mut V, EditorAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let active_tab = state.active_tab();
    let tab_shell = (chrome == EditorChromeMode::Tab)
        .then(|| get_text_editor_tab_shell_style(true, 0.0, false));

    div()
        .id("code-editor-view")
        .relative()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .w_full()
        .h_full()
        .when_some(tab_shell, |el, s| el.left(px(s.left_px)))
        .bg(tokens.background)
        .text_color(tokens.foreground)
        .flex()
        .flex_col()
        .overflow_hidden()
        .when_some(active_tab, |this, tab| {
            this.child(render_editor_pane_for_tab(
                tokens,
                state,
                tab,
                chrome,
                on_action.clone(),
                cx,
            ))
        })
        // Empty state when no tabs are open
        .when(active_tab.is_none(), |this| {
            this.items_center().justify_center().child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.0))
                    .text_color(tokens.muted_foreground)
                    .child(Icon::new(IconName::FileCode).size(px(32.0)))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.foreground)
                            .child("No files open in Editor"),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .child("Double-click any file in SFTP to inspect or edit it here."),
                    ),
            )
        })
        // Render any active modal/opener/unsaved overlays scoped to this surface

}

/// Render all active editor overlays (`TextEditorModal`, `FileOpenerDialog`, `UnsavedChangesDialog`)
/// so `shell.rs` can mount them at root window level with a single call.
pub fn render_editor_overlays<V: 'static>(
    tokens: &NetcattyTokens,
    state: &CodeEditorState,
    viewport_width: Pixels,
    loading_in_pane: bool,
    on_action: impl Fn(&mut V, EditorAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let on_modal_close = on_action.clone();
    let on_modal_pane = on_action.clone();
    let on_opener = on_action.clone();
    let on_unsaved = on_action;

    div()
        .id("editor-overlays-root")
        .absolute().inset_0()
        // 1. TextEditorModal (`sftp-015..sftp-030`)
        .when_some(state.modal.as_ref().filter(|_| !loading_in_pane), |this, modal| {
            let tab_proj = modal.as_tab_projection();
            let pane = render_editor_pane_for_tab(
                tokens,
                state,
                &tab_proj,
                EditorChromeMode::Modal,
                on_modal_pane.clone(),
                cx,
            );
            this.child(render_text_editor_modal_shell(
                tokens,
                &modal.file_name,
                pane,
                move |view, window, cx| {
                    on_modal_close(view, EditorAction::RequestCloseModal, window, cx);
                },
                cx,
            ))
        })
        // 2. FileOpenerDialog (`sftp-001..sftp-014`)
        .when_some(state.file_opener.as_ref(), |this, opener| {
            this.child(render_file_opener_dialog(
                tokens,
                opener,
                viewport_width,
                move |view, act, window, cx| {
                    on_opener(view, EditorAction::FileOpener(act), window, cx);
                },
                cx,
            ))
        })
        // 3. UnsavedChangesDialog (`sftp-117..sftp-125`) — rendered last so it stacks above TextEditorModal
        .when_some(state.unsaved_prompt.pending.as_ref(), |this, prompt| {
            this.child(render_unsaved_changes_dialog(
                tokens,
                prompt,
                move |view, choice, window, cx| {
                    on_unsaved(
                        view,
                        EditorAction::ResolveUnsavedPrompt(choice),
                        window,
                        cx,
                    );
                },
                cx,
            ))
        })
}

/// Core reusable `TextEditorPane` renderer shared by `TextEditorTabView`, `TextEditorModal`,
/// and `EditorWindowPage` (`components/editor/TextEditorPane.tsx`).
pub(crate) fn render_editor_pane_for_tab<V: 'static>(
    tokens: &NetcattyTokens,
    state: &CodeEditorState,
    tab: &EditorTab,
    chrome: EditorChromeMode,
    on_action: impl Fn(&mut V, EditorAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let on_key = on_action.clone();
    let find_open = tab.find.find_open;
    let find_document = search_matches::document_key(state, tab);
    let has_pickers = state.picker_for(chrome, &find_document).is_some();
    let comment_language = tab.language_id.clone();
    let escape_document = find_document.clone();
    let on_escape = on_action.clone();
    let replace_document = find_document.clone();
    let on_replace_action = on_action.clone();
    let select_options = tab.find.clone();
    let select_scope = tab.find_scope.clone();
    let scoped = tab.find_scope.is_some();
    let action_document = find_document.clone();
    let on_search_action = on_action.clone();
    let is_modal = chrome == EditorChromeMode::Modal;
    let is_window = chrome == EditorChromeMode::Window;
    let cancel_prompt = if is_window {
        state.detached_unsaved_prompt.is_open()
    } else {
        state.unsaved_prompt.is_open()
    };
    let save_blocked = tab.is_read_only() || cancel_prompt;
    let handles_escape = cancel_prompt || is_modal || find_open || has_pickers;
    let dismiss = move |view: &mut V, window: &mut Window, cx: &mut Context<V>| {
        window.prevent_default();
        cx.stop_propagation();
        let action = if cancel_prompt && is_window {
            EditorAction::ResolveDetachedUnsavedPrompt(UnsavedChoice::Cancel)
        } else if cancel_prompt {
            EditorAction::ResolveUnsavedPrompt(UnsavedChoice::Cancel)
        } else if has_pickers {
            clear_language_filter_input(window, cx);
            EditorAction::ClosePickers
        } else if find_open {
            EditorAction::ToggleFind
        } else {
            EditorAction::RequestCloseModal
        };
        on_escape(view, action, window, cx);
        if cancel_prompt || has_pickers || find_open {
            search_matches::focus_document(&escape_document, window, cx);
        }
    };
    let close_action = if is_modal {
        EditorAction::RequestCloseModal
    } else if is_window {
        EditorAction::RequestCloseDetachedTab(tab.id.clone())
    } else {
        EditorAction::RequestCloseTab(tab.id.clone())
    };
    let close_bound = close_action.clone();
    let on_close = on_action.clone();

    let matches = if tab.find.find_open {
        tab.find
            .matches_in_scope(&tab.content, tab.find_scope.as_deref())
    } else {
        search_matches::Matches::default()
    };

    div()
        .id(SharedString::from(format!("text-editor-pane-{}", tab.id)))
        .relative()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .w_full()
        .h_full()
        .bg(tokens.background)
        .text_color(tokens.foreground)
        .flex()
        .flex_col()
        .overflow_hidden()
        .when(handles_escape, |pane| {
            // Bound actions run before raw key events, including in the focused input.
            let input = dismiss.clone();
            let shell = dismiss.clone();
            pane.capture_action(cx.listener(move |view, _: &gpui_kit::base::input::Escape, w, cx| input(view, w, cx)))
                .capture_action(cx.listener(move |view, _: &crate::shell::DismissOverlayAction, w, cx| shell(view, w, cx)))
        })
        .capture_action(cx.listener(
            move |view, _: &gpui_kit::base::input::Replace, window, cx| {
                cx.stop_propagation();
                let action = search_matches::open_replace(&replace_document, window, cx);
                on_replace_action(view, action, window, cx);
            },
        ))
        .capture_action(
            cx.listener(move |view, _: &gpui_kit::base::input::Search, window, cx| {
                cx.stop_propagation();
                let action = search_matches::open_find(&action_document, cx);
                on_search_action(view, action, window, cx);
            }),
        )
        .capture_action(cx.listener(move |view, _: &CloseFocusedEditor, window, cx| {
            cx.stop_propagation();
            on_close(view, close_bound.clone(), window, cx);
        }))
        .capture_key_down(cx.listener(move |view, ev: &KeyDownEvent, window, cx| {
            let cmd = ev.keystroke.modifiers.platform || ev.keystroke.modifiers.control;
            let primary_only = ev.keystroke.modifiers == Modifiers::secondary_key(cx);
            let key = ev.keystroke.key.as_str();
            // Toolbar and picker controls outside the document focus scope.
            if !window.default_prevented() && editor_close_shortcut(&ev.keystroke, cx) {
                window.prevent_default();
                cx.stop_propagation();
                on_key(view, close_action.clone(), window, cx);
                return;
            }
            if line_operations::handle(&find_document, &ev.keystroke, window, cx) {
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            if search_matches::select_occurrence(
                &find_document, &select_options, select_scope.as_deref(), &ev.keystroke, window, cx,
            ) {
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            let block = key.eq_ignore_ascii_case("a") && ev.keystroke.modifiers == Modifiers {
                shift: true,
                alt: !cfg!(target_os = "linux"),
                control: cfg!(target_os = "linux"),
                ..Default::default()
            };
            if (block || primary_only && key == "/")
                && line_comments::apply(&find_document, &comment_language, block, line_comments::CommentMode::Toggle, window, cx)
            {
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            if find_open
                && key == "enter"
                && ev.keystroke.modifiers.alt
                && !cmd
                && !ev.keystroke.modifiers.shift
            {
                cx.stop_propagation();
                search_matches::select_all(
                    &find_document,
                    &select_options,
                    select_scope.as_deref(),
                    window,
                    cx,
                );
                return;
            }
            if let Some(action) = search_matches::shortcut(
                &ev.keystroke,
                find_open,
                scoped,
                &find_document,
                window,
                cx,
            ) {
                cx.stop_propagation();
                on_key(view, action, window, cx);
                return;
            }
            if primary_only && key.eq_ignore_ascii_case("s") {
                window.prevent_default();
                cx.stop_propagation();
                // The pane consumes Save while a write is pending. Only explicit
                // save requests may enqueue a newer revision on the coordinator.
                if save_blocked {
                    return;
                }
                let act = if is_modal {
                    EditorAction::SaveModal
                } else {
                    EditorAction::SaveActive
                };
                on_key(view, act, window, cx);
            } else if primary_only && key.eq_ignore_ascii_case("f") {
                cx.stop_propagation();
                let action = search_matches::open_find(&find_document, cx);
                on_key(view, action, window, cx);
            } else if key == "escape" && handles_escape {
                dismiss(view, window, cx);
            }
        }))
        .child(render_editor_toolbar(
            tokens,
            state,
            tab,
            chrome,
            on_action.clone(),
            cx,
        ))
        .when(tab.offers_copy(), |pane| {
            let messages = netcatty_ui::i18n::Messages::current(cx);
            let ui_tokens = to_ui_tokens(tokens);
            let mut row = div().w_full().flex().flex_wrap().items_center().gap(px(6.0))
                .flex_shrink_0().px(px(10.0)).py(px(4.0));
            for (local, id, label) in [
                (false, "editor-remote-copy", messages.text("sftp.editor.saveRemoteCopy")),
                (true, "editor-save-copy", messages.text("sftp.editor.saveLocalCopy")),
            ] {
                if !local && !tab.can_copy_remote { continue; }
                let on_copy = on_action.clone();
                let weak_copy = cx.weak_entity();
                row = row.child(NcButton::new(id, &ui_tokens)
                    .variant(NcButtonVariant::Outline)
                    .size(NcButtonSize::Compact)
                    .height(px(24.0))
                    .label(label)
                    .accessibility_label(label)
                    .disabled(tab.is_saving() || tab.loading || tab.copy_status.pending.is_some())
                    .on_click(move |_, window, cx| {
                        let _ = weak_copy.update(cx, |view, cx| {
                            on_copy(view, EditorAction::SaveCopy { modal: is_modal, local }, window, cx);
                        });
                    }));
            }
            pane.child(row)
        })
        // A copy receipt describes only the snapshot. The original save error stays in the header.
        .when_some(tab.copy_status.result.as_ref(), |pane, result| {
            let messages = netcatty_ui::i18n::Messages::current(cx);
            let path = result.path.as_str();
            let error = result.error.as_deref();
            let message = error.unwrap_or_else(|| messages.text("sftp.editor.copySaved"));
            let color = if error.is_some() { tokens.destructive } else { tokens.foreground };
            let toggle = on_action.clone();
            let expanded = tab.copy_status.show_path;
            pane.child(div()
                .id("editor-copy-result")
                .role(Role::Status)
                .aria_label(if path.is_empty() { message.to_owned() } else { format!("{message} {path}") })
                .flex_shrink_0()
                .w_full()
                .px(px(12.0)).py(px(4.0))
                .bg(tokens.secondary)
                .text_size(px(13.0))
                .line_height(px(18.0))
                .when(!path.is_empty(), |bar| bar.child(div()
                    .id("editor-copy-path")
                    .role(Role::Button)
                    .aria_label(messages.text("sftp.deleteConfirm.path"))
                    .cursor_pointer().flex().items_center().gap(px(4.0))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        toggle(view, EditorAction::ToggleCopyPath { modal: is_modal }, window, cx);
                    }))
                    .child(Icon::new(if expanded { IconName::ChevronDown } else { IconName::ChevronRight }).size(px(13.0)))
                    .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(copy_file_label(path)))))
                .child(div().id("copy-message").max_h(px(72.0)).overflow_y_scroll()
                    .text_color(color).child(message.to_owned()))
                .when(expanded, |bar| bar.child(div().id("copy-full-path")
                    .max_h(px(72.0)).overflow_y_scroll().child(path.to_owned()))))
        })
        .child({
            let match_count = matches.len();
            let document_key=search_matches::document_key(state,tab);
            let focus_scope=cx.try_global::<CodeEditorRuntimeGlobal>().and_then(|g|g.tabs.get(&document_key)).map(|b|b.focus_scope.clone()).unwrap_or_else(||cx.focus_handle());
            div()
                .track_focus(&focus_scope)
                .id("editor-document-container")
                .debug_selector(|| "editor-document-container".into())
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .child(render_editor_surface(
                    tokens,
                    state,
                    tab,
                    chrome,
                    focus_scope,
                    matches,
                    on_action.clone(),
                    cx,
                ))
                .child(find_layout::measure(search_matches::document_key(
                    state, tab,
                )))
                .when(tab.find.find_open, |body| {
                    body.child(render_editor_find_bar(
                        tokens,
                        state,
                        tab,
                        match_count,
                        on_action.clone(),
                        cx,
                    ))
                })
                .when(tab.loading, |body| body.child(render_editor_loading(tokens)))
        })
        .child(render_editor_footer(tokens, is_modal, state, tab, on_action, cx))
}

pub(super) fn editor_icon_btn<V: 'static>(
    id: &'static str,
    icon: IconName,
    active: bool,
    disabled: bool,
    tokens: &NetcattyTokens,
    action: EditorAction,
    on_action: impl Fn(&mut V, EditorAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let label = match id {
        "editor-btn-find" => Some(messages.text("common.search")),
        "editor-btn-wrap" => Some(messages.text("sftp.editor.wordWrap")),
        "editor-btn-promote" => Some(messages.text("sftp.editor.maximize")),
        "editor-btn-popout" => Some(messages.text("sftp.editor.popOut")),
        "editor-btn-dock" => Some(messages.text("sftp.editor.dock")),
        "editor-btn-modal-close" => Some(messages.text("sftp.editor.close")),
        _ => find_layout::label(id, cfg!(target_os = "macos")),
    };
    // TextEditorPane uses the shared ghost/secondary Button styles. Monaco's
    // find widget has its own compact control sizes and hover treatment.
    let pane_button = matches!(id, "editor-btn-find" | "editor-btn-wrap" | "editor-btn-promote"
        | "editor-btn-popout" | "editor-btn-dock" | "editor-btn-modal-close");
    let fg = tokens.foreground;
    let muted = if pane_button { fg } else { tokens.muted_foreground };
    let hover_bg = if pane_button { tokens.accent } else { fg.alpha(0.08) };
    let hover_fg = if pane_button { tokens.accent_foreground } else { fg };
    let secondary_bg = tokens.secondary;
    let secondary_fg = if pane_button { tokens.secondary_foreground } else { fg };
    let in_find = id.starts_with("editor-find-") || id.starts_with("editor-btn-replace-");
    let toggle = id == "editor-find-toggle-rep";
    let selection = id == "editor-find-selection";

    div()
        .debug_selector(|| id.to_string())
        .id(id)
        .when_some(label, |button, text| {
            button
                .role(Role::Button)
                .aria_label(text)
                .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(text).build(w, cx))
        })
        // In narrow panes, shrink the icon gutters before the language picker.
        .when(pane_button, |el| el.min_w(px(13.)).flex_shrink(1000.))
        .when(!pane_button, |el| el.flex_shrink_0())
        .when(!in_find, |el| el.size(px(24.)).rounded(px(if pane_button { RADIUS_MD } else { RADIUS_SM })))
        .when(id == "editor-btn-wrap", |el| el.aria_toggled(active.into()))
        .when(in_find && !disabled, |el| {
            el.tab_index(0)
                .on_mouse_down(gpui_kit::MouseButton::Left, |_, window, _| window.prevent_default())
                .focus_visible(move |s| s.bg(hover_bg))
        })
        .when(toggle, |el| {
            el.w(px(18.)).h_full().aria_expanded(matches!(icon, IconName::ChevronDown))
        })
        .when(selection, |el| {
            el.size(px(22.)).ml(px(2.)).mt(px(1.5)).rounded(px(5.)).aria_toggled(active.into())
        })
        .when(in_find && !toggle && !selection, |el| {
            el.size(px(16.)).rounded(px(5.)).when(id != "editor-find-close", |el| {
                el.ml(px(3.)).mt(px(4.5))
            })
        })
        .flex()
        .items_center()
        .justify_center()
        .when(disabled, |el| el.opacity(if pane_button { 0.5 } else { 0.35 }).text_color(muted))
        .when(!disabled && active, |el| {
            el.bg(secondary_bg).text_color(secondary_fg).cursor_pointer()
                .when(pane_button, |el| el.hover(move |s| s.bg(secondary_bg.alpha(0.8))))
        })
        .when(!disabled && !active, |el| {
            el.text_color(fg)
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
        })
        .on_click(cx.listener(move |view, _, window, cx| {
            if !disabled {
                on_action(view, action.clone(), window, cx);
            }
        }))
        .child(Icon::new(icon).size(px(if in_find { 16. } else { 13. })))
}

