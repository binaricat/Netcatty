use super::*;
mod grid_motion;
mod relay;
pub(crate) use grid_motion::GridMotion;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use std::rc::Rc;

struct PfRuleSnapshot {
    id: String,
    label: String,
    letter: &'static str,
    summary: String,
    relay: Option<Rc<relay::Relay>>,
    kind: ForwardRuleType,
    well_bg: Hsla,
    well_fg: Hsla,
    status_dot: Hsla,
    pulsing: bool,
    error: Option<String>,
    stoppable: bool,
    pending: bool,
    generation: u64,
    is_selected: bool,
}

pub fn render_port_forwarding_view<V: 'static>(input_owner: gpui_kit::WindowId,
    tokens: &NetcattyTokens,
    state: &PortForwardingState,
    viewport_width: f32,
    host_editor_open: bool,
    custom_groups: &[String],
    groups: &[HostGroup],
    ungrouped: &[HostEntry],
    on_action: impl Fn(&mut V, PortForwardAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let ui = to_ui_tokens(tokens);
    let messages = crate::chrome::i18n::Messages::current(cx);
    let fg = ui.foreground;
    let muted = ui.muted_foreground;
    let list_hover_bg = ui.secondary.alpha(0.60);
    let grid_cols: u16 = if viewport_width >= 1024. { 3 } else if viewport_width >= 768. { 2 } else { 1 };

    let has_startable = state.rules.iter().any(|r| !state.stoppable(&r.id));
    let has_stoppable = state.live.keys().any(|id| state.stoppable(id));

    let search_key = format!("{PF_SEARCH_PREFIX}{}", state.search_rev);
    let live_query = live_input_value(input_owner, &search_key, &state.search_query, cx);
    let filtered_rules = state.filtered_rules(&live_query);

    let editing_rule = state
        .editing_id
        .as_deref()
        .and_then(|id| state.rules.iter().find(|r| r.id == id));

    let search_on_change =
        view_text_callback(cx, on_action.clone(), PortForwardAction::SetSearchQuery);

    let weak_menu = cx.entity().downgrade();
    let on_menu = on_action.clone();
    let weak_start_all = cx.entity().downgrade();
    let on_start_all = on_action.clone();
    let weak_stop_all = cx.entity().downgrade();
    let on_stop_all = on_action.clone();
    let weak_view = cx.entity().downgrade();
    let on_view_toggle = on_action.clone();
    let weak_sort = cx.entity().downgrade();
    let on_sort = on_action.clone();

    let on_esc = on_action.clone();
    let has_open_popover = state.new_menu_open || state.list_menu.is_some() || state.rule_menu.is_some();
    let has_open_aside = state.aside_open;
    let picker_open = state.host_picker.is_some();
    let picker_menu = state.host_picker.as_ref().is_some_and(TargetPicker::has_open_menu);

    div()
        .id("vault-port-forwarding-view")
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_row()
        .overflow_hidden()
        .on_key_down(cx.listener(move |v, ev: &KeyDownEvent, w, cx| {
            if ev.keystroke.key == "escape" {
                if picker_open && !host_editor_open {
                    on_esc(v, PortForwardAction::HostPicker(if picker_menu { HostPickerAction::DismissMenu } else { HostPickerAction::Close }), w,cx);
                    cx.stop_propagation();
                } else if has_open_popover {
                    on_esc(v, PortForwardAction::ClosePopovers, w, cx);
                } else if has_open_aside {
                    UiInputRegistry::remove_prefix(w.window_handle().window_id(), PF_FORM_PREFIX, cx);
                    on_esc(v, PortForwardAction::CloseAside, w, cx);
                }
            }
        }))
        .child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                // Official VaultPageHeader (`PortForwardingNew.tsx:745-845`)
                .child(
                    netcatty_ui::vault::vault_toolbar(ui.border)
                        .id("pf-page-header")
                        // Electron draws the toolbar's divider over its bottom padding.
                        .pb(px(7.))
                        .child(
                            NcButton::new("pf-new-rule", &ui)
                                .variant(NcButtonVariant::VaultHeader)
                                .size(NcButtonSize::Default)
                                .icon(IconName::Zap)
                                .label(messages.text("pf.action.newForwarding"))
                                .trailing_icon(if state.new_menu_open { IconName::ChevronUp } else { IconName::ChevronDown })
                                .active(state.new_menu_open)
                                .on_click(move |_, window, cx| {
                                    if let Some(view) = weak_menu.upgrade() {
                                        let cb = on_menu.clone();
                                        view.update(cx, |v, cx| {
                                            cb(v, PortForwardAction::ToggleNewMenu, window, cx);
                                        });
                                    }
                                }),
                        )
                        .child(
                            NcButton::new("pf-start-all", &ui)
                                .variant(NcButtonVariant::VaultHeader)
                                .size(NcButtonSize::Default)
                                .icon(IconName::Play)
                                .label(messages.text("pf.action.startAll"))
                                .accessibility_label(messages.text("pf.action.startAll"))
                                .disabled(!has_startable || !state.bulk_pending.is_empty())
                                .on_click(move |_, window, cx| {
                                    if let Some(view) = weak_start_all.upgrade() {
                                        let cb = on_start_all.clone();
                                        view.update(cx, |v, cx| {
                                            cb(v, PortForwardAction::StartAll, window, cx);
                                        });
                                    }
                                }),
                        )
                        .child(
                            NcButton::new("pf-stop-all", &ui)
                                .variant(NcButtonVariant::VaultHeader)
                                .size(NcButtonSize::Default)
                                .icon(IconName::Square)
                                .label(messages.text("pf.action.stopAll"))
                                .accessibility_label(messages.text("pf.action.stopAll"))
                                .disabled(!has_stoppable || !state.bulk_pending.is_empty())
                                .on_click(move |_, window, cx| {
                                    if let Some(view) = weak_stop_all.upgrade() {
                                        let cb = on_stop_all.clone();
                                        view.update(cx, |v, cx| {
                                            cb(v, PortForwardAction::StopAll, window, cx);
                                        });
                                    }
                                }),
                        )
                        // Right: Real NcInput search + View Mode + Sort
                        .child(
                            div()
                                .ml_auto()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .min_w_0()
                                .child(
                                    div()
                                        .id("pf-search-box")
                                        .w(px(if viewport_width < 1024. { 176.0 } else { 256.0 }))
                                        .child(
                                            VaultLiveInput::new(
                                                search_key,
                                                state.search_query.clone(),
                                                messages.text("common.searchPlaceholder"),
                                                &ui,
                                            )
                                            .size(NcInputSize::VaultSearch)
                                            .cleanable(true)
                                            .on_change(search_on_change),
                                        ),
                                )
                                .child(vault_header_icon_chevron_btn(
                                    "pf-view-mode",
                                    if state.list_mode {
                                        IconName::List
                                    } else {
                                        IconName::LayoutGrid
                                    },
                                    &ui,
                                    move |_, window, cx| {
                                        if let Some(view) = weak_view.upgrade() {
                                            let cb = on_view_toggle.clone();
                                            view.update(cx, |v, cx| {
                                                cb(v, PortForwardAction::OpenListMenu(true), window, cx);
                                            });
                                        }
                                    },
                                ))
                                .child(vault_header_icon_chevron_btn(
                                    "pf-sort-mode",
                                    state.sort_mode.icon(),
                                    &ui,
                                    move |_, window, cx| {
                                        if let Some(view) = weak_sort.upgrade() {
                                            let cb = on_sort.clone();
                                            view.update(cx, |v, cx| {
                                                cb(v, PortForwardAction::OpenListMenu(false), window, cx);
                                            });
                                        }
                                    },
                                )),
                        ),
                )
                .when_some(state.list_menu,|host,view|{
                    let cb=on_action.clone();let weak=cx.weak_entity();
                    host.child(render_popover_dismiss_backdrop("pf-list-menu-dismiss",move|w,cx|{let _=weak.update(cx,|s,cx|cb(s,PortForwardAction::ClosePopovers,w,cx));}))
                        .child(div().absolute().right(px(if view{62.}else{14.})).top(px(58.)).child(list_controls::menu(view,state,&ui,on_action.clone(),cx)))
                })
                // New Forwarding Popover Menu (`PortForwardingNew.tsx:767-792`, deferred via `NcPopover`)
                .when(state.new_menu_open, |this| {
                    let entries: [(ForwardRuleType, IconName, Hsla, &str); 3] = [
                        (
                            ForwardRuleType::Local,
                            IconName::Globe,
                            rgb(0x3b82f6).into(),
                            messages.text("pf.type.menu.local"),
                        ),
                        (
                            ForwardRuleType::Remote,
                            IconName::Server,
                            rgb(0xf97316).into(),
                            messages.text("pf.type.menu.remote"),
                        ),
                        (
                            ForwardRuleType::Dynamic,
                            IconName::Shuffle,
                            rgb(0xa855f7).into(),
                            messages.text("pf.type.menu.dynamic"),
                        ),
                    ];
                    let menu_items: Vec<AnyElement> = entries
                        .into_iter()
                        .map(|(rt, icon, icon_col, title)| {
                            let cb = on_action.clone();
                            let weak = cx.entity().downgrade();
                            let hover_bg = ui.accent;
                            div()
                                .id(SharedString::from(format!("pf-menu-{}", rt.short_label())))
                                .debug_selector(move ||format!("pf-menu-{}",rt.short_label()))
                                .whitespace_nowrap()
                                .px(px(12.0))
                                .py(px(8.0))
                                .rounded(px(RADIUS_SM))
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover_bg))
                                .on_click(move |_, window, cx| {
                                    UiInputRegistry::remove_prefix(window.window_handle().window_id(), PF_FORM_PREFIX, cx);
                                    if let Some(view) = weak.upgrade() {
                                        let cb = cb.clone();
                                        view.update(cx, |v, cx| {
                                            cb(
                                                v,
                                                PortForwardAction::OpenCreateOfType(rt),
                                                window,
                                                cx,
                                            );
                                        });
                                    }
                                })
                                .flex()
                                .flex_row()
                                .when(messages.is_rtl(), |row| {
                                    let mut row = row.flex_row_reverse();
                                    // Chromium uses Geeza Pro for Arabic missing from Mona Sans.
                                    if cfg!(target_os = "macos") {
                                        row.text_style().font_fallbacks = Some(FontFallbacks::from_fonts(
                                            vec!["Geeza Pro".into(), ".SystemUIFont".into()],
                                        ));
                                    }
                                    row
                                })
                                .h(px(40.))
                                .items_center()
                                .gap(px(12.))
                                .text_size(px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(Icon::new(icon).size(px(16.)).text_color(icon_col))
                                .child(title)
                                .into_any_element()
                        })
                        .collect();

                    let weak_dismiss = cx.entity().downgrade();
                    let cb_dismiss = on_action.clone();
                    this.child(render_popover_dismiss_backdrop(
                        "pf-new-popover-backdrop",
                        move |window, cx| {
                            if let Some(view) = weak_dismiss.upgrade() {
                                let cb = cb_dismiss.clone();
                                view.update(cx, |v, cx| {
                                    cb(v, PortForwardAction::ClosePopovers, window, cx);
                                });
                            }
                        },
                    ))
                    .child(
                        div()
                            .absolute()
                            .left(px(16.0))
                            .top(px(56.0))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(NcPopover::new("pf-new-popover", &ui)
                                .p(4.)
                                .shadow_md()
                                .child(div().flex().flex_col().children(menu_items))),
                    )
                })
                // Scrollable rules body
                .child(
                    div()
                        .id("pf-list-scroll")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .child(if filtered_rules.is_empty() {
                            div()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .py(px(64.0))
                                .flex()
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .text_color(muted)
                                .child(
                                    div()
                                        .w(px(64.0))
                                        .h(px(64.0))
                                        .mb(px(16.0))
                                        .rounded(px(16.0))
                                        .bg(ui.secondary.alpha(0.80))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            Icon::new(IconName::ArrowLeftRight)
                                                .size(px(32.0))
                                                .text_color(muted.alpha(0.60)),
                                        ),
                                )
                                .child(
                                    div()
                                        .mb(px(8.0))
                                        .text_size(px(17.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(fg)
                                        .child(messages.text("pf.empty.title")),
                                )
                                .child(
                                    div()
                                        .max_w(px(360.0))
                                        .text_size(px(13.0))
                                        .text_color(muted)
                                        .child(messages.text("pf.empty.desc")),
                                )
                                .into_any_element()
                        } else {
                            let is_grid = !state.list_mode;
                            let cols = if is_grid {
                                (grid_cols.max(1)) as usize
                            } else {
                                1
                            };
                            let count = filtered_rules.len();
                            let reorder = search_is_blank(&live_query);
                            let hosts: BTreeMap<_, _> = groups.iter().flat_map(|g| &g.hosts)
                                .chain(ungrouped).map(|h| (h.id.as_str(), h)).collect();
                            let mut relays = BTreeMap::new();
                            let items: Rc<Vec<PfRuleSnapshot>> = Rc::new(
                                filtered_rules
                                    .into_iter()
                                    .map(|rule| {
                                        let is_selected = state.selected_id.as_deref() == Some(&rule.id);
                                        let (well_bg, well_fg) =
                                            rule.rule_type.well_colors(rule.active, tokens);
                                        let stoppable = state.stoppable(&rule.id);
                                        let phase = state.live.get(&rule.id);
                                        let (status_dot, pulsing) = pf_status_dot_style(
                                            phase.map(|s| s.status),
                                            rule.active,
                                            stoppable,
                                            ui,
                                        );
                                        PfRuleSnapshot {
                                            id: rule.id.clone(),
                                            label: rule.label.clone(),
                                            letter: rule.rule_type.letter(),
                                            summary: rule.summary(messages),
                                            kind: rule.rule_type,
                                            relay: rule.host_id.as_deref().and_then(|id| hosts.get(id))
                                                .map(|host| relays.entry(host.id.as_str())
                                                    .or_insert_with(|| Rc::new(relay::Relay::from(*host))).clone()),
                                            well_bg,
                                            well_fg,
                                            status_dot,
                                            pulsing,
                                            error: phase.filter(|p| matches!(p.status,
                                                netcatty_transport::types::PortForwardStatus::Error |
                                                netcatty_transport::types::PortForwardStatus::Connecting |
                                                netcatty_transport::types::PortForwardStatus::Reconnecting))
                                                .and_then(|p| p.error.clone()),
                                            stoppable,
                                            pending: state.pending(&rule.id),
                                            generation: phase.map_or(0, |s| s.generation),
                                            is_selected,
                                        }
                                    })
                                    .collect(),
                            );
                            let row_count = items.len().div_ceil(cols);
                            let scroll = state.list_scroll.clone();
                            let weak = cx.entity().downgrade();
                            let action_cb = on_action.clone();
                            let list_id = if is_grid {
                                "pf-grid-virtual-list"
                            } else {
                                "pf-row-virtual-list"
                            };

                            let motion = state.grid_motion.clone();
                            let preview = motion.clone();
                            let previous = items.clone();
                            let render_rule = move |rule: &PfRuleSnapshot, offset: Point<Pixels>| -> AnyElement {
                                let id_t = rule.id.clone();
                                let id_e = rule.id.clone();
                                let id_dbg = rule.id.clone();
                                let cb_t = action_cb.clone();
                                let cb_e = action_cb.clone();
                                let weak_t = weak.clone();
                                let weak_e = weak.clone();
                                let is_selected = rule.is_selected;
                                let stoppable = rule.stoppable;
                                let card_group = SharedString::from(format!("pf-card-{}", rule.id));

                                let relay_host = rule.relay.clone();
                                let kind = rule.kind;
                                let summary_id = format!("pf-summary-{}", rule.id);
                                let inner = div()
                                    .w_full()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .w(px(44.0))
                                            .h(px(44.0))
                                            .flex_shrink_0()
                                            .rounded(px(RADIUS_XL))
                                            .bg(rule.well_bg)
                                            .text_color(rule.well_fg)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(14.0))
                                            .font_weight(FontWeight::BOLD)
                                            .child(rule.letter),
                                    )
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
                                                    .gap(px(8.0))
                                                    .min_w_0()
                                                    .child(
                                                        div()
                                                            .min_w_0()
                                                            .overflow_hidden()
                                                            .whitespace_nowrap()
                                                            .text_ellipsis()
                                                            .text_size(px(14.0))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(fg)
                                                            .child(rule.label.clone()),
                                                    )
                                                    .child({
                                                        let dot_id = SharedString::from(format!(
                                                            "pf-error-{}",
                                                            rule.id
                                                        ));
                                                        let dot = div()
                                                            .w(px(8.0))
                                                            .h(px(8.0))
                                                            .flex_shrink_0()
                                                            .rounded(px(4.0))
                                                            .id(dot_id)
                                                            .bg(rule.status_dot)
                                                            .when_some(
                                                                rule.error.clone(),
                                                                |dot, error| {
                                                                    let tip_tokens = ui;
                                                                    dot.tooltip(move |window, cx| {
                                                                        netcatty_ui::controls::nc_tooltip_builder(&error, tip_tokens)(window, cx)
                                                                    })
                                                                },
                                                            );
                                                        if rule.pulsing {
                                                            use gpui_kit::{
                                                                Animation, AnimationExt as _,
                                                            };
                                                            dot.with_animation(
                                                                SharedString::from(format!(
                                                                    "pf-pulse-{}",
                                                                    rule.id
                                                                )),
                                                                Animation::new(PF_PULSE_PERIOD)
                                                                    .repeat()
                                                                    .with_easing(pf_pulse_opacity),
                                                                |el, delta| el.opacity(delta),
                                                            )
                                                            .into_any_element()
                                                        } else {
                                                            dot.into_any_element()
                                                        }
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(summary_id.clone()))
                                                    .debug_selector(move || summary_id.clone())
                                                    .tooltip_show_delay(std::time::Duration::from_millis(300))
                                                    .tooltip(move |_, cx| cx.new(|_| relay::RelayTooltip {
                                                        host: relay_host.clone(), kind, tokens: ui,
                                                    }).into())
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_ellipsis()
                                                    .text_size(px(11.0))
                                                    .text_color(muted)
                                                    .child(rule.summary.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .opacity(0.0)
                                            .group_hover(card_group.clone(), |s| s.opacity(1.0))
                                            .child(
                                                NcButton::new(
                                                    SharedString::from(format!(
                                                        "pf-toggle-{}",
                                                        rule.id
                                                    )),
                                                    &ui,
                                                )
                                                .variant(NcButtonVariant::Ghost)
                                                .size(NcButtonSize::IconXs)
                                                .disabled(rule.pending)
                                                .when(rule.pending, |button| {
                                                    button.content(netcatty_ui::controls::NcSpinner::new().size(12.))
                                                })
                                                .when(!rule.pending, |button| {
                                                    button.icon(if stoppable { IconName::Square } else { IconName::Play })
                                                })
                                                .on_click(move |_, window, cx| {
                                                    cx.stop_propagation();
                                                    if let Some(view) = weak_t.upgrade() {
                                                        let cb = cb_t.clone();
                                                        let id = id_t.clone();
                                                        view.update(cx, |v, cx| {
                                                            cb(
                                                                v,
                                                                PortForwardAction::ToggleRule(id),
                                                                window,
                                                                cx,
                                                            );
                                                        });
                                                    }
                                                }),
                                            ),
                                    );

                                let on_open_edit = move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
                                    UiInputRegistry::remove_prefix(
                                        w.window_handle().window_id(),
                                        PF_FORM_PREFIX,
                                        cx,
                                    );
                                    if let Some(view) = weak_e.upgrade() {
                                        let cb = cb_e.clone();
                                        let id = id_e.clone();
                                        view.update(cx, |v, cx| {
                                            cb(v, PortForwardAction::OpenEdit(id), w, cx);
                                        });
                                    }
                                };

                                let row = list_controls::row(
                                    &rule.id,
                                    &rule.label,
                                    rule.generation,
                                    &ui,
                                    reorder,
                                    is_grid,
                                    {
                                        let preview = preview.clone();
                                        let previous = previous.clone();
                                        move |size| preview.start(&previous, cols, size)
                                    },
                                    &weak,
                                    action_cb.clone(),
                                );
                                if is_grid {
                                    row.group(card_group)
                                        .debug_selector(move || format!("pf-row-{id_dbg}"))
                                        .h(px(VAULT_GRID_CARD_HEIGHT))
                                        .rounded(px(RADIUS_XL))
                                        .cursor_pointer()
                                        // Electron's .soft-card shadow takes precedence over the
                                        // selection ring. Only list rows show it.
                                        .on_click(on_open_edit)
                                        .child(
                                            // Animate the contents only. Keep drop hit boxes in the new slots.
                                            div()
                                                .size_full()
                                                .relative()
                                                .left(offset.x)
                                                .top(offset.y)
                                                .rounded(px(RADIUS_XL))
                                                .shadow(ui.soft_card_shadow())
                                                .child(
                                                    NcSoftCard::vault_item(&ui)
                                                        .grid_hover_lift(format!("pf-row-lift-{}", rule.id))
                                                        // 44px badge + padding and stroke = 68px grid slot.
                                                        .p(11.0)
                                                        .gap(0.0)
                                                        .child(div().w_full().px(px(1.)).child(inner)),
                                                ),
                                        )
                                        .into_any_element()
                                } else {
                                    row.group(card_group)
                                        .debug_selector(move || format!("pf-row-{id_dbg}"))
                                        .w_full()
                                        .h(px(VAULT_LIST_ROW_HEIGHT))
                                        .px(px(12.0))
                                        .py(px(8.0))
                                        .rounded(px(VAULT_LIST_ROW_RADIUS))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .when(is_selected, |el| el.shadow(vec![BoxShadow {
                                            color: ui.primary,
                                            offset: point(px(0.), px(0.)),
                                            blur_radius: px(0.),
                                            spread_radius: px(2.),
                                            inset: false,
                                        }]))
                                        .hover(move |s| s.bg(list_hover_bg))
                                        .on_click(on_open_edit)
                                        .child(inner)
                                        .into_any_element()
                                }
                            };

                            div()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .px(px(12.0))
                                        .pt(px(12.0))
                                        .pb(px(12.0))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .text_size(px(16.0))
                                                .line_height(px(24.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(muted)
                                                .child(messages.text("pf.title")),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(muted)
                                                .child(messages.format(
                                                    "pf.rulesCount",
                                                    &[("count", &count.to_string())],
                                                )),
                                        ),
                                )
                                .child(
                                    div()
                                        .relative()
                                        .flex_1()
                                        .min_h_0()
                                        .w_full()
                                        .child(
                                            uniform_list(list_id, row_count, move |range, window, cx| {
                                                let offset = motion.sample(cols, window, cx);
                                                range
                                                    .map(|row_ix| {
                                                        if is_grid {
                                                            let start = row_ix * cols;
                                                            let end =
                                                                (start + cols).min(items.len());
                                                            div()
                                                                .w_full()
                                                                .pb(px(12.0))
                                                                .grid()
                                                                .grid_cols(grid_cols)
                                                                .gap(px(12.0))
                                                                .children(
                                                                    items[start..end]
                                                                        .iter()
                                                                        .enumerate()
                                                                        .map(|(i, rule)| render_rule(rule, offset(&rule.id, start + i))),
                                                                )
                                                                .into_any_element()
                                                        } else {
                                                            div()
                                                                .w_full()
                                                                .pb(px(10.0))
                                                                .child(render_rule(&items[row_ix], Point::default()))
                                                                .into_any_element()
                                                        }
                                                    })
                                                    .collect::<Vec<_>>()
                                            })
                                            .track_scroll(&scroll)
                                            .size_full()
                                            .px(px(12.0))
                                            .pb(px(if is_grid { 4.0 } else { 12.0 })),
                                        )
                                        .child(
                                            Scrollbar::vertical(&scroll)
                                                .id("pf-list-scrollbar")
                                                .mode(ScrollbarMode::Always)
                                                .styles(move |styles| {
                                                    styles
                                                        .track(|s| s.bg(Hsla::transparent_black()))
                                                        .thumb(move |s| {
                                                            s.bg(muted.alpha(0.32))
                                                                .width(px(4.0))
                                                                .inset(px(3.0))
                                                                .radius(px(2.0))
                                                        })
                                                }),
                                        ),
                                )
                                .into_any_element()
                        }),
                ),
        )
        // Official Resizable NcAsidePanel (`ResizeTarget::VaultUtilityAside`)
        .when(state.aside_open && !host_editor_open, |this| {
            if let Some(picker) = &state.host_picker {
                let cb = on_action.clone();
                let selected = if state.draft_host.is_empty() { &[][..] } else { std::slice::from_ref(&state.draft_host) };
                return this.child(host_picker::render(input_owner, picker, state.picker_revision, selected, &[], custom_groups, groups, ungrouped, &ui,
                    move |view, action, window, cx| cb(view, PortForwardAction::HostPicker(action), window, cx), cx));
            }
            let selected = groups.iter().flat_map(|group| &group.hosts).chain(ungrouped).find(|h| h.id == state.draft_host);
            let resize_snap = ResizeLayoutGlobal::snapshot(input_owner, cx);
            // Electron `PortForwardingNew.tsx:107-111`: the port forwarding panels keep their own
            // resizable width (`w-[360px]`, 320..720, persisted), not the shared utility aside width.
            let aside_w = resize_snap.dims.port_forwarding_panel_width;
            let dragging = resize_snap
                .active_drag
                .is_some_and(|d| d.target == ResizeTarget::PortForwardingPanel);
            // The resize hit area overlays the divider, without consuming list width.
            let handle = render_vertical_resize_handle(
                "pf-aside-resize-handle",
                ResizeTarget::PortForwardingPanel,
                aside_w,
                0.0,
                dragging,
                tokens.border,
                tokens.primary,
            );
            this.child(
                div().w_0().h_full().relative()
                    .child(div().absolute().right_0().h_full().child(handle)),
            )
            .child(render_pf_aside(input_owner,
                &ui,
                state,
                editing_rule,
                selected,
                aside_w,
                on_action.clone(),
                cx,
            ))
        })
        .when_some(state.rule_menu.as_ref(), |root, menu| {
            let ForwardMenu::Context(id, position) = menu else { return root; };
            if !state.rules.iter().any(|r| r.id == *id) { return root; }
            root.child(list_controls::rule_menu(
                id, *position, state, &ui, on_action.clone(), cx,
            ))
        })
        .when_some(state.delete_target.as_deref().and_then(|id|state.rules.iter().find(|r|r.id==id)),|root,rule|{
            use crate::chrome::vault::aside::{VaultDeleteConfirmDialogProps,render_generic_vault_delete_confirm_dialog};
            let id=rule.id.clone();
            let active=state.stoppable(&id);
            let props=VaultDeleteConfirmDialogProps{
                title:messages.format("vault.deleteConfirm.title",&[("name",&rule.label)]),
                description:if active{messages.format("pf.deleteActive.desc",&[("label",&rule.label)])}else{messages.text("vault.deleteConfirm.portForwardingDesc").into()},
                confirm_label:messages.text(if active{"pf.deleteActive.confirm"}else{"common.delete"}).into(),
                disabled:state.deleting,
            };
            let confirm=on_action.clone();let cancel=on_action.clone();
            root.child(render_generic_vault_delete_confirm_dialog(tokens,&props,None,move|v,w,cx|confirm(v,PortForwardAction::Delete(id.clone()),w,cx),move|v,w,cx|cancel(v,PortForwardAction::CancelDelete,w,cx),cx))
        })
}


