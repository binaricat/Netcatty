use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionLogAction {
    Toggle,
    Open,
    Reveal,
    ChooseApplication,
    SystemDefault,
}

/// Render the `⋮` toolbar overflow popover (`TerminalToolbar.tsx:905-1159`) with collapsed items,
/// collapsible encoding and open-log submenus, click-outside & Esc dismiss.
#[allow(clippy::too_many_arguments)]
pub fn render_toolbar_overflow_popover<F>(
    toolbar: &TerminalToolbarLayout,
    protocol: &str,
    host_id: Option<&str>,
    status: SessionStatus,
    encoding: &str,
    session_logging: bool,
    can_open_session_log: bool,
    open_submenu: Option<OverflowSubmenuKind>,
    messages: netcatty_ui::i18n::Messages,
    colors: &TerminalChromeColors,
    on_action: F,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    let connected = status == SessionStatus::Connected;
    let on_esc = on_action.clone();
    let on_dismiss_left = on_action.clone();
    let on_dismiss_right = on_action.clone();

    let mut menu = div()
        .id("terminal-overflow-menu")
        .debug_selector(|| "terminal-overflow-menu".into())
        .absolute()
        .top(px(34.0))
        .right(px(8.0))
        .w(px(240.0))
        .max_h(px(440.0))
        .overflow_y_scroll()
        .p(px(4.0))
        .rounded(px(8.4))
        .border_1()
        .border_color(colors.border)
        .bg(colors.side_panel_bg)
        .shadow_lg()
        .flex()
        .flex_col()
        .gap(px(1.0))
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(gpui_kit::MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_key_down(move |ev, window, cx| {
            if ev.keystroke.key.eq_ignore_ascii_case("escape") {
                cx.stop_propagation();
                on_esc(TerminalChromeAction::CloseOverflowMenu, window, cx);
            }
        });

    let active_inline = match open_submenu {
        Some(OverflowSubmenuKind::OpenSessionLog) => Some(TerminalToolbarItem::OpenSessionLog),
        Some(OverflowSubmenuKind::Encoding) => Some(TerminalToolbarItem::Encoding),
        _ => None,
    }.filter(|i| toolbar.shown.contains(i));
    let entries = active_inline.as_slice();
    for &item in if entries.is_empty() { toolbar.collapsed.as_slice() } else { entries } {
        if !toolbar_item_available_for_host(item, protocol, host_id) {
            continue;
        }
        match item {
            TerminalToolbarItem::Encoding => {
                let expanded = open_submenu == Some(OverflowSubmenuKind::Encoding);
                let on_sub = on_action.clone();
                let active_label = resolve_toolbar_encoding_label(encoding);
                menu = menu.child(context_menu_item(
                    IconName::Languages,
                    "Encoding",
                    Some(active_label.as_str()),
                    expanded,
                    false,
                    false,
                    colors,
                    move |w, cx| {
                        on_sub(
                            TerminalChromeAction::ToggleOverflowSubmenu(
                                OverflowSubmenuKind::Encoding,
                            ),
                            w,
                            cx,
                        )
                    },
                ));
                if expanded {
                    let normalized = netcatty_domain::terminal_encoding::normalize_terminal_encoding(
                        Some(encoding),
                    );
                    for (code, label) in toolbar_encoding_options(encoding) {
                        let active = encoding.eq_ignore_ascii_case(&code)
                            || normalized.eq_ignore_ascii_case(&code);
                        let on_pick = on_action.clone();
                        menu = menu.child(
                            div().pl(px(14.0)).child(context_menu_item(
                                IconName::Languages,
                                label,
                                None,
                                active,
                                false,
                                false,
                                colors,
                                move |w, cx| {
                                    on_pick(
                                        TerminalChromeAction::SetEncoding(code.clone()),
                                        w,
                                        cx,
                                    )
                                },
                            )),
                        );
                    }
                }
            }
            TerminalToolbarItem::SessionLog => {
                let toggle = on_action.clone();
                menu = menu.child(context_menu_item(
                    IconName::FileText,
                    messages.text(if session_logging {
                        "terminal.toolbar.stopSessionLog"
                    } else {
                        "terminal.toolbar.startSessionLog"
                    }),
                    None,
                    false,
                    !connected && !session_logging,
                    false,
                    colors,
                    move |w, cx| toggle(TerminalChromeAction::SessionLog(SessionLogAction::Toggle), w, cx),
                ));
            }
            TerminalToolbarItem::OpenSessionLog => {
                if can_open_session_log {
                    let expanded = open_submenu == Some(OverflowSubmenuKind::OpenSessionLog);
                    let inline = active_inline == Some(TerminalToolbarItem::OpenSessionLog);
                    if inline {
                        menu = menu.w(px(224.));
                    } else {
                        let open = on_action.clone();
                        menu = menu.child(context_menu_item(
                            IconName::FileText,
                            messages.text("terminal.toolbar.sessionLog.menu"),
                            None,
                            expanded,
                            false,
                            false,
                            colors,
                            move |w, cx| open(TerminalChromeAction::ToggleOverflowSubmenu(OverflowSubmenuKind::OpenSessionLog), w, cx),
                        ));
                    }
                    if expanded {
                        for (label, action) in [
                            ("terminal.toolbar.sessionLog.open", SessionLogAction::Open),
                            ("terminal.toolbar.sessionLog.reveal", SessionLogAction::Reveal),
                            ("terminal.toolbar.sessionLog.chooseApplication", SessionLogAction::ChooseApplication),
                            ("terminal.toolbar.sessionLog.systemDefault", SessionLogAction::SystemDefault),
                        ] {
                            if inline && action == SessionLogAction::Open {
                                continue;
                            }
                            let act = on_action.clone();
                            menu = menu.child(div().pl(px(if inline { 0. } else { 14. })).child(context_menu_item(
                                IconName::FileText, messages.text(label), None, false, false, false, colors,
                                move |w, cx| act(TerminalChromeAction::SessionLog(action), w, cx),
                            )));
                        }
                    }
                }
            }
            other => {
                let disabled = toolbar_is_item_disabled(other, status, protocol);
                let on_pick = on_action.clone();
                let row = context_menu_item(
                    toolbar_item_icon(other),
                    match other {
                        TerminalToolbarItem::Sftp | TerminalToolbarItem::ConfigureOsc7 if disabled => messages.text("terminal.toolbar.availableAfterConnect"),
                        TerminalToolbarItem::Sftp => messages.text("terminal.toolbar.openSftp"),
                        TerminalToolbarItem::Browser => messages.text("terminal.browser.open"),
                        TerminalToolbarItem::ConfigureOsc7 => messages.text("terminal.toolbar.configureOsc7"),
                        TerminalToolbarItem::Recording => messages.text("scripts.recording.start"),
                        TerminalToolbarItem::Theme => messages.text("terminal.toolbar.terminalSettings"),
                        TerminalToolbarItem::History => messages.text("terminal.toolbar.history"),
                        _ => toolbar_item_label(other),
                    },
                    None,
                    false,
                    disabled,
                    false,
                    colors,
                    move |w, cx| {
                        let act = match other {
                            TerminalToolbarItem::Compose => TerminalChromeAction::ToggleCompose,
                            TerminalToolbarItem::Search => TerminalChromeAction::ToggleSearch,
                            TerminalToolbarItem::Highlight => {
                                TerminalChromeAction::ToggleHighlightPopover
                            }
                            TerminalToolbarItem::Recording => TerminalChromeAction::StartRecording,
                            TerminalToolbarItem::ConfigureOsc7 => TerminalChromeAction::ConfigureOsc7,
                            other_item => TerminalChromeAction::TriggerToolbar(other_item),
                        };
                        on_pick(act, w, cx);
                    },
                );
                menu = if other == TerminalToolbarItem::ConfigureOsc7 {
                    menu.child(div().debug_selector(|| "terminal-overflow-configure-osc7".into()).child(row))
                } else {
                    menu.child(row)
                };
            }
        }
    }

    deferred(
        div()
            .absolute()
            .inset_0()
            .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_dismiss_left(TerminalChromeAction::CloseOverflowMenu, window, cx);
            })
            .on_mouse_down(gpui_kit::MouseButton::Right, move |_, window, cx| {
                cx.stop_propagation();
                on_dismiss_right(TerminalChromeAction::CloseOverflowMenu, window, cx);
            })
            .child(menu),
    )
    .with_priority(10)
    .into_any_element()
}

