use super::*;

/// Render the unified 28px translucent `TerminalHostInfoTopbar` or its compact top-right floating
/// circular speed-dial pill (`28px`) when `show_host_info_bar` is `false`.
#[allow(clippy::too_many_arguments)]
pub fn render_terminal_topbar<F>(
    title: &str,
    address: &str,
    protocol: &str,
    host_id: Option<&str>,
    copy_hostname: Option<&str>,
    system_sidebar: bool,
    status: SessionStatus,
    stats: Option<&ServerStats>,
    active_stats_hover: Option<ServerStatsHoverCard>,
    show_host_info_bar: bool,
    host_info_bar_title_mode: HostInfoBarTitleMode,
    show_server_stats: bool,
    show_line_timestamps: bool,
    pane_width_px: f32,
    compact_expanded: bool,
    search_open: bool,
    compose_open: bool,
    session_logging: bool,
    show_close: bool,
    pane_magnified: Option<bool>,
    broadcast_scope: Option<BroadcastScope>,
    session_id: &str,
    messages: netcatty_ui::i18n::Messages,
    toolbar: &TerminalToolbarLayout,
    colors: &TerminalChromeColors,
    sizing: netcatty_ui::chrome_sizing::UiChromeSizing,
    toolbar_extras: Option<AnyElement>,
    header_surface: impl FnOnce(Div) -> Div,
    on_action: F,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    // Terminal.tsx scopes these two colors to each pane's header.
    let colors = &TerminalChromeColors {
        toolbar_btn_hover: crate::themes::mix_srgb_hsla(colors.surface_fg, colors.surface_bg, 0.22),
        toolbar_btn_active: crate::themes::mix_srgb_hsla(colors.accent, colors.surface_bg, 0.78),
        ..*colors
    };
    let status_dot_color = match status {
        SessionStatus::Connected => colors.status_connected,
        SessionStatus::Connecting | SessionStatus::Reconnecting => colors.status_connecting,
        SessionStatus::Disconnected | SessionStatus::Error => colors.status_disconnected,
    };
    let _ = status_dot_color;
    let hover_bg = colors.toolbar_btn_hover;

    let header_menu = || {
        let cb = on_action.clone();
        move |e:&gpui_kit::MouseDownEvent,w:&mut Window,cx:&mut App| {
            // The title and compact toggle share the terminal right-click binding.
            // Keep the host-specific menu only for the default menu gesture.
            if e.modifiers.shift
                || cx.try_global::<crate::input::MousePreferences>()
                    .is_some_and(|prefs| prefs.right != "context-menu")
            {
                return;
            }
            cx.stop_propagation();
            cb(TerminalChromeAction::OpenHostInfoMenu(e.position),w,cx);
        }
    };
    let customizable_actions = || {
        let on_customize = on_action.clone();
        div().flex().items_center().on_mouse_down(
            gpui_kit::MouseButton::Right,
            move |event, window, cx| {
                cx.stop_propagation();
                on_customize(TerminalChromeAction::OpenTopbarContextMenu(event.position), window, cx);
            },
        )
    };

    // Trailing `⋮` overflow button matching `TerminalToolbar.tsx:1115-1159` (`MoreVertical`):
    // Left-click toggles the collapsed-actions overflow popover (second click closes!);
    // Right-click opens ToolbarCustomizeContextMenu.
    let overflow_button = || {
        let on_overflow = on_action.clone();
        let overflow_btn = div()
            .id(SharedString::from(format!("terminal-toolbar-overflow-{session_id}")))
            .debug_selector(|| "terminal-toolbar-overflow".into())
            .role(gpui_kit::Role::Button)
            .aria_label(messages.text("terminal.toolbar.more"))
            .h(px(24.0))
            .w(px(24.0))
            .flex_shrink_0()
            .rounded(px(5.0))
            .flex()
            .items_center()
            .justify_center()
            .text_color(colors.surface_fg)
            .cursor_pointer()
            .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_overflow(TerminalChromeAction::ToggleOverflowMenu, window, cx);
            });
        overflow_btn.child(Icon::new(IconName::EllipsisVertical).size(px(14.0)))
    };

    if !show_host_info_bar && !search_open {
        let on_toggle = on_action.clone();
        let mut wrapper = header_surface(div()
            .absolute()
            .right(px(6.0))
            .top(px(4.0))
            .flex()
            .flex_row_reverse()
            .items_center()
            .gap(px(6.0)));

        // Circular 28px toggle pill (ChevronsLeft when closed, X when open — TerminalView.tsx:1089)
        wrapper = wrapper.child(
            div().id("terminal-compact-actions-toggle").on_mouse_down(gpui_kit::MouseButton::Right,header_menu())
                .debug_selector({let sid=session_id.to_owned(); move||format!("terminal-compact-toggle-{sid}")})
                .h(px(TERMINAL_COMPACT_PILL_HEIGHT))
                .w(px(TERMINAL_COMPACT_PILL_HEIGHT))
                .rounded_full()
                .border_1()
                .border_color(colors.border)
                .bg(colors.topbar_bg)
                .text_color(colors.surface_fg)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_toggle(TerminalChromeAction::ToggleCompactActions, window, cx);
                })
                .child(
                    Icon::new(if compact_expanded {
                        IconName::X
                    } else {
                        IconName::ChevronsLeft
                    })
                    .size(px(13.0)),
                ),
        );

        if compact_expanded {
            let mut pill = div()
                .h(px(TERMINAL_COMPACT_PILL_HEIGHT))
                .px(px(6.0))
                .rounded_full()
                .border_1()
                .border_color(colors.border)
                .bg(colors.topbar_bg)
                .flex()
                .items_center()
                .gap(px(2.0));
            if show_close {
                let on_drag = on_action.clone();
                pill = pill.child(
                    div()
                        .w(px(20.)).h(px(24.)).flex_shrink_0()
                        .flex().items_center().justify_center()
                        .cursor_grab().text_color(colors.muted_fg)
                        .on_mouse_down(gpui_kit::MouseButton::Left, move |event, window, cx| {
                            cx.stop_propagation();
                            on_drag(TerminalChromeAction::BeginPaneDrag(event.position), window, cx);
                        })
                        .child(Icon::new(IconName::GripVertical).size(px(12.))),
                );
            }
            if let Some(scope) = broadcast_scope {
                pill = pill.child(pane_layout_button(session_id, PaneButton::Broadcast(scope != BroadcastScope::Off), messages, colors, sizing, on_action.clone()));
            }
            if show_close {
                pill = pill.child(pane_layout_button(session_id, PaneButton::Detach, messages, colors, sizing, on_action.clone()));
            }
            if let Some(magnified) = pane_magnified {
                pill = pill
                    .when(show_close, |row| row.child(pane_layout_button(session_id, PaneButton::Focus, messages, colors, sizing, on_action.clone())))
                    .child(pane_layout_button(session_id, PaneButton::Zoom(magnified), messages, colors, sizing, on_action.clone()));
            }
            let mut actions = customizable_actions();
            for &item in &toolbar.shown {
                if !toolbar_item_available_for_host(item, protocol, host_id) {
                    continue;
                }
                actions = actions.child(render_toolbar_button(
                    item,
                    status,
                    protocol,
                    search_open,
                    compose_open,
                    session_id,
                    messages,
                    session_logging,
                    colors,
                    sizing,
                    on_action.clone(),
                ));
            }
            pill = pill.child(actions.child(overflow_button())).children(toolbar_extras);
            if show_close {
                pill = pill.child(pane_layout_button(session_id, PaneButton::Close(pane_magnified == Some(true)), messages, colors, sizing, on_action.clone()));
            }
            wrapper = wrapper.child(pill);
        }

        return wrapper.into_any_element();
    }

    let mut bar = header_surface(div()
        .h(px(sizing.terminal_topbar_height()))
        .when(show_host_info_bar, |bar| bar.w_full().px(px(8.)))
        .when(!show_host_info_bar, |bar| bar.ml_auto().px(px(4.)))
        .flex_shrink_0()
        .bg(colors.topbar_bg)
        .flex()
        .items_center()
        .gap(px(4.0)));

    let mut left = div().on_mouse_down(gpui_kit::MouseButton::Right,header_menu())
        .debug_selector({
            let sid = session_id.to_owned();
            move || format!("terminal-host-controls-{sid}")
        })
        .flex()
        .items_center()
        .gap(px(4.0))
        .min_w(px(if show_host_info_bar && pane_width_px > 480. { 128. } else { 0. }))
        .overflow_hidden();

    let mut drag_handle = div()
        .debug_selector({
            let sid = session_id.to_owned();
            move || format!("terminal-pane-drag-handle-{sid}")
        })
        .flex()
        .items_center()
        .gap(px(4.0))
        .min_w_0();
    if show_close {
        let on_drag = on_action.clone();
        drag_handle = drag_handle
            .cursor_grab()
            .on_mouse_down(gpui_kit::MouseButton::Left, move |event, window, cx| {
                cx.stop_propagation();
                on_drag(TerminalChromeAction::BeginPaneDrag(event.position), window, cx);
            });
    }

    let (primary_title, alternate) =
        resolve_host_info_bar_labels(title, address, protocol, host_info_bar_title_mode);
    let tooltip = if alternate.is_some() {
        format!("{} · {}", title.trim(), address.trim())
    } else { primary_title.clone() };
    drag_handle = drag_handle.child(
        div()
            .id(SharedString::from(format!("terminal-title-{session_id}")))
            .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(tooltip.clone()).build(w, cx))
            .debug_selector({
                let sid = session_id.to_owned();
                move || format!("terminal-topbar-title-{sid}")
            })
            .text_size(px(sizing.effective_secondary_font_size()))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(colors.surface_fg)
            .truncate()
            .max_w(px(288.))
            .child(SharedString::from(primary_title)),
    );
    if show_host_info_bar {
        left = left.child(drag_handle);
    } else if show_close {
        let on_drag = on_action.clone();
        left = left.child(div().w(px(20.)).h(px(24.)).flex().items_center().justify_center()
            .cursor_grab().text_color(colors.muted_fg)
            .on_mouse_down(gpui_kit::MouseButton::Left, move |event, window, cx| {
                cx.stop_propagation();
                on_drag(TerminalChromeAction::BeginPaneDrag(event.position), window, cx);
            })
            .child(Icon::new(IconName::GripVertical).size(px(12.))));
    }

    // Compact left-cluster host controls matching `TerminalView.tsx:831-949`:
    // Copy (remote hosts only), Line Timestamps, System Manager (remote hosts only), Disconnect, Reconnect.
    if let Some(hostname) = copy_hostname {
        let on_copy = on_action.clone();
        left = left.child(render_mini_icon_button(
            IconName::Copy,
            Some(messages.format("terminal.statusbar.copyHostname.tooltip", &[("hostname", hostname)])),
            false,
            Some((session_id, messages.text("terminal.statusbar.copyHostname.label"), false)),
            colors,
            sizing,
            move |window, cx| on_copy(TerminalChromeAction::CopyAddress, window, cx),
        ));
    }
    {
        let on_ts = on_action.clone();
        left = left.child(render_mini_icon_button(
            IconName::Clock3,
            None,
            show_line_timestamps,
            Some((session_id, messages.text(if show_line_timestamps {
                "terminal.toolbar.timestampsDisable"
            } else {
                "terminal.toolbar.timestampsEnable"
            }), false)),
            colors,
            sizing,
            move |window, cx| on_ts(TerminalChromeAction::ToggleLineTimestamps, window, cx),
        ));
    }
    if system_sidebar {
        let on_sys = on_action.clone();
        left = left.child(render_mini_icon_button(
            IconName::Activity,
            None,
            false,
            Some((session_id, toolbar_item_label(TerminalToolbarItem::SystemManager), false)),
            colors,
            sizing,
            move |window, cx| {
                on_sys(
                    TerminalChromeAction::TriggerToolbar(TerminalToolbarItem::SystemManager),
                    window,
                    cx,
                )
            },
        ));
    }
    {
        let on_disc = on_action.clone();
        left = left.child(render_mini_icon_button(
            IconName::Unplug,
            None,
            false,
            Some((session_id, messages.text("terminal.statusbar.disconnect.label"),
                toolbar_is_item_disabled(TerminalToolbarItem::Disconnect, status, protocol))),
            colors,
            sizing,
            move |window, cx| on_disc(TerminalChromeAction::Disconnect, window, cx),
        ));
    }
    {
        let on_rc = on_action.clone();
        left = left.child(render_mini_icon_button(
            IconName::RefreshCw,
            None,
            false,
            Some((session_id, messages.text("terminal.statusbar.reconnect.label"),
                toolbar_is_item_disabled(TerminalToolbarItem::Reconnect, status, protocol))),
            colors,
            sizing,
            move |window, cx| on_rc(TerminalChromeAction::Reconnect, window, cx),
        ));
    }

    bar = bar.child(left);

    // Keep stats next to the session controls. Only the tools align to the far edge.
    if show_host_info_bar && should_show_inline_server_stats(pane_width_px, show_server_stats) {
        if let Some(st) = stats {
            bar = bar.child(render_server_stats_strip(
                session_id,
                st,
                active_stats_hover,
                messages,
                colors,
                on_action.clone(),
            ));
        }
    }

    // Right cluster: customizable Lucide toolbar + overflow + optional close
    // (`TerminalView.tsx:914-947` — NO floating "Reconnect" text pill in topbar).
    let mut right = div().ml_auto().flex().items_center().gap(px(2.0)).flex_shrink_0();

    if let Some(scope) = broadcast_scope {
        right = right.child(pane_layout_button(session_id, PaneButton::Broadcast(scope != BroadcastScope::Off), messages, colors, sizing, on_action.clone()));
    }
    if show_close {
        right = right.child(pane_layout_button(session_id, PaneButton::Detach, messages, colors, sizing, on_action.clone()));
    }
    if let Some(magnified) = pane_magnified {
        right = right
            .when(show_close, |row| row.child(pane_layout_button(session_id, PaneButton::Focus, messages, colors, sizing, on_action.clone())))
            .child(pane_layout_button(session_id, PaneButton::Zoom(magnified), messages, colors, sizing, on_action.clone()));
    }
    let mut actions = customizable_actions();
    for &item in &toolbar.shown {
        if !toolbar_item_available_for_host(item, protocol, host_id) {
            continue;
        }
        actions = actions.child(render_toolbar_button(
            item,
            status,
            protocol,
            search_open,
            compose_open,
            session_id,
            messages,
            session_logging,
            colors,
            sizing,
            on_action.clone(),
        ));
    }

    actions = actions.child(overflow_button());
    right = right.child(actions).children(toolbar_extras);
    if show_close {
        right = right.child(pane_layout_button(session_id, PaneButton::Close(pane_magnified == Some(true)), messages, colors, sizing, on_action));
    }

    bar.child(right).into_any_element()
}

