use super::*;
use netcatty_ui::controls::text_with_overflow_tooltip;

pub(super) fn filter_shortcut_action(side: SftpPaneSide, key: &Keystroke, window: &mut Window, cx: &mut App) -> SftpAction {
    let quick_switch = cx.try_global::<netcatty_terminal::input::font_zoom::Bindings>()
        .is_some_and(|bindings| bindings.matching_application_actions(key).any(|id| id == "quick-switch"));
    if quick_switch {
        window.dispatch_action(Box::new(crate::shell::ToggleQuickSwitcher), cx);
    }
    SftpAction::FocusFilter { side, take_focus: !quick_switch }
}

/// Keep the search shortcut with the clicked file pane, including its toolbar and path input.
pub(super) fn file_filter_scope<V: 'static>(
    element: Stateful<Div>,
    side: SftpPaneSide,
    state: &SftpWorkspaceState,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let blocked = state.visible_modal().is_some() || state.active_popover.is_some();
    element.focusable().capture_key_down(cx.listener(
        move |view, event: &KeyDownEvent, window, cx| {
            if blocked {
                return;
            }
            let chord = netcatty_terminal::input::shortcut_chord::shortcut_event(
                &event.keystroke, window.modifiers().shift,
            );
            let command = super::super::shortcuts::command_for_event(&chord, cx);
            if command == Some(super::super::interactions::SftpShortcutCommand::FocusFilter) {
                window.prevent_default();
                cx.stop_propagation();
                let action = filter_shortcut_action(side, &chord, window, cx);
                on_action(view, action, window, cx);
            }
        },
    ))
}

