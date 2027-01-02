use super::*;
use netcatty_ui::controls::text_with_overflow_tooltip;

/// Official `VaultHostCard` for both `Grid` (`68px` `.soft-card`) and `List` (`56px` row),
/// translated 1:1 from `components/vault/VaultHostCard.tsx:228-304` and
/// `components/vault/VaultHostListSection.tsx:338-353`.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_vault_host_card<V: 'static>(
    tokens: &NetcattyTokens, viewport: &HostViewport,
    host: &HostEntry,
    meta: HostCardMeta,
    view_mode: VaultViewMode,
    multi_select_mode: bool,
    checkbox_focus: Option<&VaultListItem>,
    selected_host_ids: &host_drag::HostSelection,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    window: &mut Window,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let rtl = netcatty_ui::i18n::Messages::current(cx).is_rtl();
    let is_grid = view_mode == VaultViewMode::Grid;
    let is_selected = selected_host_ids.contains(&host.id);
    let host_id = host.id.clone();
    let edit_host_id = host.id.clone();
    let on_activate = on_action.clone();
    let on_edit = on_action.clone();
    let card_group = SharedString::from(format!("vault-host-card-grp-{}", host.id));

    let list_hover_bg = tokens.secondary.alpha(0.60);
    let edit_hover_bg = tokens.foreground.alpha(0.10);
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;

    // Official `renderHostEditButton(host, compact)` (`VaultHostListSection.tsx:338-353`):
    // `opacity-0 group-hover:opacity-100 transition-opacity shrink-0`, `h-6 w-6` compact / `h-8 w-8` grid.
    let render_edit_btn = |compact: bool| {
        let edit_id = edit_host_id.clone();
        let on_edit_cb = on_edit.clone();
        let grp = card_group.clone();
        div()
            .id(SharedString::from(format!("vault-host-edit-{}", host.id)))
            .w(px(if compact { 24.0 } else { 32.0 }))
            .h(px(if compact { 24.0 } else { 32.0 }))
            .flex_shrink_0()
            .rounded(px(6.4))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .text_color(muted)
            .opacity(0.0)
            .group_hover(grp, |s| s.opacity(1.0))
            .hover(move |s| s.bg(edit_hover_bg).text_color(fg))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(cx.listener(move |view, _, window, cx| {
                cx.stop_propagation();
                on_edit_cb(view, VaultAction::EditHost(edit_id.clone()), window, cx);
            }))
            .child(Icon::new(IconName::Pencil).size(px(if compact { 13.0 } else { 14.0 })))
    };

    let desktop_icons = indicators::desktop_indicators(tokens,host,meta,on_action.clone(),cx);

    let card = host_drag::card(div().id(SharedString::from(format!("vault-host-card-{}", host.id))),
        DropTarget::Item(VaultListItem::Host(host.id.clone())), (!multi_select_mode || is_selected).then(||host.label.clone()),
        (multi_select_mode && is_selected).then(|| selected_host_ids.clone()),
        is_grid,tokens,on_action.clone(),cx)
        .role(if multi_select_mode { Role::CheckBox } else { Role::Button })
        .aria_label(host.label.clone())
        .when(multi_select_mode, |row| row.aria_toggled(is_selected.into()))
        .debug_selector({let name=format!("vault-host-card-{}",host.id);move||name})
        .when(matches!(checkbox_focus, Some(VaultListItem::Host(id)) if id == &host.id), |row| {
            row.child(div().absolute().inset_0().rounded(px(if is_grid {
                VAULT_GRID_CARD_RADIUS
            } else {
                VAULT_LIST_ROW_RADIUS
            })).border_2().border_color(tokens.primary))
        })
        .group(card_group.clone())
        .relative().child(viewport.marquee.marker(Some(host.id.clone()),&viewport.scroll))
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
        .when(rtl, |row| row.flex_row_reverse())
        .items_center()
        .gap(px(12.0))
        .when(is_grid, |this| {
            vault_item_surface(this, tokens.card, tokens.border, tokens.foreground)
                .px(px(12.0))
                .py(px(8.0))
                .when(is_selected, |el| el.border_color(tokens.primary))
                .when(is_selected && multi_select_mode, |el| el.bg(tokens.primary.alpha(0.12)))
        })
        .when(!is_grid, |this| {
            this.px(px(8.0))
                .py(px(8.0))
                .when(is_selected, |el| el.bg(if multi_select_mode { tokens.primary.alpha(0.14) } else { list_hover_bg }))
                .when(!is_selected, |el| el.hover(move |s| s.bg(list_hover_bg)))
        })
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
        // Pinned star indicator in Grid mode (`VaultHostCard.tsx:264-266`)
        .when(is_grid && meta.pinned, |this| {
            this.child(
                div()
                    .absolute()
                    .top(px(6.0))
                    .right(px(6.0))
                    .child(Icon::empty().path("icons/ai/star-filled.svg").size(px(10.0)).text_color(rgb(0xfbbf24))),
            )
        })
        // Multi-select checkbox when enabled (`VaultHostCard.tsx:268-276`)
        .when(multi_select_mode, |this| {
            this.child(
                Icon::new(if is_selected {
                    IconName::SquareCheck
                } else {
                    IconName::Square
                })
                .size(px(18.0))
                .text_color(if is_selected { tokens.primary } else { muted }),
            )
        })
        // Official `DistroAvatar` size="lg" (`44x44`, `rounded-[12px]`, `20px` SVG)
        .child(render_host_distro_badge_with_override(
            Some(host.distro.as_str()),
            Some(host.protocol.as_str()),
            meta.avatar_override,
            AvatarSize::Lg,
        ))
        // Two-line host info column (`VaultHostCard.tsx:278-301`)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(2.0))
                // Top row: optional bare 14px RDP/VNC icon + label + (List mode) inline hover edit button
                // + optional `managed` badge + optional `HostNotesIndicator`.
                // Official `VaultHostCard.tsx` NEVER renders `[VNC]`/`[Telnet]` text badge pills here.
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .when(rtl, |row| row.flex_row_reverse())
                        .items_center()
                        .gap(px(6.0))
                        .min_w_0()
                        .children(desktop_icons)
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(14.0))
                                .line_height(px(20.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(fg)
                                .child(text_with_overflow_tooltip(
                                    "host-label",
                                    host.label.clone(),
                                )),
                        )
                        .when(!is_grid, |row| row.child(render_edit_btn(true)))
                        .when(meta.managed, |row| {
                            row.child(
                                div()
                                    .flex_shrink_0()
                                    .h(px(16.0))
                                    .px(px(6.0))
                                    .rounded(px(4.0))
                                    .bg(tokens.secondary)
                                    .text_size(px(10.0))
                                    .text_color(muted)
                                    .flex()
                                    .items_center()
                                    .child("managed"),
                            )
                        })
                        .when(meta.has_notes, |row| row.children(indicators::note(
                            tokens, &host.id, host.notes.as_deref(), false,
                        ))),
                )
                // Subtitle row: mono address (`getVaultHostRowSubtitle`, `VaultHostCard.tsx:297`)
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .font_family(MONO_FONT_FAMILY)
                        .text_size(px(11.0))
                        .line_height(px(16.0))
                        .text_color(muted)
                        .when(rtl, |el| el.text_right())
                        .child(text_with_overflow_tooltip(
                            "host-subtitle",
                            host.vault_card_subtitle(),
                        )),
                ),
        )
        // Grid mode right-end hover edit button (`VaultHostCard.tsx:302`)
        .when(is_grid, |this| this.child(render_edit_btn(false)));
    if is_grid {
        netcatty_ui::hover::vault_grid_hover_lift(
            SharedString::from(format!("vault-host-card-lift-{}", host.id)),
            card,
            window,
            cx,
        )
    } else {
        card
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_grouped_host_cards<V: 'static>(
    keyboard: Option<&mut navigation::Navigation>,
    checkbox_focus: Option<&VaultListItem>,
    tokens: &NetcattyTokens,
    displayed_hosts: &[HostWithGroup<'_>],
    viewport: &HostViewport,
    host_meta: &HashMap<String, HostCardMeta>,
    view_mode: VaultViewMode,
    grid_cols: u16,
    multi_select_mode: bool,
    selected_host_ids: &host_drag::HostSelection,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    window: &mut Window,
    cx: &mut Context<V>,
) -> impl IntoElement {
    enum Row<'a>{ Header(String,usize), Hosts(Vec<&'a HostEntry>) }
    let mut groups:Vec<(&str,Vec<&HostEntry>)>=Vec::new();
    for item in displayed_hosts {
        let group=item.group_name.unwrap_or("");
        if groups.last().is_none_or(|(key,_)|*key!=group){groups.push((group,Vec::new()));}
        groups.last_mut().unwrap().1.push(item.host);
    }
    let grid=view_mode==VaultViewMode::Grid;
    let cols=if grid {grid_cols.max(1) as usize}else{1};
    let mut rows=Vec::new();
    let messages=crate::chrome::i18n::Messages::current(cx);
    for (group,hosts) in groups{
        let name=if group.is_empty(){messages.text("vault.groups.ungrouped")}else{group};
        rows.push(Row::Header(name.to_owned(),hosts.len()));
        rows.extend(hosts.chunks(cols).map(|h|Row::Hosts(h.to_vec())));
    }
    let height=|i:usize|match (&rows[i],grid){
        (Row::Header(..),true)=>56.,(Row::Header(..),false)=>44.,(_,true)=>80.,(_,false)=>56.
    };
    if let Some(nav)=keyboard {
        let mut top=0.;
        for (i,row) in rows.iter().enumerate() {
            if let Row::Hosts(items)=row { nav.grouped_row(top,height(i),items); }
            top+=height(i);
        }
    }
    viewport.rows(Section::Hosts,rows.len(),3,height,0.,|i,cx|match &rows[i]{
        // Leave the grid gap below the divider inside the existing virtual row.
        Row::Header(name,count)=>div().w_full().h_full()
            .when(grid, |header| header.h(px(height(i) - 12.)).pt(px(4.)))
            .flex().items_center().gap(px(8.)).border_b_1().border_color(tokens.border.alpha(0.40)).text_color(tokens.muted_foreground)
            .child(Icon::new(IconName::FolderTree).size(px(14.)))
            .child(div().min_w_0().truncate().child(name.clone()))
            .child(div().flex_shrink_0().child(format!("({count})")))
            .into_any_element(),
        Row::Hosts(items)=>{
            let cards=items.iter().map(|host|viewport.card(view_mode,"grouped",&host.id,render_vault_host_card(tokens,viewport,host,host_meta.get(&host.id).copied().unwrap_or_default(),view_mode,multi_select_mode,checkbox_focus,selected_host_ids,on_action.clone(),window,cx))).collect::<Vec<_>>();
            if grid{netcatty_ui::vault::grid_row(cards,cols,messages.is_rtl()).into_any_element()}else{div().w_full().children(cards).into_any_element()}
        }
    },cx)
}
