use std::rc::Rc;

use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};

use super::*;
use netcatty_transport::plugin_host::HostViewContribution;

mod rows;
use self::rows::{
    flatten_quick_switcher_rows, render_quick_switcher_row, QuickSwitcherRowColors,
    QuickSwitcherVirtualState,
};

/// Resolve the target again at dispatch. A stale row may outlive a package
/// replacement, a change in visibility, or a lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginPaletteTarget {
    pub plugin: String,
    pub view: String,
    pub version: String,
    pub location: String,
}

impl PluginPaletteTarget {
    pub(crate) fn matches(&self, entry: &HostViewContribution) -> bool {
        self.plugin == entry.plugin_id && self.view == entry.view_id
            && self.version == entry.version && self.location == entry.location
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginPaletteItem {
    View {
        target: PluginPaletteTarget,
        title: String,
        subtitle: String,
        icon: String,
    },
    Command(Box<netcatty_transport::plugin_host::HostCommandContribution>),
}

impl PluginPaletteItem {
    pub(crate) fn enabled(&self) -> bool {
        match self {
            Self::View { .. } => true,
            Self::Command(command) => command.enabled,
        }
    }
}

pub(crate) fn append_plugin_palette(
    items: &mut Vec<QuickSwitcherItem>,
    query: &str,
    entries: &[HostViewContribution],
    commands: &[netcatty_transport::plugin_host::HostCommandContribution],
) {
    // Both lists follow the installed package order. Preserve menu and view
    // order within a package and place its commands before its views.
    let query = query.trim();
    let mut menus = commands.iter()
        .filter(|m| matches_search_query(query, &[&m.title, &m.category, &m.plugin_name]))
        .peekable();
    let command = |m: &netcatty_transport::plugin_host::HostCommandContribution|
        QuickSwitcherItem::Plugin(PluginPaletteItem::Command(Box::new(m.clone())));
    for entry in entries.iter()
        .filter(|entry| matches_search_query(query, &[&entry.title, &entry.plugin_name, &entry.view_id]))
    {
        while let Some(menu) = menus.next_if(|m| m.plugin_id <= entry.plugin_id) {
            items.push(command(menu));
        }
        items.push(QuickSwitcherItem::Plugin(PluginPaletteItem::View {
            target: PluginPaletteTarget {
                plugin: entry.plugin_id.clone(),
                view: entry.view_id.clone(),
                version: entry.version.clone(),
                location: entry.location.clone(),
            },
            title: entry.title.clone(),
            subtitle: entry.plugin_name.clone(),
            icon: entry.icon.clone(),
        }));
    }
    items.extend(menus.map(command));
}

/// Ordered selectable item inside `QuickSwitcher`, in the flat order of `QuickSwitcher.tsx`
/// `flatItems`, so rendering and `Up`/`Down`/`Enter` keyboard navigation stay synchronized.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuickSwitcherItem {
    DirectConnect {
        raw_query: String,
        protocol: HostProtocol,
    },
    OpenLocal,
    Shell(netcatty_transport::LocalShellInfo),
    BuiltInTab {
        tab_id: &'static str,
    },
    SelectTab {
        tab_id: String,
        title: String,
        address: String,
        kind: WorkTabKind,
        workspace: bool,
    },
    SelectHost {
        host_id: String,
    },
    Plugin(PluginPaletteItem),
    PaneMagnify {
        magnified: bool,
        title: String,
    },
}

/// `QuickSwitcher.tsx` header a row belongs to. Quick connect rows have none: they sit under
/// the header of the group they follow, or at the top when nothing else matches.
pub(super) fn quick_switcher_section(item: &QuickSwitcherItem) -> Option<&'static str> {
    match item {
        QuickSwitcherItem::DirectConnect { .. } => None,
        QuickSwitcherItem::SelectHost { .. } => Some("hosts"),
        QuickSwitcherItem::BuiltInTab { .. } | QuickSwitcherItem::SelectTab { .. } => Some("tabs"),
        QuickSwitcherItem::OpenLocal | QuickSwitcherItem::Shell(_) => Some("shells"),
        QuickSwitcherItem::PaneMagnify { .. } => Some("pane"),
        QuickSwitcherItem::Plugin(_) => Some("plugins"),
    }
}

