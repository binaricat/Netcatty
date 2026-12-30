use super::*;
use gpui_kit::base::A11yDisabledExt as _;

#[allow(clippy::too_many_arguments)]
pub(super) fn attach_vault_nav_popovers<V: 'static>(
    root: Stateful<Div>,
    input_owner: WindowId,
    tokens: &NetcattyTokens,
    ui: &netcatty_ui::prelude::UiTokens,
    prefs: &VaultNavSidebarPrefs,
    active_id_str: &str,
    width: f32,
    _visible_ids: &[String],
    _visible_len: usize,
    is_customized: bool,
    hover_bg: Hsla,
    _fg: Hsla,
    _muted: Hsla,
    primary: Hsla,
    messages: crate::chrome::i18n::Messages,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let active_id_str = active_id_str.to_string();
    let ui = *ui;
    root
        // Right-click ContextMenu for sidebar nav items (`VaultNavSidebar.tsx:251-308`)
        .when_some(prefs.context_menu.clone(), |this, menu| {
            let on_hide_action = on_action.clone();
            let active_for_hide = active_id_str.clone();
            let hide_item_id = menu.item_id.clone();
            let up_item_id = menu.item_id.clone();
            let down_item_id = menu.item_id.clone();
            let can_move_up = menu.index_in_visible > 0;
            let can_move_down = menu.index_in_visible + 1 < menu.visible_len;
            let menu_rows = 4 + usize::from(!menu.locked);
            let (menu_x, menu_y, menu_anchor) = vault_nav_context_menu_placement(
                menu.x,
                menu.y,
                menu.viewport,
                menu_rows,
            );
            let mut ctx_rows: Vec<(VaultNavCtxAction, bool)> = Vec::new();
            if !menu.locked {
                ctx_rows.push((VaultNavCtxAction::Hide, !menu.can_hide));
            }
            ctx_rows.push((VaultNavCtxAction::MoveUp, !can_move_up));
            ctx_rows.push((VaultNavCtxAction::MoveDown, !can_move_down));
            ctx_rows.push((VaultNavCtxAction::Customize, false));
            ctx_rows.push((VaultNavCtxAction::Reset, !is_customized));
            let hl = |action: VaultNavCtxAction| {
                menu.highlight
                    .is_some_and(|i| ctx_rows.get(i).is_some_and(|(a, _)| *a == action))
            };
            let label_hide = messages.format("vault.nav.hideItem", &[("label", menu.label.as_str())]);
            let label_up = messages.text("vault.nav.moveUp");
            let label_down = messages.text("vault.nav.moveDown");
            let label_customize = messages.text("vault.nav.customize");
            let label_reset = messages.text("vault.nav.resetDefault");
            let key_rows = ctx_rows.clone();
            let key_item_id = menu.item_id.clone();
            let key_active = active_id_str.clone();
            let key_on_hide = on_action.clone();

            this.child(
                deferred(
                    div()
                        .id("vault-nav-context-backdrop")
                        .absolute()
                        .inset_0()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            VaultNavSidebarPrefs::close_context_menu(cx);
                        })
                        .on_mouse_down(MouseButton::Right, |_, _, cx| {
                            VaultNavSidebarPrefs::close_context_menu(cx);
                        })
                        .child(
                            anchored()
                                .position(point(px(menu_x), px(menu_y)))
                                .anchor(menu_anchor)
                                .child(
                            div()
                                .id("vault-nav-context-menu")
                                .debug_selector(|| "vault-nav-context-menu".into())
                                .track_focus(&menu.focus)
                                .on_key_down(cx.listener(move |view, ev: &KeyDownEvent, window, cx| {
                                    let current = cx
                                        .global::<VaultNavSidebarPrefs>()
                                        .context_menu
                                        .as_ref()
                                        .and_then(|m| m.highlight);
                                    let enabled: Vec<usize> = key_rows
                                        .iter()
                                        .enumerate()
                                        .filter(|(_, (_, disabled))| !*disabled)
                                        .map(|(i, _)| i)
                                        .collect();
                                    let handled = match ev.keystroke.key.as_str() {
                                        "escape" => {
                                            VaultNavSidebarPrefs::close_context_menu(cx);
                                            true
                                        }
                                        key @ ("down" | "up" | "home" | "end") => {
                                            let next = match (key, current) {
                                                ("home", _) => enabled.first().copied(),
                                                ("end", _) => enabled.last().copied(),
                                                ("down", None) => enabled.first().copied(),
                                                ("up", None) => enabled.last().copied(),
                                                ("down", Some(c)) => {
                                                    enabled.iter().copied().find(|&i| i > c).or(Some(c))
                                                }
                                                (_, Some(c)) => {
                                                    enabled.iter().rev().copied().find(|&i| i < c).or(Some(c))
                                                }
                                                _ => None,
                                            };
                                            VaultNavSidebarPrefs::set_context_menu_highlight(next, cx);
                                            true
                                        }
                                        "enter" | "space" => {
                                            if let Some((action, disabled)) =
                                                current.and_then(|i| key_rows.get(i).copied())
                                            {
                                                if !disabled {
                                                    VaultNavSidebarPrefs::close_context_menu(cx);
                                                    run_vault_nav_ctx_action(
                                                        action,
                                                        &key_item_id,
                                                        &key_active,
                                                        &key_on_hide,
                                                        view,
                                                        window,
                                                        cx,
                                                    );
                                                }
                                            }
                                            true
                                        }
                                        _ => false,
                                    };
                                    if handled {
                                        cx.stop_propagation();
                                    }
                                }))
                                .min_w(px(192.0))
                                .rounded(px(6.0))
                                .bg(ui.popover)
                                .border_1()
                                .border_color(ui.border.alpha(0.75))
                                .shadow(vec![
                                    BoxShadow::new(px(0.0), px(8.0), black().alpha(0.28))
                                        .blur_radius(px(18.0)),
                                ])
                                .p(px(4.0))
                                .flex()
                                .flex_col()
                                .gap(px(0.0))
                                .occlude()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_mouse_down_out(|_, _, cx| {
                                    VaultNavSidebarPrefs::close_context_menu(cx);
                                })
                                .when(!menu.locked, |m| {
                                    let disabled = !menu.can_hide;
                                    m.child(
                                        div()
                                            .id("vault-nav-ctx-hide")
                                            .when(hl(VaultNavCtxAction::Hide), |d| d.bg(hover_bg))
                                            .debug_selector(|| "vault-nav-ctx-hide".into())
                                            .h(px(32.0))
                                            .px(px(8.0))
                                            .gap(px(8.0))
                                            .rounded(px(RADIUS_SM))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .text_size(px(14.0))
                                            .when(disabled, |d| {
                                                d.text_color(ui.muted_foreground.alpha(0.5))
                                            })
                                            .when(!disabled, |d| {
                                                d.cursor_pointer()
                                                    .text_color(ui.foreground)
                                                    .hover(move |s| s.bg(hover_bg))
                                                    .on_click(cx.listener(
                                                        move |view, _, window, cx| {
                                                            if let Some(fb) =
                                                                VaultNavSidebarPrefs::set_item_visible(
                                                                    &hide_item_id,
                                                                    false,
                                                                    &active_for_hide,
                                                                    cx,
                                                                )
                                                            {
                                                                if let Some(sec) =
                                                                    builtin_section_from_id(&fb)
                                                                {
                                                                    on_hide_action(
                                                                        view,
                                                                        VaultAction::SelectNavSection(
                                                                            sec,
                                                                        ),
                                                                        window,
                                                                        cx,
                                                                    );
                                                                }
                                                            }
                                                        },
                                                    ))
                                            })
                                            .child(
                                                Icon::new(IconName::EyeOff)
                                                    .size(px(14.0))
                                                    .text_color(ui.muted_foreground),
                                            )
                                            .child(label_hide),
                                    )
                                })
                                .child(
                                    div()
                                        .id("vault-nav-ctx-move-up")
                                        .when(hl(VaultNavCtxAction::MoveUp), |d| d.bg(hover_bg))
                                        .h(px(32.0))
                                        .px(px(8.0))
                                        .gap(px(8.0))
                                        .rounded(px(RADIUS_SM))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .text_size(px(14.0))
                                        .when(!can_move_up, |d| {
                                            d.text_color(ui.muted_foreground.alpha(0.5))
                                        })
                                        .when(can_move_up, |d| {
                                            d.cursor_pointer()
                                                .text_color(ui.foreground)
                                                .hover(move |s| s.bg(hover_bg))
                                                .on_click(move |_, _, cx| {
                                                    VaultNavSidebarPrefs::move_item(
                                                        &up_item_id,
                                                        VaultNavMoveDirection::Up,
                                                        true,
                                                        cx,
                                                    );
                                                })
                                        })
                                        .child(
                                            Icon::new(IconName::ChevronUp)
                                                .size(px(14.0))
                                                .text_color(ui.muted_foreground),
                                        )
                                        .child(label_up),
                                )
                                .child(
                                    div()
                                        .id("vault-nav-ctx-move-down")
                                        .when(hl(VaultNavCtxAction::MoveDown), |d| d.bg(hover_bg))
                                        .h(px(32.0))
                                        .px(px(8.0))
                                        .gap(px(8.0))
                                        .rounded(px(RADIUS_SM))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .text_size(px(14.0))
                                        .when(!can_move_down, |d| {
                                            d.text_color(ui.muted_foreground.alpha(0.5))
                                        })
                                        .when(can_move_down, |d| {
                                            d.cursor_pointer()
                                                .text_color(ui.foreground)
                                                .hover(move |s| s.bg(hover_bg))
                                                .on_click(move |_, _, cx| {
                                                    VaultNavSidebarPrefs::move_item(
                                                        &down_item_id,
                                                        VaultNavMoveDirection::Down,
                                                        true,
                                                        cx,
                                                    );
                                                })
                                        })
                                        .child(
                                            Icon::new(IconName::ChevronDown)
                                                .size(px(14.0))
                                                .text_color(ui.muted_foreground),
                                        )
                                        .child(label_down),
                                )
                                // Separator
                                .child(
                                    div()
                                        .w_full()
                                        .h(px(1.0))
                                        .my(px(4.0))
                                        .bg(ui.border.alpha(0.55)),
                                )
                                .child(
                                    div()
                                        .id("vault-nav-ctx-customize")
                                        .when(hl(VaultNavCtxAction::Customize), |d| d.bg(hover_bg))
                                        .debug_selector(|| "vault-nav-ctx-customize".into())
                                        .h(px(32.0))
                                        .px(px(8.0))
                                        .gap(px(8.0))
                                        .rounded(px(RADIUS_SM))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .cursor_pointer()
                                        .text_size(px(14.0))
                                        .text_color(ui.foreground)
                                        .hover(move |s| s.bg(hover_bg))
                                        .on_click(|_, _, cx| {
                                            VaultNavSidebarPrefs::open_customize_popover(cx);
                                        })
                                        .child(
                                            Icon::new(IconName::SlidersHorizontal)
                                                .size(px(14.0))
                                                .text_color(ui.muted_foreground),
                                        )
                                        .child(label_customize),
                                )
                                .child(
                                    div()
                                        .id("vault-nav-ctx-reset")
                                        .when(hl(VaultNavCtxAction::Reset), |d| d.bg(hover_bg))
                                        .debug_selector(|| "vault-nav-ctx-reset".into())
                                        .h(px(32.0))
                                        .px(px(8.0))
                                        .gap(px(8.0))
                                        .rounded(px(RADIUS_SM))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .text_size(px(14.0))
                                        .when(!is_customized, |d| {
                                            d.text_color(ui.muted_foreground.alpha(0.5))
                                        })
                                        .when(is_customized, |d| {
                                            d.cursor_pointer()
                                                .text_color(ui.foreground)
                                                .hover(move |s| s.bg(hover_bg))
                                                .on_click(|_, _, cx| {
                                                    VaultNavSidebarPrefs::reset_defaults(cx);
                                                })
                                        })
                                        .child(
                                            Icon::new(IconName::RotateCcw)
                                                .size(px(14.0))
                                                .text_color(ui.muted_foreground),
                                        )
                                        .child(label_reset),
                                ),
                                ),
                        ),
                )
                .with_priority(15),
            )
        })
        // Floating `VaultNavCustomizePopover` (`VaultNavCustomizePopover.tsx:80-277`)
        .when(prefs.customize_open, |this| {
            let manageable_ids = prefs.manageable_ids();
            let manageable_items: Vec<ResolvedNavDescriptor> = manageable_ids
                .iter()
                .filter_map(|id| resolve_nav_descriptor(id, &prefs.plugin_pages, messages))
                .collect();
            let total_count = manageable_items.len();
            let visible_count = manageable_items
                .iter()
                .filter(|item| !prefs.config.hidden.iter().any(|h| h == &item.id))
                .count();
            let popover_left = width + 8.0;

            this.child(
                deferred(
                    div()
                        .id("vault-nav-customize-backdrop")
                        .absolute()
                        .inset_0()
                        .on_mouse_down(MouseButton::Left, |_, window, cx| {
                            VaultNavSidebarPrefs::close_popover(window.window_handle().window_id(), cx);
                        })
                        .child(
                            div()
                                .id("vault-nav-customize-popover-wrap")
                                .absolute()
                                .left(px(popover_left))
                                .bottom(px(56.0))
                                .occlude()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_mouse_down_out(|_, window, cx| {
                                    VaultNavSidebarPrefs::close_popover(window.window_handle().window_id(), cx);
                                })
                                .on_click(|_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .child(
                                    NcPopover::new("vault-nav-customize-popover", &ui)
                                        .non_deferred()
                                        .width(288.0)
                                        .p(0.0)
                                        .on_close(|window, cx| {
                                            VaultNavSidebarPrefs::close_popover(window.window_handle().window_id(), cx);
                                        })
                                        // Header: title + visibleCount/total + customizeHint
                                        .child(
                                            div()
                                                .w_full()
                                                .px(px(12.0))
                                                .py(px(10.0))
                                                .border_b_1()
                                                .border_color(ui.border.alpha(0.60))
                                                .flex()
                                                .flex_col()
                                                .gap(px(2.0))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .justify_between()
                                                        .gap(px(8.0))
                                                        .child(
                                                            div()
                                                                .text_size(px(12.0))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(ui.foreground)
                                                                .child(messages.text("vault.nav.customize")),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(11.0))
                                                                .text_color(ui.muted_foreground)
                                                                .child(format!(
                                                                    "{visible_count}/{total_count}"
                                                                )),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(11.0))
                                                        .text_color(ui.muted_foreground)
                                                        .child(messages.text("vault.nav.customizeHint")),
                                                ),
                                        )
                                        // Scrollable list (`max-h-[340px] overflow-y-auto p-1.5 space-y-0.5`)
                                        .child(
                                            div()
                                                .id("vault-nav-customize-list")
                                                .role(Role::List)
                                                .aria_label(messages.text("vault.nav.customize"))
                                                .debug_selector(|| "vault-nav-customize-list".into())
                                                .w_full()
                                                .max_h(px(340.0))
                                                .overflow_y_scroll()
                                                .p(px(6.0))
                                                .flex()
                                                .flex_col()
                                                .gap(px(2.0))
                                                .children(manageable_items.into_iter().enumerate().map(
                                                    |(idx, item)| {
                                                        let item_visible = !prefs
                                                            .config
                                                            .hidden
                                                            .iter()
                                                            .any(|h| h == &item.id);
                                                        let item_can_hide =
                                                            !item.locked && prefs.can_hide(&item.id);
                                                        let disable_toggle = item.locked
                                                            || (item_visible && !item_can_hide);
                                                        let move_buttons = MoveButtons {
                                                            id: item.id.clone(), label: item.label.clone(),
                                                            index: idx, count: total_count, ui,
                                                        };
                                                        let group = SharedString::from(format!("vault-nav-cust-group-{}", item.id));
                                                        let row_id = format!("vault-nav-cust-row-{}", item.id);
                                                        let id_toggle = item.id.clone();
                                                        let toggle_label = messages.format("vault.nav.toggleVisibility", &[("label", &item.label)]);
                                                        let active_for_toggle = active_id_str.clone();
                                                        let on_toggle_action = on_action.clone();
                                                        let drag_payload = VaultNavDragPayload {
                                                            item_id: item.id.clone(),
                                                            label: item.label.clone(),
                                                            from_popover: true,
                                                            bg: tokens.card,
                                                            fg: tokens.foreground,
                                                            border: tokens.border.alpha(0.70),
                                                        };

                                                        let row = div()
                                                            .id(SharedString::from(row_id.clone()))
                                                            .debug_selector(move || row_id.clone())
                                                            .role(Role::ListItem)
                                                            .group(group.clone())
                                                            .relative()
                                                            .w_full()
                                                            .flex_shrink_0()
                                                            .px(px(8.0))
                                                            .py(px(6.0))
                                                            .rounded(px(RADIUS_SM))
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(8.0))
                                                            .hover(move |s| s.bg(hover_bg));
                                                        draggable_row(row, input_owner, prefs, drag_payload, primary)
                                                            .child(div().cursor_grab().flex_shrink_0().text_color(ui.muted_foreground.alpha(0.60))
                                                                .group_hover(group, move |s| s.text_color(ui.muted_foreground))
                                                                .child(Icon::new(IconName::GripVertical).size(px(13.))))
                                                            // Item icon
                                                            .child(
                                                                Icon::new(item.icon)
                                                                    .size(px(15.0))
                                                                    .text_color(
                                                                        ui.muted_foreground,
                                                                    ),
                                                            )
                                                            // Label + optional "Plugin" pill
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .min_w_0()
                                                                    .flex()
                                                                    .flex_row()
                                                                    .items_center()
                                                                    .gap(px(6.0))
                                                                    .child(
                                                                        div()
                                                                            .min_w_0()
                                                                            .overflow_hidden()
                                                                            .whitespace_nowrap()
                                                                            .text_ellipsis()
                                                                            .text_size(px(12.0))
                                                                            .font_weight(
                                                                                FontWeight::MEDIUM,
                                                                            )
                                                                            .text_color(
                                                                                if item_visible {
                                                                                    ui.foreground
                                                                                } else {
                                                                                    ui.muted_foreground
                                                                                },
                                                                            )
                                                                            .child(item.label),
                                                                    )
                                                                    .when(
                                                                        item.plugin_name.is_some(),
                                                                        |lbl| {
                                                                            lbl.child(
                                                                                div()
                                                                                    .px(px(4.0))
                                                                                    .py(px(1.0))
                                                                                    .rounded(px(3.0))
                                                                                    .bg(ui.secondary)
                                                                                    .text_size(px(9.0))
                                                                                    .font_weight(FontWeight::MEDIUM)
                                                                                    .text_color(ui.muted_foreground)
                                                                                    .child(messages.text("vault.nav.pluginBadge")),
                                                                            )
                                                                        },
                                                                    ),
                                                            )
                                                            .child(move_buttons)
                                                            // Locked Pin icon OR compact visibility Switch
                                                            .child(if item.locked {
                                                                div()
                                                                    .id(SharedString::from(format!(
                                                                        "vault-nav-pin-{}",
                                                                        item.id
                                                                    )))
                                                                    .w(px(32.0))
                                                                    .pr(px(4.0))
                                                                    .flex()
                                                                    .items_center()
                                                                    .justify_end()
                                                                    .aria_label(messages.text("vault.nav.alwaysVisible"))
                                                                    .tooltip(move |window, cx| {
                                                                        netcatty_ui::controls::text_tooltip(messages.text("vault.nav.alwaysVisible"))
                                                                            .build(window, cx)
                                                                    })
                                                                    .child(
                                                                        Icon::new(IconName::Pin)
                                                                            .size(px(12.0))
                                                                            .text_color(
                                                                                ui.muted_foreground
                                                                                    .alpha(0.70),
                                                                            ),
                                                                    )
                                                                    .into_any_element()
                                                            } else {
                                                                div()
                                                                    .w(px(32.0))
                                                                    .flex()
                                                                    .items_center()
                                                                    .justify_end()
                                                                    .child(
                                                                        VisibilitySwitch {
                                                                                label: toggle_label.into(),
                                                                                button: NcSwitch::new(
                                                                                    SharedString::from(format!("vault-nav-vis-{}", item.id)),
                                                                                    item_visible, &ui,
                                                                                )
                                                                                .size(NcSwitchSize::Compact)
                                                                                .disabled(disable_toggle)
                                                                                .on_change(cx.processor(move |view, next: bool, window, cx| {
                                                                                    let fallback = VaultNavSidebarPrefs::set_item_visible(
                                                                                        &id_toggle, next, &active_for_toggle, cx,
                                                                                    );
                                                                                    if let Some(sec) = fallback.as_deref().and_then(builtin_section_from_id) {
                                                                                        on_toggle_action(view, VaultAction::SelectNavSection(sec), window, cx);
                                                                                    }
                                                                                })),
                                                                            },
                                                                    )
                                                                    .into_any_element()
                                                            })
                                                    },
                                                )),
                                        )
                                        // Footer: border-t + right-aligned Reset to default button
                                        .child(
                                            div()
                                                .w_full()
                                                .border_t_1()
                                                .border_color(ui.border.alpha(0.60))
                                                .px(px(10.0))
                                                .py(px(8.0))
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .justify_end()
                                                .child(
                                                    div()
                                                        .id("vault-nav-customize-reset")
                                                        .debug_selector(|| "vault-nav-customize-reset".into())
                                                        .role(Role::Button)
                                                        .aria_label(messages.text("vault.nav.resetDefault"))
                                                        .h(px(28.0))
                                                        .px(px(8.0))
                                                        .gap(px(6.0))
                                                        .rounded(px(RADIUS_SM))
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .text_size(px(12.0))
                                                        .when(!is_customized, |b| {
                                                            b.text_color(
                                                                ui.muted_foreground.alpha(0.45),
                                                            )
                                                        })
                                                        .when(is_customized, |b| {
                                                            b.cursor_pointer().focusable().tab_index(0)
                                                                .focus_visible(move |s| s.bg(hover_bg))
                                                                .text_color(ui.muted_foreground)
                                                                .hover(move |s| {
                                                                    s.bg(hover_bg)
                                                                        .text_color(ui.foreground)
                                                                })
                                                                .on_click(|_, _, cx| {
                                                                    VaultNavSidebarPrefs::reset_defaults(cx);
                                                                })
                                                        })
                                                        .child(
                                                            Icon::new(IconName::RotateCcw)
                                                                .size(px(12.0)),
                                                        )
                                                        .child(messages.text("vault.nav.resetDefault"))
                                                        .a11y_disabled(!is_customized),
                                                ),
                                        ),
                                ),
                        ),
                )
                .with_priority(15),
            )
        })
}

