use super::*;
use crate::chrome::sftp::state::BookmarkMenu;

/// Floating pane-scoped popovers: Host Picker, Bookmarks, Encoding, Column Menu, Tab Menu, and Row Context Menu.
pub(super) fn render_pane_popover<V: 'static>(
    tokens: &NetcattyTokens,
    state: &SftpWorkspaceState,
    pane: &SftpPaneState,
    popover: &SftpPopover,
    narrow: bool,
    available_hosts: &[HostEntry],
    connected_hosts: &[SftpConnectedHostEntry],
    editor_label: &'static str,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let ui_tokens = to_ui_tokens(tokens);
    let side = pane.side;
    let p = side.id_prefix();
    let on_dismiss = on_action.clone();

    let on_esc = on_action.clone();
    let on_input_esc = on_action.clone();
    let nested_bookmarks = matches!(popover, SftpPopover::Bookmarks(_))
        && pane.active_tab().is_some_and(|tab| controls::controls(state, pane, tab, narrow)
            .overflow.iter().any(|item| item.key == "bookmark"));
    let escape = if matches!(popover, SftpPopover::Bookmarks(_))
        && matches!(state.bookmark_menu, BookmarkMenu::Rename { .. })
    {
        SftpAction::BookmarkMenu(BookmarkMenu::Manage)
    } else if nested_bookmarks {
        SftpAction::TogglePopover(SftpPopover::More(side))
    } else {
        SftpAction::ClosePopover
    };
    let input_escape = escape.clone();
    let renaming = matches!(escape, SftpAction::BookmarkMenu(BookmarkMenu::Manage));
    let composing = move |window: &Window, cx: &App| {
        renaming && crate::ui_bridge::UiInputRegistry::input(
            window.window_handle().window_id(), &format!("sftp.bookmark.{p}"), cx,
        ).is_some_and(|input| input.read(cx).is_composing())
    };
    super::super::register_input_dismiss_binding(cx);
    let (top_px, right_px, body): (f32, f32, AnyElement) = match popover {
        SftpPopover::HostPicker(_, entry) => {
            return render_host_picker(
                tokens,
                state,
                pane,
                *entry,
                available_hosts,
                connected_hosts,
                on_action,
                cx,
            );
        }
        SftpPopover::Bookmarks(_) if !nested_bookmarks => (
            SFTP_TAB_BAR_HEIGHT + SFTP_TOOLBAR_HEIGHT + 1.0,
            8.0,
            bookmarks::render_bookmarks_menu(tokens, state, pane, on_action, cx).into_any_element(),
        ),
        SftpPopover::Bookmarks(_) | SftpPopover::More(_) | SftpPopover::Encoding(_) | SftpPopover::TextEncoding(_) => {
            let Some(tab) = pane.active_tab() else {
                return div().into_any_element();
            };
            let mut body = div().flex().flex_col();
            let menu_row = |id: &str, icon: AnyElement, key: &'static str, action: SftpAction| {
                let label = netcatty_ui::i18n::Messages::current(cx).text(key);
                let dispatch = on_action.clone();
                let active = matches!(action, SftpAction::ToggleHiddenFiles(_)) && tab.show_hidden;
                let submenu = matches!(action, SftpAction::TogglePopover(_));
                let disabled = matches!(action, SftpAction::CopyCurrentPath(_)) && tab.toolbar_display_path().is_empty();
                let selector = format!("sftp-{id}-{p}");
                div().id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector.clone())
                    .role(Role::Button).aria_label(label)
                    .flex().items_center().gap(px(8.)).px(px(8.)).h(px(28.)).min_w(px(144.))
                    .rounded(px(4.)).text_size(px(13.))
                    .text_color(if active { tokens.primary } else { tokens.foreground })
                    .when(disabled, |row| row.opacity(0.5))
                    .when(!disabled, |row| row.cursor_pointer().hover(|s| s.bg(tokens.secondary)))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        cx.stop_propagation();
                        if disabled { return; }
                        if !submenu { dispatch(v, SftpAction::ClosePopover, w, cx); }
                        dispatch(v, action.clone(), w, cx);
                    }))
                    .child(icon).child(label)
            };
            let controls = controls::controls(state, pane, tab, narrow);
            let inline_encoding = controls.inline.iter().any(|item|item.key=="encoding");
            for item in controls.overflow {
                if item.key == "bookmark" && !pane.bookmarks.is_empty() {
                    let target = if nested_bookmarks { SftpPopover::More(side) } else { SftpPopover::Bookmarks(side) };
                    let row = menu_row(item.id, action_icon(&item, tab), item.label, SftpAction::TogglePopover(target))
                        .tab_index(0)
                        .when(item.active, |row| row.text_color(rgb(0xeab308)))
                        .child(div().flex_1())
                        .child(Icon::new(IconName::ChevronRight).size(px(12.)));
                    body = body.child(div().relative().child(row).when(nested_bookmarks, |menu| {
                        let popup = NcPopover::new(SharedString::from(format!("sftp-nested-bookmarks-{p}")), &ui_tokens)
                            .non_deferred().p(0.).width(320.)
                            .child(bookmarks::render_bookmarks_menu(tokens, state, pane, on_action.clone(), cx));
                        menu.child(div().absolute().top_0().right(relative(1.)).mr(px(10.)).w_0()
                            .child(anchored().anchor(Anchor::TopRight).snap_to_window_with_margin(px(4.)).child(popup)))
                    }));
                    continue;
                }
                if item.key!="encoding" {
                    let disabled = item.key == "copyPath" && tab.toolbar_display_path().is_empty();
                    let row = menu_row(item.id, action_icon(&item, tab), item.label, item.action)
                        .when(item.key == "listDensity" && item.active, |row| row.text_color(tokens.primary));
                    body = body.child(path_button(row, disabled, tokens));
                    continue;
                }
                for (id, key, target) in [
                    ("encoding", "sftp.encoding.label", SftpPopover::Encoding(side)),
                    ("text-encoding", "sftp.encoding.text", SftpPopover::TextEncoding(side)),
                ] {
                    let nested = *popover == target;
                    let next = if nested { SftpPopover::More(side) } else { target };
                    let row = menu_row(id, Icon::new(IconName::Languages).size(px(14.)).into_any_element(), key, SftpAction::TogglePopover(next)).tab_index(0);
                    body = body.child(div().relative().child(row).when(nested, |menu| {
                        let anchor = div().absolute().top(px(0.));
                        let anchor = if narrow && side == SftpPaneSide::Left {
                            anchor.left(relative(1.)).ml(px(10.))
                        } else {
                            anchor.right(relative(1.)).mr(px(10.))
                        };
                        let text = matches!(popover, SftpPopover::TextEncoding(_));
                        menu.child(anchor.child(
                            NcPopover::new(SharedString::from(format!("sftp-encoding-card-{p}")), &ui_tokens)
                                .non_deferred().p(4.).child(render_encoding_menu(tokens, pane, text, on_action.clone(), cx)),
                        ))
                    }));
                }
            }
            if inline_encoding && matches!(popover,SftpPopover::Encoding(_) | SftpPopover::TextEncoding(_)) {
                body = div().flex().flex_col()
                    .child(render_encoding_menu(tokens,pane,matches!(popover,SftpPopover::TextEncoding(_)),on_action.clone(),cx))
                    .child(menu_row("encoding-switch",Icon::new(IconName::Languages).size(px(14.)).into_any_element(),
                        if matches!(popover,SftpPopover::Encoding(_)) {"sftp.encoding.text"} else {"sftp.encoding.label"},
                        SftpAction::TogglePopover(if matches!(popover,SftpPopover::Encoding(_)){SftpPopover::TextEncoding(side)}else{SftpPopover::Encoding(side)})));
            }
            (SFTP_TAB_BAR_HEIGHT + SFTP_TOOLBAR_HEIGHT + 2.0, 8.0, body.into_any_element())
        }
        SftpPopover::ColumnMenu(_) => {
            return render_column_menu(tokens, state, pane, on_action, cx).into_any_element();
        }
        SftpPopover::TabMenu { tab_id, extended, .. } => {
            return render_tab_menu(tokens, state, pane, tab_id, *extended, available_hosts, on_action, cx).into_any_element();
        }
        SftpPopover::ContextMenu { entry_name, entry_path, .. } => {
            return render_row_context_menu(tokens, state, pane, entry_name, entry_path.as_deref(), editor_label, on_action, cx).into_any_element();
        }
    };

    div()
        .id(SharedString::from(format!("sftp-popover-backdrop-{p}")))
        .absolute()
        .inset_0()
        .key_context("SftpDismissible")
        // Input::escape unmarks before bubbling. Check composition in
        // capture as well, while the native marked range is still present.
        .capture_action(move |_: &gpui_kit::component::input::Enter, window, cx| {
            if composing(window, cx) {
                cx.stop_propagation();
            }
        })
        .capture_action(move |_: &gpui_kit::component::input::Escape, window, cx| {
            if composing(window, cx) {
                cx.stop_propagation();
            }
        })
        .on_action(cx.listener(move |view, _: &super::super::DismissSftpInputOverlay, window, cx| {
            cx.stop_propagation();
            if !composing(window, cx) {
                on_input_esc(view, input_escape.clone(), window, cx);
            }
        }))
        .on_key_down(cx.listener(move |view, ev: &KeyDownEvent, window, cx| {
            if ev.keystroke.key == "escape" {
                cx.stop_propagation();
                if !composing(window, cx) {
                    on_esc(view, escape.clone(), window, cx);
                }
            }
        }))
        .on_click(cx.listener(move |view, _, window, cx| {
            cx.stop_propagation();
            on_dismiss(view, SftpAction::ClosePopover, window, cx);
        }))
        .child(
            div()
                .id(SharedString::from(format!("sftp-popover-anchor-{p}")))
                .absolute().top(px(top_px))
                    .map(|el| if matches!(popover,SftpPopover::Bookmarks(_)) && !nested_bookmarks {el.left(px(8.))} else {el.right(px(right_px))})
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(
                    NcPopover::new(SharedString::from(format!("sftp-popover-card-{p}")), &ui_tokens)
                        .p(if nested_bookmarks || matches!(popover, SftpPopover::More(_) | SftpPopover::Encoding(_) | SftpPopover::TextEncoding(_)) { 4.0 } else { 0.0 })
                        .child(body),
                ),
        )
        .into_any_element()
}

