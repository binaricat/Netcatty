use std::rc::Rc;

use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};

use super::*;
use crate::chrome::sftp::state::BookmarkMenu;

const HOST_SWITCHER_ROW_HEIGHT: f32 = 44.0;
const HOST_SWITCHER_ROW_GAP: f32 = 2.0;
const HOST_SWITCHER_ROW_STRIDE: f32 = HOST_SWITCHER_ROW_HEIGHT + HOST_SWITCHER_ROW_GAP;
const HOST_SWITCHER_MAX_HEIGHT: f32 = 240.0;

struct HostSwitcherItem {
    id: SharedString,
    label: String,
    subtitle: String,
    action: SftpAction,
    is_selected: bool,
}

struct HostSwitcherScrollState {
    scroll: UniformListScrollHandle,
    last_selected: Option<usize>,
}

#[derive(IntoElement)]
struct VirtualHostSwitcherList {
    scroll_id: SharedString,
    list_id: SharedString,
    items: Rc<Vec<HostSwitcherItem>>,
    selected_host_index: Option<usize>,
    fg: Hsla,
    muted: Hsla,
    hover_bg: Hsla,
    dispatch: Rc<dyn Fn(SftpAction, &mut Window, &mut App)>,
}

impl RenderOnce for VirtualHostSwitcherList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let count = self.items.len();
        let total_h = (count as f32 * HOST_SWITCHER_ROW_STRIDE - HOST_SWITCHER_ROW_GAP).max(0.0);
        let list_h = total_h.clamp(HOST_SWITCHER_ROW_HEIGHT, HOST_SWITCHER_MAX_HEIGHT);
        let overflow = total_h > HOST_SWITCHER_MAX_HEIGHT;
        let state_entity = window.use_keyed_state(
            SharedString::from(format!("{}-state", self.scroll_id)),
            cx,
            |_, _| HostSwitcherScrollState {
                scroll: UniformListScrollHandle::new(),
                last_selected: None,
            },
        );
        let scroll = state_entity.update(cx, |s, _| {
            if s.last_selected != self.selected_host_index {
                s.last_selected = self.selected_host_index;
                if let Some(ix) = self.selected_host_index {
                    s.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
                }
            }
            s.scroll.clone()
        });

        let items = self.items;
        let fg = self.fg;
        let muted = self.muted;
        let hover_bg = self.hover_bg;
        let dispatch = self.dispatch;
        let thumb_bg = muted.alpha(0.28);
        let thumb_hover = muted.alpha(0.55);

        div()
            .id(self.scroll_id)
            .relative()
            .w_full()
            .h(px(list_h))
            .overflow_hidden()
            .child(
                uniform_list(self.list_id, count, move |range, _window, _cx| {
                    range
                        .map(|idx| {
                            let item = &items[idx];
                            let action = item.action.clone();
                            let on_host = dispatch.clone();
                            let row = div()
                                .id(item.id.clone())
                                .when(item.is_selected, |el| el.bg(hover_bg))
                                .w_full()
                                .h(px(HOST_SWITCHER_ROW_HEIGHT))
                                .px(px(8.0))
                                .py(px(6.0))
                                .rounded(px(RADIUS_SM))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .cursor_pointer()
                                .text_color(fg)
                                .hover(move |s| s.bg(hover_bg))
                                .on_click(move |_, window, cx| {
                                    on_host(action.clone(), window, cx);
                                })
                                .child(
                                    Icon::new(IconName::Server)
                                        .size(px(14.0))
                                        .text_color(rgb(SKY_400)),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(12.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(item.label.clone()),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .font_family(MONO_FONT_FAMILY)
                                                .text_size(px(10.5))
                                                .text_color(muted)
                                                .child(item.subtitle.clone()),
                                        ),
                                );
                            div()
                                .w_full()
                                .h(px(HOST_SWITCHER_ROW_STRIDE))
                                .pb(px(HOST_SWITCHER_ROW_GAP))
                                .child(row)
                        })
                        .collect()
                })
                .track_scroll(&scroll)
                .size_full()
                .when(overflow, |el| el.pr(px(8.0))),
            )
            .when(overflow, |el| {
                el.child(
                    Scrollbar::vertical(&scroll)
                        .mode(ScrollbarMode::Always)
                        .styles(move |styles| {
                            styles
                                .track(|s| s.bg(Hsla::transparent_black()))
                                .thumb(move |s| s.bg(thumb_bg).width(px(4.)))
                                .thumb_hover(move |s| s.bg(thumb_hover))
                                .thumb_active(move |s| s.bg(thumb_hover))
                        }),
                )
            })
    }
}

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