fn draggable_row(
    row: Stateful<Div>,
    owner: WindowId,
    prefs: &VaultNavSidebarPrefs,
    payload: VaultNavDragPayload,
    primary: Hsla,
) -> Stateful<Div> {
    let id = payload.item_id.clone();
    let active = prefs.customize_drag && prefs.drag_owner == Some(owner);
    let dragging = active && prefs.dragged_item.as_ref() == Some(&id);
    let position = prefs.active_drop.as_ref()
        .filter(|target| active && target.window == owner && target.target_id == id)
        .map(|target| target.position);
    let moving = id.clone();
    row.when(dragging, |el| el.opacity(0.45))
        .on_drag(payload, move |drag, _, _, cx| {
            VaultNavSidebarPrefs::begin_drag(&drag.item_id, owner, true, cx);
            cx.new(|_| drag.clone())
        })
        .on_drag_move::<VaultNavDragPayload>(move |ev, _, cx| {
            let prefs = cx.global::<VaultNavSidebarPrefs>();
            if prefs.customize_drag && prefs.drag_owner == Some(owner) {
                VaultNavSidebarPrefs::update_drop_target(owner, &moving, ev.bounds, ev.event.position, cx);
            }
        })
        .when_some(position, |el, position| {
            let line = div().absolute().left(px(6.)).right(px(6.)).h(px(2.))
                .debug_selector(|| "vault-nav-cust-insertion-line".into())
                .rounded_full().bg(primary);
            el.child(match position {
                VaultNavDropPosition::Before => line.top(px(-1.)),
                VaultNavDropPosition::After => line.bottom(px(-1.)),
            })
        })
        .on_drop(move |drag: &VaultNavDragPayload, _, cx| {
            let prefs = cx.global::<VaultNavSidebarPrefs>();
            if !drag.from_popover || !prefs.customize_drag || prefs.drag_owner != Some(owner) {
                return;
            }
            if let Some(target) = prefs.active_drop.as_ref()
                .filter(|target| target.window == owner && target.target_id == id)
            {
                VaultNavSidebarPrefs::reorder_item(&drag.item_id, &id, target.position, cx);
            }
        })
}

