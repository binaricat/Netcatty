use super::*;

/// Optional per-host presentation metadata sourced from domain `Host`
/// (`components/vault/VaultHostCard.tsx`: pinned star, managed badge, notes icon,
/// custom host icon/color).
#[derive(Debug, Clone, Copy, Default)]
pub struct HostCardMeta {
    pub pinned: bool,
    pub last_connected_at:i64,
    pub order: Option<i64>,
    pub original_index: usize,
    pub has_notes: bool,
    pub companions:crate::chrome::protocol_visuals::CompanionDesktops,
    pub managed: bool,
    pub avatar_override: Option<HostAvatarOverride>,
}

/// Official `rounded-xl` (12px) corner radius for grid group & host `.soft-card`s
/// (`VaultHostCard.tsx`, `VaultHostListSection.tsx`).
pub const VAULT_GRID_CARD_RADIUS: f32 = netcatty_ui::tokens::RADIUS_XL;

/// Official `rounded-lg` (8px) corner radius for list group & host rows
/// (`VaultHostCard.tsx`, `VaultHostListSection.tsx`).
pub const VAULT_LIST_ROW_RADIUS: f32 = 8.0;

pub(in crate::chrome::vault) const VAULT_HOST_GRID_MIN_CARD_WIDTH: f32 = 220.0;

/// Official grid column calculation (`vaultHostGridLayout.ts`).
pub fn compute_grid_columns(available_width: f32) -> u16 {
    const GAP: f32 = 12.0;
    const MAX_COLS: u16 = 4;
    if !available_width.is_finite() || available_width <= 0.0 {
        return 1;
    }
    let cols = ((available_width + GAP) / (VAULT_HOST_GRID_MIN_CARD_WIDTH + GAP)).floor() as i32;
    cols.clamp(1, MAX_COLS as i32) as u16
}

#[derive(Clone)]
pub(super) struct HostWithGroup<'a> {
    pub(super) host: &'a HostEntry,
    pub(super) group_name: Option<&'a str>,
    pub(super) order: Option<i64>,
    pub(super) original_index: usize,
}

pub(super) fn sort_hosts(items: &mut Vec<HostWithGroup<'_>>, sort_mode: VaultSortMode) {
    match sort_mode {
        VaultSortMode::Manual => netcatty_domain::host_tree::order::sort_hosts_by_saved_order(
            items, |item| item.order, |item| (&item.host.label, &item.host.id),
        ),
        VaultSortMode::Az => items.sort_by(|a,b| compare(&a.host.label,&b.host.label)),
        VaultSortMode::Za => items.sort_by(|a,b| compare(&b.host.label,&a.host.label)),
        VaultSortMode::Newest => items.sort_by(|a, b| b.host.created_at.cmp(&a.host.created_at)),
        VaultSortMode::Oldest => items.sort_by(|a, b| a.host.created_at.cmp(&b.host.created_at)),
        VaultSortMode::Group => items.sort_by(|a,b| compare(a.group_name.unwrap_or(""),b.group_name.unwrap_or("")).then_with(||compare(&a.host.label,&b.host.label))),
        VaultSortMode::Ip => items.sort_by(|a,b| compare_host_addresses(&a.host.hostname,&b.host.hostname).then_with(||compare(&a.host.label,&b.host.label))),
    }
}

/// Project one level for grid/list cards. Count every descendant host once,
/// borrowing the segment from the original path until the visible cards are built.
pub(super) fn child_group_counts<'a>(
    prefix: &str,
    custom: &'a [String],
    host_paths: impl Iterator<Item = &'a str>,
) -> (BTreeMap<&'a str, usize>, bool) {
    let mut children = BTreeMap::new();
    let mut has_general_child = false;
    for (path, count) in custom.iter().map(|path| (path.as_str(), 0))
        .chain(host_paths.map(|path| (path, 1)))
    {
        let Some(relative) = path.strip_prefix(prefix).filter(|p| !p.is_empty()) else { continue };
        let Some(child) = relative.split('/').next() else { continue };
        has_general_child |= path.starts_with("General/");
        *children.entry(child).or_default() += count;
    }
    (children, has_general_child)
}

