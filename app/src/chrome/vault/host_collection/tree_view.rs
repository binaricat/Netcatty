use super::*;
use netcatty_ui::controls::text_with_overflow_tooltip;

pub(super) const TREE_ROOT_LEFT_PADDING: f32 = 4.0;
pub(super) const TREE_CHECKBOX_WIDTH: f32 = 16.0;
pub(super) const TREE_CHECKBOX_GAP: f32 = 8.0;
pub(super) const TREE_DEPTH_INDENT_STEP: f32 = 16.0;

/// Reserve HostTreeView's empty checkbox slot without adding a hit target.
pub(crate) fn tree_host_row_left_padding(depth: usize, multi_select_mode: bool) -> f32 {
    let slot = if multi_select_mode { 0.0 } else { TREE_CHECKBOX_WIDTH + TREE_CHECKBOX_GAP };
    TREE_ROOT_LEFT_PADDING + depth as f32 * TREE_DEPTH_INDENT_STEP + slot
}

pub(super) fn ordered_tree_groups<'a>(
    children: &'a BTreeMap<String, netcatty_domain::host_tree::HostGroupNode>,
    sort_mode: VaultSortMode,
    order: &HashMap<String, usize>,
) -> Vec<&'a netcatty_domain::host_tree::HostGroupNode> {
    let mut nodes: Vec<_> = children.values().collect();
    match sort_mode {
        VaultSortMode::Manual => nodes.sort_by_key(|n| order.get(&n.path).copied().unwrap_or(usize::MAX)),
        VaultSortMode::Za => nodes.sort_by(|a,b| compare(&b.name,&a.name)),
        _ => nodes.sort_by(|a,b| compare(&a.name,&b.name)),
    }
    nodes
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TreePosition {
    depth: usize,
    index: usize,
    size: usize,
}

// Number each sibling set before flattening it. Expanded descendants and
// virtual viewport boundaries must not affect the positions of later siblings.
fn push_siblings<T>(
    stack: &mut Vec<(T, TreePosition)>,
    depth: usize,
    groups: Vec<T>,
    hosts: Vec<T>,
) {
    let size = groups.len() + hosts.len();
    let start = stack.len();
    for (index, row) in groups.into_iter().chain(hosts).enumerate() {
        stack.push((row, TreePosition { depth, index: index + 1, size }));
    }
    stack[start..].reverse();
}

