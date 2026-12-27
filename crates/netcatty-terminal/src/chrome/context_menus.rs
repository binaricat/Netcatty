use super::*;

/// Boolean context only. Extensions never receive the buffer or selection.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CanvasMenuState {
    pub has_selection: bool,
    pub alternate_screen: bool,
    pub reconnectable: bool,
}

/// Additional rows supplied by the application use the existing keyboard,
/// focus, scroll, dismissal and disabled-item behavior.
pub struct CanvasMenuAction {
    pub id: String,
    pub icon: AnyElement,
    pub label: String,
    pub shortcut: String,
    pub checked: bool,
    pub enabled: bool,
    pub activate: Box<dyn Fn(&mut Window, &mut App)>,
}

pub struct WorkspacePaneClose {
    pub show_shortcut: bool,
    pub close: std::rc::Rc<dyn Fn(&mut App)>,
}

/// Render the floating right-click context menu for the terminal canvas matching
/// `components/terminal/TerminalContextMenu.tsx`.
#[allow(clippy::too_many_arguments)]
pub fn render_terminal_context_menu<F>(
    position: Point<Pixels>,
    window: &Window,
    has_selection: bool,
    can_attach_selection: bool,
    session_id: Option<String>,
    extras: Vec<CanvasMenuAction>,
    still_current: impl Fn(&App) -> bool + Clone + 'static,
    paste_selection_label: &'static str,
    save_screen_label: Option<&'static str>,
    upload_image_label: Option<&'static str>,
    serial_labels: Option<(&'static str, &'static str)>,
    show_reconnect: bool,
    open_sftp_label: Option<&'static str>,
    open_browser_label: Option<&'static str>,
    broadcast: Option<BroadcastScope>,
    show_line_timestamps: bool,
    workspace_close: Option<WorkspacePaneClose>,
    colors: &TerminalChromeColors,
    focus: &netcatty_ui::overlay::MenuFocus,
    scroll: gpui_kit::ScrollHandle,
    on_action: F,
    cx: &mut App,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    let mut items = TerminalMenuRows {
        keyboard: focus.rows(),
        child_count: 0,
        row_indices: Vec::new(),
        cx,
    };

    let messages = netcatty_ui::i18n::Messages::current(items.cx);
    let mut menu = pointer_menu_panel(128., colors);

    // Clipboard & buffer actions
    menu = menu
        .child(items.bound_row(
            IconName::Copy,
            "Copy",
            "copy",
            false,
            !has_selection,
            false,
            colors,
            {
                let cb = on_action.clone();
                move |w, cx| cb(TerminalChromeAction::CopySelection, w, cx)
            },
        ))
        .child(items.bound_row(
            IconName::ClipboardPaste,
            "Paste",
            "paste",
            false,
            false,
            false,
            colors,
            {
                let cb = on_action.clone();
                move |w, cx| cb(TerminalChromeAction::PasteClipboard, w, cx)
            },
        ))
        .when_some(upload_image_label, |menu, label| menu.child(items.row(
            IconName::Upload, label, None, false, false, false, colors, {
                let cb = on_action.clone();
                move |w,cx| cb(TerminalChromeAction::UploadClipboardImage,w,cx)
            }
        )))
        .when(can_attach_selection, |menu| menu.child(items.row(
            IconName::Sparkles,
            "Add to Conversation",
            None,
            false,
            !has_selection,
            false,
            colors,
            {
                let cb = on_action.clone();
                move |w, cx| cb(TerminalChromeAction::AskAiSelection, w, cx)
            },
        )))
        .child(items.bound_row(
            IconName::ClipboardPaste, paste_selection_label,
            "paste-selection", false, !has_selection, false, colors, {
                let cb=on_action.clone();
                move |w,cx|cb(TerminalChromeAction::PasteSelection,w,cx)
            },
        ))
        .child(items.bound_row(
            IconName::Terminal,
            "Select All",
            "select-all",
            false,
            false,
            false,
            colors,
            {
                let cb = on_action.clone();
                move |w, cx| cb(TerminalChromeAction::SelectAll, w, cx)
            },
        ))
        .when_some(open_sftp_label, |menu, label| menu.child(items.separator(colors)).child(items.row(
            IconName::FolderInput,
            label,
            None,
            false,
            false,
            false,
            colors,
            {
                let cb = on_action.clone();
                move |w, cx| {
                    cb(
                        TerminalChromeAction::TriggerToolbar(TerminalToolbarItem::Sftp),
                        w,
                        cx,
                    )
                }
            },
        )))
        .when_some(open_browser_label, |menu, label| menu.child(items.separator(colors)).child(items.row(
            IconName::Earth,
            label,
            None,
            false,
            false,
            false,
            colors,
            {
                let cb = on_action.clone();
                move |w, cx| {
                    cb(
                        TerminalChromeAction::TriggerToolbar(TerminalToolbarItem::Browser),
                        w,
                        cx,
                    )
                }
            },
        )))
        .when(show_reconnect, |menu| menu.child(items.separator(colors)).child(items.row(
            IconName::RefreshCw,
            "Reconnect",
            None,
            false,
            false,
            false,
            colors,
            {
                let cb = on_action.clone();
                move |w, cx| cb(TerminalChromeAction::Reconnect, w, cx)
            },
        )))
        .when_some(serial_labels, |mut menu, (send,receive)| {
            menu = menu.child(items.separator(colors));
            for (item, icon, label) in [(TerminalToolbarItem::YmodemSend,IconName::Upload,send),(TerminalToolbarItem::YmodemReceive,IconName::Download,receive)] {
                let cb=on_action.clone();
                menu=menu.child(items.row(icon,label,None,false,false,false,colors,move|w,cx|cb(TerminalChromeAction::TriggerToolbar(item),w,cx)));
            }
            menu
        })
        .child(items.separator(colors))
        // Splits & broadcast
        .child(items.bound_row(
            IconName::SquareSplitVertical,
            messages.text("terminal.menu.splitHorizontal"),
            "split-horizontal",
            false,
            false,
            false,
            colors,
            {
                let cb = on_action.clone();
                move |w, cx| {
                    cb(
                        TerminalChromeAction::TriggerToolbar(TerminalToolbarItem::SplitVertical),
                        w,
                        cx,
                    )
                }
            },
        ))
        .child(items.bound_row(
            IconName::SquareSplitHorizontal,
            messages.text("terminal.menu.splitVertical"),
            "split-vertical",
            false,
            false,
            false,
            colors,
            {
                let cb = on_action.clone();
                move |w, cx| {
                    cb(
                        TerminalChromeAction::TriggerToolbar(TerminalToolbarItem::SplitHorizontal),
                        w,
                        cx,
                    )
                }
            },
        ))
        .child(items.separator(colors))
        .when_some(save_screen_label, |menu,label| menu.child(items.row(
            IconName::Download,label,None,false,false,false,colors,{
                let cb=on_action.clone();
                move |w,cx|cb(TerminalChromeAction::SaveScreen,w,cx)
            }
        )))
        .child(items.bound_row(
            IconName::Trash,
            "Clear Buffer",
            "clear-buffer",
            false,
            false,
            false,
            colors,
            {
                let cb = on_action.clone();
                move |w, cx| cb(TerminalChromeAction::ClearBuffer, w, cx)
            },
        ))
        .when_some(session_id, |mut menu, sid| {
            use crate::workspace::{PaneCommand, RequestPaneAction};
            for (command, icon, key) in [
                (PaneCommand::Rename, IconName::Pencil, "terminal.menu.rename"),
                (PaneCommand::Detach, IconName::ExternalLink, "terminal.menu.detach"),
            ] {
                if command == PaneCommand::Detach && workspace_close.is_none() {
                    continue;
                }
                let session_id = sid.clone();
                let dismiss = on_action.clone();
                menu = menu.child(items.separator(colors)).child(items.row(
                    icon, messages.text(key), None, false, false, false, colors,
                    move |w, cx| {
                        dismiss(TerminalChromeAction::CloseContextMenu, w, cx);
                        w.dispatch_action(Box::new(RequestPaneAction {
                            session_id: session_id.clone(),
                            command,
                        }), cx);
                    },
                ));
            }
            menu
        })
        .child(items.separator(colors))
        .child(items.bound_row(
            IconName::Search,
            messages.text("terminal.toolbar.search"),
            "search-terminal",
            false,
            false,
            false,
            colors,
            {
                let cb = on_action.clone();
                move |w, cx| cb(TerminalChromeAction::ToggleSearch, w, cx)
            },
        ))
        .when_some(broadcast, |menu, scope| {
            let label = match scope {
                BroadcastScope::Off => "Broadcast Input",
                BroadcastScope::Workspace => "Broadcast: Workspace",
                BroadcastScope::Global => "Broadcast: All Tabs",
            };
            menu.child(items.row(
                IconName::Radio, label, None, scope != BroadcastScope::Off, false, false, colors,
                {
                    let cb = on_action.clone();
                    move |w, cx| cb(TerminalChromeAction::CycleBroadcast, w, cx)
                },
            ))
        })
        // Tools
        .child(items.row(
            IconName::Zap,
            messages.text("terminal.toolbar.scripts"),
            None,
            false,
            false,
            false,
            colors,
            {
                let cb = on_action.clone();
                move |w, cx| {
                    cb(
                        TerminalChromeAction::TriggerToolbar(TerminalToolbarItem::Scripts),
                        w,
                        cx,
                    )
                }
            },
        ))
        .child(items.row(
            IconName::Clock3,
            messages.text(if show_line_timestamps { "terminal.toolbar.timestampsDisable" } else { "terminal.toolbar.timestampsEnable" }),
            None,
            show_line_timestamps,
            false,
            false,
            colors,
            {
                let cb = on_action.clone();
                move |w, cx| cb(TerminalChromeAction::ToggleLineTimestamps, w, cx)
            },
        ));

    if !extras.is_empty() {
        menu = menu.child(items.separator(colors));
    }
    for extra in extras {
        let dismiss = on_action.clone();
        let current = still_current.clone();
        if extra.enabled {
            items.row_indices.push(items.child_count);
        }
        items.child_count += 1;
        menu = menu.child(context_menu_item_with_keys(
            Some((&mut items.keyboard, items.cx)),
            RowIcon::Extension(extra.id, extra.icon),
            extra.label,
            (!extra.shortcut.is_empty()).then_some(extra.shortcut.as_str()),
            extra.checked,
            !extra.enabled,
            false,
            colors,
            move |w, cx| {
                if current(cx) {
                    dismiss(TerminalChromeAction::CloseContextMenu, w, cx);
                    (extra.activate)(w, cx);
                }
            },
        ));
    }

    if let Some(target) = workspace_close {
        let label = netcatty_ui::i18n::Messages::current(items.cx).text("terminal.menu.closeTerminal");
        let hint = items.cx.try_global::<crate::input::font_zoom::Bindings>()
            .filter(|_| target.show_shortcut)
            .and_then(|bindings| bindings.menu_shortcut("close-session"));
        let dismiss = on_action.clone();
        menu = menu.child(items.separator(colors)).child(items.row(
            IconName::Trash, label, hint.as_deref(), false, false, true, colors,
            move |w, cx| {
                dismiss(TerminalChromeAction::CloseContextMenu, w, cx);
                (target.close)(cx);
            },
        ));
    }

    items.popup(menu, position, window, scroll, on_action)
}