/// Render one complete SFTP pane (Left or Right).
pub fn render_sftp_pane<V: 'static>(
    tokens: &NetcattyTokens,
    state: &SftpWorkspaceState,
    side: SftpPaneSide,
    loading_editor: bool,
    narrow: bool,
    available_hosts: &[HostEntry],
    connected_hosts: &[SftpConnectedHostEntry],
    editor_label: &'static str,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let pane = state.pane(side);
    let is_focused = state.focused_side == side;
    let side_prefix = side.id_prefix();

    let on_focus = on_action.clone();
    let active_tab = pane.active_tab();
    let connected_tab = active_tab.filter(|tab| !tab.is_disconnected_placeholder());

    let pane_popover = state.active_popover.as_ref().filter(|pop| match pop {
        SftpPopover::HostPicker(s, _)
        | SftpPopover::Bookmarks(s)
        | SftpPopover::More(s)
        | SftpPopover::Encoding(s)
        | SftpPopover::TextEncoding(s)
        | SftpPopover::ColumnMenu(s)
        | SftpPopover::TabMenu { side: s, .. }
        | SftpPopover::ContextMenu { side: s, .. } => *s == side,
    });

    div()
        .id(SharedString::from(format!("sftp-pane-{side_prefix}")))
        .when_some(connected_tab, |pane, tab| {
            let pane = file_filter_scope(pane, side, state, on_action.clone(), cx);
            file_keyboard_scope(pane, side, state, tab, on_action.clone(), cx)
        })
        .relative()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .h_full()
        .bg(tokens.background)
        .flex()
        .flex_col()
        .overflow_hidden()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |view, _, window, cx| {
                on_focus(view, SftpAction::FocusPane(side), window, cx);
            }),
        )
        // 1. Per-pane 32px tab bar
        .when(!pane.tabs.is_empty(), |el| el.child(render_pane_tab_bar(
            tokens,
            pane,
            on_action.clone(),
            cx,
        )))
        // 1b..4. Pane body container (`SftpPaneWrapper` `sftp-368` + `SftpPaneEmptyState` `sftp-396/398`):
        // Keep inactive tabs mounted in hidden `absolute inset-0` wrapper slots so per-tab scroll/tree
        // state survives tab switches, with the active tab layered on top.
        .child(
            div()
                .id(SharedString::from(format!("sftp-pane-body-{side_prefix}")))
                .debug_selector(move || format!("sftp-pane-body-{side_prefix}"))
                .relative()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .children(pane.tabs.iter().filter(|tab| Some(tab.id.as_str()) != active_tab.map(|a| a.id.as_str())).map(|inactive| {
                    let wrapper_id = format!("sftp-pane-wrapper-{side_prefix}-{}", inactive.id);
                    let wrapper_sel = wrapper_id.clone();
                    div()
                        .id(SharedString::from(wrapper_id))
                        .debug_selector(move || wrapper_sel)
                        .absolute()
                        .inset_0()
                        .invisible()
                        .overflow_hidden()
                        .into_any_element()
                }))
                .when(connected_tab.is_none(), |this| {
                    let entry = if active_tab.is_some_and(SftpTabState::is_disconnected_placeholder) {
                        HostPickerEntry::SwitchTab
                    } else {
                        HostPickerEntry::EmptyPane
                    };
                    this.child(render_pane_empty_state(
                        tokens,
                        side,
                        entry,
                        on_action.clone(),
                        cx,
                    ))
                })
                .when_some(connected_tab, |this, tab| {
                    let wrapper_id = format!("sftp-pane-wrapper-{side_prefix}-{}", tab.id);
                    let wrapper_sel = wrapper_id.clone();
                    let (files, overlay) = render_file_body(tokens, state, side, tab, state.column_visibility, on_action.clone(), cx);
                    this.child(
                        div()
                            .id(SharedString::from(wrapper_id))
                            .debug_selector(move || wrapper_sel)
                            .map(|pane| pane_drop_target(pane, tokens, side, tab, on_action.clone(), cx))
                            .absolute()
                            .inset_0()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            // 2. Per-pane 36px toolbar + editable breadcrumb path bar
                            .child(render_pane_toolbar(
                                tokens,
                                state,
                                pane,
                                tab,
                                narrow,
                                pane_popover,
                                on_action.clone(),
                                cx,
                            ))
                            // 3. Optional inline filter strip
                            .when(tab.filter_focus.is_some(), |inner| {
                                inner.child(render_filter_bar(tokens, side, tab, on_action.clone(), cx))
                            })
                            // 4. Multi-column sortable header + scrollable file list / tree
                            .map(|inner| {
                                let header = render_column_header(
                                    tokens, state, side, tab, state.column_visibility, on_action.clone(), cx,
                                );
                                if tab.view_mode == SftpViewMode::Tree {
                                    inner.child(tree_region().child(header).child(files).children(overlay))
                                } else {
                                    inner.child(header).child(files).child(pane_footer(tokens, state, tab, cx))
                                        .children(overlay)
                                }
                            }),
                    )
                })
                .when(loading_editor, |body| body.child(editor_loading(tokens, side_prefix, cx))),
        )
        // 5. Floating pane-local popover (Host Picker, Bookmarks, Encoding, Column Menu, Tab Menu, Context Menu)
        .when_some(pane_popover, |this, pop| {
            this.child(render_pane_popover(
                tokens,
                state,
                pane,
                pop,
                narrow,
                available_hosts,
                connected_hosts,
                editor_label,
                on_action.clone(),
                cx,
            ))
        })
        // 7. Top-left 12x12 primary focus triangle indicator (painted above pane chrome)
        .when(is_focused, |this| {
            this.child(render_focus_triangle(tokens, side_prefix))
        })
}

/// Cover only the pane body while reading the file (SftpView.tsx:684-691).
fn editor_loading(tokens: &NetcattyTokens, side: &'static str, cx: &App) -> impl IntoElement {
    let text = netcatty_ui::i18n::Messages::current(cx).text("sftp.status.loading");
    div()
        .id(SharedString::from(format!("sftp-editor-loading-{side}")))
        .debug_selector(move || format!("sftp-editor-loading-{side}"))
        .absolute()
        .inset_0()
        .occlude()
        .bg(tokens.background.alpha(0.8))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .text_color(tokens.muted_foreground)
        .child(
            div()
                .debug_selector(|| "sftp-editor-loading-spinner".into())
                .size(px(24.))
                .child(Icon::new(IconName::LoaderCircle)
                    .size(px(24.))
                    .text_color(tokens.muted_foreground)
                    .with_animation(
                        "sftp-editor-spin",
                        Animation::new(std::time::Duration::from_secs(1)).repeat(),
                        |icon, phase| icon.transform(Transformation::rotate(percentage(phase))),
                    )),
        )
        .child(div().debug_selector(|| "sftp-editor-loading-label".into())
            .text_size(px(14.)).line_height(px(20.)).child(text))
}

