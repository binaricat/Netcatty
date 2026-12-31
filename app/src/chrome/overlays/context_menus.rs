use super::*;

/// Official TopTabs right-click context menu covering:
/// - `SessionTabContextMenuContent` (`SessionTabContextMenuContent.tsx:33-115`)
/// - `WorkspaceTopTab` context menu (`TopTabItems.tsx:1212-1244`)
/// - `EditorTopTab` context menu (Pop Out / Focus Window + Close)
pub fn render_top_tab_context_menu<V: 'static>(
    tokens: &NetcattyTokens,
    menu: &TopTabContextMenuState,
    status: SessionStatus,
    workspace: Option<Entity<netcatty_terminal::SplitWorkspaceView>>,
    session_host: Option<&netcatty_domain::models::Host>,
    window: &Window,
    on_action: impl Fn(&mut V, OverlayAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let fg = tokens.foreground;
    let destructive = tokens.destructive;
    let hover_bg = tokens.secondary;
    let border_col = tokens.border;
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let idx = menu.tab_index;
    let tab_id = menu.tab_id.clone();

    let show_shortcut = match menu.kind {
        TopTabContextKind::Plugin => false,
        TopTabContextKind::FocusRow { ref session_id } => workspace.as_ref().is_some_and(|view| {
            let ws = view.read(cx);
            ws.root.pane_count() > 1 && ws.focused_session_id == *session_id
        }),
        TopTabContextKind::Editor { detached, is_active, .. } => is_active && !detached,
        TopTabContextKind::Session { is_active, .. } | TopTabContextKind::Workspace { is_active, .. } => is_active,
    };
    let mut rows: Vec<AnyElement> = Vec::new();
    let mut keyboard = menu.focus.rows();
    let mut make_item = |id: String,
                     label: String,
                     color: Hsla,
                     enabled: bool,
                     action: OverlayAction,
                     cx: &mut Context<V>|
     -> AnyElement {
        let cb = on_action.clone();
        let shortcut = cx.try_global::<netcatty_terminal::input::font_zoom::Bindings>()
            .filter(|_| show_shortcut).and_then(|s| match &action {
            OverlayAction::TabClose(_) => s.menu_shortcut("close-tab"),
            OverlayAction::FocusRow { command: FocusRowCommand::Close, .. } => s.menu_shortcut("close-session"),
            OverlayAction::TabAddSessionToWorkspace(_) => s.menu_shortcut("add-session-to-workspace"),
            _ => None,
        });
        tab_context_row_owned(
            &mut keyboard,
            id,
            label,
            shortcut,
            tokens.muted_foreground,
            color,
            hover_bg,
            enabled,
            move |v, w, cx| cb(v, action.clone(), w, cx),
            cx,
        )
        .into_any_element()
    };

    match &menu.kind {
        TopTabContextKind::FocusRow { session_id, .. } => {
            use FocusRowCommand::*;
            for (key, command) in [
                ("tabs.copyTab", Copy),
                ("tabs.copyTabToNewWindow", CopyToWindow),
                ("tabs.duplicateSession", Duplicate),
                ("terminal.menu.detach", Detach),
                ("common.rename", Rename),
                ("terminal.menu.reconnect", Reconnect),
                ("common.close", Close),
            ] {
                let action = OverlayAction::FocusRow {
                    workspace_id: tab_id.clone(), session_id: session_id.clone(), command,
                };
                rows.push(make_item(
                    format!("focus-row-{key}"), messages.text(key).into(),
                    if command == Close { destructive } else { fg },
                    command != Reconnect || !is_session_reconnect_disabled(status, false),
                    action, cx,
                ));
            }
        }
        TopTabContextKind::Editor { detached, is_active, busy } => {
            let win_label = messages
                .text(if *detached {
                    "sftp.editor.focusWindow"
                } else {
                    "sftp.editor.popOut"
                })
                .to_owned();
            rows.push(make_item(
                "tab-ctx-editor-window".into(),
                win_label,
                fg,
                true,
                OverlayAction::EditorWindow(tab_id.clone()),
                cx,
            ));
            // Reload acts on the focused document only, never a background tab.
            if *is_active && !*detached {
                rows.push(make_item(
                    "tab-ctx-editor-reload".into(),
                    messages.text("terminal.browser.reload").to_owned(),
                    fg,
                    !*busy,
                    OverlayAction::ReloadEditor(tab_id.clone()),
                    cx,
                ));
            }
            rows.push(make_item(
                "tab-ctx-close".into(),
                messages.text("sftp.editor.close").to_owned(),
                destructive,
                true,
                OverlayAction::TabClose(tab_id.clone()),
                cx,
            ));
        }
        TopTabContextKind::Session { can_add_session, .. } => {
            rows.push(make_item(
                "tab-ctx-copy".into(),
                messages.text("tabs.copyTab").to_owned(),
                fg,
                true,
                OverlayAction::TabCopy(tab_id.clone()),
                cx,
            ));
            rows.push(make_item(
                "tab-ctx-copy-new-window".into(),
                messages.text("tabs.copyTabToNewWindow").to_owned(),
                fg,
                true,
                OverlayAction::TabCopyToNewWindow(tab_id.clone()),
                cx,
            ));
            rows.push(make_item(
                "tab-ctx-convert-workspace".into(),
                messages.text("tabs.convertToWorkspace").to_owned(),
                fg,
                true,
                OverlayAction::TabConvertToWorkspace(tab_id.clone()),
                cx,
            ));
            if *can_add_session {
                rows.push(make_item(
                    "tab-ctx-add-session".into(),
                    messages.text("tabs.addSessionToWorkspace").to_owned(),
                    fg,
                    true,
                    OverlayAction::TabAddSessionToWorkspace(tab_id.clone()),
                    cx,
                ));
            }
            if !session_host.and_then(|host| host.protocol.as_ref()).is_some_and(|p| p.is_plugin()) {
                rows.push(make_item(
                    "tab-ctx-move-new-window".into(),
                    messages.text("tabs.moveTabToNewWindow").to_owned(),
                    fg,
                    status == SessionStatus::Connected,
                    OverlayAction::TabMoveToNewWindow(tab_id.clone()),
                    cx,
                ));
            }
            rows.push(make_item(
                "tab-ctx-duplicate".into(),
                messages.text("tabs.duplicateSession").to_owned(),
                fg,
                true,
                OverlayAction::TabDuplicateSession(tab_id.clone()),
                cx,
            ));
            if menu.can_rename {
                rows.push(make_item(
                    "tab-ctx-rename".into(),
                    messages.text("common.rename").to_owned(),
                    fg,
                    true,
                    OverlayAction::TabRename(tab_id.clone()),
                    cx,
                ));
            }
            if session_host.is_some() {
                rows.push(make_item(
                    "tab-ctx-edit-host".into(),
                    messages.text("terminal.layer.hostTree.editHost").to_owned(),
                    fg,
                    true,
                    OverlayAction::TabEditHost(tab_id.clone()),
                    cx,
                ));
            }
            rows.push(make_item(
                "tab-ctx-reconnect".into(),
                messages.text("terminal.menu.reconnect").to_owned(),
                fg,
                !is_session_reconnect_disabled(status, false),
                OverlayAction::TabReconnect(tab_id.clone()),
                cx,
            ));
            rows.push(make_item(
                "tab-ctx-close".into(),
                messages.text("common.close").to_owned(),
                destructive,
                true,
                OverlayAction::TabClose(tab_id.clone()),
                cx,
            ));
            rows.push(div().h(px(1.)).my(px(4.)).bg(border_col).into_any_element());
            rows.push(make_item(
                "tab-ctx-others".into(),
                messages.text("tabs.closeOthers").to_owned(),
                fg,
                menu.total_tabs > 1,
                OverlayAction::TabCloseOthers(tab_id.clone()),
                cx,
            ));
            rows.push(make_item(
                "tab-ctx-left".into(),
                messages.text("tabs.closeToLeft").to_owned(),
                fg,
                idx > 0,
                OverlayAction::TabCloseLeft(tab_id.clone()),
                cx,
            ));
            rows.push(make_item(
                "tab-ctx-right".into(),
                messages.text("tabs.closeToRight").to_owned(),
                fg,
                idx + 1 < menu.total_tabs,
                OverlayAction::TabCloseRight(tab_id.clone()),
                cx,
            ));
            rows.push(make_item(
                "tab-ctx-all".into(),
                messages.text("tabs.closeAll").to_owned(),
                destructive,
                true,
                OverlayAction::TabCloseAll(tab_id.clone()),
                cx,
            ));
        }
        TopTabContextKind::Workspace { .. } => {
            if menu.can_rename {
                rows.push(make_item(
                    "tab-ctx-rename".into(),
                    messages.text("common.rename").to_owned(),
                    fg,
                    true,
                    OverlayAction::TabRename(tab_id.clone()),
                    cx,
                ));
            }
            rows.push(make_item(
                "tab-ctx-copy".into(),
                messages.text("tabs.copyTab").to_owned(),
                fg,
                true,
                OverlayAction::TabCopy(tab_id.clone()),
                cx,
            ));
            rows.push(make_item(
                "tab-ctx-add-session".into(),
                messages.text("tabs.addSessionToWorkspace").to_owned(),
                fg,
                true,
                OverlayAction::TabAddSessionToWorkspace(tab_id.clone()),
                cx,
            ));
            // Resolve presentation on each render in pane-tree order. A process
            // may report a new title while the pointer menu remains open.
            let mut has_detach_rows = false;
            if let Some(view) = workspace {
                let ids = view.read(cx).root.collect_session_ids();
                for sid in ids {
                    let Some(session) = view.read(cx).session(&sid, cx) else { continue };
                    let name = session.read(cx).tab_title(cx);
                    let label = messages.text("terminal.menu.detachSession")
                        .replace("{name}", if name.is_empty() { &sid } else { &name });
                    has_detach_rows = true;
                    rows.push(make_item(
                        format!("tab-ctx-detach-{sid}"),
                        label,
                        fg,
                        true,
                        OverlayAction::TabDetachSession {
                            tab_id: tab_id.clone(),
                            session_id: sid,
                        },
                        cx,
                    ));
                }
            }
            if has_detach_rows {
                rows.push(div().h(px(1.)).my(px(4.)).bg(border_col).into_any_element());
            }
        }
        TopTabContextKind::Plugin => {}
    }
    if matches!(menu.kind,TopTabContextKind::Workspace{..}|TopTabContextKind::Plugin){
            rows.push(make_item(
                "tab-ctx-close".into(),
                messages.text("common.close").to_owned(),
                destructive,
                true,
                OverlayAction::TabClose(tab_id.clone()),
                cx,
            ));
            rows.push(div().h(px(1.)).my(px(4.)).bg(border_col).into_any_element());
            rows.push(make_item(
                "tab-ctx-others".into(),
                messages.text("tabs.closeOthers").to_owned(),
                fg,
                menu.total_tabs > 1,
                OverlayAction::TabCloseOthers(tab_id.clone()),
                cx,
            ));
            rows.push(make_item(
                "tab-ctx-left".into(),
                messages.text("tabs.closeToLeft").to_owned(),
                fg,
                idx > 0,
                OverlayAction::TabCloseLeft(tab_id.clone()),
                cx,
            ));
            rows.push(make_item(
                "tab-ctx-right".into(),
                messages.text("tabs.closeToRight").to_owned(),
                fg,
                idx + 1 < menu.total_tabs,
                OverlayAction::TabCloseRight(tab_id.clone()),
                cx,
            ));
            rows.push(make_item(
                "tab-ctx-all".into(),
                messages.text("tabs.closeAll").to_owned(),
                destructive,
                true,
                OverlayAction::TabCloseAll(tab_id.clone()),
                cx,
            ));
    }

    let editor = matches!(menu.kind, TopTabContextKind::Editor { .. });
    let dismiss_key = on_action.clone();
    let dismiss_key = cx.listener(move |v, _: &(), w, cx| dismiss_key(v, OverlayAction::CloseAll, w, cx));
    let on_dismiss_right = on_action.clone();
    let on_dismiss = on_action;

    deferred(
        div()
            .id("top-tab-context-menu-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(MouseButton::Right, cx.listener(move |v, _, w, cx| {
                cx.stop_propagation();
                on_dismiss_right(v, OverlayAction::CloseAll, w, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, _, w, cx| {
                    on_dismiss(v, OverlayAction::CloseAll, w, cx);
                }),
            )
            .child(
                netcatty_ui::overlay::pointer_context_menu(
                    menu.anchor,
                    div()
                        .id("top-tab-context-menu")
                        .role(Role::Menu)
                        .debug_selector(|| "top-tab-context-menu".into())
                        .min_w(px(128.))
                        .max_w((window.viewport_size().width - px(24.)).max(px(128.)))
                        .when(editor, |panel| panel.w(px(192.)))
                        .p(px(4.0))
                        .rounded(px(8.0))
                        .bg(tokens.popover)
                        .border_1()
                        .border_color(tokens.border)
                        .shadow_md()
                        .flex()
                        .flex_col()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .children(rows)
                        .map(|panel| keyboard.panel(panel, move |w, cx| dismiss_key(&(), w, cx))),
                    window,
                ),
            ),
    )
    .with_priority(netcatty_ui::overlay::Z_CONTEXT_MENU)
}