/// GPUI header controls remain available by right-clicking the title or compact pill.
#[allow(clippy::too_many_arguments)]
pub fn render_host_info_context_menu<F>(
    position: Point<Pixels>,
    window: &Window,
    toolbar: &TerminalToolbarLayout,
    show_host_info_bar: bool,
    show_server_stats: bool,
    show_line_timestamps: bool,
    colors: &TerminalChromeColors,
    focus: &netcatty_ui::overlay::MenuFocus,
    scroll: gpui_kit::ScrollHandle,
    on_action: F,
    cx: &mut App,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    let mut items = TerminalMenuRows {
        keyboard: focus.rows(),
        child_count: 0,
        row_indices: Vec::new(),
        cx,
    };
    let mut menu = pointer_menu_panel(192., colors)
        .child(items.row(
            if show_host_info_bar {
                IconName::Eye
            } else {
                IconName::EyeOff
            },
            if show_host_info_bar {
                "Collapse to Floating Pill"
            } else {
                "Show Host Info Bar"
            },
            None,
            show_host_info_bar,
            false,
            false,
            colors,
            {
                let cb = on_action.clone();
                move |w, cx| cb(TerminalChromeAction::ToggleHostInfoBar, w, cx)
            },
        ))
        .child(items.row(
            IconName::Activity,
            "Show Server Stats",
            None,
            show_server_stats,
            false,
            false,
            colors,
            {
                let cb = on_action.clone();
                move |w, cx| cb(TerminalChromeAction::ToggleServerStats, w, cx)
            },
        ))
        .child(items.row(
            IconName::Clock3,
            "Show Line Timestamps",
            None,
            show_line_timestamps,
            false,
            false,
            colors,
            {
                let cb = on_action.clone();
                move |w, cx| cb(TerminalChromeAction::ToggleLineTimestamps, w, cx)
            },
        ))
        .child(items.row(
            IconName::Copy,
            "Copy Host Address",
            None,
            false,
            false,
            false,
            colors,
            {
                let cb = on_action.clone();
                move |w, cx| cb(TerminalChromeAction::CopyAddress, w, cx)
            },
        ))
        .child(items.separator(colors))
        .child(items.row(
            IconName::PanelRight, "Side Panel", None, toolbar.is_shown(TerminalToolbarItem::SidePanel),
            false, false, colors, {
                let cb=on_action.clone();
                move |w,cx| cb(TerminalChromeAction::ToggleToolbarItem(TerminalToolbarItem::SidePanel),w,cx)
            }
        ));

    items.popup(menu, position, window, scroll, on_action)
}