#[allow(clippy::too_many_arguments)]
pub fn render_vault_host_collection<V: 'static>(
    input_owner: gpui_kit::WindowId,
    tokens: &NetcattyTokens,
    groups: &[HostGroup],
    custom_groups: &[String],
    tree_hosts: &[netcatty_domain::models::Host],
    group_configs: &[netcatty_domain::models::GroupConfig],
    managed_groups: &HashSet<String>,
    ungrouped_hosts: &[HostEntry],
    host_meta: &HashMap<String, HostCardMeta>,
    search_matches: Option<&HashSet<String>>,
    viewport: &HostViewport,
    list_focus: &FocusHandle,
    focused_item: Option<&VaultListItem>,
    show_recent_hosts:bool,
    only_ungrouped_at_root:bool,
    view_mode: VaultViewMode,
    sort_mode: VaultSortMode,
    search_query: &str,
    selected_tags: &HashSet<String>,
    selected_group_path: Option<&str>,
    tree_expanded_paths: &HashSet<String>,
    multi_select_mode: bool,
    selected_host_ids: &HashSet<String>,
    live_session_count: usize,
    grid_cols: u16,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    window: &mut Window,
    cx: &mut Context<V>,
) -> impl Iterator<Item = AnyElement> {
    viewport.motion.frame(view_mode == VaultViewMode::Grid, cx);
    let messages = crate::chrome::i18n::Messages::current(cx);
    // Cards can be the first monospace surface in a cold window. Register only the
    // lightweight JetBrains faces, without loading the terminal fallback bundle.
    if view_mode != VaultViewMode::Tree && (!ungrouped_hosts.is_empty() || groups.iter().any(|g| !g.hosts.is_empty())) {
        crate::assets::ensure_mono_fonts_registered(cx);
    }
    // A focused card is highlighted even outside multi-select. Shift/Cmd drags
    // and capture loss must use the actual selection, never that visual highlight.
    let marquee_baseline = selected_host_ids;
    let focused_hosts = match focused_item {
        Some(VaultListItem::Host(id)) => HashSet::from([id.clone()]),
        _ => HashSet::new(),
    };
    let selected_host_ids = &std::sync::Arc::new(if multi_select_mode {
        selected_host_ids.iter().filter(|id| !id.is_empty()).cloned().collect()
    } else { focused_hosts });
    let mut selected_groups = if multi_select_mode {
        super::super::VaultUiOverlayState::snapshot(input_owner, cx).selected_group_paths
    } else if let Some(VaultListItem::Group(path)) = focused_item {
        HashSet::from([path.clone()])
    } else { HashSet::new() };
    let open_focused = on_action.clone();
    let clear_focus = on_action.clone();
    let search_query = crate::chrome::vault::host_filter_query(search_query);
    let has_filters = !search_query.is_empty() || !selected_tags.is_empty();
    let matches_filters = |host: &HostEntry, group_name: Option<&str>| -> bool {
        if !search_matches.map_or_else(||host.matches_search(search_query, group_name), |ids|ids.contains(&host.id)) {
            return false;
        }
        if !selected_tags.is_empty() && !host.tags.iter().any(|tag| selected_tags.contains(tag)) {
            return false;
        }
        true
    };

    // Collect filtered hosts across all groups + ungrouped
    let mut all_filtered_hosts: Vec<HostWithGroup<'_>> = Vec::new();
    for group in groups {
        for host in &group.hosts {
            if matches_filters(host, Some(group.path.as_str())) {
                all_filtered_hosts.push(HostWithGroup {
                    host,
                    group_name: Some(group.path.as_str()),
                    order: host_meta.get(&host.id).and_then(|m| m.order),
                    original_index: host_meta.get(&host.id).map_or(all_filtered_hosts.len(), |m| m.original_index),
                });
            }
        }
    }
    for host in ungrouped_hosts {
        if matches_filters(host, None) {
            all_filtered_hosts.push(HostWithGroup {
                host,
                group_name: None,
                order: host_meta.get(&host.id).and_then(|m| m.order),
                original_index: host_meta.get(&host.id).map_or(all_filtered_hosts.len(), |m| m.original_index),
            });
        }
    }

    // Stable sorts must resolve ties in vault order, not in group traversal order.
    all_filtered_hosts.sort_by_key(|h| h.original_index);

    // For Grid/List: filter to selected group when drilled in
    let mut displayed_hosts: Vec<HostWithGroup<'_>> = if let Some(group_path) = selected_group_path
    {
        all_filtered_hosts
            .iter()
            .filter(|item| item.group_name == Some(group_path) || (group_path=="General" && item.group_name.is_none()))
            .cloned()
            .collect()
    } else if only_ungrouped_at_root && search_query.is_empty() {
        all_filtered_hosts.iter().filter(|h|h.group_name.is_none()).cloned().collect()
    } else {
        all_filtered_hosts.clone()
    };
    sort_hosts(&mut displayed_hosts, sort_mode);

    // Search/tag filtering rebuilds the folder tree from the sorted matches
    // alone, even in the flat layouts. Unfiltered folders use vault order.
    if sort_mode == VaultSortMode::Manual && (view_mode == VaultViewMode::Tree || has_filters) {
        sort_hosts(&mut all_filtered_hosts, sort_mode);
    }
    let prefix = selected_group_path.map(|p| format!("{p}/")).unwrap_or_default();
    let custom = if has_filters { &[][..] } else { custom_groups };
    // A group config can outlive the folder. It contributes settings and rank,
    // but must not by itself create a selectable (and deletable) folder.
    let host_paths = all_filtered_hosts.iter().filter_map(|h| {
        h.group_name.or_else(|| (!has_filters).then_some("General"))
    });
    let (children, has_general_child) = child_group_counts(&prefix, custom, host_paths.clone());
    let has_custom_general = custom_groups.iter().any(|g| g == "General" || g.starts_with("General/"));
    let mut displayed_groups = children
        .into_iter()
        .filter(|(name, _)| {
            selected_group_path.is_some()
                || *name != "General"
                || has_custom_general
                || has_general_child
        })
        .map(|(name, count)| {
            (
                HostGroup {
                    path: format!("{prefix}{name}"),
                    name: name.to_owned(),
                    hosts: Vec::new(),
                    default_expanded: true,
                },
                count,
            )
        })
        .collect::<Vec<_>>();
    if sort_mode == VaultSortMode::Manual {
        if view_mode != VaultViewMode::Tree {
            use netcatty_domain::host_tree::order::{group_sibling_ranks, TreeSurface};
            let ranks = group_sibling_ranks(custom, group_configs, host_paths, TreeSurface::VaultCards);
            displayed_groups.sort_by_key(|(g, _)| ranks.get(&g.path).copied().unwrap_or(usize::MAX));
        }
    } else {
        displayed_groups.sort_by(|(a,_),(b,_)| compare(&a.name, &b.name));
    }
    // Select the filtered collection before featured cards are split out or rows virtualized.
    let toolbar = multi_select_mode.then(|| {
        let tree = view_mode == VaultViewMode::Tree;
        let visible = if tree { &all_filtered_hosts } else { &displayed_hosts };
        let mut paths: HashSet<String> = if tree {
            visible.iter().filter_map(|h| h.group_name)
                .chain(custom_groups.iter().filter(|_| !has_filters).map(String::as_str))
                .flat_map(netcatty_domain::host_tree::ancestor_group_paths)
                .collect()
        } else {
            displayed_groups.iter().map(|(group, _)| group.path.clone()).collect()
        };
        if !selected_groups.is_subset(&paths) {
            selected_groups.retain(|path| paths.contains(path));
            super::super::VaultUiOverlayState::update(input_owner, cx, |s| {
                s.selected_group_paths.clone_from(&selected_groups);
            });
        }
        // A matching descendant must never implicitly select its entire folder.
        if has_filters {
            paths.clear();
        }
        super::super::render_multi_select_bar(
            input_owner, tokens, selected_host_ids.len(), selected_groups.len(),
            VaultAction::SelectAllHosts {
                hosts: visible.iter().map(|h| h.host.id.clone()).collect(),
                groups: paths,
            },
            on_action.clone(), cx,
        ).into_any_element()
    });
    let empty_before_featured = displayed_hosts.is_empty();
    let mut pinned=Vec::new();
    let mut recent=Vec::new();
    if view_mode!=VaultViewMode::Tree && selected_group_path.is_none(){
        for h in &all_filtered_hosts{
            if let Some(meta)=host_meta.get(&h.host.id){
                if meta.pinned{pinned.push(h.clone());}
                else if show_recent_hosts && meta.last_connected_at>0{recent.push(h.clone());}
            }
        }
        // Electron filters the original vault array before its stable sort. This view
        // collects grouped hosts first, so restore the original order for equal keys.
        pinned.sort_by(|a,b| compare(&a.host.label,&b.host.label)
            .then_with(|| a.original_index.cmp(&b.original_index)));
        recent.sort_by_key(|h| (std::cmp::Reverse(host_meta[&h.host.id].last_connected_at), h.original_index));
        recent.truncate(6);
        let featured=pinned.iter().chain(&recent).map(|h|h.host.id.as_str()).collect::<HashSet<_>>();
        displayed_hosts.retain(|h|!featured.contains(h.host.id.as_str()));
    }

    let entries_count = if view_mode == VaultViewMode::Tree {
        all_filtered_hosts.len()
    } else {
        displayed_hosts.len()
    };

    let checkbox_focus = focused_item.filter(|_| multi_select_mode && list_focus.is_focused(window));
    let mut keyboard = (viewport.inline_name.is_none() && list_focus.is_focused(window))
        .then(|| navigation::Navigation::new(viewport,view_mode,grid_cols,sort_mode));
    if let Some(nav)=keyboard.as_mut().filter(|_|view_mode!=VaultViewMode::Tree) {
        for (section,items) in [(Section::Pinned,&pinned),(Section::Recent,&recent)] {
            nav.cards(section,items.iter().map(|h|VaultListItem::Host(h.host.id.clone())));
        }
        nav.cards(Section::Groups,displayed_groups.iter().map(|(g,_)|VaultListItem::Group(g.path.clone())));
        if sort_mode!=VaultSortMode::Group {
            nav.cards(Section::Hosts,displayed_hosts.iter().map(|h|VaultListItem::Host(h.host.id.clone())));
        }
    }
    viewport.marquee.clear_visible();
    let click_marquee=viewport.marquee.clone();
    let frame_marquee=viewport.marquee.clone();
    let dispatch_marquee=on_action.clone();
    let list = div()
        .id("vault-host-list").debug_selector(||"vault-host-list".into()).relative()
        .track_focus(list_focus)
        .track_scroll(&viewport.scroll)
        .on_click(cx.listener(move |view, _, window, cx| {if !click_marquee.consume_click(){clear_focus(view, VaultAction::ClearItemFocus, window, cx);}}))
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .px(px(16.0))
        .pb(px(16.0))
        .pt(px(if view_mode == VaultViewMode::Tree {
            2.0
        } else {
            8.0
        }))
        .flex()
        .flex_col()
        .gap(px(12.0))
        // Breadcrumb bar (Grid & List modes only — matches VaultHostListSection.tsx:566)
        .when(view_mode != VaultViewMode::Tree, |this| {
            this.child(render_breadcrumb_bar(
                tokens, viewport,
                selected_group_path,
                on_action.clone(),
                cx,
            ))
        })
        .children([
            ("vault-hosts-pinned", Section::Pinned,"vault.hosts.pinned",IconName::Pin,pinned.as_slice()),
            ("vault-hosts-recent", Section::Recent,"vault.hosts.recentlyConnected",IconName::Clock,recent.as_slice()),
        ].into_iter().filter(|(_,_,_,_,items)|!items.is_empty()).map(|(selector,section,title,icon,items)|{
            let cards=viewport.cards(section,items.len(),view_mode,grid_cols,|index,cx|{
                let h=items[index].host;
                viewport.card(view_mode,selector,&h.id,render_vault_host_card(tokens,viewport,h,HostCardMeta { managed: false, ..host_meta[&h.id] },view_mode,multi_select_mode,checkbox_focus,selected_host_ids,on_action.clone(),window,cx))
            },cx);
            div().debug_selector(move||selector.into()).flex_shrink_0().flex().flex_col().mb(px(4.)).gap(px(10.)).child(div().flex().items_center().gap(px(6.)).text_sm().font_weight(FontWeight::SEMIBOLD).text_color(tokens.muted_foreground).child(Icon::new(icon).size(px(14.))).child(messages.text(title))).child(cards)
        }).collect::<Vec<_>>())
        // Groups section (Grid & List modes at root level)
        .when(
            view_mode != VaultViewMode::Tree && !displayed_groups.is_empty(),
            |this| {
                let group_cards = viewport.cards(Section::Groups, displayed_groups.len(),view_mode,grid_cols,|index,cx|{
                    let (group,count)=&displayed_groups[index];
                    viewport.card(view_mode,"group",&group.path,render_group_item(tokens,viewport,group,indicators::group_note(group_configs,&group.path),*count,managed_groups.contains(&group.path),selected_groups.contains(&group.path),checkbox_focus,multi_select_mode,view_mode,on_action.clone(),window,cx))
                },cx);
                let groups_container = div()
                    .id("vault-groups-section-drop")
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .when(netcatty_ui::i18n::Messages::current(cx).is_rtl(), |row| row.flex_row_reverse())
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens.muted_foreground)
                                    .child(messages.text("vault.groups.title")),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(tokens.muted_foreground)
                                    .child(messages.format("vault.groups.total", &[("count", &displayed_groups.len().to_string())])),
                            ),
                    )
                    .child(group_cards);
                if let Some(current_group_path) = selected_group_path {
                    this.child(
                        host_drag::row(
                            groups_container,
                            DropTarget::Item(VaultListItem::Group(current_group_path.to_owned())),
                            None,
                            None,
                            false,
                            tokens,
                            on_action.clone(),
                            cx,
                        )
                        .rounded(px(8.0)),
                    )
                } else {
                    this.child(groups_container)
                }
            },
        )
        // Electron hides the empty root section if folders or featured hosts already occupy it.
        .when(view_mode == VaultViewMode::Tree || selected_group_path.is_some() || has_filters || !displayed_hosts.is_empty() || (displayed_groups.is_empty() && pinned.is_empty() && recent.is_empty()), |this| this.child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                // Section header: "Hosts" | "{count} entries" | "{count} live"
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .when(netcatty_ui::i18n::Messages::current(cx).is_rtl(), |row| row.flex_row_reverse())
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(14.)).line_height(px(20.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.muted_foreground)
                                .child(messages.text("vault.nav.hosts")),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .when(netcatty_ui::i18n::Messages::current(cx).is_rtl(), |row| row.flex_row_reverse())
                                .items_center()
                                .gap(px(8.0))
                                .text_size(px(12.)).line_height(px(16.))
                                .text_color(tokens.muted_foreground)
                                .child(messages.format("vault.hosts.header.entries", &[("count", &entries_count.to_string())]))
                                .child(
                                    div()
                                        .bg(tokens.secondary.alpha(0.80))
                                        .border_1()
                                        .border_color(tokens.border.alpha(0.70))
                                        .rounded(px(6.4))
                                        .px(px(8.0))
                                        .py(px(4.0))
                                        .text_size(px(11.)).line_height(px(15.))
                                        .child(messages.format("vault.hosts.header.live", &[("count",&live_session_count.to_string())])),
                                ),
                        ),
                )
                // Main collection body per viewMode
                .child(match view_mode {
                    VaultViewMode::Tree => render_host_tree_view(
                        keyboard.as_mut(),
                        checkbox_focus,
                        tokens,
                        custom_groups,
                        tree_hosts,
                        group_configs,
                        managed_groups,
                        viewport,
                        &all_filtered_hosts,
                        host_meta,
                        sort_mode,
                        has_filters,
                        tree_expanded_paths,
                        &selected_groups,
                        multi_select_mode,
                        selected_host_ids,
                        on_action.clone(),
                        cx,
                    )
                    .into_any_element(),
                    VaultViewMode::Grid | VaultViewMode::List => {
                        if empty_before_featured {
                            render_empty_hosts_state(tokens, messages).into_any_element()
                        } else if sort_mode == VaultSortMode::Group {
                            render_grouped_host_cards(
                                keyboard.as_mut(),
                                checkbox_focus,
                                tokens,
                                &displayed_hosts,
                                viewport,
                                host_meta,
                                view_mode,
                                grid_cols,
                                multi_select_mode,
                                selected_host_ids,
                                on_action.clone(),
                                window,
                                cx,
                            )
                            .into_any_element()
                        } else {
                            viewport.cards(Section::Hosts, displayed_hosts.len(),view_mode,grid_cols,|index,cx|{
                                let host=displayed_hosts[index].host;
                                viewport.card(view_mode,"main",&host.id,render_vault_host_card(tokens,viewport,host,host_meta.get(&host.id).copied().unwrap_or_default(),view_mode,multi_select_mode,checkbox_focus,selected_host_ids,on_action.clone(),window,cx))
                            },cx).into_any_element()
                        }
                    }
                }),
        ))
        .map(|row| {
            if let Some(nav)=keyboard.as_mut() { nav.locate(focused_item); }
            row
        })
        .on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape" {
                if let Some((ids,multi))=frame_marquee.cancel() {
                    cx.stop_propagation(); dispatch_marquee(view,VaultAction::MarqueeSelection(ids,multi),window,cx);
                }
            } else if let Some(action) = keyboard.as_ref().filter(|_|event.keystroke.modifiers == Modifiers::default()).and_then(|nav|nav.key(event.keystroke.key.as_str(),event.is_held)) {
                cx.stop_propagation();
                open_focused(view, action, window, cx);
            }
        }))
        .when(view_mode!=VaultViewMode::Tree,|row|viewport.marquee.attach(row,&viewport.scroll,list_focus,marquee_baseline,multi_select_mode,tokens.primary,on_action.clone(),cx))
        .into_any_element();
    toolbar.into_iter().chain(std::iter::once(list))
}

