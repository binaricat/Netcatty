//! Left host tree sidebar (`TerminalHostTreeSidebar.tsx` + `TerminalHostTreeToolbar.tsx`).
//!
//! Default width: exactly 220px (`TERMINAL_HOST_TREE_DEFAULT_WIDTH`), with a 36px
//! top toolbar strip (`h-9`), registered search field, interactive
//! Tag Filter dropdown, 28px tree rows (`HOST_TREE_ROW_HEIGHT`), and a crisp 1px
//! right separator / resize gutter.

pub(crate) mod hover;
mod drawers;
mod rows;
pub mod toolbar;
use super::vault::{
    host_drag::{sidebar_row, DropTarget},
    VaultAction, VaultListItem,
};
use netcatty_domain::models::Host;
use std::collections::{BTreeSet, HashSet};

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_ui::prelude::{NcContextMenu, NcContextMenuEntry, RADIUS_MD};

use crate::chrome::distro_avatar::{render_host_distro_badge_with_override, AvatarSize};
use crate::model::{
    HostEntry, HostGroup, HOST_TREE_INDENT_STEP, HOST_TREE_ROW_HEIGHT, HOST_TREE_TOOLBAR_HEIGHT,
};
use crate::theme::NetcattyTokens;
use crate::ui_bridge::{
    resize_drag_handle, to_ui_tokens, ResizeLayoutGlobal,
    ResizeTarget, UiInputRegistry, WindowState,
};

pub(crate) mod motion;
pub const COLLAPSED_KEY: &str = "netcatty_terminal_host_tree_collapsed_v1";
pub const HOST_TREE_WIDTH_KEY: &str = "netcatty_terminal_host_tree_width_v1";
pub const HOST_TREE_SEARCH_INPUT_KEY: &str = "host-tree.search";

#[derive(Clone, Copy)]
pub enum ToolbarAction {
    CancelRename,
    NewHost,
    LocalShell,
    Close,
    Customize(toolbar::Change),
    NewGroup,
    Expand,
    Collapse,
}

/// Transient toolbar and filter choices belong to the tree in the originating window.
#[derive(Default, Clone)]
pub struct HostTreeUiState {
    search_motion: drawers::Motion,
    tags_motion: drawers::Motion,
    pub search_open: bool,
    pub tag_filter_open: bool,
    pub more_open: bool,
    root_menu: Option<Point<Pixels>>,
    customize: Option<Point<Pixels>>,
    subitem: Option<usize>,
    pub selected_tags: HashSet<String>,
}

impl HostTreeUiState {
    fn snapshot(owner: WindowId, cx: &App) -> Self {
        WindowState::<Self>::get(owner, cx).cloned().unwrap_or_default()
    }

    fn toggle_search(window: &mut Window, cx: &mut App) {
        let state = WindowState::<Self>::get_mut(window.window_handle().window_id(), cx);
        state.search_open = !state.search_open;
        state.tag_filter_open = false;
        state.more_open = false;
        if state.search_open {
            UiInputRegistry::ensure(
                HOST_TREE_SEARCH_INPUT_KEY,
                "",
                crate::chrome::i18n::Messages::current(cx).text("terminal.layer.hostTree.search"),
                window,
                cx,
            );
            UiInputRegistry::focus(HOST_TREE_SEARCH_INPUT_KEY, window, cx);
        }
        window.refresh();
    }

    fn toggle_tag_filter(window: &mut Window, cx: &mut App) {
        let state = WindowState::<Self>::get_mut(window.window_handle().window_id(), cx);
        state.tag_filter_open = !state.tag_filter_open;
        state.search_open = false;
        state.more_open = false;
        window.refresh();
    }

    fn toggle_more(window: &mut Window, cx: &mut App) {
        let state = WindowState::<Self>::get_mut(window.window_handle().window_id(), cx);
        state.more_open = !state.more_open;
        window.refresh();
    }

    fn toggle_tag(tag: String, window: &mut Window, cx: &mut App) {
        let state = WindowState::<Self>::get_mut(window.window_handle().window_id(), cx);
        if !state.selected_tags.remove(&tag) {
            state.selected_tags.insert(tag);
        }
        window.refresh();
    }