pub(super) fn pointer_menu_panel(min_width: f32, colors: &TerminalChromeColors) -> Div {
    div()
        .min_w(px(min_width))
        .p(px(4.))
        .rounded(px(netcatty_ui::tokens::RADIUS_MD))
        .border_1()
        .border_color(colors.border)
        .bg(crate::themes::mix_srgb_hsla(colors.surface_fg, colors.side_panel_bg, 0.04))
        .shadow_md()
        .flex()
        .flex_col()
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(gpui_kit::MouseButton::Right, |_, _, cx| cx.stop_propagation())
}

pub(super) fn context_menu_separator(colors: &TerminalChromeColors) -> AnyElement {
    div()
        .my(px(4.0))
        .mx(px(-4.0))
        .h(px(1.0))
        .flex_shrink_0()
        .bg(colors.border)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) struct TerminalMenuRows<'a> {
    pub(super) keyboard: netcatty_ui::overlay::MenuRows,
    pub(super) child_count: usize,
    pub(super) row_indices: Vec<usize>,
    pub(super) cx: &'a mut App,
}

impl TerminalMenuRows<'_> {
    fn popup(
        self,
        menu: Div,
        position: Point<Pixels>,
        window: &Window,
        scroll: gpui_kit::ScrollHandle,
        on_action: impl Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
    ) -> AnyElement {
        let left = on_action.clone();
        let right = on_action.clone();
        let viewport = window.viewport_size();
        let (top, _, bottom, _) = netcatty_ui::overlay::MENU_COLLISION_PADDING;
        let panel = self.keyboard.scrollable_panel(
            menu.id("terminal-keyboard-menu")
                .role(gpui_kit::Role::Menu)
                .max_h((viewport.height - px(top + bottom)).max(px(32.))),
            move |w, cx| on_action(TerminalChromeAction::CloseContextMenu, w, cx),
            scroll,
            self.row_indices,
        );
        let backdrop = div()
            .relative()
            .w(viewport.width)
            .h(viewport.height)
            .occlude()
            .on_mouse_down(gpui_kit::MouseButton::Left, move |_, w, cx| {
                cx.stop_propagation();
                left(TerminalChromeAction::CloseContextMenu, w, cx);
            })
            .on_mouse_down(gpui_kit::MouseButton::Right, move |_, w, cx| {
                cx.stop_propagation();
                right(TerminalChromeAction::CloseContextMenu, w, cx);
            })
            .child(netcatty_ui::overlay::pointer_context_menu(position, panel, window));
        deferred(
            gpui_kit::anchored()
                .position(gpui_kit::point(px(0.), px(0.)))
                .child(backdrop),
        )
        // Electron mounts terminal context menus above its notification stack.
        .with_priority(netcatty_ui::overlay::Z_TOAST + 1)
        .into_any_element()
    }

    fn separator(&mut self, colors: &TerminalChromeColors) -> AnyElement {
        self.child_count += 1;
        context_menu_separator(colors)
    }

    fn bound_row(
        &mut self,
        icon: IconName,
        label: &'static str,
        action: &'static str,
        checked: bool,
        disabled: bool,
        destructive: bool,
        colors: &TerminalChromeColors,
        activate: impl Fn(&mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let hint = self.cx.try_global::<crate::input::font_zoom::Bindings>()
            .and_then(|bindings| bindings.menu_shortcut(action));
        self.row(icon, label, hint.as_deref(), checked, disabled, destructive, colors, activate)
    }

    fn row(
        &mut self,
        icon: IconName,
        label: &'static str,
        trailing: Option<&str>,
        checked: bool,
        disabled: bool,
        destructive: bool,
        colors: &TerminalChromeColors,
        activate: impl Fn(&mut Window, &mut App) + 'static,
    ) -> AnyElement {
        if !disabled {
            self.row_indices.push(self.child_count);
        }
        self.child_count += 1;
        context_menu_item_with_keys(
            Some((&mut self.keyboard, self.cx)), RowIcon::BuiltIn(icon), label, trailing,
            checked, disabled, destructive, colors, activate,
        )
    }
}