pub(super) fn render_breadcrumb_bar<V: 'static>(
    tokens: &NetcattyTokens, viewport: &HostViewport,
    selected_group_path: Option<&str>,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let on_root = on_action.clone();
    let mut row = div()
        .flex()
        .flex_row()
        .when(netcatty_ui::i18n::Messages::current(cx).is_rtl(), |row| row.flex_row_reverse())
        .items_center()
        .gap(px(8.0))
        .text_size(px(14.)).line_height(px(20.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(
            host_drag::row(div().id("vault-breadcrumb-all-hosts").debug_selector(|| "vault-breadcrumb-all-hosts".into()),DropTarget::Root,None,None,false,tokens,on_action.clone(),cx)
                .when_some(viewport.move_highlight("", tokens), |row, color| row.bg(color))
                .px(px(4.)).mx(px(-4.))
                .rounded(px(6.0))
                .cursor_pointer().on_mouse_down(MouseButton::Left,|_,_,cx|cx.stop_propagation())
                .text_color(tokens.primary)
                .hover(|s| s.underline())
                .on_click(cx.listener(move |view, _, window, cx| {
                    on_root(view, VaultAction::SelectGroupBreadcrumb(None), window, cx);
                }))
                .child(crate::chrome::i18n::Messages::current(cx).text("vault.hosts.allHosts")),
        );

    if let Some(path) = selected_group_path {
        let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        for (idx, part) in parts.iter().enumerate() {
            let is_last = idx + 1 == parts.len();
            let crumb_path = parts[..=idx].join("/");
            let on_crumb = on_action.clone();
            let crumb_el = div()
                .id(SharedString::from(format!("vault-crumb-{crumb_path}")))
                .debug_selector({
                    let path = crumb_path.clone();
                    move || format!("vault-crumb-{path}")
                })
                .px(px(4.0))
                .mx(px(-4.0))
                .rounded(px(6.0))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .text_color(if is_last {
                    tokens.foreground
                } else {
                    tokens.primary
                })
                .when(!is_last, |this| this.hover(|s| s.underline()))
                .on_click(cx.listener(move |view, _, window, cx| {
                    on_crumb(
                        view,
                        VaultAction::SelectGroupBreadcrumb(Some(crumb_path.clone())),
                        window,
                        cx,
                    );
                }))
                .child((*part).to_string());
            let crumb_node: AnyElement = if is_last {
                crumb_el.into_any_element()
            } else {
                let target_path = parts[..=idx].join("/");
                host_drag::row(
                    crumb_el,
                    DropTarget::Item(VaultListItem::Group(target_path.clone())),
                    None,
                    None,
                    false,
                    tokens,
                    on_action.clone(),
                    cx,
                )
                .when_some(viewport.move_highlight(&target_path, tokens), |row, color| {
                    row.bg(color)
                })
                .into_any_element()
            };
            row = row
                .child(div().text_color(tokens.muted_foreground).child(if netcatty_ui::i18n::Messages::current(cx).is_rtl() { "‹" } else { "›" }))
                .child(crumb_node);
        }
    }

    row
}

pub(super) fn group_edit_button<V:'static>(
    tokens:&NetcattyTokens,path:&str,compact:bool,group:SharedString,
    on_action:impl Fn(&mut V,VaultAction,&mut Window,&mut Context<V>)+'static,cx:&mut Context<V>,
)->impl IntoElement{
    let path=path.to_owned();
    let hover=tokens.foreground.alpha(0.10);
    let selector=format!("vault-group-edit-{path}");
    div().id(SharedString::from(selector.clone())).debug_selector(move||selector)
        .size(px(if compact{24.0}else{32.0})).flex_shrink_0().rounded(px(6.4)).flex().items_center().justify_center()
        .cursor_pointer().text_color(tokens.muted_foreground).opacity(0.).group_hover(group,|s|s.opacity(1.))
        .hover(move|s|s.bg(hover))
        .on_click(cx.listener(move|view,_,window,cx|{cx.stop_propagation();on_action(view,VaultAction::OpenGroupAside(path.clone()),window,cx);}))
        .child(Icon::new(IconName::Pencil).size(px(if compact{13.0}else{14.0})))
}