pub(super) fn render_host_picker_menu<V: 'static>(
    tokens: &NetcattyTokens,
    state: &SftpWorkspaceState,
    pane: &SftpPaneState,
    entry: HostPickerEntry,
    available_hosts: &[HostEntry],
    connected_hosts: &[SftpConnectedHostEntry],
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let ui_tokens = to_ui_tokens(tokens);
    let side = pane.side;
    let p = side.id_prefix();
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.foreground.alpha(0.08);
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let on_local = on_action.clone();
    let on_search = on_action.clone();
    let query = state.host_picker_query(side, entry);
    let needle = query.trim().to_ascii_lowercase();
    let switch_tab_id = (entry == HostPickerEntry::SwitchTab)
        .then(|| pane.active_tab_id.clone())
        .filter(|id| !id.is_empty());

    let matches_query = |h: &HostEntry| -> bool {
        if needle.is_empty() {
            true
        } else {
            h.label.to_ascii_lowercase().contains(&needle)
                || h.hostname.to_ascii_lowercase().contains(&needle)
        }
    };

    let connected_matches: Vec<SftpConnectedHostEntry> = connected_hosts
        .iter()
        .filter(|item| matches_query(&item.host))
        .cloned()
        .collect();
    let connected_by_host_id: std::collections::HashMap<&str, &HostEntry> = connected_hosts
        .iter()
        .map(|item| (item.host.id.as_str(), &item.host))
        .collect();

    let mut sftp_hosts: Vec<HostEntry> = available_hosts
        .iter()
        .filter(|h| {
            matches!(
                h.protocol,
                HostProtocol::Ssh | HostProtocol::Mosh | HostProtocol::Et | HostProtocol::Telnet
            )
        })
        .filter(|h| {
            connected_by_host_id
                .get(h.id.as_str())
                .is_none_or(|live| !sftp_host_endpoints_equal(h, live))
        })
        .filter(|h| matches_query(h))
        .cloned()
        .collect();
    sftp_hosts.sort_by_cached_key(|h| h.label.to_lowercase());

    let count = 1 + connected_matches.len() + sftp_hosts.len();
    let connected_match_count = connected_matches.len();
    let selected = netcatty_ui::virtual_list::clamp_list_index(state.host_picker_selected_index.get() as isize, count);
    state.host_picker_selected_index.set(selected);

    enum PickerSelection {
        Local,
        Connected(SftpConnectedHostEntry),
        Saved(HostEntry),
    }
    let selected_item = if selected == 0 {
        PickerSelection::Local
    } else if selected <= connected_matches.len() {
        PickerSelection::Connected(connected_matches[selected - 1].clone())
    } else {
        PickerSelection::Saved(sftp_hosts[selected - 1 - connected_matches.len()].clone())
    };
    let make_select_action = move |selection: PickerSelection| -> SftpAction {
        match (switch_tab_id.clone(), selection) {
            (Some(tab_id), PickerSelection::Local) => SftpAction::SwitchTabTarget {
                side,
                tab_id,
                target: SftpSwitchTarget::Local,
            },
            (Some(tab_id), PickerSelection::Connected(item)) => SftpAction::SwitchTabTarget {
                side,
                tab_id,
                target: SftpSwitchTarget::Host {
                    host: item.host,
                    source_session_id: Some(item.session_id),
                },
            },
            (Some(tab_id), PickerSelection::Saved(host)) => SftpAction::SwitchTabTarget {
                side,
                tab_id,
                target: SftpSwitchTarget::Host {
                    host,
                    source_session_id: None,
                },
            },
            (None, PickerSelection::Local) => SftpAction::OpenLocalTab(side),
            (None, PickerSelection::Connected(item)) => SftpAction::OpenConnectedHostTab {
                side,
                host: item.host,
                source_session_id: Some(item.session_id),
            },
            (None, PickerSelection::Saved(host)) => SftpAction::OpenHostTab { side, host },
        }
    };
    let local_action = make_select_action(PickerSelection::Local);
    let enter_action = make_select_action(selected_item);
    let switch_id_for_connected = (entry == HostPickerEntry::SwitchTab)
        .then(|| pane.active_tab_id.clone())
        .filter(|id| !id.is_empty());
    let switch_id_for_saved = switch_id_for_connected.clone();
    let on_enter = on_action.clone();
    let on_step = on_action.clone();

    div()
        .capture_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
            let delta = match event.keystroke.key.as_str() {
                "down" => 1, "up" => -1, _ => return,
            };
            cx.stop_propagation();
            window.prevent_default();
            on_step(view, SftpAction::HostPickerStep { delta, item_count: count }, window, cx);
        }))
        .w(px(276.0))
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(
            div()
                .px(px(6.0))
                .pt(px(2.0))
                .text_size(px(11.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(muted)
                .child(messages.text("sftp.picker.title")),
        )
        .child(
            SftpBoundInput::new(
                format!("sftp.host_picker.{p}"),
                query,
                messages.text("sftp.picker.searchPlaceholder"),
                &ui_tokens,
                cx,
                move |view, q, window, cx| {
                    on_search(view, SftpAction::SetHostPickerQuery(side, entry, q), window, cx);
                },
            )
            .size(NcInputSize::Compact)
            .leading_icon(IconName::Search)
            .cleanable(true)
            .auto_focus(true)
            .on_enter(cx, move |view, _, window, cx| {
                on_enter(view, enter_action.clone(), window, cx);
            }),
        )
        .child(
            div()
                .id(SharedString::from(format!("sftp-pick-local-{p}")))
                .when(selected == 0, |el| el.bg(hover_bg))
                .w_full()
                .px(px(8.0))
                .py(px(6.0))
                .rounded(px(RADIUS_SM))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .cursor_pointer()
                .text_color(fg)
                .hover(move |s| s.bg(hover_bg))
                .on_click(cx.listener(move |view, _, window, cx| {
                    on_local(view, local_action.clone(), window, cx);
                }))
                .child(
                    Icon::new(IconName::Monitor)
                        .size(px(14.0))
                        .text_color(rgb(EMERALD_400)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .child(messages.text("sftp.picker.local.title")),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(muted)
                                .child(messages.text("sftp.picker.local.desc")),
                        ),
                ),
        )
        .child(
            div()
                .h(px(1.0))
                .w_full()
                .my(px(2.0))
                .bg(tokens.border.alpha(0.5)),
        )
        .when(!connected_matches.is_empty(), |el| {
            let connected_count = connected_matches.len();
            el.child(
                div()
                    .id(SharedString::from(format!("sftp-pick-connected-section-{p}")))
                    .debug_selector(move || format!("sftp-pick-connected-section-{p}"))
                    .px(px(6.0))
                    .py(px(2.0))
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(muted)
                    .child(format!(
                        "{} ({connected_count})",
                        messages.text("sftp.picker.connected.section")
                    )),
            )
            .children(connected_matches.into_iter().enumerate().map(|(index, item)| {
                let on_host = on_action.clone();
                let id = item.host.id.clone();
                let label = item.host.label.clone();
                let subtitle = item.host.vault_card_subtitle();
                let action = match &switch_id_for_connected {
                    Some(tab_id) => SftpAction::SwitchTabTarget {
                        side,
                        tab_id: tab_id.clone(),
                        target: SftpSwitchTarget::Host {
                            host: item.host.clone(),
                            source_session_id: Some(item.session_id.clone()),
                        },
                    },
                    None => SftpAction::OpenConnectedHostTab {
                        side,
                        host: item.host.clone(),
                        source_session_id: Some(item.session_id.clone()),
                    },
                };
                div()
                    .id(SharedString::from(format!("sftp-pick-connected-{p}-{id}")))
                    .debug_selector(move || format!("sftp-pick-connected-{p}-{id}"))
                    .when(selected == index + 1, |el| el.bg(hover_bg))
                    .w_full()
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(px(RADIUS_SM))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .text_color(fg)
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        on_host(view, action.clone(), window, cx);
                    }))
                    .child(
                        div()
                            .relative()
                            .w(px(14.0))
                            .h(px(14.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::Server)
                                    .size(px(14.0))
                                    .text_color(rgb(EMERALD_400)),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .top(px(-1.0))
                                    .right(px(-1.0))
                                    .w(px(6.0))
                                    .h(px(6.0))
                                    .rounded(px(9999.0))
                                    .bg(rgb(EMERALD_400)),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(label),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .font_family(MONO_FONT_FAMILY)
                                    .text_size(px(10.5))
                                    .text_color(muted)
                                    .child(subtitle),
                            ),
                    )
            }))
        })
        .child(
            div()
                .px(px(6.0))
                .py(px(2.0))
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(muted)
                .child(format!("SSH Hosts ({})", sftp_hosts.len())),
        )
        .child(if sftp_hosts.is_empty() {
            div()
                .id(SharedString::from(format!("sftp-pick-hosts-scroll-{p}")))
                .max_h(px(HOST_SWITCHER_MAX_HEIGHT))
                .flex()
                .flex_col()
                .child(
                    div()
                        .px(px(8.0))
                        .py(px(10.0))
                        .text_size(px(11.5))
                        .text_color(muted)
                        .child(messages.text("sftp.picker.noMatch")),
                )
                .into_any_element()
        } else {
            let weak = cx.weak_entity();
            let on_host_action = on_action.clone();
            let dispatch: Rc<dyn Fn(SftpAction, &mut Window, &mut App)> =
                Rc::new(move |action, window, cx| {
                    let _ = weak.update(cx, |view, cx| on_host_action(view, action, window, cx));
                });
            let selected_host_index = selected
                .checked_sub(1 + connected_match_count)
                .filter(|&ix| ix < sftp_hosts.len());
            let items: Vec<HostSwitcherItem> = sftp_hosts
                .into_iter()
                .enumerate()
                .map(|(index, host)| {
                    let id = host.id.clone();
                    let label = host.label.clone();
                    let subtitle = host.vault_card_subtitle();
                    let is_selected = selected == 1 + connected_match_count + index;
                    let action = match &switch_id_for_saved {
                        Some(tab_id) => SftpAction::SwitchTabTarget {
                            side,
                            tab_id: tab_id.clone(),
                            target: SftpSwitchTarget::Host {
                                host,
                                source_session_id: None,
                            },
                        },
                        None => SftpAction::OpenHostTab { side, host },
                    };
                    HostSwitcherItem {
                        id: SharedString::from(format!("sftp-pick-host-{p}-{id}")),
                        label,
                        subtitle,
                        action,
                        is_selected,
                    }
                })
                .collect();
            VirtualHostSwitcherList {
                scroll_id: SharedString::from(format!("sftp-pick-hosts-scroll-{p}")),
                list_id: SharedString::from(format!("sftp-pick-hosts-uniform-{p}")),
                items: Rc::new(items),
                selected_host_index,
                fg,
                muted,
                hover_bg,
                dispatch,
            }
            .into_any_element()
        })
}