/// Host card/row right-click context menu: Connect / Edit / Duplicate / SFTP / Delete.
pub fn render_host_context_menu<V: 'static>(
    tokens: &NetcattyTokens,
    menu: &HostContextMenuState,
    on_action: impl Fn(&mut V, OverlayAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    use netcatty_ui::prelude::{NcContextMenu, NcContextMenuEntry};
    let messages = crate::chrome::i18n::Messages::current(cx);
    let preferences = cx.try_global::<crate::chrome::vault::HostListPreferences>().copied();
    let host = &menu.host_id;
    use crate::chrome::protocol_visuals::{BLUE_500, SKY_500, TEAL_500, render_protocol_icon};
    let item = |id: &'static str, label: &'static str, action: OverlayAction| {
        let dispatch = on_action.clone();
        NcContextMenuEntry::item(id, messages.text(label))
            .on_click(cx.listener(move |view, _, window, cx| dispatch(view, action.clone(), window, cx)))
    };
    let row = |id, label, icon, action| item(id, label, action).with_icon(icon);
    let tree = menu.surface != HostMenuSurface::Card;
    let mut connect = row("host-ctx-connect","vault.hosts.connect",if tree { IconName::Monitor } else { IconName::Plug },OverlayAction::HostConnect(host.clone()));
    if menu.enter_connects { connect = connect.with_shortcut("Enter"); }
    let mut entries = vec![connect];
    if menu.can_sftp && preferences.is_none_or(|p|p.show_sftp_tab) {
        entries.push(row("host-ctx-sftp", "vault.hosts.openSftp", IconName::Files, OverlayAction::HostOpenSftp(host.clone())));
    }
    for &protocol in &menu.direct_protocols {
        let (id, label, size, color) = match protocol {
            HostProtocol::Ssh => ("host-ctx-ssh", "vault.hosts.connectSsh", 16., SKY_500),
            HostProtocol::Rdp => ("host-ctx-rdp", "vault.hosts.connectRdp", 15., BLUE_500),
            HostProtocol::Vnc => ("host-ctx-vnc", "vault.hosts.connectVnc", 15., TEAL_500),
            _ => continue,
        };
        entries.push(item(id, label, OverlayAction::HostDesktop(host.clone(), protocol))
            .with_icon_element(render_protocol_icon(protocol, size, rgb(color).into())));
    }
    if menu.surface != HostMenuSurface::TerminalTree && matches!(menu.protocol.as_str(), "ssh" | "mosh" | "local") {
        entries.push(row("host-ctx-browser","terminal.browser.open",IconName::Earth,OverlayAction::HostOpenBrowser(host.clone())));
    }
    for &protocol in &menu.system_protocols {
        let (id, label, path, color) = match protocol {
            HostProtocol::Rdp => ("host-ctx-system-rdp", "vault.hosts.openInSystemRdp", "icons/system-rdp-client.svg", BLUE_500),
            HostProtocol::Vnc => ("host-ctx-system-vnc", "vault.hosts.openInSystemVnc", "icons/system-vnc-client.svg", TEAL_500),
            _ => continue,
        };
        let tint: Hsla = rgb(color).into();
        entries.push(item(id, label, OverlayAction::HostSystemDesktop(host.clone(), protocol))
            .with_icon_element(svg().path(path).size(px(15.)).text_color(tint.alpha(0.85)).into_any_element()));
    }
    if tree {
        entries.push(row("host-ctx-edit", "terminal.layer.hostTree.editHost", IconName::Settings2, OverlayAction::HostEdit(host.clone())));
        entries.push(row("host-ctx-rename", "common.rename", IconName::Pencil, OverlayAction::HostRename(host.clone())));
    } else {
        entries.push(row("host-ctx-edit", "action.edit", IconName::Pencil, OverlayAction::HostEdit(host.clone())));
    }
    entries.push(row("host-ctx-dup", "action.duplicate", IconName::Copy, OverlayAction::HostDuplicate(host.clone())));
    if menu.can_copy_address {
        entries.push(row("host-ctx-copy-address", "terminal.statusbar.copyHostname.label", IconName::Copy, OverlayAction::HostCopyAddress(host.clone())));
    }
    entries.push(row("host-ctx-copy-credentials", "vault.hosts.copyCredentials", if tree { IconName::Server } else { IconName::ClipboardCopy }, OverlayAction::HostCopyCredentials(host.clone())));
    if !tree {
        entries.push(row("host-ctx-pin", if menu.pinned {"vault.hosts.unpin"} else {"vault.hosts.pinToTop"}, IconName::Pin, OverlayAction::HostTogglePin(host.clone())));
    }
    entries.push(row("host-ctx-del", "action.delete", if tree { IconName::Server } else { IconName::Trash }, OverlayAction::HostDelete(host.clone())).destructive());
    let ui = crate::ui_bridge::to_ui_tokens(tokens);
    let commands = crate::runtime::plugin_host_views::menus(cx, &menu.plugin_context());
    for command in commands {
        let dispatch = on_action.clone();
        let id = host.clone();
        let protocol = menu.protocol.clone();
        let icon = crate::runtime::plugin_host_views::menu_icon(cx, &command, 13., ui.muted_foreground);
        entries.push(
            NcContextMenuEntry::item(format!("host-ctx-plugin-{}", command.menu_id), command.title.clone())
                .with_icon_element(icon)
                .with_checkmark(command.checked == Some(true))
                .with_shortcut(command.shortcut.clone())
                .disabled(!command.enabled)
                .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
                    dispatch(view, OverlayAction::HostPluginCommand {
                        id: id.clone(),
                        protocol: protocol.clone(),
                        command: Box::new(command.clone()),
                        alternate: event.modifiers().alt || window.modifiers().alt,
                    }, window, cx);
                })),
        );
    }
    let weak = cx.weak_entity();
    NcContextMenu::new("host-context-menu", entries, &ui)
        .standard_rows(16.).min_w(128.)
        .fit_viewport(true)
        .position(menu.anchor.x.into(), menu.anchor.y.into())
        .on_close(move |window, cx| {
            let _ = weak.update(cx, |view, cx| on_action(view, OverlayAction::CloseAll, window, cx));
        })
}