pub(super) enum PaneButton {
    Broadcast(bool),
    Detach,
    Focus,
    Zoom(bool),
    Close(bool),
}

pub(super) fn pane_layout_button(
    session_id: &str,
    button: PaneButton,
    messages: netcatty_ui::i18n::Messages,
    colors: &TerminalChromeColors,
    sizing: netcatty_ui::chrome_sizing::UiChromeSizing,
    on_action: impl Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
) -> AnyElement {
    let (name, icon, label, action) = match button {
        PaneButton::Broadcast(active) => (
            "broadcast",
            IconName::Radio,
            if active { "terminal.toolbar.broadcastDisable" } else { "terminal.toolbar.broadcastEnable" },
            TerminalChromeAction::CycleBroadcast,
        ),
        PaneButton::Detach => (
            "detach",
            IconName::ExternalLink,
            "terminal.toolbar.detach",
            TerminalChromeAction::DetachPane,
        ),
        PaneButton::Focus => (
            "focus",
            IconName::PanelLeft,
            "terminal.toolbar.focusMode",
            TerminalChromeAction::TogglePaneFocusMode,
        ),
        PaneButton::Close(true) => (
            "close",
            IconName::X,
            "terminal.paneMagnification.restore",
            TerminalChromeAction::SetPaneMagnified(false),
        ),
        PaneButton::Close(false) => (
            "close",
            IconName::X,
            "terminal.toolbar.closeSession",
            TerminalChromeAction::ClosePane,
        ),
        PaneButton::Zoom(true) => (
            "zoom",
            IconName::Minimize2,
            "terminal.paneMagnification.restore",
            TerminalChromeAction::SetPaneMagnified(false),
        ),
        PaneButton::Zoom(false) => (
            "zoom",
            IconName::Maximize2,
            "terminal.paneMagnification.magnify",
            TerminalChromeAction::SetPaneMagnified(true),
        ),
    };
    let id = format!("terminal-pane-{name}-{session_id}");
    let label = messages.text(label);
    let key_action = action.clone();
    let on_key = on_action.clone();
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .role(gpui_kit::Role::Button)
        .aria_label(label)
        .tab_stop(true)
        .size(px(sizing.terminal_topbar_button_size()))
        .flex_shrink_0()
        .rounded(px(5.))
        .flex()
        .items_center()
        .justify_center()
        .text_color(if matches!(button, PaneButton::Broadcast(true)) { colors.status_connected } else { colors.surface_fg })
        .cursor_pointer()
        .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(label).build(w, cx))
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
            cx.stop_propagation()
        })
        .on_key_down(move |ev, w, cx| {
            if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                on_key(key_action.clone(), w, cx);
            }
        })
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            on_action(action.clone(), w, cx);
        })
        .child(Icon::new(icon).size(px(if matches!(button, PaneButton::Close(_)) {
            (sizing.effective_secondary_icon_size() - 1.0).max(10.0)
        } else {
            sizing.effective_secondary_icon_size()
        })))
        .test_support()
        .into_any_element()
}