/// Official top-left 12x12 primary corner triangle on the active SFTP pane (`SftpView.tsx:62-77`).
pub(super) fn render_focus_triangle(tokens: &NetcattyTokens, side_prefix: &str) -> impl IntoElement {
    let size = SFTP_FOCUS_INDICATOR_SIZE as usize;
    let color = tokens.primary;
    div()
        .id(SharedString::from(format!(
            "sftp-focus-indicator-{side_prefix}"
        )))
        .absolute()
        .top_0()
        .left_0()
        .w(px(SFTP_FOCUS_INDICATOR_SIZE))
        .h(px(SFTP_FOCUS_INDICATOR_SIZE))
        .flex()
        .flex_col()
        .children((0..size).map(move |row| {
            let width = (size - row) as f32;
            div().w(px(width)).h(px(1.0)).bg(color)
        }))
}

/// Official 32px (`h-8`) per-pane SFTP tab bar with host picker `+` and magnify toggle.
pub(super) fn render_pane_tab_bar<V: 'static>(
    tokens: &NetcattyTokens,
    pane: &SftpPaneState,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let side = pane.side;
    let side_prefix = side.id_prefix();
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = linear_gradient(
        135.,
        linear_color_stop(tokens.accent.alpha(0.18), 0.),
        linear_color_stop(tokens.primary.alpha(0.18), 1.),
    );
    let ring = tokens.primary.alpha(0.5);
    let messages = crate::chrome::i18n::Messages::current(cx);
    let on_add = on_action.clone();

    div()
        .id(SharedString::from(format!("sftp-tabbar-{side_prefix}")))
        .debug_selector(move || format!("sftp-tabbar-{side_prefix}"))
        .relative()
        .map(|bar| tab_drag::bar(bar, tokens, side, on_action.clone(), cx))
        .w_full()
        .h(px(SFTP_TAB_BAR_HEIGHT))
        .flex_shrink_0()
        .bg(tokens.secondary.alpha(0.30))
        .border_b_1()
        .border_color(tokens.border.alpha(0.40))
        .flex()
        .flex_row()
        .items_stretch()
        // Scrollable tabs strip
        .child(
            div()
                .map(|el| tab_scroll::strip(el, pane, cx))
                .id(SharedString::from(format!("sftp-tabs-strip-{side_prefix}")))
                .debug_selector(move || format!("sftp-tabs-strip-{side_prefix}"))
                .track_scroll(&pane.strip.handle)
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .items_stretch()
                .overflow_x_scroll()
                // Let each tab take keyboard focus before stopping the press.
                // SelectTab chooses the target after click, not during a drag.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .children(pane.tabs.iter().enumerate().map(|(index,tab)| {
                    let is_active = tab.id == pane.active_tab_id;
                    let tab_id_select = tab.id.clone();
                    let tab_id_close = tab.id.clone();
                    let tab_id_middle = tab.id.clone();
                    let keyboard_tab = tab.id.clone();
                    let focus = tab.tab_focus.get_or_init(|| cx.focus_handle().tab_stop(true)).clone();
                    let on_key = on_action.clone();
                    let debug_id = format!("sftp-tab-{side_prefix}-{index}");
                    let anchor = std::rc::Rc::new(std::cell::Cell::new(Bounds::default()));
                    let keyboard_anchor = anchor.clone();
                    let tab_id_menu = tab.id.clone();
                    let on_middle = on_action.clone();
                    let on_select = on_action.clone();
                    let on_close = on_action.clone();
                    let on_tab_menu = on_action.clone();
                    let icon = if tab.is_local {
                        IconName::Monitor
                    } else {
                        IconName::HardDrive
                    };
                    let icon_color = if is_active { tokens.primary } else { muted };
                    let destructive = tokens.destructive;

                    div()
                        .id(SharedString::from(format!("sftp-tab-{}", tab.id)))
                        .debug_selector(move || debug_id.clone())
                        .role(Role::Tab)
                        .map(|row| tab_drag::tab(row, tokens, pane, index, anchor, on_action.clone(), cx))
                        .track_focus(&focus)
                        .focus_visible(move |s| s.shadow(vec![
                            BoxShadow::new(px(0.), px(0.), ring).spread_radius(px(1.)).inset(),
                        ]))
                        .on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
                            // The close button has its own keyboard activation.
                            if !focus.is_focused(window) { return; }
                            let k = &event.keystroke;
                            let action = if super::super::column_layout::is_sftp_column_menu_key(
                                &k.key, k.modifiers.shift,
                            ) {
                                let bounds = keyboard_anchor.get();
                                SftpAction::OpenTabMenu {
                                    side, tab_id: keyboard_tab.clone(),
                                    extended: k.modifiers.shift && !k.key.eq_ignore_ascii_case("f10"),
                                    position: point(bounds.left() + px(24.), bounds.bottom()),
                                }
                            } else if matches!(k.key.as_str(), "enter" | "space") {
                                SftpAction::SelectTab { side, tab_id: keyboard_tab.clone() }
                            } else { return };
                            cx.stop_propagation();
                            window.prevent_default();
                            on_key(view, action, window, cx);
                        }))
                        .aria_label(tab.label.clone())
                        .aria_keyshortcuts("Enter Space Shift+F10 ContextMenu Shift+ContextMenu")
                        .aria_selected(is_active)
                        .relative()
                        .min_w(px(100.0))
                        .max_w(px(180.0))
                        .flex_shrink_0()
                        .h_full()
                        .px(px(12.0))
                        .gap(px(8.0))
                        .border_r_1()
                        .border_color(tokens.border.alpha(0.40))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .cursor_pointer()
                        .when(is_active, |el| {
                            el.text_color(fg).child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .right_0()
                                    .bottom_0()
                                    .h(px(2.0))
                                    .bg(tokens.accent),
                            )
                        })
                        .when(!is_active, |el| {
                            el.text_color(muted)
                                .hover(move |s| s.text_color(fg))
                        })
                        .on_mouse_down(MouseButton::Right, cx.listener(move |view, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            on_tab_menu(view, SftpAction::OpenTabMenu {
                                side, tab_id: tab_id_menu.clone(), position: event.position, extended: event.modifiers.shift,
                            }, window, cx);
                        }))
                        // SftpTabBar closes on a completed auxiliary click, never
                        // when a press on another tab ends over this one.
                        .on_mouse_down(MouseButton::Middle, |_, window, _| window.prevent_default())
                        .on_aux_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
                            if !event.is_middle_click() { return; }
                            window.prevent_default();
                            cx.stop_propagation();
                            on_middle(view, SftpAction::CloseTab { side, tab_id: tab_id_middle.clone() }, window, cx);
                        }))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            cx.stop_propagation();
                            on_select(
                                view,
                                SftpAction::SelectTab {
                                    side,
                                    tab_id: tab_id_select.clone(),
                                },
                                window,
                                cx,
                            );
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(Icon::new(icon).size(px(12.0)).flex_shrink_0().text_color(icon_color))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(text_with_overflow_tooltip(
                                            "tab-label",
                                            tab.label.clone(),
                                        )),
                                ),
                        )
                        .child(
                        div()
                            .id(SharedString::from(format!("sftp-tab-close-{}", tab.id)))
                            .debug_selector(move || format!("sftp-tab-close-{side_prefix}-{index}"))
                            .focusable()
                            .tab_index(0)
                            .focus_visible(move |s| s.bg(destructive.alpha(0.10)).text_color(destructive))
                            .role(Role::Button)
                            .aria_label(messages.text("common.close"))
                            .w(px(16.0))
                            .h(px(16.0))
                            .rounded(px(3.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(move |s| {
                                s.bg(destructive.alpha(0.10)).text_color(destructive)
                            })
                            .on_click(cx.listener(move |view, _, window, cx| {
                                cx.stop_propagation();
                                on_close(
                                    view,
                                    SftpAction::CloseTab {
                                        side,
                                        tab_id: tab_id_close.clone(),
                                    },
                                    window,
                                    cx,
                                );
                            }))
                            .child(Icon::new(IconName::X).size(px(12.0))),
                        )
                        .map(tab_accessibility::TabControl::Trigger)
                })),
        )
        .child(tab_scroll::fades(pane, tokens.secondary))
        // Host picker '+' button
        .child(
            div()
                .id(SharedString::from(format!("sftp-add-tab-{side_prefix}")))
                .debug_selector(move || format!("sftp-add-tab-{side_prefix}"))
                .role(Role::Button)
                .aria_label(messages.text("sftp.tabs.addTab"))
                .tooltip(netcatty_ui::controls::nc_tooltip_builder(messages.text("sftp.tabs.addTab"), to_ui_tokens(tokens)))
                .focusable()
                .tab_index(0)
                .focus_visible(move |s| s.bg(hover_bg).text_color(fg))
                .flex_shrink_0()
                .w(px(31.0))
                .h_full()
                .border_l_1()
                .border_color(tokens.border.alpha(0.40))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_color(muted)
                .hover(move |s| s.bg(hover_bg).text_color(fg))
                .on_click(cx.listener(move |view, _, window, cx| {
                    cx.stop_propagation();
                    on_add(view, SftpAction::AddEmptyTab(side), window, cx);
                }))
                .child(Icon::new(IconName::Plus).size(px(14.0))),
        )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ToolbarTone {
    Idle,
    Active,
    Pressed,
}