    fn clear_tags(window: &mut Window, cx: &mut App) {
        WindowState::<Self>::get_mut(window.window_handle().window_id(), cx).selected_tags.clear();
        window.refresh();
    }

    pub(crate) fn close_popovers(owner: WindowId, cx: &mut App) -> bool {
        let Some(state) = WindowState::<Self>::get_existing_mut(owner, cx) else { return false };
        if state.root_menu.take().is_some() {
            cx.refresh_windows();
            return true;
        }
        if !state.tag_filter_open && !state.more_open && state.customize.is_none() {
            return false;
        }
        state.customize = None;
        state.subitem = None;
        state.tag_filter_open = false;
        state.more_open = false;
        cx.refresh_windows();
        true
    }
}

fn collect_all_tags(groups: &[HostGroup], ungrouped_hosts: &[HostEntry]) -> Vec<String> {
    let mut tags = BTreeSet::new();
    for g in groups {
        for h in &g.hosts {
            for t in &h.tags {
                if !t.trim().is_empty() {
                    tags.insert(t.clone());
                }
            }
        }
    }
    for h in ungrouped_hosts {
        for t in &h.tags {
            if !t.trim().is_empty() {
                tags.insert(t.clone());
            }
        }
    }
    let mut sorted: Vec<_> = tags.into_iter().collect();
    sorted.sort_by(|a, b| netcatty_domain::collation::compare(a, b));
    sorted
}