/// Render the exact 1:1 slim full-width inline `TerminalSearchBar` docked directly beneath the
/// 28px host-info topbar (`components/terminal/TerminalSearchBar.tsx:94-191`).
pub fn render_search_bar<F>(
    search: &SearchState,
    search_input: &Entity<InputState>,
    messages: netcatty_ui::i18n::Messages,
    colors: &TerminalChromeColors,
    on_action: F,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    let has_query = !search.query.is_empty();
    let has_no_results = has_query && search.matches.is_empty();
    let status_label = has_no_results.then(|| messages.text("terminal.search.noResults"));

    let on_prev = on_action.clone();
    let on_next = on_action.clone();
    let on_key = on_action;
    let field = search_input.clone();
    let padded_field = search_input.clone();
    let paste_field = search_input.downgrade();

    let mut bar = div().id("terminal-search-bar")
        .debug_selector(|| "terminal-search-bar".into())
        .key_context("NetcattyTerminalSearch")
        .w_full()
        .flex_shrink_0()
        .px(px(8.0))
        .pt(px(0.0))
        .pb(px(8.0))
        .bg(colors.topbar_bg.opacity(0.86))
        .flex()
        .items_center()
        .gap(px(6.0))
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(gpui_kit::MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_key_down(move |ev, window, cx| {
            let key = ev.keystroke.key.as_str();
            // TerminalSearchBar leaves a clicked arrow focused (tabIndex=-1).
            // Its native Enter/Space activation belongs to the button, and
            // neither search-field shortcuts nor the PTY should see its keys.
            use gpui_kit::Focusable;
            if !field.read(cx).focus_handle(cx).is_focused(window) {
                cx.stop_propagation();
                return;
            }
            let mod_g = key.eq_ignore_ascii_case("g")
                && (ev.keystroke.modifiers.platform || ev.keystroke.modifiers.control);
            // InputState handles plain, Shift and platform-secondary Enter via
            // PressEnter. Other modified Enter chords bubble here. Keep IME
            // composition and the disconnected-session Enter guard intact.
            let mods = ev.keystroke.modifiers;
            let extra_enter = key.eq_ignore_ascii_case("enter")
                && (mods.alt || mods.control || mods.platform)
                && mods != gpui_kit::Modifiers::secondary_key(cx)
                && !field.read(cx).is_composing();
            if key.eq_ignore_ascii_case("escape") {
                window.prevent_default();
                cx.stop_propagation();
                on_key(TerminalChromeAction::CloseSearch, window, cx);
            } else if key.eq_ignore_ascii_case("f3") || mod_g || extra_enter {
                window.prevent_default();
                cx.stop_propagation();
                if ev.keystroke.modifiers.shift {
                    on_key(TerminalChromeAction::SearchPrev, window, cx);
                } else {
                    on_key(TerminalChromeAction::SearchNext, window, cx);
                }
            }
        })
        // Full-width slim h-6 input with leading 12px Search icon (`TerminalSearchBar.tsx:107-136`)
        .child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .h(px(24.0))
                .pl(px(8.0))
                .pr(px(8.0))
                .rounded(px(4.0))
                .bg(colors.surface_fg.opacity(0.05))
                // The DOM input spans the full field, including its padding.
                .on_mouse_down(gpui_kit::MouseButton::Left, move |event, window, cx| {
                    use gpui_kit::Focusable;
                    padded_field.read(cx).focus_handle(cx).focus(window, cx);
                    let field = padded_field.read(cx);
                    let bounds = field.input_bounds();
                    if field.is_composing() || bounds.size.width <= px(0.) {
                        return;
                    }
                    let edge = if event.position.x < bounds.left() {
                        0
                    } else if event.position.x >= bounds.right() {
                        field.value().len()
                    } else {
                        // The native input already placed the caret in the text.
                        return;
                    };
                    // The icon and padding sit outside InputState's hit box.
                    // Chromium treats repeated clicks here as clicks at the
                    // nearest text edge, selecting a word or the whole line.
                    if !event.modifiers.shift && event.click_count >= 2 {
                        use unicode_segmentation::UnicodeSegmentation;
                        let value = field.value();
                        let selection = if event.click_count >= 3 {
                            0..value.len()
                        } else if edge == 0 {
                            0..value.split_word_bounds().next().unwrap_or_default().len()
                        } else {
                            let word = value.split_word_bounds().next_back().unwrap_or_default();
                            edge - word.len()..edge
                        };
                        padded_field.update(cx, |field, cx| {
                            field.set_selected_range(selection, cx);
                        });
                        return;
                    }
                    let anchor = if !event.modifiers.shift {
                        edge
                    } else if field.is_selection_reversed() {
                        field.selected_range().end
                    } else {
                        field.selected_range().start
                    };
                    padded_field.update(cx, |field, cx| {
                        field.set_selected_range_with_direction(
                            anchor.min(edge)..anchor.max(edge), edge < anchor, cx,
                        );
                    });
                })
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(px(11.0))
                .text_color(colors.surface_fg)
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(colors.surface_fg.opacity(0.40))
                        .child(Icon::new(IconName::Search).size(px(12.0))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .relative()
                        .debug_selector(|| "terminal-search-text".into())
                        .child(input_placeholder::before_input_paint(
                            search_input.clone(), colors.surface_fg, input_placeholder::SEARCH,
                        ))
                        .child(Input::new(search_input).appearance(false)
                            // Chromium's text input discards trailing newlines but
                            // turns each interior line boundary into one space.
                            // GPUI's default paste would concatenate separate words.
                            .on_paste(move |item, window, cx| {
                                let Some(text) = item.text() else { return false };
                                if !text.contains(['\r', '\n']) {
                                    return false;
                                }
                                let query = text.trim_end_matches(['\r', '\n'])
                                    .replace("\r\n", " ").replace(['\r', '\n'], " ");
                                paste_field.update(cx, |input, cx| {
                                    input.replace(query, window, cx);
                                }).is_ok()
                            })
                            .h(px(24.)).p(px(0.)).text_size(px(11.)).text_color(colors.surface_fg)),
                ),
        );

    if let Some(label) = status_label {
        bar = bar.child(
            div()
                .debug_selector(|| "terminal-search-no-results".into())
                .flex_shrink_0()
                .text_size(px(10.0))
                .text_color(if search.regex_error.is_some() {
                    colors.status_disconnected
                } else {
                    colors.surface_fg.opacity(0.50)
                })
                .child(SharedString::from(label)),
        );
    }

    bar.child(div().flex().gap(px(2.)).child(search_nav_button(
        "terminal-search-previous",
        IconName::ChevronUp,
        messages.text("terminal.search.prevMatch"),
        !has_query,
        colors,
        move |window, cx| on_prev(TerminalChromeAction::SearchPrev, window, cx),
    ))
    .child(search_nav_button(
        "terminal-search-next",
        IconName::ChevronDown,
        messages.text("terminal.search.nextMatch"),
        !has_query,
        colors,
        move |window, cx| on_next(TerminalChromeAction::SearchNext, window, cx),
    )))
    .into_any_element()
}