pub(super) fn render_mini_icon_button<F: Fn(&mut Window, &mut App) + 'static>(
    icon: IconName,
    tooltip: Option<String>,
    active: bool,
    control: Option<(&str, &'static str, bool)>,
    colors: &TerminalChromeColors,
    sizing: netcatty_ui::chrome_sizing::UiChromeSizing,
    on_click: F,
) -> AnyElement {
    let disabled = control.is_some_and(|(_, _, disabled)| disabled);
    let hover_bg = colors.toolbar_btn_hover;
    let surface_fg = colors.surface_fg;
    let mini_btn = sizing.terminal_topbar_mini_button_size();
    let mut btn = div().debug_selector(move || format!("terminal-info-{icon:?}"))
        .ml(px(2.))
        .h(px(mini_btn))
        .w(px(mini_btn))
        .flex_shrink_0()
        .rounded(px(4.0))
        .flex()
        .items_center()
        .justify_center()
        .text_color(if active {
            colors.surface_fg
        } else {
            colors.muted_fg
        })
        .when(disabled, |b| b.opacity(0.3))
        .when(!disabled, |b| {
            b.cursor_pointer()
                .hover(move |s| s.bg(hover_bg).text_color(surface_fg))
                .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_click(window, cx);
                })
        });
    if active {
        btn = btn.bg(colors.toolbar_btn_active);
    }
    let btn = btn.child(Icon::new(icon).size(px(sizing.terminal_topbar_mini_icon_size())));
    if let Some((session_id, label, _)) = control {
        btn.id(SharedString::from(format!("terminal-info-{icon:?}-{session_id}")))
            .role(gpui_kit::Role::Button)
            .aria_label(label)
            .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(tooltip.clone().unwrap_or_else(||label.to_owned())).build(w, cx))
            .a11y_disabled(disabled)
            .into_any_element()
    } else {
        btn.into_any_element()
    }
}