/// Row index inside the scrolling list, counting the section headers above `selected`.
pub fn quick_switcher_visual_index(items: &[QuickSwitcherItem], selected: usize) -> usize {
    let mut headers = 0;
    let mut last = None;
    for (idx, item) in items.iter().enumerate() {
        if let Some(section) = quick_switcher_section(item) {
            if last != Some(section) {
                headers += 1;
                last = Some(section);
            }
        }
        if idx == selected {
            return idx + headers;
        }
    }
    selected + headers
}

#[cfg(test)]
/// Build the exact ordered list of navigable items for `QuickSwitcher`.
pub fn build_quick_switcher_items(
    query: &str,
    hosts: &[HostEntry],
    tabs: &[WorkTabItem],
    show_sftp_tab: bool,
) -> Vec<QuickSwitcherItem> {
    quick_switcher_catalog(query,hosts,tabs,show_sftp_tab,&[],None,&[], |_| None)
}

/// Mirrors `QuickSwitcher.tsx` `flatItems`: an address row leads only when nothing else
/// matches; matching hosts come next, then built-in tabs, open tabs and local shells.
pub fn quick_switcher_catalog(
    query: &str,
    hosts: &[HostEntry],
    tabs: &[WorkTabItem],
    show_sftp_tab: bool,
    shells: &[netcatty_transport::LocalShellInfo],
    pane_magnify: Option<(bool, String)>,
    workspace_titles: &[(String, String)],
    session_id: impl Fn(&str) -> Option<String>,
) -> Vec<QuickSwitcherItem> {
    let trimmed = query.trim();

    let quick_connect = is_switcher_quick_connect_input(trimmed).then(|| {
        let protocol = match trimmed.get(..6) {
            Some(prefix) if prefix.eq_ignore_ascii_case("rdp://") => HostProtocol::Rdp,
            Some(prefix) if prefix.eq_ignore_ascii_case("vnc://") => HostProtocol::Vnc,
            _ => HostProtocol::Ssh,
        };
        QuickSwitcherItem::DirectConnect {
            raw_query: trimmed.to_owned(),
            protocol,
        }
    });

    let host_rows: Vec<QuickSwitcherItem> = quick_switcher_host_matches(trimmed, hosts)
        .into_iter()
        .map(|host| QuickSwitcherItem::SelectHost { host_id: host.id.clone() })
        .collect();

    let mut builtin_tabs = Vec::new();
    if matches_search_query(trimmed, &["Vaults", "vault", "hosts", "connections"]) {
        builtin_tabs.push(QuickSwitcherItem::BuiltInTab { tab_id: VAULT_TAB_ID });
    }
    if show_sftp_tab && matches_search_query(trimmed, &["SFTP", "files", "transfer", "sftp"]) {
        builtin_tabs.push(QuickSwitcherItem::BuiltInTab { tab_id: SFTP_TAB_ID });
    }

    let mut workspace_rows: Vec<QuickSwitcherItem> = Vec::new();
    let mut tab_rows: Vec<QuickSwitcherItem> = Vec::new();
    // Electron passes sessions and workspaces here. Recordings remain
    // available from the strip and its overflow menu.
    for tab in tabs.iter().filter(|tab| tab.kind != WorkTabKind::Log) {
        if let Some((_, workspace_title)) = workspace_titles.iter().find(|(id, _)| id == &tab.id) {
            if matches_search_query(trimmed, &[workspace_title.as_str(), tab.id.as_str()]) {
                workspace_rows.push(QuickSwitcherItem::SelectTab {
                    tab_id: tab.id.clone(),
                    title: workspace_title.clone(),
                    address: String::new(),
                    kind: tab.kind,
                    workspace: true,
                });
            }
        } else if trimmed.is_empty() || matches_search_query(trimmed, &[
            tab.title.as_str(),
            tab.address.as_deref().unwrap_or(""),
            session_id(&tab.id).as_deref().unwrap_or(""),
            tab.id.as_str(),
        ]) {
            tab_rows.push(QuickSwitcherItem::SelectTab {
                tab_id: tab.id.clone(),
                title: tab.title.clone(),
                address: tab.address.clone().unwrap_or_default(),
                kind: tab.kind,
                workspace: false,
            });
        }
    }

    let shell_rows = quick_switcher_shell_matches(trimmed, shells);

    let has_tabs_section = !builtin_tabs.is_empty() || !workspace_rows.is_empty() || !tab_rows.is_empty();
    let quick_connect_leads = host_rows.is_empty() && !has_tabs_section;
    let mut items = Vec::new();
    if quick_connect_leads {
        items.extend(quick_connect.clone());
    }
    items.extend(host_rows.iter().cloned());
    if !host_rows.is_empty() {
        items.extend(quick_connect.clone());
    }
    items.extend(builtin_tabs);
    items.extend(workspace_rows);
    items.extend(tab_rows);
    if host_rows.is_empty() && has_tabs_section {
        items.extend(quick_connect);
    }
    if !shell_rows.is_empty() {
        items.extend(shell_rows.into_iter().map(|i| QuickSwitcherItem::Shell(shells[i].clone())));
    } else if trimmed.is_empty() {
        items.push(QuickSwitcherItem::OpenLocal);
    }
    if let Some((magnified, title)) = pane_magnify.filter(|(_, title)| {
        trimmed.is_empty() || matches_search_query(trimmed, &[title.as_str(), "pane", "magnify", "zoom"])
    }) {
        items.push(QuickSwitcherItem::PaneMagnify { magnified, title });
    }
    items
}