pub(super) fn action_icon(item: &controls::Item, tab: &SftpTabState) -> AnyElement {
    let icon = Icon::new(item.icon).size(px(if item.key == "bookmark" { 12. } else { 14. }));
    // Session reuse suppresses only the initial connect spinner. Later
    // listings on that same SSH session still show refresh progress.
    if item.key == "refresh" && tab.loading && !tab.reconnecting
        && !(tab.connect_request.is_some() && tab.source_session_id.is_some())
    {
        return div()
            .debug_selector(|| "sftp-refresh-spinning".into())
            .size(px(14.))
            .child(icon.with_animation(
                "sftp-refresh-spin",
                Animation::new(std::time::Duration::from_secs(1)).repeat(),
                |icon, phase| icon.transform(Transformation::rotate(percentage(phase))),
            ))
            .into_any_element();
    }
    icon.into_any_element()
}

/// Electron `h-5 w-5` ghost button of the history row (back and forward).
pub(super) fn nav_icon_button<V: 'static>(
    id: String,
    icon: IconName,
    disabled: bool,
    tokens: &NetcattyTokens,
    action: SftpAction,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let button = toolbar_button(id, Icon::new(icon).size(px(13.)), ToolbarTone::Idle, false, 20.0, disabled, tokens, action, on_action, cx)
        .text_color(tokens.muted_foreground);
    path_button(button, disabled, tokens)
}