#[allow(clippy::too_many_arguments)]
pub fn render_host_tree_sidebar<V: 'static>(
    window: &mut Window,
    tokens: &NetcattyTokens,
    viewport: &super::vault::host_viewport::HostViewport,
    sidebar_viewport: &super::vault::host_viewport::HostViewport,
    vault: Option<&netcatty_domain::models::SyncPayload>,
    toolbar_layout: &toolbar::Layout,
    groups: &[HostGroup],
    ungrouped_hosts: &[HostEntry],
    expanded_groups: &HashSet<String>,
    active_host_id: Option<&str>,
    on_toggle_group: impl Fn(&mut V, String, &mut Window, &mut Context<V>) + Clone + 'static,
    on_select_host: impl Fn(&mut V, String, &mut Window, &mut Context<V>) + Clone + 'static,
    on_desktop: impl Fn(&mut V, String, crate::model::HostProtocol, &mut Window, &mut Context<V>)
        + Clone
        + 'static,
    on_host_context_menu: impl Fn(&mut V, String, &mut Window, &mut Context<V>) + Clone + 'static,
    on_vault: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    on_tools: impl Fn(&mut V, ToolbarAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let input_owner = window.window_handle().window_id();
    let tree_ui = HostTreeUiState::snapshot(input_owner, cx);
    let live_query = UiInputRegistry::value(input_owner, HOST_TREE_SEARCH_INPUT_KEY, cx);
    let all_tags = collect_all_tags(groups, ungrouped_hosts);
    let can_reorder = live_query.trim().is_empty() && tree_ui.selected_tags.is_empty();
    let editing = viewport.inline_name.as_ref().and_then(|(i, _)| match i {
        super::vault::VaultListItem::Group(path) => Some(path.as_str()),
        _ => None,
    });
    let rows = rows::visible_rows(
        groups,
        ungrouped_hosts,
        vault.map_or(&[], |v| &v.hosts),
        vault.map_or(&[], |v| &v.custom_groups),
        vault.map_or(&[], |v| &v.group_configs),
        expanded_groups,
        &live_query,
        &tree_ui.selected_tags,
        editing,
    );
    let editor = viewport.inline_name.as_ref().and_then(|(item, field)| {
        let index = rows.iter().position(|row| match (row, item) {
            (rows::Row::Group { path, .. }, VaultListItem::Group(id)) => path == id,
            (rows::Row::Host { host, .. }, VaultListItem::Host(id)) => &host.id == id,
            _ => false,
        })?;
        let reveal = &sidebar_viewport.reveal_new_group;
        if reveal.get() == Some(field.entity_id()) {
            let scroll = &sidebar_viewport.scroll;
            let height = scroll.bounds().size.height;
            if height > px(0.) {
                let center = px(4. + (index as f32 + 0.5) * HOST_TREE_ROW_HEIGHT);
                scroll.set_offset(point(px(0.), height * 0.5 - center));
                reveal.set(None);
            }
        }
        Some(index)
    });
    let body = if rows.is_empty() {
        div()
            .w_full()
            .px(px(12.))
            .py(px(32.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .text_size(px(12.))
            .text_color(tokens.host_tree_muted)
            .child(Icon::new(IconName::Server).size(px(24.)).opacity(0.5))
            .child(crate::chrome::i18n::Messages::current(cx).text("terminal.layer.hostTree.empty"))
            .into_any_element()
    } else {
        sidebar_viewport
            .rows_with_editor(
                super::vault::host_viewport::Section::Tree,
                rows.len(),
                8,
                |_| HOST_TREE_ROW_HEIGHT,
                0.,
                editor,
                |i, cx| {
                    let element = match &rows[i] {
                        rows::Row::Group {
                            path,
                            name,
                            depth,
                            expanded,
                            has_children,
                        } => {
                            let target = path.clone();
                            let toggle = on_toggle_group.clone();
                            render_group_row(
                                path,
                                name,
                                *depth,
                                *expanded,
                                *has_children,
                                tokens,
                                viewport,
                                can_reorder,
                                on_vault.clone(),
                                move |v, w, cx| toggle(v, target.clone(), w, cx),
                                cx,
                            )
                            .into_any_element()
                        }
                        rows::Row::Host {
                            host,
                            domain,
                            depth,
                        } => {
                            let id = host.id.clone();
                            let ctx_id = id.clone();
                            let select = on_select_host.clone();
                            let menu = on_host_context_menu.clone();
                            render_host_row(
                                viewport,
                                host,
                                *domain,
                                *depth,
                                active_host_id == Some(id.as_str()),
                                tokens,
                                move |v, w, cx| select(v, id.clone(), w, cx),
                                move |v, w, cx| menu(v, ctx_id.clone(), w, cx),
                                on_desktop.clone(),
                                can_reorder,
                                on_vault.clone(),
                                cx,
                            )
                            .into_any_element()
                        }
                    };
                    if viewport.inline_name.is_none() || editor == Some(i) { return element; }
                    // Cancel before a different row takes focus and queues blur-save.
                    let action = on_tools.clone();
                    div().size_full().capture_any_mouse_down(cx.listener(move |v, _, w, cx| {
                        action(v, ToolbarAction::CancelRename, w, cx);
                    })).child(element).into_any_element()
                },
                cx,
            )
            .into_any_element()
    };

    let resize_state = ResizeLayoutGlobal::snapshot(input_owner, cx);
    let live_tree_w = resize_state.dims.host_tree_width;
    let is_tree_dragging = resize_state
        .active_drag
        .is_some_and(|d| d.target == ResizeTarget::HostTree);

    div()
        .id("terminal-host-tree-sidebar")
        .debug_selector(|| "terminal-host-tree-sidebar".into())
        .relative()
        .w(px(live_tree_w))
        .h_full()
        .flex_shrink_0()
        .bg(tokens.host_tree_bg)
        .text_color(tokens.host_tree_fg)
        .flex()
        .flex_row()
        .overflow_hidden()
        .child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                // 36px top toolbar strip (TerminalHostTreeToolbar.tsx)
                .child(toolbar::render(input_owner,
                    tokens,
                    &tree_ui,
                    toolbar_layout,
                    can_reorder && !groups.is_empty(),
                    on_tools.clone(),
                    cx,
                ))
                .child(drawers::render(input_owner, tokens, &all_tags, &live_query, window, cx))
                // Scrollable host tree body
                .child(
                    div()
                        .id("terminal-host-tree-content")
                        .debug_selector(|| "terminal-host-tree-content".into())
                        // Host and group rows consume right-clicks before they
                        // bubble here. The empty-state illustration is blank space too.
                        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            let state = WindowState::<HostTreeUiState>::get_mut(input_owner, cx);
                            state.more_open = false;
                            state.customize = None;
                            state.subitem = None;
                            state.root_menu = Some(event.position);
                            window.refresh();
                        })
                        .track_scroll(&sidebar_viewport.scroll)
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .py(px(4.0))
                        .pr(px(1.))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .child(body)
                        .child(
                            sidebar_row(
                                div()
                                    .id("sidebar-drop-root")
                                    .debug_selector(|| "sidebar-drop-root".into()),
                                DropTarget::Root,
                                None,
                                can_reorder,
                                tokens,
                                on_vault.clone(),
                                cx,
                            )
                            .w_full()
                            .flex_1()
                            .min_h(px(8.)),
                        ),
                ),
        )
        .when_some(tree_ui.root_menu, |tree, pos| {
            let dismiss = move |window: &mut Window, cx: &mut App| {
                WindowState::<HostTreeUiState>::get_mut(input_owner, cx).root_menu = None;
                window.refresh();
            };
            let label = crate::chrome::i18n::Messages::current(cx).text("terminal.layer.hostTree.newHost");
            let create = NcContextMenuEntry::item("sidebar-root-new-host", label)
                .with_icon(IconName::Plus)
                .on_click(cx.listener(move |view, _, window, cx| {
                    dismiss(window, cx);
                    on_tools(view, ToolbarAction::NewHost, window, cx);
                }));
            tree.child(
                NcContextMenu::new("terminal-host-tree-root-context", vec![create], &to_ui_tokens(tokens))
                    .standard_rows(16.).min_w(128.)
                    .position(pos.x.into(), pos.y.into())
                    .on_close(dismiss),
            )
        })
        // Overlay the hit area so the toolbar border reaches the adjacent panel.
        .child(
            resize_drag_handle("terminal-host-tree-resize-gutter", ResizeTarget::HostTree, live_tree_w, 1280.)
                .absolute()
                .right_0()
                .top_0()
                .h_full()
                .w(px(6.))
                .border_r_1()
                .border_color(tokens.host_tree_separator)
                .hover(|style| style.border_r(px(2.)))
                .when(is_tree_dragging, |handle| {
                    handle.border_r(px(2.)).border_color(tokens.primary.alpha(0.85))
                }),
        )
}