/// Electron `filterQuickSwitcherHosts`: an empty term keeps the vault order; otherwise hosts
/// matching `getHostSearchMatch` rank by score, then by label.
pub(crate) fn quick_switcher_host_matches<'a>(term: &str, hosts: &'a [HostEntry]) -> Vec<&'a HostEntry> {
    if term.is_empty() {
        // The UI stores hosts by group, while the overlay receives the
        // original vault array in Electron.
        let mut ordered = hosts.iter().collect::<Vec<_>>();
        ordered.sort_by_key(|host| host.vault_index);
        return ordered;
    }
    let picker_search = netcatty_domain::vault_search::VaultSearch::for_picker(term);
    let mut matches: Vec<(i64, &HostEntry)> = hosts
        .iter()
        .filter_map(|host| {
            let fields = netcatty_domain::host_search::HostSearchFields {
                label: &host.label,
                group: host.group.as_deref().unwrap_or(""),
                hostname: &host.hostname,
                tags: &host.tags,
            };
            netcatty_domain::host_search::host_search_match(term, &fields)
                .map(|m| (m.score, host))
                .or_else(|| {
                    // Retain workspace searches that match a user's login name.
                    picker_search.matches_fields(
                        fields.label,
                        fields.hostname,
                        host.group.as_deref(),
                        fields.tags,
                        &host.username,
                        None,
                    ).then_some((0, host))
                })
        })
        .collect();
    matches.sort_by(|(left_score, left), (right_score, right)| {
        right_score
            .cmp(left_score)
            .then_with(|| netcatty_domain::collation::compare(&left.label, &right.label))
            .then_with(|| left.vault_index.cmp(&right.vault_index))
    });
    matches.into_iter().map(|(_, host)| host).collect()
}

pub(crate) fn quick_switcher_shell_matches(
    term: &str,
    shells: &[netcatty_transport::LocalShellInfo],
) -> Vec<usize> {
    let mut matches: Vec<_> = shells.iter().enumerate()
        .filter(|(_, shell)| matches_search_query(term, &[&shell.name, &shell.id, &shell.path]))
        .map(|(i, _)| i)
        .collect();
    matches.sort_by_key(|&i| !shells[i].is_default);
    matches
}

/// Map a pointer X coordinate along a slider track to a clamped window opacity in `0.50..=1.00`.
pub fn opacity_from_slider_x(mouse_x: f32, track_left: f32, track_width: f32) -> f32 {
    if track_width <= 1.0 {
        return 1.0;
    }
    let ratio = ((mouse_x - track_left) / track_width).clamp(0.0, 1.0);
    let pct = (50.0 + ratio * 50.0).round();
    (pct / 100.0).clamp(0.50, 1.0)
}

