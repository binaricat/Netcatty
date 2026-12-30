use super::*;

pub(super) fn nav_section_icon(section: VaultNavSection) -> IconName {
    match section {
        VaultNavSection::Hosts => IconName::LayoutGrid,
        VaultNavSection::Keychain => IconName::Key,
        VaultNavSection::Proxies => IconName::Globe,
        VaultNavSection::PortForwarding => IconName::Plug,
        VaultNavSection::Scripts => IconName::FileCode,
        VaultNavSection::Notes => IconName::NotebookText,
        VaultNavSection::KnownHosts => IconName::BookMarked,
        VaultNavSection::Logs => IconName::Activity,
    }
}

pub(super) struct ResolvedNavDescriptor {
    pub(super) id: String,
    pub(super) label: String,
    pub(super) tooltip: String,
    pub(super) icon: IconName,
    pub(super) locked: bool,
    pub(super) plugin_name: Option<String>,
    pub(super) badge: Option<PluginViewBadgeDisplay>,
    pub(super) builtin: Option<VaultNavSection>,
}

pub(super) fn resolve_nav_descriptor(
    id: &str,
    plugin_pages: &[PluginVaultNavDescriptor],
    messages: crate::chrome::i18n::Messages,
) -> Option<ResolvedNavDescriptor> {
    if let Some(section) = builtin_section_from_id(id) {
        let label = messages.text(match section {
            VaultNavSection::Hosts => "vault.nav.hosts",
            VaultNavSection::Keychain => "vault.nav.keychain",
            VaultNavSection::Proxies => "vault.nav.proxies",
            VaultNavSection::PortForwarding => "vault.nav.portForwarding",
            VaultNavSection::Scripts => "vault.nav.scripts",
            VaultNavSection::Notes => "vault.nav.notes",
            VaultNavSection::KnownHosts => "vault.nav.knownHosts",
            VaultNavSection::Logs => "vault.nav.logs",
        });
        return Some(ResolvedNavDescriptor {
            id: section.id().to_string(),
            label: label.to_owned(),
            tooltip: label.to_owned(),
            icon: nav_section_icon(section),
            locked: is_locked_vault_nav_id(section.id()),
            plugin_name: None,
            badge: None,
            builtin: Some(section),
        });
    }
    plugin_pages.iter().find(|p| p.nav_id == id).map(|p| {
        let base_tip = format!("{} — {}", p.label, p.plugin_name);
        let badge_label = format_plugin_view_badge_label(p.badge.as_ref());
        let tooltip = match (
            p.badge.as_ref().and_then(|b| b.tooltip.as_deref()),
            badge_label.as_deref(),
        ) {
            (Some(bt), _) if !bt.trim().is_empty() => format!("{base_tip} · {}", bt.trim()),
            (_, Some(bl)) => format!("{base_tip} ({bl})"),
            _ => base_tip,
        };
        ResolvedNavDescriptor {
            id: p.nav_id.clone(),
            label: p.label.clone(),
            tooltip,
            icon: p.icon,
            locked: false,
            plugin_name: Some(p.plugin_name.clone()),
            badge: p.badge.clone(),
            builtin: None,
        }
    })
}

pub(super) fn badge_tone_colors(tone: PluginViewBadgeTone, tokens: &NetcattyTokens) -> (Hsla, Hsla) {
    match tone {
        PluginViewBadgeTone::Default => (tokens.muted_foreground.alpha(0.22), tokens.foreground),
        PluginViewBadgeTone::Info => (rgb(0x3b82f6).into(), white()),
        PluginViewBadgeTone::Warning => (rgb(0xf59e0b).into(), rgb(0x111827).into()),
        PluginViewBadgeTone::Danger => (tokens.destructive, white()),
    }
}

pub(super) fn render_plugin_view_badge(
    badge: &PluginViewBadgeDisplay,
    overlay: bool,
    tokens: &NetcattyTokens,
) -> Option<AnyElement> {
    if !is_plugin_view_badge_visible(Some(badge)) {
        return None;
    }
    let (bg, fg) = badge_tone_colors(badge.tone, tokens);
    let label = format_plugin_view_badge_label(Some(badge));
    let el = if let Some(text) = label {
        let mut pill = div()
            .h(px(if overlay { 14.0 } else { 18.0 }))
            .min_w(px(if overlay { 14.0 } else { 18.0 }))
            .px(px(if overlay { 3.0 } else { 5.0 }))
            .rounded_full()
            .bg(bg)
            .text_color(fg)
            .text_size(px(if overlay { 9.0 } else { 10.0 }))
            .font_weight(FontWeight::SEMIBOLD)
            .flex()
            .items_center()
            .justify_center()
            .child(text);
        if overlay {
            pill = pill.absolute().top(px(-5.0)).right(px(-6.0));
        }
        pill.into_any_element()
    } else {
        let mut dot = div()
            .w(px(7.0))
            .h(px(7.0))
            .rounded_full()
            .bg(bg)
            .flex_shrink_0();
        if overlay {
            dot = dot.absolute().top(px(-2.0)).right(px(-2.0));
        }
        dot.into_any_element()
    };
    Some(el)
}