/// Disabled path controls remain readable to assistive technology but are
/// skipped by keyboard traversal. GPUI dispatches Enter and Space as clicks.
pub(super) fn path_button(button: Stateful<Div>, disabled: bool, tokens: &NetcattyTokens) -> AnyElement {
    if disabled {
        return tab_accessibility::TabControl::DisabledItem(button).into_any_element();
    }
    let fg = tokens.foreground;
    let bg = tokens.secondary;
    button.focusable().tab_index(0)
        .focus_visible(move |style| style.bg(bg).text_color(fg))
        .into_any_element()
}

pub(super) fn toolbar_button<V: 'static>(
    id: String,
    icon: impl IntoElement,
    tone: ToolbarTone,
    label_active: bool,
    size: f32,
    disabled: bool,
    tokens: &NetcattyTokens,
    action: SftpAction,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.foreground.alpha(0.08);
    let active_bg = if matches!(action, SftpAction::ToggleHiddenFiles(_)) {
        tokens.secondary
    } else {
        tokens.primary.alpha(0.14)
    };
    let primary = tokens.primary;

    let saved_bookmark = label_active && matches!(action, SftpAction::TogglePopover(SftpPopover::Bookmarks(_)));
    let tone = if saved_bookmark {ToolbarTone::Idle} else {tone};
    let toggle_side = match &action {
        SftpAction::TogglePopover(SftpPopover::More(side) | SftpPopover::Bookmarks(side)) => Some(*side),
        _ => None,
    };
    let on_focus = on_action.clone();
    let label = match &action {
        SftpAction::CopyCurrentPath(_) => Some("sftp.copyCurrentPath"),
        SftpAction::TogglePopover(SftpPopover::Encoding(_)) => Some("sftp.encoding.label"),
        SftpAction::ToggleDensity(_) => Some(if label_active { "sftp.listDensity.switchToComfortable" } else { "sftp.listDensity.switchToCompact" }),
        SftpAction::ToggleFilter(_) => Some("sftp.filter"),
        SftpAction::TogglePopover(SftpPopover::More(_)) => Some("common.more"),
        SftpAction::TogglePopover(SftpPopover::Bookmarks(_)) => Some("sftp.bookmark.list"),
        SftpAction::ToggleCurrentBookmark(_) => Some("sftp.bookmark.add"),
        SftpAction::OpenNewEntryModal { is_folder, .. } => Some(if *is_folder { "sftp.newFolder" } else { "sftp.newFile" }),
        SftpAction::ToggleViewMode(_) => Some(if label_active { "sftp.viewMode.switchToList" } else { "sftp.viewMode.switchToTree" }),
        SftpAction::ToggleHiddenFiles(_) => Some("settings.sftp.showHiddenFiles"),
        SftpAction::RefreshPane(_) => Some("common.refresh"),
        SftpAction::NavigateBack(_) => Some("sftp.goBack"),
        SftpAction::NavigateForward(_) => Some("sftp.goForward"),
        SftpAction::NavigateUp(_) => Some("sftp.up"),
        SftpAction::NavigateHome(_) => Some("sftp.home"),
        _ => None,
    };
    let ui_tokens = crate::ui_bridge::to_ui_tokens(tokens);
    div()
        .id(SharedString::from(id.clone())).debug_selector(move || id.clone())
        .when_some(label, |button, key| {
            let text = netcatty_ui::i18n::Messages::current(cx).text(key);
            button
                .role(Role::Button)
                .aria_label(text)
                .tooltip(netcatty_ui::controls::nc_tooltip_builder(text, ui_tokens))
        })
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .rounded(px(RADIUS_MD))
        .flex()
        .items_center()
        .justify_center()
        .when(disabled, |el| el.opacity(0.35).text_color(muted))
        .when(!disabled && tone == ToolbarTone::Active, |el| {
            el.bg(active_bg).text_color(primary).cursor_pointer()
        })
        .when(!disabled && tone == ToolbarTone::Pressed, |el| {
            el.bg(tokens.secondary).text_color(fg).cursor_pointer()
        })
        .when(!disabled && tone == ToolbarTone::Idle, |el| {
            el.text_color(fg)
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg).text_color(fg))
        })
        // A toolbar toggle owns its click. The workspace otherwise dismisses it on press.
        .when_some(toggle_side, |el, side| el.on_mouse_down(MouseButton::Left,
            cx.listener(move |view, _, window, cx| {
                cx.stop_propagation();
                on_focus(view, SftpAction::FocusPane(side), window, cx);
            })
        ))
        .on_click(cx.listener(move |view, _, window, cx| {
            cx.stop_propagation();
            if !disabled {
                if label_active && matches!(action, SftpAction::TogglePopover(SftpPopover::More(_))) {
                    on_action(view, SftpAction::ClosePopover, window, cx);
                } else {
                    on_action(view, action.clone(), window, cx);
                }
            }
        }))
        .when(saved_bookmark, |button| button.child(bookmarks::selected_icon()))
        .when(!saved_bookmark, |button| button.child(icon))
}