pub(super) fn context_menu_item<F: Fn(&mut Window, &mut App) + 'static>(
    icon: IconName,
    label: impl Into<SharedString>,
    trailing: Option<&str>,
    checked: bool,
    disabled: bool,
    destructive: bool,
    colors: &TerminalChromeColors,
    on_click: F,
) -> AnyElement {
    context_menu_item_with_keys(None, RowIcon::BuiltIn(icon), label, trailing, checked, disabled, destructive, colors, on_click)
}

enum RowIcon {
    BuiltIn(IconName),
    Extension(String, AnyElement),
}

fn context_menu_item_with_keys<F: Fn(&mut Window, &mut App) + 'static>(
    keyboard: Option<(&mut netcatty_ui::overlay::MenuRows, &mut App)>,
    icon: RowIcon,
    label: impl Into<SharedString>,
    trailing: Option<&str>,
    checked: bool,
    disabled: bool,
    destructive: bool,
    colors: &TerminalChromeColors,
    on_click: F,
) -> AnyElement {
    let label: SharedString = label.into();
    let pointer = keyboard.is_some();
    let hover_bg = colors.toolbar_btn_hover;
    let base_fg = if disabled {
        colors.surface_fg.opacity(0.50)
    } else if destructive {
        colors.status_disconnected
    } else {
        colors.surface_fg
    };
    let icon_fg = if disabled {
        base_fg
    } else if destructive {
        colors.status_disconnected
    } else {
        colors.muted_fg
    };

    let (selector, hint_prefix, icon_element) = match icon {
        RowIcon::Extension(id, icon) => (id.clone(), format!("{id}-hint"), icon),
        RowIcon::BuiltIn(icon) => (
            format!("terminal-context-{label}"),
            format!("terminal-context-hint-{label}"),
            Icon::new(icon).size(px(if pointer { 14. } else { 13. })).into_any_element(),
        ),
    };
    let label = match (keyboard.as_ref(), label.as_ref()) {
        (Some((_, cx)), text) if selector.starts_with("terminal-context-") => {
            let key = match text {
                "Copy" => Some("terminal.menu.copy"),
                "Paste" => Some("terminal.menu.paste"),
                "Add to Conversation" => Some("terminal.menu.addSelectionToAI"),
                "Select All" => Some("terminal.menu.selectAll"),
                "Clear Buffer" => Some("terminal.menu.clearBuffer"),
                "Reconnect" => Some("terminal.menu.reconnect"),
                "Reset Toolbar Layout" => Some("toolbar.layout.reset"),
                "Search Terminal" => Some("terminal.toolbar.searchTerminal"),
                "Command History" => Some("terminal.toolbar.history"),
                "Open Session Log" => Some("terminal.toolbar.openSessionLog"),
                "Configure OSC 7 CWD" => Some("terminal.toolbar.configureOsc7"),
                "Start Recording Script" => Some("scripts.recording.start"),
                "Terminal Settings" => Some("terminal.toolbar.terminalSettings"),
                "Text Encoding" => Some("terminal.toolbar.encoding"),
                "Scripts & Snippets" => Some("terminal.toolbar.scripts"),
                _ => None,
            };
            key.map(|k| SharedString::from(netcatty_ui::i18n::Messages::current(cx).text(k))).unwrap_or(label)
        }
        _ => label,
    };
    let mut row = div()
        .id(SharedString::from(selector.clone()))
        .role(gpui_kit::Role::MenuItem)
        .aria_label(label.clone())
        .debug_selector(|| selector.clone())
        .h(px(if pointer { 32. } else { 26. }))
        .when(pointer, |row| row.flex_shrink_0())
        .px(px(8.0))
        .rounded(px(if pointer { netcatty_ui::tokens::RADIUS_SM } else { 6. }))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(if pointer { 0. } else { 8. }))
        .text_size(px(if pointer { 14. } else { 12. }))
        .text_color(base_fg);

    if !disabled {
        row = row.cursor_pointer().hover(move |s| s.bg(hover_bg));
        row = if let Some((keyboard, cx)) = keyboard {
            keyboard.item(row, label.as_ref(), std::rc::Rc::new(on_click), hover_bg, cx)
        } else {
            row.on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_click(window, cx);
            })
        };
    }

    let left = div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .min_w_0()
        .child(
            div()
                .flex_shrink_0()
                .text_color(icon_fg)
                .child(icon_element),
        )
        .child(
            div()
                .when(pointer, |text| text.whitespace_nowrap())
                .when(!pointer, |text| text.truncate())
                .child(label.clone()),
        );

    let mut right = div()
        .flex()
        .items_center()
        .gap(px(5.0))
        .flex_shrink_0()
        .text_size(px(if pointer { 12. } else { 10.5 }))
        .text_color(if disabled { colors.muted_fg.opacity(0.50) } else { colors.muted_fg });

    if let Some(hint) = trailing {
        right = right
            .when(pointer, |hint| hint.pl(px(16.)).whitespace_nowrap())
            .child(div()
                .id(SharedString::from(hint_prefix))
                .role(gpui_kit::Role::Label)
                .aria_value(hint.to_owned())
                .child(hint.to_owned()));
    }
    if checked {
        right = right.child(
            div()
                .text_color(colors.accent)
                .child(Icon::new(IconName::Check).size(px(12.0))),
        );
    }

    row.child(left).child(right).test_support().into_any_element()
}

