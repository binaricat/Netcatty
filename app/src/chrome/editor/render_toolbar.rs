use super::*;

#[cfg(all(test, feature = "ui-tests"))]
mod tests;

pub(super) fn render_editor_toolbar<V: 'static>(
    tokens: &NetcattyTokens,
    state: &CodeEditorState,
    tab: &EditorTab,
    chrome: EditorChromeMode,
    on_action: impl Fn(&mut V, EditorAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let ui_tokens = to_ui_tokens(tokens);
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.foreground.alpha(0.08);
    let is_modal = chrome == EditorChromeMode::Modal;
    let is_window = chrome == EditorChromeMode::Window;
    let is_saving = tab.is_saving();
    let is_dirty = tab.is_dirty();
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let save_label = messages.text(if is_saving {
        "sftp.editor.saving"
    } else if tab.session_id == crate::chrome::sftp::state::LOCAL_FS_KEY {
        "common.save"
    } else {
        "sftp.editor.save"
    });
    let can_promote = can_promote_text_editor(is_saving) && !tab.loading && tab.copy_status.pending.is_none();

    let find_document = search_matches::document_key(state, tab);
    let on_find = on_action.clone();
    let on_save = on_action.clone();
    let picker = state.picker_for(chrome, &find_document);
    let language_picker_open = picker == Some(EditorPicker::Language);
    let on_lang_toggle = on_action.clone();
    let language_label = get_language_name(&tab.language_id);
    let on_lang_collapse = on_action.clone();
    let weak_lang_close = cx.weak_entity();
    let on_lang_select = on_action.clone();
    let on_lang_clear = on_action.clone();
    let language_document = find_document.clone();
    let on_lang_backdrop = on_action.clone();
    let on_enc_backdrop = on_action.clone();
    let weak_save = cx.weak_entity();
    let weak_lang_sel = cx.weak_entity();

    let display_title = if is_dirty {
        format!("{} *", tab.title)
    } else {
        tab.title.clone()
    };
    let subtitle = if !is_modal && !tab.path.is_empty() {
        Some(tab.subtitle())
    } else {
        None
    };

    let wrap_action = if is_modal {
        EditorAction::ToggleModalWordWrap
    } else {
        EditorAction::ToggleWordWrap
    };
    let save_action = if is_modal {
        EditorAction::SaveModal
    } else {
        EditorAction::SaveActive
    };
    let pop_out_action = if is_modal {
        EditorAction::PopOutModal
    } else {
        EditorAction::PopOutTab(tab.id.clone())
    };

    let encoding_items: Vec<AnyElement> = SUPPORTED_ENCODINGS
        .iter()
        .enumerate()
        .map(|(idx, &enc)| {
            let active = tab.encoding == enc;
            let enc_owned = enc.to_string();
            let on_pick = on_action.clone();
            div()
                .id(("editor-enc-opt", idx))
                .debug_selector(move || format!("editor-encoding-{enc}"))
                .w_full()
                .px(px(8.0))
                .py(px(5.0))
                .rounded(px(RADIUS_SM))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .cursor_pointer()
                .text_size(px(12.0))
                .text_color(if active { tokens.primary } else { fg })
                .hover(move |s| s.bg(hover_bg))
                .on_click(cx.listener(move |view, _, window, cx| {
                    cx.stop_propagation();
                    let action = if is_modal {
                        EditorAction::SetModalEncoding(enc_owned.clone())
                    } else {
                        EditorAction::SetEncoding(enc_owned.clone())
                    };
                    on_pick(view, action, window, cx);
                }))
                .child(enc)
                .when(active, |el| {
                    el.child(
                        Icon::new(IconName::Check)
                            .size(px(11.5))
                            .text_color(tokens.primary),
                    )
                })
                .into_any_element()
        })
        .collect();

    div()
        .id("editor-toolbar")
        .debug_selector(|| "editor-toolbar".into())
        .relative()
        .w_full()
        .h(px(EDITOR_TOOLBAR_HEIGHT))
        .flex_shrink_0()
        .px(px(12.0))
        .py(px(6.0))
        .gap(px(12.0))
        .bg(tokens.background)
        .border_b_1()
        .border_color(tokens.border.alpha(0.6))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        // Left (`TextEditorPane.tsx:477-492`): filename (+ ' *') + subtitle + inline saveError
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .overflow_hidden()
                .child(
                    div()
                        .id("editor-header-title")
                        .debug_selector(|| "editor-header-title".into())
                        .role(Role::Label)
                        .aria_label(display_title.clone())
                        .flex_shrink_0()
                        .line_height(px(20.0))
                        .min_w_0()
                        .truncate()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .child(display_title),
                )
                .when_some(subtitle, |el, sub| {
                    el.child(
                        div()
                            .id("editor-header-subtitle")
                            .debug_selector(|| "editor-header-subtitle".into())
                            .role(Role::Label)
                            .aria_label(sub.clone())
                            .line_height(px(16.0))
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.0))
                            .text_color(muted)
                            .child(sub.clone())
                            .tooltip(move |window, cx| {
                                let text = sub.clone();
                                gpui_kit::component::tooltip::Tooltip::element(move |_, _| {
                                    div()
                                        .max_w(px(384.))
                                        .whitespace_normal()
                                        .debug_selector(|| "editor-subtitle-tooltip".into())
                                        .child(text.clone())
                                }).build(window, cx)
                            }),
                    )
                })
                // Inline save error (`TextEditorPane.tsx:491`, `sftp-080`)
                .when_some(tab.save_error.as_deref(), |el, err| {
                    el.child(
                        div()
                            .id("editor-header-save-error")
                            .debug_selector(|| "editor-header-save-error".into())
                            .role(Role::Status)
                            .aria_label(err.to_string())
                            .line_height(px(16.0))
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.0))
                            .text_color(tokens.destructive)
                            .child(err.to_string()),
                    )
                }),
        )
        // Right (`TextEditorPane.tsx:493-605`): Search, WordWrap, LanguageCombobox, Save, (Maximize), (PopOut), (Dock), (Close)
        .child(
            div()
                .min_w_0()
                .flex_shrink(1.)
                .h(px(24.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                // Search (`sftp-081`)
                .child(editor_icon_btn(
                    "editor-btn-find",
                    IconName::Search,
                    false,
                    false,
                    tokens,
                    EditorAction::OpenFind { seed:None,start:0,caret:0 },
                    move |view, _, window, cx| {
                        let action = search_matches::open_find(&find_document, cx);
                        on_find(view, action, window, cx);
                    },
                    cx,
                ))
                // Word wrap (`sftp-082`)
                .child(editor_icon_btn(
                    "editor-btn-wrap",
                    IconName::TextWrap,
                    tab.word_wrap,
                    false,
                    tokens,
                    wrap_action,
                    on_action.clone(),
                    cx,
                ))
                // Searchable Language Combobox (`sftp-083`)
                .child(
                    div()
                        .id("editor-btn-language")
                        .debug_selector(|| "editor-btn-language".into())
                        .role(Role::ComboBox)
                        .aria_label(messages.text("sftp.editor.syntaxHighlight"))
                        .aria_expanded(language_picker_open)
                        .tab_index(0)
                        .relative()
                        .w(px(170.0))
                        .flex_shrink(1.)
                        .h(px(24.0))
                        .min_w(px(112.0))
                        .max_w(px(170.0))
                        .px(px(12.0))
                        .rounded(px(RADIUS_MD))
                        .border_1()
                        .border_color(ui_tokens.input)
                        .bg(ui_tokens.background)
                        .cursor_pointer()
                        .hover(move |s| s.bg(ui_tokens.secondary.alpha(0.50)))
                        .focus_visible(move |s| s.border_color(ui_tokens.ring))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .text_size(px(12.0))
                        .text_color(fg)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            cx.stop_propagation();
                            if language_picker_open {
                                clear_language_filter_input(window, cx);
                            } else {
                                language_filter_input(window, cx).update(cx, |s, cx| {
                                    s.set_value(language_label.clone(), window, cx);
                                    s.focus(window, cx);
                                    s.select_all(window, cx);
                                });
                            }
                            on_lang_toggle(view, EditorAction::ToggleLanguagePicker, window, cx);
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .pr(px(12.))
                                .truncate()
                                .child(tab.language.clone()),
                        )
                        .child(
                            div()
                                .id("editor-clear-language")
                                .debug_selector(|| "editor-clear-language".into())
                                .role(Role::Button)
                                .aria_label(messages.text("common.clear"))
                                .pr(px(4.))
                                .cursor_pointer()
                                .text_color(muted)
                                .hover(move |s| s.text_color(fg))
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    cx.stop_propagation();
                                    clear_language_filter_input(window, cx);
                                    let action = if is_modal {
                                        EditorAction::SetModalLanguageId("plaintext".into())
                                    } else {
                                        EditorAction::SetLanguageId("plaintext".into())
                                    };
                                    on_lang_clear(view, action, window, cx);
                                }))
                                .child(Icon::new(IconName::X).size(px(14.))),
                        )
                        .when(language_picker_open, |trigger| {
                            let picker = EditorLanguagePopover {
                                current_language_id: tab.language_id.clone(),
                                tokens: ui_tokens,
                                on_close: Rc::new(move |w, cx| {
                                    clear_language_filter_input(w, cx);
                                    let _ = weak_lang_close.update(cx, |view, cx| {
                                        on_lang_collapse(view, EditorAction::ClosePickers, w, cx);
                                    });
                                }),
                                on_select: Rc::new(move |id, w, cx| {
                                    clear_language_filter_input(w, cx);
                                    let _ = weak_lang_sel.update(cx, |view, cx| {
                                        let clear = id.is_empty();
                                        let id = if clear { "plaintext".to_string() } else { id };
                                        let action = if is_modal {
                                            EditorAction::SetModalLanguageId(id)
                                        } else {
                                            EditorAction::SetLanguageId(id)
                                        };
                                        on_lang_select(view, action, w, cx);
                                        if clear {
                                            on_lang_select(view, EditorAction::ToggleLanguagePicker, w, cx);
                                            language_filter_input(w, cx).update(cx, |s, cx| s.focus(w, cx));
                                        } else {
                                            search_matches::focus_document(&language_document, w, cx);
                                        }
                                    });
                                }),
                            };
                            trigger.child(
                                deferred(
                                    div()
                                        .id("editor-language-layer")
                                        .debug_selector(|| "editor-language-layer".into())
                                        .absolute()
                                        .top(px(-1.))
                                        .left(px(-1.))
                                        .right(px(-1.))
                                        .occlude()
                                        .on_mouse_down_out(cx.listener(
                                            move |view, _, window, cx| {
                                                clear_language_filter_input(window, cx);
                                                on_lang_backdrop(
                                                    view,
                                                    EditorAction::ClosePickers,
                                                    window,
                                                    cx,
                                                );
                                            },
                                        ))
                                        .on_click(|_, _, cx| cx.stop_propagation())
                                        .child(picker),
                                )
                                .with_priority(if is_modal {
                                    Z_DIALOG_POPOVER
                                } else {
                                    Z_POPOVER
                                }),
                            )
                        })
                        .child(
                            Icon::new(IconName::ChevronDown)
                                .size(px(16.0))
                                .opacity(0.5)
                                .flex_shrink_0()
                                .text_color(muted),
                        ),
                )
                // Save button (`TextEditorPane.tsx:533-547`, `sftp-084`)
                .child(
                    div().flex_shrink_0().child(NcButton::new("editor-btn-save", &ui_tokens)
                        .variant(NcButtonVariant::Default)
                        .size(NcButtonSize::Compact)
                        .height(px(24.0))
                        .gap_px(px(4.0))
                        .icon(IconName::CloudUpload)
                        .icon_size(px(13.0))
                        .loading(is_saving)
                        .label(save_label)
                        .accessibility_label(save_label)
                        .disabled(is_saving || tab.loading)
                        .on_click(move |_, window, cx| {
                            if !is_saving {
                                let _ = weak_save.update(cx, |view, cx| {
                                    on_save(view, save_action.clone(), window, cx);
                                });
                            }
                        })),
                )
                // Maximize / Promote-to-tab button — modal chrome only (`sftp-085`)
                .when(is_modal, |el| {
                    el.child(editor_icon_btn(
                        "editor-btn-promote",
                        IconName::Maximize2,
                        false,
                        !can_promote,
                        tokens,
                        EditorAction::PromoteModalToTab,
                        on_action.clone(),
                        cx,
                    ))
                })
                // Pop-out to dedicated editor window — modal & tab chrome (`sftp-086`)
                .when(!is_window, |el| {
                    el.child(editor_icon_btn(
                        "editor-btn-popout",
                        IconName::SquareArrowOutUpRight,
                        false,
                        !can_promote,
                        tokens,
                        pop_out_action,
                        on_action.clone(),
                        cx,
                    ))
                })
                // Dock back to main window — window chrome only (`sftp-087`)
                .when(is_window, |el| {
                    el.child(editor_icon_btn(
                        "editor-btn-dock",
                        IconName::PanelLeft,
                        false,
                        !can_promote,
                        tokens,
                        EditorAction::DockDetachedTab(tab.id.clone()),
                        on_action.clone(),
                        cx,
                    ))
                })
                // Close button — modal chrome only (`sftp-088`)
                .when(is_modal, |el| {
                    el.child(editor_icon_btn(
                        "editor-btn-modal-close",
                        IconName::X,
                        false,
                        false,
                        tokens,
                        EditorAction::RequestCloseModal,
                        on_action.clone(),
                        cx,
                    ))
                }),
        )
        // Deferred Encoding Picker popover with outside-click dismiss backdrop (`sftp-100`)
        .when(picker == Some(EditorPicker::Encoding), |this| {
            this.child(
                deferred(
                    div()
                        .id("editor-enc-popover-backdrop")
                        .absolute()
                        .inset_0()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |view, _, window, cx| {
                                cx.stop_propagation();
                                on_enc_backdrop(view, EditorAction::ClosePickers, window, cx);
                            }),
                        )
                        .child(
                            div()
                                .id("editor-enc-popover-anchor")
                                .absolute()
                                .bottom(px(EDITOR_FOOTER_HEIGHT + 4.0))
                                .left(px(120.0))
                                .occlude()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_click(|_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .child(
                                    NcPopover::new("editor-enc-popover", &ui_tokens)
                                        .non_deferred()
                                        .width(142.0)
                                        .p(4.0)
                                        .children(encoding_items),
                                ),
                        ),
                )
                .with_priority(Z_POPOVER),
            )
        })
}