#[derive(IntoElement)]
pub(super) struct BrandToggle(Stateful<Div>);

impl RenderOnce for BrandToggle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (control, progress) =
            netcatty_ui::hover::hover_progress("vault-brand-hover", self.0, window, cx);
        control.opacity(1. - 0.2 * progress).test_support()
    }
}


pub(super) fn run_vault_nav_ctx_action<V: 'static>(
    action: VaultNavCtxAction,
    item_id: &str,
    active_id: &str,
    on_hide: &impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>),
    view: &mut V,
    window: &mut Window,
    cx: &mut Context<V>,
) {
    match action {
        VaultNavCtxAction::Hide => {
            if let Some(fallback) = VaultNavSidebarPrefs::set_item_visible(item_id, false, active_id, cx) {
                if let Some(sec) = builtin_section_from_id(&fallback) {
                    on_hide(view, VaultAction::SelectNavSection(sec), window, cx);
                }
            }
        }
        VaultNavCtxAction::MoveUp => {
            VaultNavSidebarPrefs::move_item(item_id, VaultNavMoveDirection::Up, true, cx)
        }
        VaultNavCtxAction::MoveDown => {
            VaultNavSidebarPrefs::move_item(item_id, VaultNavMoveDirection::Down, true, cx)
        }
        VaultNavCtxAction::Customize => VaultNavSidebarPrefs::open_customize_popover(cx),
        VaultNavCtxAction::Reset => VaultNavSidebarPrefs::reset_defaults(cx),
    }
}

/// Drop indicator for a nav row (`VaultNavSidebarList`, `data-vault-nav-drop-indicator`):
/// a 6px dot with a 2px rounded bar straddling the row's top (`before`) or bottom (`after`) edge.
fn vault_nav_drop_indicator(
    position: VaultNavDropPosition,
    collapsed: bool,
    color: Hsla,
) -> impl IntoElement {
    let inset = if collapsed { px(4.0) } else { px(6.0) };
    let indicator = div()
        .absolute()
        .left(inset)
        .right(inset)
        .h(px(6.0))
        .flex()
        .items_center()
        .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(color).flex_shrink_0())
        .child(div().flex_1().h(px(2.0)).rounded_full().bg(color));
    #[cfg(all(test, feature = "ui-tests"))]
    let indicator = indicator.debug_selector(|| "vault-nav-insertion-line".into());
    match position {
        VaultNavDropPosition::Before => indicator.top(px(-3.0)),
        VaultNavDropPosition::After => indicator.bottom(px(-3.0)),
    }
}

/// Right-click menu placement matching Electron's Radix `ContextMenuContent`
/// (`side="right"`, `align="start"`, `sideOffset=2`, `collisionPadding` 36/12/12/12):
/// the menu's top-left starts at the pointer plus the side offset, flips to the left
/// of the pointer when the right side overflows and the left side fits better, and
/// slides up so its bottom stays within the bottom padding while the pointer remains
/// inside the menu. Returns the anchor point in window coordinates and its corner.
pub(super) fn vault_nav_context_menu_placement(
    pointer_x: f32,
    pointer_y: f32,
    viewport: (f32, f32),
    rows: usize,
) -> (f32, f32, Anchor) {
    const SIDE_OFFSET: f32 = 2.0;
    const MENU_WIDTH: f32 = 192.0;
    const PAD_TOP: f32 = 36.0;
    const PAD_EDGE: f32 = 12.0;
    let (viewport_w, viewport_h) = viewport;
    let menu_h = 19.0 + 32.0 * rows as f32;
    let right_x = pointer_x + SIDE_OFFSET;
    let left_x = pointer_x - SIDE_OFFSET - MENU_WIDTH;
    let right_over = (right_x + MENU_WIDTH - (viewport_w - PAD_EDGE)).max(0.0);
    let left_over = (PAD_EDGE - left_x).max(0.0);
    let flip_x = right_over > 0.0 && left_over < right_over;
    let menu_y = if pointer_y + menu_h > viewport_h - PAD_EDGE {
        (viewport_h - PAD_EDGE - menu_h).min(pointer_y).max(PAD_TOP)
    } else {
        pointer_y
    };
    let anchor = if flip_x { Anchor::TopRight } else { Anchor::TopLeft };
    let menu_x = if flip_x { pointer_x - SIDE_OFFSET } else { right_x };
    (menu_x, menu_y, anchor)
}