pub(super) fn render_group_item<V: 'static>(
    tokens: &NetcattyTokens, viewport:&HostViewport,
    group: &HostGroup,
    notes: Option<&str>,
    host_count: usize,
    managed: bool,
    selected: bool,
    checkbox_focus: Option<&VaultListItem>,
    multi_select_mode: bool,
    view_mode: VaultViewMode,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    window: &mut Window,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let group_path = group.path.clone();
    let row_group=SharedString::from(format!("group-card-{}",group.path));
    let edit=on_action.clone();
    let menu_path=group.path.clone();
    let is_grid = view_mode == VaultViewMode::Grid;
    let highlight = viewport.move_highlight(&group.path, tokens);
    let list_hover_bg = highlight.unwrap_or_else(|| tokens.secondary.alpha(0.60));

    let card = host_drag::card(div().id(SharedString::from(format!("vault-group-card-{}", group.path))),
        DropTarget::Item(VaultListItem::Group(group.path.clone())), (!multi_select_mode).then(||group.name.clone()), None,
        is_grid,tokens,on_action.clone(),cx)
        .relative().child(viewport.marquee.marker(None,&viewport.scroll)).role(if multi_select_mode { Role::CheckBox } else { Role::Button })
        .aria_label(group.name.clone())
        .when(multi_select_mode, |row| row.aria_toggled(selected.into()))
        .debug_selector({let name=format!("vault-group-card-{}",group.path);move||name})
        .on_mouse_down(MouseButton::Right,move|ev,window,cx|{
            cx.stop_propagation();
            super::super::VaultUiOverlayState::update(window.window_handle().window_id(), cx,|s|s.group_menu=Some((menu_path.clone(),ev.position)));
            cx.refresh_windows();
        })
        .group(row_group.clone())
        .w_full()
        .h(px(if is_grid {
            VAULT_GRID_CARD_HEIGHT
        } else {
            VAULT_LIST_ROW_HEIGHT
        }))
        .rounded(px(if is_grid {
            VAULT_GRID_CARD_RADIUS
        } else {
            VAULT_LIST_ROW_RADIUS
        }))
        .cursor_pointer()
        .flex()
        .flex_row()
        .when(netcatty_ui::i18n::Messages::current(cx).is_rtl(), |row| row.flex_row_reverse())
        .items_center()
        .gap(px(12.0))
        .when(is_grid, |this| {
            vault_item_surface(this, tokens.card, tokens.border)
                .px(px(12.0))
                .py(px(8.0))
        })
        .when(!is_grid, |this| {
            this.px(px(8.0))
                .py(px(8.0))
                .hover(move |s| s.bg(list_hover_bg))
        })
        .when(matches!(checkbox_focus, Some(VaultListItem::Group(path)) if path == &group.path), |row| {
            row.relative().child(div().absolute().inset_0().rounded(px(if is_grid {
                VAULT_GRID_CARD_RADIUS
            } else {
                VAULT_LIST_ROW_RADIUS
            })).border_2().border_color(tokens.primary))
        })
        .when(selected && is_grid, |row| row.border_color(tokens.primary))
        .when(selected && !is_grid, |row| row.bg(tokens.secondary.alpha(0.60)))
        .when_some(highlight, |row, color| row.bg(color))
        .on_click(cx.listener(move |view, _, window, cx| {
            cx.stop_propagation();
            on_action(view, VaultAction::ClickItem(VaultListItem::Group(group_path.clone())), window, cx);
        }))
        // Official `VaultEntityIcon` (`h-11 w-11`, primary bg, white FolderTree 20px;
        // swaps to CheckSquare/Square in multi-select per `VaultHostListSection.tsx:802-808`)
        .child(
            div()
                .w(px(44.0))
                .h(px(44.0))
                .flex_shrink_0()
                .rounded(px(12.0))
                .bg(tokens.primary)
                .text_color(tokens.primary_foreground)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(if multi_select_mode {
                        if selected {
                            IconName::SquareCheck
                        } else {
                            IconName::Square
                        }
                    } else {
                        IconName::FolderTree
                    })
                    .size(px(20.0))
                    .text_color(tokens.primary_foreground),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(2.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .when(netcatty_ui::i18n::Messages::current(cx).is_rtl(), |row| row.flex_row_reverse())
                        .items_center()
                        .gap(px(6.0))
                        .min_w_0()
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.foreground)
                                .child(group.name.clone()),
                        )
                        .children(indicators::note(tokens,&group.path,notes,true))
                        .when(managed, |row| {
                            row.child(
                                div()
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
                        }),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(tokens.muted_foreground)
                        .child(crate::chrome::i18n::Messages::current(cx).format("vault.groups.hostsCount", &[("count", &host_count.to_string())])),
                ),
        )
        .when(!multi_select_mode, |row| {
            row.child(group_edit_button(tokens, &group.path, !is_grid, row_group, edit, cx))
        });
    if is_grid {
        netcatty_ui::hover::vault_grid_hover_lift(
            SharedString::from(format!("vault-group-card-lift-{}", group.path)),
            card,
            window,
            cx,
        )
    } else {
        card
    }
}