// The same actions move between the toolbar and More at the pane breakpoint.
pub(super) fn collapsible_actions(side: SftpPaneSide, show_hidden: bool) -> [(&'static str, IconName, &'static str, SftpAction); 4] {
    [
        ("new-folder", IconName::FolderPlus, "sftp.newFolder", SftpAction::OpenNewEntryModal {
            side, is_folder: true, tree_directory: None,
        }),
        ("new-file", IconName::FilePlus, "sftp.newFile", SftpAction::OpenNewEntryModal {
            side, is_folder: false, tree_directory: None,
        }),
        ("hidden", if show_hidden { IconName::EyeOff } else { IconName::Eye },
            "settings.sftp.showHiddenFiles", SftpAction::ToggleHiddenFiles(side)),
        ("refresh", IconName::RefreshCw, "common.refresh", SftpAction::RefreshPane(side)),
    ]
}

/// The paired terminal browser and standalone panes use the same
/// navigation history, path editor, and breadcrumb width budget.
pub(super) fn render_path_row<V: 'static>(
    tokens: &NetcattyTokens,
    state: &SftpWorkspaceState,
    side: SftpPaneSide,
    tab: &SftpTabState,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let p = side.id_prefix();
    let nav_blocked = tab.is_disconnected_placeholder()
        || tab.reconnecting
        || tab.connection_status == crate::chrome::sftp::state::ConnectionStatus::Connecting;

    div()
        .id(SharedString::from(format!("sftp-toolbar-path-row-{p}")))
        .debug_selector(move || format!("sftp-toolbar-path-row-{p}"))
        .w_full()
        .h(px(SFTP_TOOLBAR_ROW_HEIGHT))
        .px(px(8.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .min_w_0()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .flex_shrink_0()
                .child(nav_icon_button(
                    format!("sftp-back-{p}"),
                    IconName::ArrowLeft,
                    nav_blocked || !tab.can_go_back(),
                    tokens,
                    SftpAction::NavigateBack(side),
                    on_action.clone(),
                    cx,
                ))
                .child(nav_icon_button(
                    format!("sftp-fwd-{p}"),
                    IconName::ArrowRight,
                    nav_blocked || !tab.can_go_forward(),
                    tokens,
                    SftpAction::NavigateForward(side),
                    on_action.clone(),
                    cx,
                )),
        )
        .child(render_breadcrumb_bar(
            tokens,
            state,
            side,
            tab,
            on_action.clone(),
            cx,
        ))
}