#[cfg(test)]
/// Fuzzy-match helper for `QuickSwitcher`.
pub fn fuzzy_matches(query: &str, candidate: &str) -> bool {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    let c = candidate.to_ascii_lowercase();
    if c.contains(&q) {
        return true;
    }
    let mut chars = q.chars();
    let mut current = chars.next();
    for ch in c.chars() {
        if Some(ch) == current {
            current = chars.next();
            if current.is_none() {
                return true;
            }
        }
    }
    false
}

/// Protocol badge with `QuickSwitcher.tsx` metrics: `text-[10px] font-semibold leading-4
/// rounded-md border px-1.5 gap-0.5`.
pub(super) fn quick_switcher_protocol_badge(protocol: HostProtocol, companion: bool) -> AnyElement {
    let colors = protocol_colors(protocol);
    let label = if companion { format!("+{}", protocol.badge_label()) } else { protocol.badge_label().to_owned() };
    div()
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.))
        .h(px(16.))
        .px(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(colors.badge_border)
        .bg(colors.badge_bg)
        .text_color(colors.badge_fg)
        .text_size(px(10.))
        .font_weight(FontWeight::SEMIBOLD)
        .when(protocol.is_remote_desktop(), |el| {
            el.child(render_protocol_icon(protocol, 10.0, colors.badge_fg))
        })
        .child(label)
        .into_any_element()
}

/// `QuickSwitcher.tsx` section header: `h-8 items-end px-4 pb-1.5 text-xs font-medium`.
pub(super) fn quick_switcher_header(muted: Hsla, label: String) -> AnyElement {
    div()
        .h(px(32.))
        .px(px(16.))
        .pb(px(6.))
        .flex()
        .items_end()
        .flex_shrink_0()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(muted)
        .child(label)
        .into_any_element()
}