pub(super) fn tab_context_row_owned<V: 'static>(
    keyboard: &mut netcatty_ui::overlay::MenuRows,
    id: String,
    label: String,
    shortcut: Option<String>,
    muted: Hsla,
    text_color: Hsla,
    hover_bg: Hsla,
    enabled: bool,
    on_click: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    use gpui_kit::base::A11yDisabledExt;
    let dbg = id.clone();
    let shortcut_id = format!("{id}-shortcut");
    let activate = cx.listener(move |view, _: &(), w, cx| on_click(view, w, cx));
    div()
        .id(SharedString::from(id))
        .debug_selector(move || dbg.clone())
        .role(Role::MenuItem)
        .aria_label(label.clone())
        .h(px(32.0))
        .px(px(8.0))
        .rounded(px(6.0))
        .flex()
        .items_center()
        .whitespace_nowrap()
        .text_size(px(14.0))
        .text_color(text_color)
        .when(enabled, |r| {
            let r = r.cursor_pointer().hover(move |style| style.bg(hover_bg));
            keyboard.item(r, &label, std::rc::Rc::new(move |w, cx| activate(&(), w, cx)), hover_bg, cx)
        })
        .when(!enabled, |r| r.opacity(0.5))
        .child(div().flex_1().min_w_0().truncate().child(label))
        .when_some(shortcut, |row, chord| {
            use gpui_kit::base::TestSupportExt;
            row.child(div()
                .id(SharedString::from(shortcut_id.clone()))
                .debug_selector(move || shortcut_id.clone())
                .role(Role::Label)
                .aria_value(chord.clone())
                .flex_shrink_0()
                .pl(px(16.))
                .text_size(px(12.))
                .text_color(muted)
                .child(chord)
                .test_support())
        })
        .a11y_disabled(!enabled)
}