/// Per-pane two-row stacked toolbar (`SftpPaneToolbar.tsx:1343-1422`):
/// Row 1 (`h-7 px-2`): Back/Forward nav history + editable breadcrumb path bar.
/// Row 2 (`h-7 px-2 border-t`): action controls without crowding the path row.
pub(super) fn render_pane_toolbar<V: 'static>(
    tokens: &NetcattyTokens,
    state: &SftpWorkspaceState,
    pane: &SftpPaneState,
    tab: &SftpTabState,
    narrow: bool,
    pane_popover: Option<&SftpPopover>,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let side = pane.side;
    let p = side.id_prefix();
    let controls = controls::controls(state,pane,tab,narrow);
    // Reuse the same focus handle across placement changes. A dialog opened
    // from inline Bookmarks can then restore focus to a newly mounted More.
    let bookmark_inline = controls.inline.iter().any(|item| item.key == "bookmark");
    let trigger = |button: Stateful<Div>, action: SftpAction, cx: &mut Context<V>| {
        let focus = tab.bookmark_focus.get_or_init(|| cx.focus_handle().tab_stop(true)).clone();
        let dispatch = on_action.clone();
        let hover = tokens.foreground.alpha(0.1);
        button.track_focus(&focus)
            .focus_visible(move |style| style.bg(hover))
            .on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                if focus.is_focused(window) && key.modifiers == Default::default()
                    && matches!(key.key.as_str(), "enter" | "space")
                {
                    window.prevent_default();
                    cx.stop_propagation();
                    dispatch(view, action.clone(), window, cx);
                }
            }))
    };
    let more_open = matches!(pane_popover, Some(SftpPopover::More(_) | SftpPopover::Encoding(_) | SftpPopover::TextEncoding(_)));
    let row_border = tokens.border.alpha(0.40);

    div()
        .id(SharedString::from(format!("sftp-toolbar-{p}")))
        .debug_selector(move || format!("sftp-toolbar-{p}"))
        .w_full()
        .min_h(px(SFTP_TOOLBAR_HEIGHT))
        .flex_shrink_0()
        .bg(tokens.secondary.alpha(0.20))
        .border_b_1()
        .border_color(row_border)
        .flex()
        .flex_col()
        .child(render_path_row(tokens, state, side, tab, on_action.clone(), cx))
        // Row 2 (`h-7 px-2 border-t`): Action cluster (`terminal-sftp-actions`)
        .child(
            div()
                .id(SharedString::from(format!("sftp-toolbar-actions-row-{p}")))
                .debug_selector(move || format!("sftp-toolbar-actions-row-{p}"))
                .w_full()
                .h(px(SFTP_TOOLBAR_ROW_HEIGHT))
                .px(px(5.0))
                .border_t_1()
                .border_color(row_border)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .min_w_0()
                // Let GPUI activate the focused button on key-up without
                // also opening the selected directory on key-down.
                .on_key_down(|event, _, cx| {
                    let key = &event.keystroke;
                    if key.modifiers == Default::default() && matches!(key.key.as_str(), "enter" | "space") {
                        cx.stop_propagation();
                    }
                })
                .children(controls.inline.iter().map(|item| {
                    let id = format!("sftp-{}-{p}", item.id);
                    let tone = match item.key {
                        "viewMode" => ToolbarTone::Pressed,
                        "listDensity" if item.active => ToolbarTone::Pressed,
                        _ if item.active => ToolbarTone::Active,
                        _ => ToolbarTone::Idle,
                    };
                    let disabled = item.key == "copyPath" && tab.toolbar_display_path().is_empty();
                    let size = if item.key == "bookmark" { 20. } else { 24. };
                    let button = toolbar_button(
                        id, action_icon(item, tab), tone, item.active, size, disabled, tokens,
                        item.action.clone(), on_action.clone(), cx,
                    );
                    if item.key == "bookmark" {
                        let button = button.when(!item.active && !pane.bookmarks.is_empty(), |b| b.text_color(tokens.primary));
                        trigger(button, item.action.clone(), cx).into_any_element()
                    } else {
                        path_button(button, disabled, tokens)
                    }
                }))
                .map(|row|controls::attach(row,tokens,state,side,&controls,on_action.clone(),cx))
                .child(div().flex_1())
                .when(!controls.overflow.is_empty(), |el| {
                    el.child(toolbar_button(
                        format!("sftp-more-{p}"),
                        Icon::new(IconName::Ellipsis).size(px(13.)),
                        if more_open { ToolbarTone::Active } else { ToolbarTone::Idle },
                        more_open,
                        24.,
                        false,
                        tokens,
                        SftpAction::TogglePopover(SftpPopover::More(side)),
                        on_action.clone(),
                        cx,
                    ).when(!bookmark_inline, |button| trigger(button, SftpAction::TogglePopover(SftpPopover::More(side)), cx)))
                })
        )
}