pub(super) fn pf_status_dot_style(
    status: Option<netcatty_transport::types::PortForwardStatus>,
    active: bool,
    stoppable: bool,
    ui: UiTokens,
) -> (Hsla, bool) {
    use netcatty_transport::types::PortForwardStatus;
    match status {
        Some(PortForwardStatus::Error) => (rgb(0xfb2c36).into(), false),
        Some(PortForwardStatus::Connecting | PortForwardStatus::Reconnecting) => {
            (rgb(0xf0b100).into(), true)
        }
        Some(PortForwardStatus::Active) => (rgb(0x00bc7d).into(), false),
        None if stoppable && !active => (rgb(0xf0b100).into(), true),
        None if active => (rgb(0x00bc7d).into(), false),
        Some(PortForwardStatus::Inactive) if stoppable => (ui.muted_foreground.alpha(0.60), true),
        _ => (ui.muted_foreground.alpha(0.40), false),
    }
}

// RuleCard uses Tailwind animate-pulse. CSS eases each half independently.
pub(super) const PF_PULSE_PERIOD: std::time::Duration = std::time::Duration::from_secs(2);

pub(super) fn pf_pulse_opacity(phase: f32) -> f32 {
    let progress = 1. - (2. * phase - 1.).abs();
    1. - 0.5 * gpui_kit::base::animation::cubic_bezier(0.4, 0., 0.6, 1.)(progress)
}