/// Official `HostTreeView` (`40px` rows, `DistroAvatar` `AvatarSize::Tree` 24x24,
/// Expand All / Collapse All bar, official RDP/VNC protocol badges).
#[allow(clippy::too_many_arguments)]
pub(super) fn render_host_tree_view<V: 'static>(
    keyboard: Option<&mut navigation::Navigation>,
    checkbox_focus: Option<&VaultListItem>,
    tokens: &NetcattyTokens,
    custom_groups: &[String],
    tree_hosts: &[netcatty_domain::models::Host],
    group_configs: &[netcatty_domain::models::GroupConfig],
    managed_groups: &HashSet<String>,
    viewport: &HostViewport,
    filtered_hosts: &[HostWithGroup<'_>],
    host_meta: &HashMap<String, HostCardMeta>,
    sort_mode: VaultSortMode,
    has_filters: bool,
    expanded_paths: &HashSet<String>,
    selected_groups: &HashSet<String>,
    multi_select_mode: bool,
    selected_host_ids: &host_drag::HostSelection,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    use netcatty_domain::host_tree::{HostGroupNode, HostGroupTree};
    use netcatty_domain::host_tree::order::{group_sibling_ranks, TreeSurface};
    let custom = if has_filters { &[][..] } else { custom_groups };
    let tree = HostGroupTree::from_grouped_ids(
        filtered_hosts.iter().map(|h| (h.host.id.as_str(), h.group_name)),
        custom.iter().map(String::as_str),
    );
    let hosts: HashMap<_, _> = filtered_hosts.iter().map(|h| (h.host.id.as_str(), h)).collect();
    let group_order = if sort_mode == VaultSortMode::Manual {
        group_sibling_ranks(custom, group_configs, filtered_hosts.iter().filter_map(|h| h.group_name), TreeSurface::Vault)
    } else {
        HashMap::new()
    };
    enum TreeRow<'a> {
        Group(&'a HostGroupNode),
        Host(&'a HostEntry),
    }
    fn group_rows<'a>(
        children: &'a BTreeMap<String, HostGroupNode>,
        sort_mode: VaultSortMode,
        group_order: &HashMap<String, usize>,
    ) -> Vec<TreeRow<'a>> {
        ordered_tree_groups(children, sort_mode, group_order)
            .into_iter().map(TreeRow::Group).collect()
    }
    let host_rows = |ids: &[String]| {
        let mut items: Vec<_> = ids.iter().filter_map(|id| hosts.get(id.as_str()).copied().cloned()).collect();
        sort_hosts(&mut items, sort_mode);
        items.into_iter().map(|h| TreeRow::Host(h.host)).collect::<Vec<_>>()
    };
    let visible_groups_count = tree.root_children.len();
    let mut stack = Vec::new();
    push_siblings(
        &mut stack, 0,
        group_rows(&tree.root_children, sort_mode, &group_order),
        host_rows(&tree.ungrouped_host_ids),
    );
    let mut rows = Vec::new();
    while let Some((item, pos)) = stack.pop() {
        if let TreeRow::Group(group) = &item {
            if expanded_paths.contains(&group.path) {
                push_siblings(
                    &mut stack, pos.depth + 1,
                    group_rows(&group.children, sort_mode, &group_order),
                    host_rows(&group.host_ids),
                );
            }
        }
        rows.push((item, pos));
    }
    if let Some(nav) = keyboard {
        for (row, pos) in &rows {
            match row {
                TreeRow::Group(group) => nav.tree(VaultListItem::Group(group.path.clone()), pos.depth,
                    (!group.children.is_empty() || !group.host_ids.is_empty()).then(|| expanded_paths.contains(&group.path))),
                TreeRow::Host(host) => nav.tree(VaultListItem::Host(host.id.clone()), pos.depth, None),
            }
        }
    }
    let body = if rows.is_empty() {
        render_empty_tree_state(tokens, crate::chrome::i18n::Messages::current(cx)).into_any_element()
    } else {
        viewport.rows(Section::Tree, rows.len(), 10, |_|40., 0., |index,cx|match &rows[index] {
            (TreeRow::Group(group), pos) => render_vault_tree_group_row(tokens, viewport, group, indicators::group_note(group_configs,&group.path), *pos, managed_groups.contains(&group.path), selected_groups.contains(&group.path), matches!(checkbox_focus, Some(VaultListItem::Group(path)) if path == &group.path), multi_select_mode, expanded_paths.contains(&group.path), on_action.clone(), cx).into_any_element(),
            (TreeRow::Host(host), pos) => {
                let meta = host_meta.get(&host.id).copied().unwrap_or_default();
                let source = tree_hosts.get(meta.original_index).filter(|h| h.id == host.id);
                render_vault_tree_host_row(
                    tokens, viewport, host, tree_subtitle(host, source, group_configs), meta,
                    *pos, false, matches!(checkbox_focus, Some(VaultListItem::Host(id)) if id == &host.id), multi_select_mode, selected_host_ids, on_action.clone(), cx,
                ).into_any_element()
            }
        }, cx)
        .id("vault-host-tree-items")
        .role(Role::Tree)
        .aria_label(crate::chrome::i18n::Messages::current(cx).text("vault.nav.hosts"))
        .into_any_element()
    };

    let on_expand_all = on_action.clone();
    let on_collapse_all = on_action;
    let hover_bg = tokens.secondary.alpha(0.75);
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(4.0))
        // Official Expand All / Collapse All bar (`HostTreeView.tsx:1262-1283`)
        .when(visible_groups_count > 0, |this| {
            this.child(
                div()
                    .w_full()
                    .mb(px(8.0))
                    .pb(px(8.0))
                    .border_b_1()
                    .border_color(tokens.border.alpha(0.30))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("vault-tree-expand-all")
                            .debug_selector(|| "vault-tree-expand-all".into())
                            .h(px(28.0))
                            .px(px(8.0))
                            .rounded(px(8.4))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(muted)
                            .hover(move |s| s.bg(hover_bg).text_color(fg))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                on_expand_all(
                                    view,
                                    VaultAction::ExpandAllTreeGroups,
                                    window,
                                    cx,
                                );
                            }))
                            .child(Icon::new(IconName::Expand).size(px(12.0)))
                            .child(crate::chrome::i18n::Messages::current(cx).text("vault.tree.expandAll")),
                    )
                    .child(
                        div()
                            .id("vault-tree-collapse-all")
                            .debug_selector(|| "vault-tree-collapse-all".into())
                            .h(px(28.0))
                            .px(px(8.0))
                            .rounded(px(8.4))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(muted)
                            .hover(move |s| s.bg(hover_bg).text_color(fg))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                on_collapse_all(
                                    view,
                                    VaultAction::CollapseAllTreeGroups,
                                    window,
                                    cx,
                                );
                            }))
                            .child(Icon::new(IconName::Minimize2).size(px(12.0)))
                            .child(crate::chrome::i18n::Messages::current(cx).text("vault.tree.collapseAll")),
                    ),
            )
        })
        .child(body)
}