#[derive(IntoElement)]
struct MoveButtons {
    id: String,
    label: String,
    index: usize,
    count: usize,
    ui: netcatty_ui::prelude::UiTokens,
}

impl RenderOnce for MoveButtons {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = crate::chrome::i18n::Messages::current(cx);
        let ui = self.ui;
        let group = SharedString::from(format!("vault-nav-cust-group-{}", self.id));
        let mut actions = div().flex().flex_shrink_0().items_center().gap(px(2.));
        let mut focused = false;
        for (name, key, icon, direction, disabled) in [
            ("up", "vault.nav.moveUp", IconName::ChevronUp, VaultNavMoveDirection::Up, self.index == 0),
            ("down", "vault.nav.moveDown", IconName::ChevronDown, VaultNavMoveDirection::Down, self.index + 1 == self.count),
        ] {
            let id = self.id.clone();
            let selector = format!("vault-nav-cust-{name}-{id}");
            let handle = window.use_keyed_state(
                SharedString::from(format!("{selector}-focus")), cx, |_, cx| cx.focus_handle().tab_stop(true),
            ).read(cx).clone();
            let selected = handle.is_focused(window);
            focused |= selected;
            let focus_debug = format!("{selector}-focused");
            let move_id = id.clone();
            actions = actions.child(
                div().id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector.clone())
                    .role(Role::Button).aria_label(format!("{}: {}", m.text(key), self.label))
                    .p(px(2.)).rounded(px(3.)).text_color(ui.muted_foreground)
                    .when(disabled, |b| b.opacity(0.3))
                    .when(!disabled, |b| b.track_focus(&handle).tab_index(0)
                        .cursor_pointer()
                        .focus_visible(move |s| s.bg(ui.secondary).text_color(ui.foreground))
                        .hover(move |s| s.bg(ui.background.alpha(0.8)).text_color(ui.foreground))
                        .on_key_down(move |ev: &KeyDownEvent, w, cx| {
                            if ev.keystroke.modifiers == Default::default()
                                && matches!(ev.keystroke.key.as_str(), "space" | "enter") {
                                cx.stop_propagation();
                                w.prevent_default();
                                VaultNavSidebarPrefs::move_item(&move_id, direction, false, cx);
                            }
                        })
                        .on_click(move |_, _, cx| VaultNavSidebarPrefs::move_item(&id, direction, false, cx)))
                    .child(div().when(selected, |el| el.debug_selector(move || focus_debug.clone()))
                        .child(Icon::new(icon).size(px(12.))))
                    .a11y_disabled(disabled)
            );
        }
        actions.opacity(if focused { 1. } else { 0. }).group_hover(group, |s| s.opacity(1.))
    }
}

#[derive(IntoElement)]
struct VisibilitySwitch {
    label: SharedString,
    button: NcSwitch,
}

impl RenderOnce for VisibilitySwitch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window.use_keyed_state("vault-nav-visibility", cx, |_, cx| cx.focus_handle().tab_stop(true))
            .read(cx).clone();
        self.button.labelled_focus(focus, self.label)
    }
}