/// Map a `TerminalToolbarItem` to its official Lucide `IconName` matching `TerminalToolbar.tsx`.
pub fn toolbar_item_icon(item: TerminalToolbarItem) -> IconName {
    match item {
        TerminalToolbarItem::Highlight => IconName::Highlighter,
        TerminalToolbarItem::Sftp => IconName::FolderInput,
        TerminalToolbarItem::Browser => IconName::Earth,
        TerminalToolbarItem::YmodemSend => IconName::Upload,
        TerminalToolbarItem::YmodemReceive => IconName::Download,
        TerminalToolbarItem::Compose => IconName::TextCursorInput,
        TerminalToolbarItem::Search => IconName::Search,
        TerminalToolbarItem::SessionLog => IconName::FileText,
        TerminalToolbarItem::Scripts => IconName::Zap,
        TerminalToolbarItem::History => IconName::RotateCcwClock,
        TerminalToolbarItem::OpenSessionLog => IconName::FileText,
        TerminalToolbarItem::ConfigureOsc7 => IconName::FolderSync,
        TerminalToolbarItem::Recording => IconName::Circle,
        TerminalToolbarItem::Theme => IconName::Palette,
        TerminalToolbarItem::Encoding => IconName::Languages,
        TerminalToolbarItem::SystemManager => IconName::Activity,
        TerminalToolbarItem::SidePanel => IconName::PanelRight,
        TerminalToolbarItem::SplitHorizontal => IconName::SquareSplitHorizontal,
        TerminalToolbarItem::SplitVertical => IconName::SquareSplitVertical,
        TerminalToolbarItem::Reconnect => IconName::RefreshCw,
        TerminalToolbarItem::Disconnect => IconName::Unplug,
        TerminalToolbarItem::ClosePane => IconName::X,
    }
}