#[allow(clippy::too_many_arguments)]
fn render_vault_tree_group_row<V: 'static>(
    tokens: &NetcattyTokens, viewport: &HostViewport,
    group: &netcatty_domain::host_tree::HostGroupNode,
    notes: Option<&str>,
    pos: TreePosition,
    managed: bool,
    selected: bool,
    focused: bool,
    multi_select_mode: bool,
    is_expanded: bool,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let group_path = group.path.clone();
    let host_count = group.total_host_count;
    let row_group=SharedString::from(format!("group-row-{}",group.path));
    let edit=on_action.clone();
    let menu_path=group.path.clone();
    let highlight = viewport.move_highlight(&group.path, tokens);
    let hover_bg = highlight.unwrap_or_else(|| tokens.secondary.alpha(0.60));
    let chevron = if is_expanded {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    };
    let folder = if is_expanded {
        IconName::FolderOpen
    } else {
        IconName::Folder
    };

    host_drag::row(div().id(SharedString::from(format!("vault-tree-group-{}",group.path))),
        DropTarget::Item(VaultListItem::Group(group.path.clone())), (!multi_select_mode).then(||group.name.clone()), None,
        false,tokens,on_action.clone(),cx)
        .when(focused, |row| row.relative().child(
            div().absolute().inset_0().rounded(px(6.4)).border_1().border_color(tokens.primary)
        ))
        .role(Role::TreeItem)
        .aria_level(pos.depth + 1)
        .aria_position_in_set(pos.index)
        .aria_size_of_set(pos.size)
        .aria_label(group.name.clone())
        .aria_selected(selected)
        .when(!group.children.is_empty() || !group.host_ids.is_empty(), |row| row.aria_expanded(is_expanded))
        .debug_selector({let name=format!("vault-tree-group-{}",group.path);move||name})
        .on_mouse_down(MouseButton::Right,move|ev,window,cx|{
            cx.stop_propagation();
            super::super::VaultUiOverlayState::update(window.window_handle().window_id(), cx,|s|s.group_menu=Some((menu_path.clone(),ev.position)));
            cx.refresh_windows();
        })
        .group(row_group.clone())
        .w_full()
        .h(px(28.))
        .pl(px(TREE_ROOT_LEFT_PADDING + pos.depth as f32 * TREE_DEPTH_INDENT_STEP))
        .pr(px(8.0))
        .rounded(px(6.4))
        .flex()
        .flex_row()
        .items_center()
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .when(selected, |row| row.bg(hover_bg))
        .when_some(highlight, |row, color| row.bg(color))
        .on_click(cx.listener(move |view, _, window, cx| {
            cx.stop_propagation();
            on_action(view, VaultAction::ClickItem(VaultListItem::Group(group_path.clone())), window, cx);
        }))
        // Chevron slot (`w-4 mr-1`)
        .child(
            div()
                .w(px(16.0))
                .mr(px(4.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .when(!group.children.is_empty() || !group.host_ids.is_empty(), |slot| slot.child(
                    Icon::new(chevron)
                        .size(px(14.0))
                        .text_color(tokens.muted_foreground),
                )),
        )
        // Folder icon or multi-select checkbox (`HostTreeView.tsx:582-596`)
        .child(
            div()
                .mr(px(8.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .child(if multi_select_mode {
                    Icon::new(if selected {
                        IconName::SquareCheck
                    } else {
                        IconName::Square
                    })
                    .size(px(16.0))
                    .text_color(if selected {
                        tokens.primary
                    } else {
                        tokens.muted_foreground
                    })
                } else {
                    Icon::new(folder)
                        .size(px(18.0))
                        .text_color(tokens.foreground.alpha(0.85))
                }),
        )
        // Group name
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tokens.foreground)
                .child(viewport.name_field(&VaultListItem::Group(group.path.clone()),tokens).unwrap_or_else(||group.name.clone().into_any_element())),
        )
        // Managed badge chip (`HostTreeView.tsx:575-580`)
        .when(managed, |this| {
            this.child(
                div()
                    .mr(px(4.0))
                    .flex_shrink_0()
                    .px(px(6.0))
                    .py(px(1.0))
                    .rounded(px(4.0))
                    .bg(tokens.primary.alpha(0.15))
                    .text_size(px(10.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.primary)
                    .child("Managed"),
            )
        })
        .children(indicators::note(tokens,&group.path,notes,true))
        // Host count pill
        .when(host_count > 0, |this| {
            this.child(
                div()
                    .flex_shrink_0()
                    .px(px(6.0))
                    .py(px(1.0))
                    .rounded(px(9999.0))
                    .border_1()
                    .border_color(tokens.border)
                    .bg(tokens.background.alpha(0.50))
                    .text_size(px(10.0))
                    .text_color(tokens.muted_foreground)
                    .child(host_count.to_string()),
            )
        })
        .when(!multi_select_mode, |row| {
            row.child(group_edit_button(tokens, &group.path, true, row_group, edit, cx))
        })
}

pub(super) fn tree_subtitle(
    row: &HostEntry,
    source: Option<&netcatty_domain::models::Host>,
    groups: &[netcatty_domain::models::GroupConfig],
) -> String {
    if row.protocol == HostProtocol::Serial {
        // Electron mirrors baud into port, which may exceed HostEntry's u16.
        let baud = source.and_then(|host| {
            host.port.map(u32::from).or_else(|| host.serial_config.as_ref().map(|c| c.baud_rate))
        }).or_else(|| (row.port != 0).then_some(u32::from(row.port))).unwrap_or(22);
        return format!("{}@{}:{baud}", row.username.trim(), row.hostname);
    }
    let Some(host) = source.filter(|_| row.protocol == HostProtocol::Telnet) else {
        return row.vault_tree_subtitle();
    };
    // Keep inherited and protocol-specific values out of the editable HostEntry.
    let effective = netcatty_domain::host_tree::resolve_effective_host(host, groups, None).host;
    let user = effective.telnet_username.as_deref().unwrap_or(&effective.username).trim();
    let port = effective.telnet_port.or(effective.port).unwrap_or_else(|| row.protocol.default_port());
    format!("{user}@{}:{port}", row.hostname)
}

/// Official `HostTreeItem` (`HostTreeView.tsx:815-975`): 40px height,
/// `DistroAvatar` `AvatarSize::Tree` (`24x24`, `rounded-[6px]`, `14px` icon),
/// two-line content (label + protocol badge on line 1, address/port on line 2).
#[allow(clippy::too_many_arguments)]
fn render_vault_tree_host_row<V: 'static>(
    tokens: &NetcattyTokens, viewport: &HostViewport,
    host: &HostEntry,
    subtitle: String,
    meta: HostCardMeta,
    pos: TreePosition,
    add_top_gap: bool,
    focused: bool,
    multi_select_mode: bool,
    selected_host_ids: &host_drag::HostSelection,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let is_selected = selected_host_ids.contains(&host.id);
    let host_id = host.id.clone();
    let edit_host_id = host.id.clone();
    let on_activate = on_action.clone();
    let on_edit = on_action.clone();
    let indent_left = tree_host_row_left_padding(pos.depth, multi_select_mode);
    let hover_bg = tokens.secondary.alpha(0.45);
    let edit_hover_bg = tokens.secondary.alpha(0.85);
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;

    let row_group = SharedString::from(format!("vault-tree-host-grp-{}", host.id));
    let is_rd_proto = matches!(host.protocol, HostProtocol::Rdp | HostProtocol::Vnc);
    let is_other_non_ssh = host.protocol != HostProtocol::Ssh && !is_rd_proto;

    host_drag::row(div().id(SharedString::from(format!("vault-tree-host-{}", host.id))),
        DropTarget::Item(VaultListItem::Host(host.id.clone())), (!multi_select_mode || is_selected).then(||host.label.clone()),
        (multi_select_mode && is_selected).then(|| selected_host_ids.clone()),
        false,tokens,on_action.clone(),cx)
        .when(focused, |row| row.relative().child(
            div().absolute().inset_0().rounded(px(6.4)).border_1().border_color(tokens.primary)
        ))
        .role(Role::TreeItem)
        .aria_level(pos.depth + 1)
        .aria_position_in_set(pos.index)
        .aria_size_of_set(pos.size)
        .aria_label(host.label.clone())
        .aria_selected(is_selected)
        .debug_selector({let name=format!("vault-tree-host-{}",host.id);move||name})
        .group(row_group.clone())
        .w_full()
        .h(px(VAULT_TREE_ROW_HEIGHT))
        .when(add_top_gap, |this| this.mt(px(4.0)))
        .pl(px(indent_left))
        .pr(px(8.0))
        .py(px(2.0))
        .rounded(px(6.4))
        .flex()
        .flex_row()
        .items_center()
        .cursor_pointer()
        .when(is_selected, |this| this.bg(if multi_select_mode {tokens.secondary} else {tokens.secondary.alpha(0.60)}))
        .when(!is_selected, |this| this.hover(move |s| s.bg(hover_bg)))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener({
                let ctx_host_id = host.id.clone();
                let on_ctx = on_action.clone();
                move |view, _, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    on_ctx(
                        view,
                        VaultAction::OpenHostContextMenu(ctx_host_id.clone()),
                        window,
                        cx,
                    );
                }
            }),
        )
        .on_click(cx.listener(move |view, _, window, cx| {
            cx.stop_propagation();
            on_activate(view, VaultAction::ClickItem(VaultListItem::Host(host_id.clone())), window, cx);
        }))
        .when(multi_select_mode, |this| {
            this.child(
                div()
                    .w(px(TREE_CHECKBOX_WIDTH))
                    .mr(px(TREE_CHECKBOX_GAP))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(if is_selected {
                            IconName::SquareCheck
                        } else {
                            IconName::Square
                        })
                        .size(px(15.0))
                        .text_color(if is_selected { tokens.primary } else { muted }),
                    ),
            )
        })
        // Official `DistroAvatar` size="tree" (`24x24`, `rounded-[6px]`, `14px` icon)
        .child(
            div().debug_selector({let id=host.id.clone(); move || format!("vault-tree-avatar-{id}")})
                .mr(px(8.0)).flex_shrink_0().child(
                render_host_distro_badge_with_override(
                    Some(host.distro.as_str()),
                    Some(host.protocol.as_str()),
                    meta.avatar_override,
                    AvatarSize::Tree,
                ),
            ),
        )
        // Two-line host info (`leading-5` 20px label + `leading-4` 16px subtitle = 36px inside 40px row)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .min_w_0()
                        .h(px(20.0))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(13.0))
                                .line_height(px(20.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(fg)
                                .child(
                                    viewport.name_field(&VaultListItem::Host(host.id.clone()), tokens)
                                        .unwrap_or_else(|| {
                                            text_with_overflow_tooltip(
                                                "host-label",
                                                host.label.clone(),
                                            )
                                            .into_any_element()
                                        }),
                                ),
                        )
                        // Hover-only inline edit pencil (`HostTreeView.tsx:895`)
                        .child(
                            div()
                                .id(SharedString::from(format!("vault-tree-edit-{}", host.id)))
                                .w(px(20.0))
                                .h(px(20.0))
                                .flex_shrink_0()
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_color(muted)
                                .opacity(0.0)
                                .group_hover(row_group.clone(), |s| s.opacity(1.0))
                                .hover(move |s| s.bg(edit_hover_bg).text_color(fg))
                                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                    window.prevent_default();
                                    cx.stop_propagation();
                                })
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    cx.stop_propagation();
                                    on_edit(
                                        view,
                                        VaultAction::EditHost(edit_host_id.clone()),
                                        window,
                                        cx,
                                    );
                                }))
                                .child(Icon::new(IconName::Pencil).size(px(12.0))),
                        )
                        .when(meta.has_notes,|label|label.children(indicators::note(tokens,&host.id,host.notes.as_deref(),false)))
                        .when(is_rd_proto || meta.companions.any(),|line|{
                            let trigger=on_action.clone();
                            line.child(crate::chrome::protocol_visuals::desktop_badges(host.protocol,meta.companions,&host.id,move|v,id,p,w,cx|trigger(v,VaultAction::ConnectDesktop(id,p),w,cx),cx))
                        }),
                )
                // 11px subtitle (`leading-4` = 16px)
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(11.0))
                        .line_height(px(16.0))
                        .text_color(muted)
                        .child(text_with_overflow_tooltip("host-subtitle", subtitle)),
                ),
        )
        // Hover-only trailing protocol tag for non-SSH non-RDP/VNC protocols (`HostTreeView.tsx:960-965`)
        .when(is_other_non_ssh, |this| {
            this.child(
                div()
                    .ml(px(8.0))
                    .flex_shrink_0()
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .bg(tokens.primary.alpha(0.10))
                    .text_size(px(10.0))
                    .text_color(tokens.primary)
                    .opacity(0.0)
                    .group_hover(row_group.clone(), |s| s.opacity(1.0))
                    .child(host.protocol.as_str().to_ascii_uppercase()),
            )
        })
        .when(!host.tags.is_empty(),|line|{
            let mut tags=host.tags.iter().take(2).cloned().collect::<Vec<_>>().join(", ");
            if host.tags.len()>2{tags.push_str("...");}
            // Hidden tags still participate in layout. Keep the host identifiable before hover.
            line.child(
                div().ml(px(4.)).min_w_0().max_w(relative(0.4)).truncate()
                    .text_size(px(10.)).text_color(muted).opacity(0.)
                    .group_hover(row_group, |s| s.opacity(1.)).child(tags),
            )
        })
}