pub fn render_vault_nav_sidebar<V: 'static>(
    input_owner: WindowId,
    tokens: &NetcattyTokens,
    active_section: VaultNavSection,
    collapsed: bool,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    VaultNavSidebarPrefs::ensure_loaded(cx);
    if !cx.has_active_drag() {
        cx.global_mut::<VaultNavSidebarPrefs>().clear_drag();
    }
    let messages = crate::chrome::i18n::Messages::current(cx);
    let ui = to_ui_tokens(tokens);
    let prefs = VaultNavSidebarPrefs::for_window(input_owner, cx);

    let settings_label = SharedString::from(messages.text("common.settings"));
    let width = ResizeLayoutGlobal::snapshot(input_owner, cx).dims.vault_sidebar_width;
    let hover_bg = tokens.foreground.alpha(0.07);
    let active_bg = tokens.foreground.alpha(0.10);
    let active_hover_bg = tokens.foreground.alpha(0.15);
    let active_border = tokens.border.alpha(0.40);
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let primary = tokens.primary;

    let active_id_str = prefs
        .selected_plugin_nav_id
        .as_deref()
        .unwrap_or_else(|| active_section.id())
        .to_string();

    let visible_ids = prefs.visible_ids();
    let visible_items: Vec<ResolvedNavDescriptor> = visible_ids
        .iter()
        .filter_map(|id| resolve_nav_descriptor(id, &prefs.plugin_pages, messages))
        .collect();
    let visible_len = visible_items.len();
    let is_customized = prefs.is_customized();

    let on_toggle_collapse = on_action.clone();
    let on_settings = on_action.clone();
    let brand_tooltip: SharedString = if collapsed {
        messages.text("vault.sidebar.expand").into()
    } else {
        messages.text("vault.sidebar.collapse").into()
    };

    let root = div()
        .id("vault-sidebar")
        .debug_selector(|| "vault-sidebar".into())
        .relative()
        .w(px(width))
        .h_full()
        .flex_shrink_0()
        .bg(tokens.secondary)
        .flex()
        .flex_col()
        // Top brand header (`pt-5 pb-6`, clicks toggle collapsed width)
        .child(
            div()
                .pt(px(20.0))
                .pb(px(24.0))
                .when(collapsed, |this| this.px(px(8.0)).justify_center())
                .when(!collapsed, |this| this.px(px(16.0)))
                .flex()
                .flex_row()
                .when(messages.is_rtl(), |row| row.flex_row_reverse())
                .items_center()
                .child(
                    BrandToggle(div()
                        .id("vault-sidebar-brand-toggle")
                        .debug_selector(|| "vault-sidebar-brand-toggle".into())
                        .role(Role::Button)
                        .aria_label(brand_tooltip.clone())
                        .tab_index(0)
                        .flex()
                        .flex_row()
                        .when(messages.is_rtl(), |row| row.flex_row_reverse())
                        .items_center()
                        .gap(px(10.0))
                        .cursor_pointer()
                        .tooltip_show_delay(std::time::Duration::from_millis(500))
                        .tooltip(move |window, cx| netcatty_ui::controls::text_tooltip(brand_tooltip.clone()).build(window, cx))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            on_toggle_collapse(
                                view,
                                VaultAction::ToggleSidebarCollapsed,
                                window,
                                cx,
                            );
                        }))
                        .child(crate::chrome::app_logo(32., 6., tokens.primary)
                            .debug_selector(|| "vault-brand-logo".into()))
                        .when(!collapsed, |this| {
                            this.child(crate::chrome::app_wordmark(20., fg, None))
                        })),
                ),
        )
        // Nav list (`VaultNavSidebarList`) — supports drag-and-drop reorder & right-click context menu
        .child({
            let drag_active = cx.has_active_drag() && !prefs.customize_drag;
            let list = netcatty_ui::prelude::scrolling_nav_list(
                "vault-nav-list",
                px(if collapsed { 6. } else { 10. }),
                px(0.),
                px(4.),
                &[],
            );
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            let list = {
                peer_drop::reset(input_owner, cx);
                list.on_mouse_up_out(MouseButton::Left, peer_drop::release)
                    .on_drag_move::<VaultNavDragPayload>(|ev, window, cx| {
                        peer_drop::hover(window, ev.event.position, cx);
                    })
            };
            list
                .children(visible_items.into_iter().enumerate().map(|(index, item)| {
                    let is_active = item.id == active_id_str;
                    let on_select = on_action.clone();
                    let item_id_click = item.id.clone();
                    let item_id_ctx = item.id.clone();
                    let item_id_drop = item.id.clone();
                    let item_id_move = item.id.clone();
                    let item_id_begin = item.id.clone();
                    let item_label_ctx = item.label.clone();
                    let item_locked = item.locked;
                    let item_can_hide = !item.locked && prefs.can_hide(&item.id);
                    let drop_position = prefs
                        .active_drop
                        .as_ref()
                        .filter(|d| drag_active && d.window == input_owner && d.target_id == item.id)
                        .map(|d| d.position);
                    let is_dragged =
                        drag_active && prefs.dragged_item.as_deref() == Some(item.id.as_str());
                    #[cfg(target_os = "macos")]
                    let is_dragged = is_dragged && prefs.drag_owner == Some(input_owner);
                    let builtin = item.builtin;
                    let tooltip_text: SharedString = item.tooltip.clone().into();
                    let drag_payload = VaultNavDragPayload {
                        item_id: item.id.clone(),
                        label: item.label.clone(),
                        from_popover: false,
                        bg: tokens.card,
                        fg: tokens.foreground,
                        border: tokens.border.alpha(0.70),
                    };

                    let row = div().id(SharedString::from(format!("vault-nav-{}", item.id)));
                    #[cfg(any(target_os = "macos", target_os = "linux"))]
                    let row = row.child(peer_drop::target(item.id.clone()));
                    row
                        .role(Role::Button)
                        .aria_label(item.label.clone())
                        .debug_selector({
                            let nav_id = format!("vault-nav-{}", item.id);
                            move || nav_id
                        })
                        .relative()
                        .when(is_dragged, |d| d.opacity(0.45))
                        .w_full()
                        .h(px(40.0))
                        .flex_shrink_0()
                        .rounded(px(RADIUS_MD))
                        .flex()
                        .flex_row()
                        .when(messages.is_rtl(), |row| row.flex_row_reverse())
                        .items_center()
                        .cursor_pointer()
                        .when(collapsed, |this| this.justify_center())
                        .when(!collapsed, |this| this.px(px(16.0)).gap(px(12.0)))
                        .when(is_active, |this| {
                            this.bg(active_bg)
                                .border_1()
                                .border_color(active_border)
                                .text_color(fg)
                                .hover(move |s| s.bg(active_hover_bg))
                        })
                        .when(!is_active, |this| {
                            this.text_color(fg)
                                .hover(move |s| s.bg(hover_bg).text_color(fg))
                        })
                        .when(collapsed && !cx.has_active_drag(), |this| {
                            this.tooltip(move |window, cx| {
                                netcatty_ui::controls::text_tooltip(tooltip_text.clone()).build(window, cx)
                            })
                        })
                        .on_drag(drag_payload, move |drag, _, _, cx| {
                            VaultNavSidebarPrefs::begin_drag(&item_id_begin, input_owner, false, cx);
                            cx.new(|_| drag.clone())
                        })
                        .on_drag_move::<VaultNavDragPayload>(move |ev, _, cx| {
                            if cx.global::<VaultNavSidebarPrefs>().customize_drag { return; }
                            VaultNavSidebarPrefs::update_drop_target(
                                input_owner,
                                &item_id_move,
                                ev.bounds,
                                ev.event.position,
                                cx,
                            );
                        })
                        .when_some(drop_position, |this, position| {
                            this.child(vault_nav_drop_indicator(position, collapsed, primary))
                        })
                        .on_drop(move |drag: &VaultNavDragPayload, _, cx| {
                            if !drag.from_popover && drag.item_id != item_id_drop {
                                let position = cx
                                    .try_global::<VaultNavSidebarPrefs>()
                                    .and_then(|p| p.active_drop.as_ref())
                                    .filter(|d| d.window == input_owner && d.target_id == item_id_drop)
                                    .map(|d| d.position)
                                    .unwrap_or(VaultNavDropPosition::Before);
                                VaultNavSidebarPrefs::reorder_item(
                                    &drag.item_id,
                                    &item_id_drop,
                                    position,
                                    cx,
                                );
                            }
                        })
                        .on_mouse_down(MouseButton::Right, move |ev, window, cx| {
                            cx.stop_propagation();
                            let pos_x: f32 = ev.position.x.into();
                            let pos_y: f32 = ev.position.y.into();
                            let viewport = window.viewport_size();
                            let viewport_w: f32 = viewport.width.into();
                            let viewport_h: f32 = viewport.height.into();
                            let focus = cx.focus_handle();
                            window.focus(&focus, cx);
                            VaultNavSidebarPrefs::open_context_menu(
                                VaultNavContextMenuState {
                                    item_id: item_id_ctx.clone(),
                                    label: item_label_ctx.clone(),
                                    index_in_visible: index,
                                    visible_len,
                                    locked: item_locked,
                                    can_hide: item_can_hide,
                                    x: pos_x,
                                    y: pos_y,
                                    viewport: (viewport_w, viewport_h),
                                    highlight: None,
                                    focus,
                                },
                                cx,
                            );
                        })
                        .on_click(cx.listener(move |view, _, window, cx| {
                            VaultNavSidebarPrefs::close_popover(window.window_handle().window_id(), cx);
                            let owns_plugins = crate::runtime::plugin_host_views::owns_window(window.window_handle().window_id(), cx);
                            if let Some(sec) = builtin {
                                if owns_plugins && cx.has_global::<VaultNavSidebarPrefs>() {
                                    cx.global_mut::<VaultNavSidebarPrefs>().selected_plugin_nav_id =
                                        None;
                                }
                                on_select(view, VaultAction::SelectNavSection(sec), window, cx);
                            } else if owns_plugins && cx.has_global::<VaultNavSidebarPrefs>() {
                                cx.global_mut::<VaultNavSidebarPrefs>().selected_plugin_nav_id =
                                    Some(item_id_click.clone());
                                cx.refresh_windows();
                            }
                        }))
                        .child(
                            div()
                                .relative()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Icon::new(item.icon).size(px(16.0)))
                                .when(collapsed, |icon_wrap| {
                                    if let Some(badge) = item.badge.as_ref() {
                                        if let Some(el) =
                                            render_plugin_view_badge(badge, true, tokens)
                                        {
                                            return icon_wrap.child(el);
                                        }
                                    }
                                    icon_wrap
                                }),
                        )
                        .when(!collapsed, |this| {
                            this.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .when(messages.is_rtl(), |el| el.text_right())
                                    .debug_selector(|| format!("vault-nav-label-{}", item.label))
                                    .child(item.label),
                            )
                            .when_some(
                                item.badge
                                    .as_ref()
                                    .and_then(|b| render_plugin_view_badge(b, false, tokens)),
                                |row, badge_el| row.child(badge_el),
                            )
                        })
                }))
        })
        // Bottom footer: ONLY the full-width ghost Settings button (`VaultViewLayout.tsx:869-912`).
        // NO standalone Customize button (`VaultNavSidebar.test.tsx:279-283`).
        .child(
            div()
                .flex_shrink_0()
                .pb(px(16.0))
                .pt(px(8.0))
                .when(collapsed, |this| this.px(px(6.0)))
                .when(!collapsed, |this| this.px(px(10.0)))
                .child(
                    div()
                        .id("vault-sidebar-settings")
                        .debug_selector(|| "vault-sidebar-settings".into())
                        .w_full()
                        .h(px(40.0))
                        .rounded(px(RADIUS_MD))
                        .flex()
                        .flex_row()
                        .when(messages.is_rtl(), |row| row.flex_row_reverse())
                        .items_center()
                        .cursor_pointer()
                        .text_color(fg)
                        .hover(move |s| s.bg(hover_bg).text_color(fg))
                        .when(collapsed, |this| {
                            this.justify_center().tooltip(move |window, cx| {
                                netcatty_ui::controls::text_tooltip(settings_label.clone()).build(window, cx)
                            })
                        })
                        .when(!collapsed, |this| this.px(px(16.0)).gap(px(12.0)))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            VaultNavSidebarPrefs::close_popover(window.window_handle().window_id(), cx);
                            on_settings(view, VaultAction::OpenSettings, window, cx);
                        }))
                        .child(Icon::new(IconName::Settings).size(px(16.0)))
                        .when(!collapsed, |this| {
                            this.child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(messages.text("common.settings")),
                            )
                        }),
                ),
        )
    ;
    attach_vault_nav_popovers(
        root, input_owner, tokens, &ui, &prefs, &active_id_str, width, &visible_ids, visible_len,
        is_customized, hover_bg, fg, muted, primary, messages, on_action, cx,
    )
}