fn render_toolbar_icon_btn(
    id: &'static str,
    icon: IconName,
    active: bool,
    muted: Hsla,
    fg: Hsla,
) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .w(px(24.0))
        .h(px(24.0))
        .flex_shrink_0()
        .when(id != "host-tree-local-shell", |b| b.rounded(px(RADIUS_MD)))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(active, |this| this.text_color(fg))
        .when(!active, |this| {
            this.text_color(muted).hover(move |s| s.text_color(fg))
        })
        .child(Icon::new(icon).size(px(14.0)))
}

fn render_group_row<V: 'static>(
    path: &str,
    name: &str,
    depth: usize,
    is_expanded: bool,
    has_children: bool,
    tokens: &NetcattyTokens,
    viewport: &super::vault::host_viewport::HostViewport,
    can_reorder: bool,
    on_vault: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    on_click: impl Fn(&mut V, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let hover_bg = tokens.host_tree_row_hover;
    let chevron = if is_expanded {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    };
    let folder_icon = if is_expanded {
        IconName::FolderOpen
    } else {
        IconName::Folder
    };

    let selector = format!("sidebar-group-{path}");
    let key = on_click.clone();
    let menu_path = path.to_owned();
    let editing = viewport
        .inline_name
        .as_ref()
        .is_some_and(|(item, _)| matches!(item,super::vault::VaultListItem::Group(p) if p==path));
    sidebar_row(
        div().id(SharedString::from(selector.clone())),
        DropTarget::Item(VaultListItem::Group(path.to_owned())),
        (can_reorder && !editing).then(|| name.to_owned()),
        can_reorder && !editing,
        tokens,
        on_vault,
        cx,
    )
    .debug_selector(move || selector.clone())
    .role(Role::Button)
    .aria_label(name.to_owned())
    .focusable()
    .tab_index(0)
    .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
        if !editing && matches!(e.keystroke.key.as_str(), "enter" | "space") {
            cx.stop_propagation();
            w.prevent_default();
            key(v, w, cx);
        }
    }))
    .w_full()
    .h(px(HOST_TREE_ROW_HEIGHT))
    .pl(px(depth as f32 * HOST_TREE_INDENT_STEP + 8.))
    .pr(px(8.0))
    .gap(px(4.0))
    .flex()
    .flex_row()
    .items_center()
    .cursor_pointer()
    .hover(move |s| s.bg(hover_bg))
    .on_mouse_down(MouseButton::Right, move |ev, window, cx| {
        window.prevent_default();
        cx.stop_propagation();
        super::vault::VaultUiOverlayState::update(window.window_handle().window_id(), cx, |s| {
            s.group_menu = Some((menu_path.clone(), ev.position))
        });
    })
    .on_click(cx.listener(move |view, _, window, cx| {
        if !editing {
            on_click(view, window, cx);
        }
    }))
    .child(
        div()
            .w(px(16.0))
            .h(px(20.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                Icon::new(chevron)
                    .opacity(if has_children { 1. } else { 0. })
                    .size(px(14.0))
                    .text_color(tokens.host_tree_muted),
            ),
    )
    .child(
        Icon::new(folder_icon)
            .size(px(14.0))
            .text_color(tokens.host_tree_folder_fg),
    )
    .child(
        div()
            .min_w_0()
            .flex_1()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_size(px(14.0))
            .line_height(px(20.))
            .font_weight(FontWeight::NORMAL)
            .text_color(tokens.host_tree_fg)
            .child(
                viewport
                    .name_field(&super::vault::VaultListItem::Group(path.to_owned()), tokens)
                    .unwrap_or_else(|| name.to_owned().into_any_element()),
            ),
    )
}