gpui_kit::actions!(sftp_path, [NextPathSuggestion, PreviousPathSuggestion, CompletePathSuggestion, CancelPathEdit]);


fn pane_footer(
    tokens: &NetcattyTokens,
    state: &SftpWorkspaceState,
    tab: &SftpTabState,
    cx: &App,
) -> Div {
    let msg = netcatty_ui::i18n::Messages::current(cx);
    let count = state.filtered_entries(tab, &tab.current_path).count().to_string();
    let mut label = msg.format("sftp.itemsCount", &[("count", &count)]);
    let selected = tab.selected_names.len();
    if selected > 0 {
        label.push_str(" - ");
        label.push_str(&msg.format("sftp.selectedCount", &[("count", &selected.to_string())]));
    }
    div().w_full().h(px(super::super::state::SFTP_FOOTER_HEIGHT)).flex_shrink_0()
        .px(px(16.)).flex().items_center().justify_between().gap(px(8.))
        .text_size(px(11.)).text_color(tokens.muted_foreground)
        .border_t_1().border_color(tokens.border.alpha(0.4)).bg(tokens.secondary.alpha(0.3))
        .child(div().flex_shrink_0().child(label))
        .child(div().min_w_0().max_w(px(200.)).truncate().child(tab.current_path.clone()))
}

#[cfg(all(test, feature = "ui-tests"))]
mod action_tests;