pub(super) fn render_modal_input_field(input: &Entity<InputState>, colors: &TerminalChromeColors) -> AnyElement {
    div()
        .w_full()
        .h(px(36.0))
        .px(px(10.0))
        .rounded(px(8.4))
        .border_1()
        .border_color(colors.border)
        .bg(colors.surface_bg)
        .flex()
        .items_center()
        .text_xs()
        .text_color(colors.surface_fg)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(Input::new(input).appearance(false)),
        )
        .into_any_element()
}

pub(super) fn render_remember_checkbox<F: Fn(&mut Window, &mut App) + 'static>(
    checked: bool,
    colors: &TerminalChromeColors,
    on_toggle: F,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .cursor_pointer()
        .on_mouse_down(gpui_kit::MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_toggle(w, cx);
        })
        .child(
            div()
                .h(px(16.0))
                .w(px(16.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(if checked {
                    colors.accent
                } else {
                    colors.border
                })
                .bg(if checked {
                    colors.accent
                } else {
                    colors.surface_bg
                })
                .flex()
                .items_center()
                .justify_center()
                .text_color(hex_rgb(0xffffff))
                .children(if checked {
                    Some(Icon::new(IconName::Check).size(px(11.0)))
                } else {
                    None
                }),
        )
        .child(
            div()
                .text_xs()
                .text_color(colors.muted_fg)
                .child("Remember in Keychain"),
        )
        .into_any_element()
}

/// Render the sleek floating `"Ask AI"` pill when text is selected in the terminal
/// (`components/terminal/TerminalSelectionAIOverlay.tsx`).
pub fn render_selection_ai_overlay<F>(
    position: Point<Pixels>,
    pane_width: f32,
    pane_height: f32,
    colors: &TerminalChromeColors,
    labels: netcatty_ui::i18n::Messages,
    on_action: F,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + 'static,
{
    let right=(position.x.as_f32()+8.).min(pane_width-8.).max(140.);
    let bottom=(position.y.as_f32()-8.).min(pane_height-8.).max(36.);
    // GPUI does not blur the grid under a translucent overlay. Use a solid
    // surface to keep the command text from bleeding through the label.
    let hover_bg = crate::themes::mix_srgb_hsla(colors.surface_fg, colors.side_panel_bg, 0.08);

    div().id("terminal-selection-ai").debug_selector(||"terminal-selection-ai".into())
        .absolute()
        .right(px(pane_width-right))
        .bottom(px(pane_height-bottom))
        .h(px(28.0))
        .px(px(8.0))
        .rounded(px(6.4))
        .border_1()
        .border_color(colors.border)
        .bg(colors.side_panel_bg)
        .shadow_lg()
        .flex()
        .items_center()
        .gap(px(6.0))
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(colors.surface_fg)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_action(TerminalChromeAction::AskAiSelection, window, cx);
        })
        .child(Icon::new(IconName::Sparkles).size(px(12.0)))
        .tooltip(move|w,cx|gpui_kit::component::tooltip::Tooltip::new(labels.text("terminal.selection.addToAIDesc")).build(w,cx))
        .child(labels.text("terminal.selection.addToAI"))
        .into_any_element()
}