fn render_host_row<V: 'static>(
    viewport: &super::vault::host_viewport::HostViewport,
    host: &HostEntry,
    domain: Option<&Host>,
    depth: usize,
    is_active: bool,
    tokens: &NetcattyTokens,
    on_click: impl Fn(&mut V, &mut Window, &mut Context<V>) + Clone + 'static,
    on_context_menu: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    on_desktop: impl Fn(&mut V, String, crate::model::HostProtocol, &mut Window, &mut Context<V>)
        + Clone
        + 'static,
    can_reorder: bool,
    on_vault: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let companions = domain
        .map(crate::chrome::protocol_visuals::CompanionDesktops::from_host)
        .unwrap_or_default();
    let hover_bg = tokens.host_tree_row_hover;
    let indent_left = (depth as f32) * HOST_TREE_INDENT_STEP + 8.0;

    let selector = format!("sidebar-host-{}", host.id);
    let key = on_click.clone();
    let editing = viewport
        .inline_name
        .as_ref()
        .is_some_and(|(item, _)| item == &super::vault::VaultListItem::Host(host.id.clone()));
    let row = super::vault::host_drag::sidebar_host_row(
        host.group.as_deref(),
        is_active,
        div().id(SharedString::from(selector.clone())),
        DropTarget::Item(VaultListItem::Host(host.id.clone())),
        (!editing).then(|| host.label.clone()),
        can_reorder && !editing,
        tokens,
        on_vault,
        cx,
    )
    .debug_selector(move || selector.clone())
    .role(Role::Button)
    .aria_label(host.label.clone())
    .focusable()
    .tab_index(0)
    .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
        if !editing && matches!(e.keystroke.key.as_str(), "enter" | "space") {
            cx.stop_propagation();
            w.prevent_default();
            key(v, w, cx);
        }
    }))
    .w_full()
    .h(px(HOST_TREE_ROW_HEIGHT))
    .pl(px(indent_left))
    .pr(px(8.0))
    .gap(px(4.0))
    .flex()
    .flex_row()
    .items_center()
    .cursor_pointer()
    .when(is_active, |this| {
        this.bg(tokens.host_tree_row_active)
    })
    .when(!is_active, |this| this.hover(move |s| s.bg(hover_bg)))
    .on_mouse_down(
        MouseButton::Right,
        cx.listener(move |view, _, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
            on_context_menu(view, window, cx);
        }),
    )
    .on_click(cx.listener(move |view, ev: &ClickEvent, window, cx| {
        if !editing && ev.click_count() == 2 {
            on_click(view, window, cx);
        }
    }))
    .child(div().w(px(16.)).flex_shrink_0())
    .child(render_host_distro_badge_with_override(
        Some(host.distro.as_str()),
        Some(host.protocol.as_str()),
        domain.and_then(crate::shell::host_avatar_override),
        AvatarSize::Xs,
    ))
    .child(
        div()
            .min_w_0()
            .flex_1()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_size(px(14.))
            .line_height(px(20.))
            .font_weight(FontWeight::NORMAL)
            .text_color(tokens.host_tree_fg)
            .child(
                viewport
                    .name_field(&super::vault::VaultListItem::Host(host.id.clone()), tokens)
                    .unwrap_or_else(|| host.label.clone().into_any_element()),
            ),
    )
    .when(
        host.protocol.is_remote_desktop() || companions.any(),
        |row| {
            row.child(crate::chrome::protocol_visuals::terminal_tree_badges(
                host.protocol,
                companions,
                &host.id,
                to_ui_tokens(tokens).is_dark,
                on_desktop,
                cx,
            ))
        },
    )
    .when(
        !host.protocol.is_remote_desktop()
            && !companions.any()
            && host.protocol != crate::model::HostProtocol::Ssh,
        |row| {
            row.child(
                div()
                    .text_size(px(10.))
                    .text_color(tokens.host_tree_muted)
                    .opacity(0.7)
                    .child(host.protocol.as_str().to_ascii_uppercase()),
            )
        },
    );
    viewport
        .sidebar_hover
        .attach(row, host, domain, tokens, editing, cx)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::rows::{visible_rows, Row};
    use crate::model::{HostEntry, HostGroup, HostProtocol};

    fn make_host(id: &str, label: &str, hostname: &str, tags: &[&str]) -> HostEntry {
        HostEntry {
            group: None,
            companion_rdp: false,
            companion_vnc: false,
            vault_index: usize::MAX,
            notes: None,
            avatar: None,
            id: id.into(),
            label: label.into(),
            hostname: hostname.into(),
            port: 22,
            username: "ops".into(),
            distro: "ubuntu".into(),
            protocol: HostProtocol::Ssh,
            tags: tags.iter().map(|s| (*s).to_string()).collect(),
            domain: None,
            local_shell_name: None,
            created_at: 1000,
        }
    }

    #[test]
    fn filter_host_tree_keeps_protocol_text_literal_and_searches_projected_notes() {
        use netcatty_domain::models::Host;

        let mut hosts = [
            make_host("a", "Plain", "a.test", &[]),
            make_host("b", "proto:ssh rack", "b.test", &[]),
            make_host("c", "Other", "c.test", &[]),
        ];
        hosts[1].protocol = HostProtocol::Rdp;
        hosts[2].notes = Some("maintenance window".into());
        let stored: Vec<Host> = hosts.iter().map(|h| serde_json::from_value(serde_json::json!({
            "id": h.id, "label": h.label, "hostname": h.hostname,
            "protocol": h.protocol.as_str(), "notes": h.notes, "username": h.username,
        })).unwrap()).collect();
        for records in [stored.as_slice(), &[]] {
            let find = |q| visible_rows(
                &[], &hosts, records, &[], &[], &HashSet::new(), q, &HashSet::new(), None,
            );
            assert!(matches!(&find("proto:ssh")[..], [Row::Host { host, .. }] if host.id == "b"));
            assert!(find("proto:rdp").is_empty());
            assert!(matches!(&find("maintenance")[..], [Row::Host { host, .. }] if host.id == "c"));
            assert_eq!(find("ops").len(), 3);
        }
    }

    #[test]
    fn filter_host_tree_matches_query_and_tags() {
        let groups = vec![HostGroup {
            path: "Production".into(),
            name: "Production".into(),
            default_expanded: true,
            hosts: vec![
                make_host("h1", "prod-eu-01", "10.0.0.1", &["prod", "eu"]),
                make_host("h2", "prod-us-01", "10.0.0.2", &["prod", "us"]),
            ],
        }];
        let ungrouped = vec![make_host("h3", "dev-box", "192.168.1.5", &["dev"])];

        let rows = visible_rows(
            &groups,
            &ungrouped,
            &[],
            &[],
            &[],
            &HashSet::new(),
            "eu",
            &HashSet::new(),
            None,
        );
        assert!(matches!(&rows[..], [Row::Group{..}, Row::Host{host,..}] if host.id=="h1"));

        let mut tags = HashSet::new();
        tags.insert("dev".to_string());
        let rows = visible_rows(&groups, &ungrouped, &[], &[], &[], &HashSet::new(), "", &tags, None);
        assert!(matches!(&rows[..], [Row::Host{host,..}] if host.id=="h3"));
    }
}