pub(super) fn search_nav_button<F: Fn(&mut Window, &mut App) + 'static>(
    id: &'static str,
    icon: IconName,
    title: &'static str,
    disabled: bool,
    colors: &TerminalChromeColors,
    on_click: F,
) -> AnyElement {
    let hover_bg = colors.surface_fg.opacity(0.10);
    let surface_fg = colors.surface_fg;
    let mut btn = div().id(id).debug_selector(move || id.into())
        .role(gpui_kit::Role::Button)
        .aria_label(title)
        .h(px(24.0))
        .w(px(24.0))
        .flex_shrink_0()
        .rounded(px(4.0))
        .flex()
        .items_center()
        .justify_center()
        .text_color(if disabled {
            colors.surface_fg.opacity(0.18)
        } else {
            colors.surface_fg.opacity(0.60)
        });
    if !disabled {
        btn = btn
            .focusable()
            .tab_stop(false)
            // Bound Escape runs before the bar's raw key handler.
            .on_action(|_: &crate::view::NativeSearchClose, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .focus_visible(move |s| s.border_1().border_color(surface_fg))
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg).text_color(surface_fg))
            .on_click(move |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                on_click(window, cx);
            });
    }
    btn.tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(title).build(w,cx))
        .child(Icon::new(icon).size(px(14.0))).a11y_disabled(disabled).into_any_element()
}