pub(super) fn render_column_menu<V: 'static>(
    tokens: &NetcattyTokens,
    state: &SftpWorkspaceState,
    pane: &SftpPaneState,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let side = pane.side;
    let p = side.id_prefix();
    let vis = state.column_visibility;
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let mut keyboard = FileMenuRows::new(state);
    let close = on_action.clone();
    let dismiss = cx.listener(move |v, _: &(), w, cx| close(v, SftpAction::ClosePopover, w, cx));
    let outside = on_action.clone();
    let mut panel = div()
        .id(SharedString::from(format!("sftp-col-menu-{p}")))
        .role(Role::Menu)
        .min_w(px(128.))
        .p(px(4.)).rounded(px(RADIUS_MD))
        .border_1().border_color(tokens.border)
        .bg(tokens.popover).text_color(tokens.popover_foreground)
        .shadow(to_ui_tokens(tokens).shadow_md())
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down_out(cx.listener(move |v, _, w, cx| outside(v, SftpAction::ClosePopover, w, cx)))
        .flex().flex_col();
    let hover = tokens.foreground.alpha(0.08);
    for (column, key, checked) in [
        (Some(SftpColumnKey::Name), "sftp.columns.name", true),
        (Some(SftpColumnKey::Modified), "sftp.columns.modified", vis.modified),
        (Some(SftpColumnKey::Size), "sftp.columns.size", vis.size),
        (Some(SftpColumnKey::Type), "sftp.columns.kind", vis.file_type),
        (Some(SftpColumnKey::Owner), "sftp.columns.owner", vis.owner),
        (None, "sftp.sort.directoriesFirst", state.directories_first),
    ] {
        let label = messages.text(key);
        let id = match column {
            Some(field) => format!("sftp-col-vis-{p}-{field:?}"),
            None => {
                panel = panel.child(keyboard.decoration(div().h(px(1.)).my(px(4.)).bg(tokens.border)));
                format!("sftp-col-dirs-first-{p}")
            }
        };
        let row = div().id(SharedString::from(id.clone())).debug_selector(move || id.clone())
            .role(Role::MenuItem).aria_label(label)
            .w_full().px(px(8.)).h(px(32.)).flex_shrink_0().rounded(px(4.))
            .flex().items_center().gap(px(8.)).text_size(px(14.))
            .child(div().w(px(16.)).when(checked, |el| el.child(Icon::new(IconName::Check).size(px(16.)))))
            .child(label);
        if column == Some(SftpColumnKey::Name) {
            panel = panel.child(keyboard.decoration(row.opacity(0.5).cursor_default()));
            continue;
        }
        let action = column.map_or(SftpAction::ToggleDirectoriesFirst(side), SftpAction::ToggleColumnVisibility);
        let dispatch = on_action.clone();
        panel = panel.child(bind_file_menu_item(
            &mut keyboard, row.cursor_pointer().hover(move |s| s.bg(hover)), label, hover, action,
            move |v, action, w, cx| {
                dispatch(v, SftpAction::ClosePopover, w, cx);
                dispatch(v, action, w, cx);
            }, cx,
        ));
    }
    FileMenuPopup {
        position: state.file_menu_position,
        panel: keyboard.panel(panel, move |w, cx| dismiss(&(), w, cx)),
    }
}