/// `QuickSwitcher.tsx` icon well: `h-6 w-6 shrink-0 items-center justify-center`.
pub(super) fn quick_switcher_icon_well() -> Div {
    div()
        .size(px(24.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
}

/// `QuickSwitcher` (configured shortcut or `+` button): real auto-focused `InputState` with live
/// search across hosts, open tabs, `parse_quick_connect` URIs and local shells, plus
/// `Up`/`Down`/`Enter`/`Esc` keyboard navigation. Metrics follow `QuickSwitcher.tsx`.
pub fn render_quick_switcher<V: 'static>(
    tokens: &NetcattyTokens,
    search_input: &Entity<InputState>,
    workspace_picker_open: bool,
    selected_index: usize,
    keyboard_navigating: bool,
    _scroll: &ScrollHandle,
    window: &mut Window,
    hosts: &[HostEntry],
    items: &[QuickSwitcherItem],
    on_action: impl Fn(&mut V, OverlayAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let labels = crate::chrome::i18n::Messages::current(cx);
    let host_menu = window.use_state(cx, |_, _| None::<(String, Point<Pixels>)>);
    let virtual_state = window.use_keyed_state("quick-switcher-virtual-list", cx, |_, _| {
        QuickSwitcherVirtualState::new()
    });
    let quick_key = crate::chrome::settings::font_zoom::quick_switch_label(cx).map(str::to_owned);
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let border = tokens.border;
    let hover_bg = tokens.muted.alpha(0.5);
    let thumb_bg = tokens.muted_foreground.alpha(0.38);
    let thumb_hover = tokens.muted_foreground.alpha(0.55);
    let row_colors = QuickSwitcherRowColors {
        fg,
        muted,
        primary: tokens.primary,
        primary_fg: tokens.primary_foreground,
        muted_bg: tokens.muted,
        selected_bg: crate::theme::composite_opaque_over(tokens.background, tokens.primary, 0.15),
        row_hover_bg: crate::theme::composite_opaque_over(tokens.background, tokens.muted, 0.5),
        resolved_mode: tokens.resolved_mode.as_gpui_mode(),
    };

    let on_backdrop = on_action.clone();
    let on_pointer = on_action.clone();
    let on_pointer_move = on_action.clone();
    let on_new_workspace = on_action.clone();
    let on_key = on_action.clone();
    let focus_border = tokens.primary;

    let (rows, selected_visual_row, fingerprint) =
        flatten_quick_switcher_rows(hosts, items, selected_index);
    let max_h = f32::from(super::super::top_picker::list_max_height(window));
    let mut total_h = 0.0_f32;
    let mut overflows = false;
    for row in &rows {
        total_h += row.height();
        if total_h > max_h {
            total_h = max_h;
            overflows = true;
            break;
        }
    }

    let list_state = virtual_state.update(cx, |st, _| {
        st.sync(rows.len(), fingerprint, selected_visual_row, selected_index == 0, keyboard_navigating)
    });

    let rows_rc = Rc::new(rows);
    let view_weak = cx.entity().downgrade();
    let row_action = on_action.clone();
    let row_host_menu = host_menu.clone();
    let list_el = list(list_state.clone(), move |ix, _window, cx| {
        let Some(entry) = rows_rc.get(ix) else {
            return div().into_any_element();
        };
        render_quick_switcher_row(
            entry,
            selected_index,
            keyboard_navigating,
            overflows,
            labels,
            row_colors,
            view_weak.clone(),
            row_host_menu.clone(),
            row_action.clone(),
            cx,
        )
    })
    .size_full();

    let panel = super::super::top_picker::panel("quick-switcher-dialog", "Quick Switcher", crate::ui_bridge::to_ui_tokens(tokens))
        .when(workspace_picker_open, |panel| {
            panel.capture_any_mouse_down(cx.listener(move |v, _, w, cx| {
                on_pointer(v, OverlayAction::QuickSwitcherPointerDown, w, cx);
            }))
        })
        .on_mouse_move(cx.listener(move |v, ev: &MouseMoveEvent, w, cx| {
            on_pointer_move(
                v,
                OverlayAction::QuickSwitcherPointerMove(f32::from(ev.position.x), f32::from(ev.position.y)),
                w,
                cx,
            );
        }))
        .on_key_down(cx.listener(move |v, ev: &KeyDownEvent, w, cx| {
            match ev.keystroke.key.as_str() {
                "up" => {
                    cx.stop_propagation();
                    on_key(v, OverlayAction::QuickSwitcherMoveSelection(-1), w, cx);
                }
                "down" => {
                    cx.stop_propagation();
                    on_key(v, OverlayAction::QuickSwitcherMoveSelection(1), w, cx);
                }
                "escape" => {
                    cx.stop_propagation();
                    on_key(v, OverlayAction::CloseAll, w, cx);
                }
                "enter" if ev.keystroke.modifiers.alt && !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.platform && !ev.keystroke.modifiers.shift => {
                    cx.stop_propagation();
                    on_key(v, OverlayAction::QuickSwitcherActivateAlternate, w, cx);
                }
                _ => {}
            }
        }))
        // `flex h-[57px] items-center gap-3 px-4 py-3 border-b border-border`
        .child(
            div()
                .id("quick-switcher-search-bar")
                .w_full()
                .h(px(57.))
                .flex_shrink_0()
                .px(px(16.))
                .border_b_1()
                .border_color(border)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.))
                .child(Icon::new(IconName::Search).size(px(16.)).text_color(muted))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .debug_selector(|| "qs-search-input".into())
                        .ml(px(-8.))
                        .child(Input::new(search_input).with_size(px(14.)).appearance(false)),
                )
                .when_some(quick_key.clone(), |header, key| {
                    header.child(
                        div()
                            .px(px(6.))
                            .py(px(2.))
                            .rounded(px(4.))
                            .bg(tokens.muted)
                            .font_family(MONO_FONT_FAMILY)
                            .text_size(px(11.))
                            .text_color(muted)
                            .child(key),
                    )
                }),
        )
        // `flex shrink-0 items-center gap-2 border-b border-border/60 px-4 py-2`
        .child(
            div()
                .w_full()
                .flex_shrink_0()
                .px(px(16.))
                .py(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .border_b_1()
                .border_color(border.alpha(0.6))
                .child(div().text_size(px(12.)).text_color(muted).child(labels.text("qs.jumpTo")))
                .when_some(quick_key, |row, key| {
                    row.child(
                        div()
                            .px(px(4.))
                            .py(px(2.))
                            .rounded(px(4.))
                            .bg(tokens.muted)
                            .font_family(MONO_FONT_FAMILY)
                            .text_size(px(10.))
                            .text_color(muted)
                            .child(key),
                    )
                })
                .child(div().flex_1())
                .child(
                    div()
                        .id("qs-new-workspace")
                        .debug_selector(|| "qs-new-workspace".into())
                        .role(Role::Button)
                        .aria_label(labels.text("qs.newWorkspace"))
                        .tab_index(0)
                        .focus(move |s| s.bg(hover_bg).text_color(fg).border_color(focus_border))
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .px(px(6.))
                        .py(px(2.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(border)
                        .text_size(px(11.))
                        .line_height(px(17.))
                        .text_color(muted)
                        .cursor_pointer()
                        .hover(move |h| h.bg(hover_bg).text_color(fg))
                        .child(Icon::new(IconName::Plus).size(px(11.)))
                        .child(labels.text("qs.newWorkspace"))
                        .on_click(cx.listener(move |v, event: &gpui_kit::ClickEvent, w, cx| {
                            if workspace_picker_open && event.is_keyboard() {
                                on_new_workspace(v, OverlayAction::QuickSwitcherPointerDown, w, cx);
                            }
                            on_new_workspace(v, OverlayAction::NewWorkspace, w, cx)
                        })),
                ),
        )
        // Virtual list metrics: `max-h-[min(360px,100vh-14rem)]`, rows and headers stacked with no gap.
        .child(
            div()
                .id("quick-switcher-list")
                .debug_selector(|| "quick-switcher-list".into())
                .role(Role::ListBox)
                .aria_label("Quick Switcher results")
                .relative()
                .w_full()
                .h(px(total_h))
                .min_h_0()
                .overflow_hidden()
                .when(total_h > 0.0, |el| el.child(list_el))
                .when(overflows, |el| {
                    el.child(
                        Scrollbar::vertical(&list_state)
                            .id("quick-switcher-scrollbar")
                            .mode(ScrollbarMode::Always)
                            .styles(move |styles| {
                                styles
                                    .track(|s| s.bg(Hsla::transparent_black()))
                                    .thumb(move |s| {
                                        s.bg(thumb_bg)
                                            .width(px(4.0))
                                            .inset(px(3.0))
                                            .radius(px(2.0))
                                    })
                                    .thumb_hover(move |s| s.bg(thumb_hover))
                                    .thumb_active(move |s| s.bg(thumb_hover))
                            }),
                    )
                }),
        );
    let menu = host_menu.read(cx).clone().map(|(host, anchor)| {
        use netcatty_ui::prelude::{NcContextMenu, NcContextMenuEntry};
        let entry = |id, key, action: OverlayAction| {
            let dispatch = on_action.clone();
            NcContextMenuEntry::item(id, labels.text(key))
                .on_click(cx.listener(move |v, _, w, cx| dispatch(v, action.clone(), w, cx)))
        };
        let mut connect = entry("qs-host-connect", "vault.hosts.connect", OverlayAction::QuickSwitcherSelectHost(host.clone()));
        if matches!(items.get(selected_index), Some(QuickSwitcherItem::SelectHost { host_id }) if host_id == &host) {
            connect = connect.with_shortcut("Enter");
        }
        let edit = entry("qs-host-edit", "terminal.layer.hostTree.editHost", OverlayAction::HostEdit(host));
        NcContextMenu::new("qs-host-menu", vec![connect, edit], &crate::ui_bridge::to_ui_tokens(tokens))
            .position(anchor.x.into(), anchor.y.into())
            .on_close(move |_, cx| host_menu.update(cx, |state, cx| {
                *state = None;
                cx.notify();
            }))
    });
    deferred(super::super::top_picker::frame(panel, cx.listener(move |v, _, w, cx| {
        on_backdrop(v, OverlayAction::CloseAll, w, cx);
    })).children(menu)).with_priority(Z_DIALOG)
}