/// Official empty hosts state for Grid / List (`VaultHostListSection.tsx:977-989`):
/// `py-24` (96px), `h-16 w-16 rounded-2xl bg-secondary/80 mb-4`, `LayoutGrid size={32} opacity-60`,
/// `h3 text-lg font-semibold text-foreground mb-2`, `p text-sm text-center max-w-sm`.
pub(super) fn render_empty_hosts_state(tokens: &NetcattyTokens, messages: crate::chrome::i18n::Messages) -> impl IntoElement {
    let title = messages.text("vault.hosts.empty.title");
    let description = messages.text("vault.hosts.empty.desc");
    div()
        .w_full()
        .py(px(96.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .child(
            div()
                .w(px(64.0))
                .h(px(64.0))
                .mb(px(16.0))
                .rounded(px(16.0))
                .bg(tokens.secondary.alpha(0.80))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::LayoutGrid)
                        .size(px(32.0))
                        .text_color(tokens.muted_foreground.alpha(0.60)),
                ),
        )
        .child(
            div()
                .id("vault-empty-title").debug_selector(move || title.to_owned())
                .mb(px(8.0)).text_size(px(18.0)).font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.foreground).child(title),
        )
        .child(
            div().id("vault-empty-description").debug_selector(move || description.to_owned())
                .max_w(px(384.)).text_size(px(14.)).text_color(tokens.muted_foreground).text_center().child(description),
        )
}