fn render_tab_menu<V: 'static>(
    tokens: &NetcattyTokens,
    state: &SftpWorkspaceState,
    pane: &SftpPaneState,
    tab_id: &str,
    extended: bool,
    hosts: &[HostEntry],
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let side = pane.side;
    let p = side.id_prefix();
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let tab = pane.tabs.iter().find(|t| t.id == tab_id);
    let connected = tab.is_some_and(|t| t.can_duplicate() && (t.is_local ||
        hosts.iter().any(|host| Some(&host.id) == t.host_id.as_ref())));
    let mut keyboard = FileMenuRows::new(state);
    let close = on_action.clone();
    let dismiss = cx.listener(move |v, _: &(), w, cx| close(v, SftpAction::ClosePopover, w, cx));
    let outside = on_action.clone();
    let mut panel = div()
        .id(SharedString::from(format!("sftp-tab-menu-{p}")))
        .role(Role::Menu)
        .debug_selector(move || format!("sftp-tab-menu-{p}"))
        .min_w(px(128.))
        .p(px(4.)).rounded(px(RADIUS_MD))
        .border_1().border_color(tokens.border)
        .bg(tokens.popover).text_color(tokens.popover_foreground)
        .shadow(to_ui_tokens(tokens).shadow_md())
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down_out(cx.listener(move |v, _, w, cx| outside(v, SftpAction::ClosePopover, w, cx)))
        .flex().flex_col();
    for (suffix, key, current_path) in [
        ("default", "sftp.tabs.copyDefaultPath", false),
        ("current", "sftp.tabs.copyCurrentPath", true),
    ] {
        let label = messages.text(key);
        let id = format!("sftp-tab-menu-{suffix}-{p}");
        panel = if connected {
            panel.child(ctx_menu_item(&mut keyboard, id, IconName::Copy, label, false, tokens,
                SftpAction::DuplicateTab { side, tab_id: tab_id.into(), current_path },
                on_action.clone(), cx))
        } else {
            panel.child(keyboard.decoration(div().id(SharedString::from(id.clone()))
                .debug_selector(move || id.clone())
                .role(Role::MenuItem).aria_label(label)
                .h(px(32.)).px(px(8.)).flex().gap(px(8.)).items_center()
                .text_size(px(14.)).opacity(0.5)
                .child(Icon::new(IconName::Copy).size(px(14.))).child(label)
                .map(tab_accessibility::TabControl::DisabledItem)))
        };
    }
    // Electron shows only the two duplicate commands. Keep the extra native
    // connection actions available via Shift + secondary click / ContextMenu.
    if extended {
        let on_switch = on_action.clone();
        panel = panel.child(keyboard.decoration(div().h(px(1.)).my(px(4.)).bg(tokens.border)))
            .child(ctx_menu_item(&mut keyboard, format!("sftp-tab-menu-switch-{p}"),
                IconName::ArrowLeftRight, messages.text("sftp.pane.selectHost"), false, tokens,
                SftpAction::SelectTab { side, tab_id: tab_id.into() }, move |view, action, window, cx| {
                    on_switch(view, action, window, cx);
                    on_switch(view, SftpAction::TogglePopover(SftpPopover::HostPicker(side, HostPickerEntry::SwitchTab)), window, cx);
                }, cx));
        if tab.is_some_and(|t| !t.is_disconnected_placeholder()) {
            panel = panel.child(ctx_menu_item(&mut keyboard, format!("sftp-tab-menu-disconnect-{p}"),
                IconName::Unplug, messages.text("remoteDesktop.toolbar.disconnect"), false, tokens,
                SftpAction::DisconnectTab { side, tab_id: tab_id.into() }, on_action.clone(), cx));
        }
        panel = panel.child(ctx_menu_item(&mut keyboard, format!("sftp-tab-menu-close-{p}"),
            IconName::X, messages.text("common.close"), true, tokens,
            SftpAction::CloseTab { side, tab_id: tab_id.into() }, on_action, cx));
    }
    FileMenuPopup {
        position: state.file_menu_position,
        panel: keyboard.panel(panel, move |w, cx| dismiss(&(), w, cx)),
    }
}