/// Human-readable label for a `TerminalToolbarItem` (used in right-click Customize Toolbar menu).
pub fn toolbar_item_label(item: TerminalToolbarItem) -> &'static str {
    match item {
        TerminalToolbarItem::Highlight => "Keyword Highlight",
        TerminalToolbarItem::Sftp => "Open SFTP",
        TerminalToolbarItem::Browser => "Open Browser",
        TerminalToolbarItem::YmodemSend => "Send YMODEM",
        TerminalToolbarItem::YmodemReceive => "Receive YMODEM",
        TerminalToolbarItem::Compose => "Compose Bar",
        TerminalToolbarItem::Search => "Search Terminal",
        TerminalToolbarItem::SessionLog => "Session Log",
        TerminalToolbarItem::Scripts => "Scripts & Snippets",
        TerminalToolbarItem::History => "Command History",
        TerminalToolbarItem::OpenSessionLog => "Open Session Log",
        TerminalToolbarItem::ConfigureOsc7 => "Configure OSC 7 CWD",
        TerminalToolbarItem::Recording => "Start Recording Script",
        TerminalToolbarItem::Theme => "Terminal Settings",
        TerminalToolbarItem::Encoding => "Text Encoding",
        TerminalToolbarItem::SystemManager => "System Manager",
        TerminalToolbarItem::SidePanel => "Side Panel",
        TerminalToolbarItem::SplitHorizontal => "Split Right",
        TerminalToolbarItem::SplitVertical => "Split Down",
        TerminalToolbarItem::Reconnect => "Reconnect",
        TerminalToolbarItem::Disconnect => "Disconnect",
        TerminalToolbarItem::ClosePane => "Close Pane",
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_toolbar_button<F>(
    item: TerminalToolbarItem,
    status: SessionStatus,
    protocol: &str,
    search_open: bool,
    compose_open: bool,
    session_id: &str,
    messages: netcatty_ui::i18n::Messages,
    session_logging: bool,
    colors: &TerminalChromeColors,
    sizing: netcatty_ui::chrome_sizing::UiChromeSizing,
    on_action: F,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    let log_actions = (item == TerminalToolbarItem::OpenSessionLog).then(|| on_action.clone());
    let icon = toolbar_item_icon(item);
    let disabled = toolbar_is_item_disabled(item, status, protocol)
        || (item == TerminalToolbarItem::SessionLog && status != SessionStatus::Connected && !session_logging);
    let active = match item {
        TerminalToolbarItem::Compose => compose_open,
        TerminalToolbarItem::Search => search_open,
        TerminalToolbarItem::SessionLog => session_logging,
        _ => false,
    };
    let btn_size = sizing.terminal_topbar_button_size();
    let mut btn = div()
        .debug_selector(move||format!("terminal-toolbar-{item:?}"))
        .h(px(btn_size))
        .w(px(btn_size))
        .flex_shrink_0()
        .rounded(px(5.0))
        .flex()
        .items_center()
        .justify_center()
        .text_color(colors.surface_fg)
        .when(disabled, |d| d.opacity(0.5));
    if !disabled {
        btn = btn
            .cursor_pointer()
            .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                let act = match item {
                    TerminalToolbarItem::OpenSessionLog => TerminalChromeAction::SessionLog(SessionLogAction::Open),
                    TerminalToolbarItem::Encoding => TerminalChromeAction::ToggleOverflowSubmenu(OverflowSubmenuKind::Encoding),
                    TerminalToolbarItem::Recording => TerminalChromeAction::StartRecording,
                    TerminalToolbarItem::ConfigureOsc7 => TerminalChromeAction::ConfigureOsc7,
                    TerminalToolbarItem::Highlight => TerminalChromeAction::ToggleHighlightPopover,
                    TerminalToolbarItem::Search => TerminalChromeAction::ToggleSearch,
                    TerminalToolbarItem::Compose => TerminalChromeAction::ToggleCompose,
                    TerminalToolbarItem::SessionLog => TerminalChromeAction::SessionLog(SessionLogAction::Toggle),
                    TerminalToolbarItem::Reconnect => TerminalChromeAction::Reconnect,
                    TerminalToolbarItem::Disconnect => TerminalChromeAction::Disconnect,
                    TerminalToolbarItem::ClosePane => TerminalChromeAction::ClosePane,
                    other => TerminalChromeAction::TriggerToolbar(other),
                };
                on_action(act, window, cx);
            });
    }
    if active && !disabled {
        btn = btn.bg(colors.toolbar_btn_active);
    }
    let glyph = if log_actions.is_some() {
        Icon::empty().path("icons/log-file-search.svg")
    } else {
        Icon::new(icon)
    };
    let btn = btn.child(glyph.size(px(sizing.effective_secondary_icon_size())));
    let label = match item {
        TerminalToolbarItem::History => "terminal.toolbar.history",
        TerminalToolbarItem::Encoding => "terminal.toolbar.encoding",
        TerminalToolbarItem::Theme => "terminal.toolbar.terminalSettings",
        TerminalToolbarItem::Recording => "scripts.recording.start",
        TerminalToolbarItem::ConfigureOsc7 if disabled => "terminal.toolbar.availableAfterConnect",
        TerminalToolbarItem::ConfigureOsc7 => "terminal.toolbar.configureOsc7",
        TerminalToolbarItem::OpenSessionLog => "terminal.toolbar.openSessionLog",
        TerminalToolbarItem::Scripts => "terminal.toolbar.scripts",
        TerminalToolbarItem::Highlight => "terminal.toolbar.hostHighlight.title",
        TerminalToolbarItem::Sftp if disabled => "terminal.toolbar.availableAfterConnect",
        TerminalToolbarItem::Sftp => "terminal.toolbar.openSftp",
        TerminalToolbarItem::Browser => "terminal.browser.open",
        TerminalToolbarItem::Compose => "terminal.toolbar.composeBar",
        TerminalToolbarItem::Search => "terminal.toolbar.searchTerminal",
        TerminalToolbarItem::SessionLog if session_logging => "terminal.toolbar.stopSessionLog",
        TerminalToolbarItem::SessionLog => "terminal.toolbar.startSessionLog",
        TerminalToolbarItem::Reconnect => "terminal.statusbar.reconnect.label",
        TerminalToolbarItem::Disconnect => "terminal.statusbar.disconnect.label",
        TerminalToolbarItem::YmodemSend => "terminal.toolbar.sendYmodem",
        TerminalToolbarItem::YmodemReceive => "terminal.toolbar.receiveYmodem",
        _ => return btn.into_any_element(),
    };
    let toggle = matches!(item, TerminalToolbarItem::Compose | TerminalToolbarItem::Search | TerminalToolbarItem::SessionLog);
    let id = SharedString::from(format!("terminal-toolbar-{item:?}-{session_id}"));
    let primary = btn.id(id)
        .role(gpui_kit::Role::Button)
        .aria_label(messages.text(label))
        .when(toggle, |b| b.aria_toggled(active.into()))
        .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(messages.text(label)).build(w, cx))
        .test_support()
        .a11y_disabled(disabled);
    let Some(toggle_menu) = log_actions else {
        return primary.into_any_element();
    };
    let actions = div()
        .id(SharedString::from(format!("terminal-toolbar-log-actions-{session_id}")))
        .debug_selector(|| "terminal-toolbar-log-actions".into())
        .role(gpui_kit::Role::Button)
        .aria_label(messages.text("terminal.toolbar.sessionLogActions"))
        .w(px(16.)).h(px(24.)).rounded(px(5.))
        .flex().items_center().justify_center().cursor_pointer()
        .text_color(colors.surface_fg)
        .child(Icon::new(IconName::ChevronDown).size(px(10.)))
        .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            toggle_menu(TerminalChromeAction::ToggleOverflowSubmenu(
                OverflowSubmenuKind::OpenSessionLog,
            ), window, cx);
        });
    div().flex().flex_shrink_0().items_center().gap(px(2.))
        .child(primary).child(actions).into_any_element()
}