/// Official empty hosts state for Tree mode (`HostTreeView.tsx:1394-1399`):
/// `text-center py-12 text-muted-foreground`, `Server size={48} opacity-50 mb-4`, `p text-sm`.
pub(super) fn render_empty_tree_state(tokens: &NetcattyTokens, messages: crate::chrome::i18n::Messages) -> impl IntoElement {
    let label = messages.text("vault.hosts.empty");
    div()
        .w_full()
        .py(px(48.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .child(
            div().mb(px(16.0)).child(
                Icon::new(IconName::Server)
                    .size(px(48.0))
                    .text_color(tokens.muted_foreground.alpha(0.50)),
            ),
        )
        .child(
            div().id("vault-empty-tree").debug_selector(move || label.to_owned())
                .text_size(px(14.)).text_color(tokens.muted_foreground).child(label),
        )
}


#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn tree_positions_count_groups_and_hosts_together_before_virtualization() {
        let mut stack = Vec::new();
        push_siblings(&mut stack, 0, vec!["prod"], vec!["root-host"]);
        let mut result = vec![stack.pop().unwrap()];
        push_siblings(&mut stack, 1, vec!["east", "west"], vec!["child-host"]);
        result.push(stack.pop().unwrap());
        push_siblings(&mut stack, 2, vec![], vec!["east-host"]);
        result.extend(stack.into_iter().rev());
        let actual: Vec<_> = result.into_iter()
            .map(|(name, pos)| (name, pos.depth + 1, pos.index, pos.size)).collect();
        assert_eq!(actual, [
            ("prod", 1, 1, 2),
            ("east", 2, 1, 3),
            ("east-host", 3, 1, 1),
            ("west", 2, 2, 3),
            ("child-host", 2, 3, 3),
            ("root-host", 1, 2, 2),
        ]);
    }
}
