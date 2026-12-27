use super::*;

/// Fail-closed unfinished SFTP transfers quit/close confirmation modal (`11d1-053` / `11d1-124`).
pub fn render_quit_transfers_confirm_dialog<V: 'static>(
    tokens: &NetcattyTokens,
    active_count: usize,
    on_action: impl Fn(&mut V, OverlayAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let on_cancel = on_action.clone();
    let on_confirm = on_action;
    let msg = crate::chrome::i18n::Messages::current(cx);
    let body = msg.format("sftp.transferCenter.quitConfirm", &[("count",&active_count.to_string())]);
    deferred(
        div()
            .id("quit-transfers-guard-backdrop")
            .debug_selector(|| "quit-transfers-guard-backdrop".into())
            .absolute()
            .inset_0()
            .bg(black().alpha(0.55))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .id("quit-transfers-guard-dialog")
                    .debug_selector(|| "quit-transfers-guard-dialog".into())
                    .w(px(420.0))
                    .rounded(px(RADIUS_LG))
                    .bg(tokens.popover)
                    .border_1()
                    .border_color(tokens.border)
                    .p(px(20.0))
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.foreground)
                            .child(msg.text("sftp.transferCenter.title")),
                    )
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(tokens.muted_foreground)
                            .child(body),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("quit-transfers-cancel-btn")
                                    .debug_selector(|| "quit-transfers-cancel-btn".into())
                                    .px(px(12.0))
                                    .py(px(7.0))
                                    .rounded(px(RADIUS_MD))
                                    .border_1()
                                    .border_color(tokens.input)
                                    .bg(tokens.background)
                                    .text_color(tokens.foreground)
                                    .text_size(px(13.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(tokens.accent))
                                    .on_click(cx.listener(move |v, _, w, cx| {
                                        on_cancel(v, OverlayAction::QuitTransfersCancel, w, cx);
                                    }))
                                    .child(msg.text("common.cancel")),
                            )
                            .child(
                                div()
                                    .id("quit-transfers-confirm-btn")
                                    .debug_selector(|| "quit-transfers-confirm-btn".into())
                                    .px(px(12.0))
                                    .py(px(7.0))
                                    .rounded(px(RADIUS_MD))
                                    .bg(tokens.destructive)
                                    .text_color(tokens.destructive_foreground)
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(tokens.destructive.alpha(0.90)))
                                    .on_click(cx.listener(move |v, _, w, cx| {
                                        on_confirm(v, OverlayAction::QuitTransfersConfirm, w, cx);
                                    }))
                                    .child(msg.text("common.close")),
                            ),
                    ),
            ),
    )
    .with_priority(Z_DIALOG + 5)
}

/// Official `TopTabsQuickControls` popover (`TopTabsQuickControls.tsx:91-208`):
/// - `w-72 p-0` (288px) with `shadow-lg`, `border-border/60`, `"Control Panel"` header.
/// - Collapsible `Window Opacity` accordion (collapsed by default, `Droplets` 14px tinted
///   `text-primary` when `< 100%`, tabular `%`, chevron toggle; continuous drag slider +
///   `100%` / `85%` / `70%` preset pills).
/// - Inline `Theme` row (`Monitor`/`Moon`/`Sun` 14px + label on left, `Light | Dark | System`
///   `h-5 text-[10px]` segmented control on right).
/// - Optional `External MCP` row (`mt-1 border-t border-border/60 pt-1`, `Plug` 14px + real
///   `NcSwitch`) gated by `show_external_mcp_toggle`.
pub fn render_quick_controls_popover<V: 'static>(
    tokens: &NetcattyTokens,
    window_opacity_pct: u8,
    theme_mode: ThemeModePreference,
    is_dark: bool,
    controls: &QuickControlsState,
    window: &Window,
    on_action: impl Fn(&mut V, OverlayAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let border = tokens.border;
    let hover_row_bg = tokens.muted.alpha(0.40);
    let on_toggle_opacity = on_action.clone();
    let on_mcp = on_action.clone();

    let slider_ratio = ((f32::from(window_opacity_pct).clamp(50.0, 100.0) - 50.0) / 50.0)
        .clamp(0.0, 1.0);
    let bounds_paint = controls.opacity_slider_bounds.clone();
    let bounds_down = controls.opacity_slider_bounds.clone();
    let bounds_move_backdrop = controls.opacity_slider_bounds.clone();
    let is_dragging = controls.opacity_dragging;
    let opacity_expanded = controls.opacity_expanded;
    let on_slider_down = on_action.clone();
    let on_slider_move_backdrop = on_action.clone();
    let on_slider_up_backdrop = on_action.clone();
    let on_dismiss = on_action.clone();

    let theme_icon = match theme_mode {
        ThemeModePreference::System => IconName::Monitor,
        _ if is_dark => IconName::Moon,
        _ => IconName::Sun,
    };
    let viewport = window.viewport_size();
    let target = controls.trigger_bounds.get()
        .map(|button| button.bottom_right())
        .unwrap_or(point(viewport.width - px(8.), px(32.)));
    let width = (viewport.width - px(16.)).clamp(px(1.), px(288.));
    let focus = controls.handles(cx);
    let navigation = focus.clone();
    let show_mcp = controls.show_external_mcp_toggle;
    let keyboard = on_action.clone();
    let ring = tokens.ring;
    let visible_focus = move |style: StyleRefinement| {
        style.shadow(vec![BoxShadow::new(px(0.), px(0.), ring).spread_radius(px(2.))])
    };

    deferred(
        div()
            .id("top-tabs-quick-controls-backdrop")
            .capture_key_down(cx.listener(move |v, ev: &KeyDownEvent, w, cx| {
                let key = ev.keystroke.key.as_str();
                let mods = ev.keystroke.modifiers;
                if mods.platform || mods.control || mods.alt {
                    return;
                }
                if key == "tab" {
                    navigation.advance(opacity_expanded, show_mcp, mods.shift, w, cx);
                } else if key == "escape" {
                    keyboard(v, OverlayAction::CloseAll, w, cx);
                } else if navigation.slider.is_focused(w) {
                    // Chromium range input uses one tenth of its span for PageUp/Down.
                    let pct = match key {
                        "home" => 50,
                        "end" => 100,
                        "left" | "down" => window_opacity_pct.saturating_sub(1),
                        "right" | "up" => window_opacity_pct + 1,
                        "pageup" => window_opacity_pct + 5,
                        "pagedown" => window_opacity_pct.saturating_sub(5),
                        _ => return,
                    }.clamp(50, 100);
                    if pct != window_opacity_pct {
                        keyboard(v, OverlayAction::SetOpacityPreset(f32::from(pct) / 100.), w, cx);
                    }
                } else {
                    return;
                }
                w.prevent_default();
                cx.stop_propagation();
            }))
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, _, w, cx| {
                    on_dismiss(v, OverlayAction::CloseAll, w, cx);
                }),
            )
            // Capture horizontal drag anywhere in viewport while dragging the opacity slider
            // so moving vertically off the 20px track never drops the drag (`shell-095`).
            .on_mouse_move(cx.listener(move |v, ev: &MouseMoveEvent, w, cx| {
                if is_dragging {
                    if let Some(bounds) = *bounds_move_backdrop.lock() {
                        let mx: f32 = ev.position.x.into();
                        let left: f32 = bounds.origin.x.into();
                        let width: f32 = bounds.size.width.into();
                        let next = opacity_from_slider_x(mx, left, width);
                        on_slider_move_backdrop(v, OverlayAction::SetOpacityPreset(next), w, cx);
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |v, _, w, cx| {
                    if is_dragging {
                        on_slider_up_backdrop(v, OverlayAction::SetOpacityDragging(false), w, cx);
                    }
                }),
            )
            .child(
                anchored()
                    .anchor(Anchor::TopRight)
                    .position(point(target.x, target.y + px(6.)))
                    .snap_to_window_with_margin(px(8.))
                    .child(div()
                    .id("top-tabs-quick-controls-popover")
                    .debug_selector(|| "top-tabs-quick-controls-popover".into())
                    .w(width)
                    .max_h((viewport.height - px(16.)).max(px(1.)))
                    .rounded(px(RADIUS_MD))
                    .bg(tokens.popover)
                    .border_1()
                    .border_color(border.alpha(0.60))
                    .shadow(crate::ui_bridge::to_ui_tokens(tokens).popover_shadow())
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    // Header (`px-3 py-2 border-b border-border/60 text-sm font-medium`)
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(8.0))
                            .border_b_1()
                            .border_color(border.alpha(0.60))
                            .text_size(px(14.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(fg)
                            .child(messages.text("topTabs.controlPanel")),
                    )
                    .child(
                        div()
                            .p(px(8.0))
                            .flex()
                            .flex_col()
                            // Collapsible Window Opacity accordion (`TopTabsQuickControls.tsx:101-159`)
                            .child(
                                div()
                                    .rounded(px(6.0))
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .id("qc-opacity-toggle")
                                            .debug_selector(|| "qc-opacity-toggle".into())
                                            .track_focus(&focus.opacity).focus_visible(visible_focus)
                                            .role(Role::Button).aria_expanded(opacity_expanded)
                                            .aria_label(messages.text("topTabs.windowOpacity"))
                                            .w_full()
                                            .px(px(8.0))
                                            .py(px(8.0))
                                            .rounded(px(6.0))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(12.0))
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(hover_row_bg))
                                            .on_click(cx.listener(move |v, _, w, cx| {
                                                on_toggle_opacity(
                                                    v,
                                                    OverlayAction::ToggleOpacityExpanded,
                                                    w,
                                                    cx,
                                                );
                                            }))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(8.0))
                                                    .min_w_0()
                                                    .text_size(px(14.0))
                                                    .text_color(fg)
                                                    .child(
                                                        Icon::new(IconName::Droplets)
                                                            .size(px(14.0))
                                                            .text_color(if window_opacity_pct < 100 {
                                                                tokens.primary
                                                            } else {
                                                                muted
                                                            }),
                                                    )
                                                    .child(
                                                        div()
                                                            .truncate()
                                                            .child(messages.text("topTabs.windowOpacity")),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .flex_shrink_0()
                                                    .child(
                                                        div()
                                                            .font_family(MONO_FONT_FAMILY)
                                                            .text_size(px(12.0))
                                                            .text_color(muted)
                                                            .child(format!("{window_opacity_pct}%")),
                                                    )
                                                    .child(
                                                        Icon::new(if opacity_expanded {
                                                            IconName::ChevronUp
                                                        } else {
                                                            IconName::ChevronDown
                                                        })
                                                        .size(px(14.0))
                                                        .text_color(muted),
                                                    ),
                                            ),
                                    )
                                    .when(opacity_expanded, |section| {
                                        section.child(
                                            div()
                                                .px(px(8.0))
                                                .pb(px(8.0))
                                                .flex()
                                                .flex_col()
                                                .gap(px(8.0))
                                                // Interactive horizontal drag track
                                                .child(
                                                    div()
                                                        .id("qc-opacity-slider-track")
                                                        .debug_selector(|| "qc-opacity-slider-track".into())
                                                        .track_focus(&focus.slider).focus_visible(visible_focus)
                                                        .role(Role::Slider).aria_label(messages.text("topTabs.windowOpacity"))
                                                        .aria_min_numeric_value(50.).aria_max_numeric_value(100.)
                                                        .aria_numeric_value_step(1.).aria_numeric_value(f64::from(window_opacity_pct))
                                                        .relative()
                                                        .w_full()
                                                        .h(px(20.0))
                                                        .flex()
                                                        .items_center()
                                                        .cursor_pointer()
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |v, ev: &MouseDownEvent, w, cx| {
                                                                cx.stop_propagation();
                                                                on_slider_down(
                                                                    v,
                                                                    OverlayAction::SetOpacityDragging(true),
                                                                    w,
                                                                    cx,
                                                                );
                                                                if let Some(bounds) = *bounds_down.lock() {
                                                                    let mx: f32 = ev.position.x.into();
                                                                    let left: f32 = bounds.origin.x.into();
                                                                    let width: f32 = bounds.size.width.into();
                                                                    let next = opacity_from_slider_x(mx, left, width);
                                                                    on_slider_down(
                                                                        v,
                                                                        OverlayAction::SetOpacityPreset(next),
                                                                        w,
                                                                        cx,
                                                                    );
                                                                }
                                                            }),
                                                        )
                                                        .child(
                                                            canvas(
                                                                move |bounds, _, _| {
                                                                    *bounds_paint.lock() = Some(bounds);
                                                                },
                                                                |_, _, _, _| {},
                                                            )
                                                            .absolute()
                                                            .inset_0(),
                                                        )
                                                        .child(
                                                            div()
                                                                .w_full()
                                                                .h(px(5.0))
                                                                .rounded_full()
                                                                .bg(tokens.secondary)
                                                                .overflow_hidden()
                                                                .child(
                                                                    div()
                                                                        .h_full()
                                                                        .w(relative(slider_ratio))
                                                                        .bg(tokens.primary),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .absolute()
                                                                .left(relative(slider_ratio))
                                                                .ml(px(-7.0))
                                                                .w(px(14.0))
                                                                .h(px(14.0))
                                                                .rounded_full()
                                                                .bg(tokens.background)
                                                                .border_2()
                                                                .border_color(tokens.primary),
                                                        ),
                                                )
                                                // Preset buttons: 100% / 85% / 70%
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .gap(px(4.0))
                                                        .children(
                                                            [(100u8, 1.0f32), (85, 0.85), (70, 0.70)]
                                                                .into_iter()
                                                                .enumerate().map(|(index, (pct, val))| {
                                                                    let active = window_opacity_pct == pct;
                                                                    let cb = on_action.clone();
                                                                    div()
                                                                        .id(SharedString::from(format!("qc-op-{pct}")))
                                                                        .debug_selector(move || format!("qc-op-{pct}"))
                                                                        .track_focus(&focus.presets[index]).focus_visible(visible_focus)
                                                                        .role(Role::Button).aria_toggled(active.into())
                                                                        .aria_label(format!("{pct}%"))
                                                                        .flex_1()
                                                                        .h(px(24.0))
                                                                        .rounded(px(6.0))
                                                                        .bg(if active {
                                                                            tokens.primary
                                                                        } else {
                                                                            tokens.muted.alpha(0.50)
                                                                        })
                                                                        .flex()
                                                                        .items_center()
                                                                        .justify_center()
                                                                        .cursor_pointer()
                                                                        .text_size(px(11.0))
                                                                        .font_weight(FontWeight::MEDIUM)
                                                                        .text_color(if active {
                                                                            tokens.primary_foreground
                                                                        } else {
                                                                            muted
                                                                        })
                                                                        .hover(move |s| {
                                                                            if active {
                                                                                s
                                                                            } else {
                                                                                s.bg(tokens.muted).text_color(fg)
                                                                            }
                                                                        })
                                                                        .on_click(cx.listener(move |v, _, w, cx| {
                                                                            cb(v, OverlayAction::SetOpacityPreset(val), w, cx);
                                                                        }))
                                                                        .child(format!("{pct}%"))
                                                                }),
                                                        ),
                                                ),
                                        )
                                    }),
                            )
                            // Inline Theme row (`TopTabsQuickControls.tsx:161-188`):
                            // Monitor/Moon/Sun 14px + "Theme" on left; Light | Dark | System (`h-5 text-[10px]`) on right
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(8.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(12.0))
                                    .hover(move |s| s.bg(hover_row_bg))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(8.0))
                                            .min_w_0()
                                            .text_size(px(14.0))
                                            .text_color(fg)
                                            .child(
                                                Icon::new(theme_icon)
                                                    .size(px(14.0))
                                                    .text_color(muted),
                                            )
                                            .child(div().truncate().child(messages.text("topTabs.controlPanel.theme"))),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .p(px(2.0))
                                            .rounded(px(6.0))
                                            .bg(tokens.muted.alpha(0.50))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .children(
                                                [
                                                    ThemeModePreference::Light,
                                                    ThemeModePreference::Dark,
                                                    ThemeModePreference::System,
                                                ]
                                                .into_iter()
                                                .enumerate().map(|(index, mode)| {
                                                    let active = mode == theme_mode;
                                                    let label = messages.text(match mode {
                                                        ThemeModePreference::Light => "topTabs.controlPanel.theme.light",
                                                        ThemeModePreference::Dark => "topTabs.controlPanel.theme.dark",
                                                        ThemeModePreference::System => "topTabs.controlPanel.theme.system",
                                                    });
                                                    let cb = on_action.clone();
                                                    div()
                                                        .id(SharedString::from(format!("qc-theme-{}", mode.id())))
                                                        .track_focus(&focus.themes[index]).focus_visible(visible_focus)
                                                        .role(Role::Button).aria_toggled(active.into()).aria_label(label)
                                                        .debug_selector(move || format!("qc-theme-{}", mode.id()))
                                                        .h(px(20.0))
                                                        .px(px(6.0))
                                                        .rounded(px(4.0))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .cursor_pointer()
                                                        .text_size(px(10.0))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .when(active, |el| {
                                                            el.bg(tokens.background)
                                                                .text_color(fg)
                                                                .shadow(crate::ui_bridge::to_ui_tokens(tokens).card_shadow())
                                                        })
                                                        .when(!active, |el| {
                                                            el.text_color(muted)
                                                                .hover(move |s| s.text_color(fg))
                                                        })
                                                        .on_click(cx.listener(move |v, _, w, cx| {
                                                            cb(v, OverlayAction::SetThemeMode(mode), w, cx);
                                                        }))
                                                        .child(label)
                                                }),
                                            ),
                                    ),
                            )
                            // Conditional External MCP toggle (`TopTabsQuickControls.tsx:191-205`)
                            .when(controls.show_external_mcp_toggle, |body| {
                                let mcp_switch_cb = on_mcp.clone();
                                let checked = controls.external_mcp_enabled;
                                body.child(
                                    div()
                                        .mt(px(4.0))
                                        .pt(px(4.0))
                                        .border_t_1()
                                        .border_color(border.alpha(0.60))
                                        .child(
                                            div()
                                                .id("qc-external-mcp")
                                                .debug_selector(|| "qc-external-mcp".into())
                                                .px(px(8.0))
                                                .py(px(8.0))
                                                .rounded(px(6.0))
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(12.0))
                                                .hover(move |s| s.bg(hover_row_bg))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap(px(8.0))
                                                        .min_w_0()
                                                        .text_size(px(14.0))
                                                        .text_color(fg)
                                                        .child(
                                                            Icon::new(IconName::Plug)
                                                                .size(px(14.0))
                                                                .text_color(muted),
                                                        )
                                                        .child(
                                                            div()
                                                                .truncate()
                                                                .child(messages.text("topTabs.controlPanel.externalMcp")),
                                                        ),
                                                )
                                                .child(
                                                    NcSwitch::new("qc-external-mcp-switch", checked, &crate::ui_bridge::to_ui_tokens(tokens))
                                                        .size(NcSwitchSize::Compact)
                                                        .labelled_focus(focus.mcp.clone(), messages.text("topTabs.controlPanel.externalMcp"))

                                                        .on_change(cx.processor(
                                                            move |v, _, w, cx| {
                                                                cx.stop_propagation();
                                                                mcp_switch_cb(
                                                                    v,
                                                                    OverlayAction::ToggleExternalMcp,
                                                                    w,
                                                                    cx,
                                                                );
                                                            },
                                                        )),
                                                ),
                                        ),
                                )
                            }),
                    )),
            ),
    )
    .with_priority(Z_POPOVER)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalMcpApprovalDecision {
    ApproveOnce,
    AlwaysAllow,
    Deny,
}

#[derive(Clone)]
pub struct PendingExternalMcpApproval {
    pub id: String,
    pub tool_name: String,
    pub arguments_preview: String,
    pub target_label: String,
    pub requires_fresh_approval: bool,
    pub respond: async_channel::Sender<ExternalMcpApprovalDecision>,
}

/// Always-mounted floating approval overlay for External MCP write tools (`__external_mcp__`),
/// visible even when the Catty AI sidebar is closed (matching `ExternalMcpApprovalsHost.tsx`).
pub fn render_external_mcp_approvals_host<V: 'static>(
    approvals: &[PendingExternalMcpApproval],
    tokens: &NetcattyTokens,
    on_action: impl Fn(&mut V, OverlayAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    use crate::ui_bridge::to_ui_tokens;
    use netcatty_ui::prelude::{NcButton, NcButtonSize, NcButtonVariant};
    let ui = to_ui_tokens(tokens);
    let mut stack = div()
        .id("external-mcp-approvals-host")
        .debug_selector(|| "external-mcp-approvals-host".into())
        .absolute()
        .right(px(16.0))
        .bottom(px(56.0))
        .w(px(360.0))
        .flex()
        .flex_col()
        .gap(px(8.0));

    for item in approvals {
        let id_deny = item.id.clone();
        let id_always = item.id.clone();
        let id_once = item.id.clone();
        let sel_deny = format!("ext-mcp-deny-{}", item.id);
        let sel_always = format!("ext-mcp-always-{}", item.id);
        let sel_once = format!("ext-mcp-approve-{}", item.id);
        let on_deny = on_action.clone();
        let on_always = on_action.clone();
        let on_once = on_action.clone();

        let mut footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(6.0))
            .child(
                div().debug_selector(move || sel_deny.clone()).child(
                    NcButton::new(SharedString::from(format!("ext-mcp-deny-{}", item.id)), &ui)
                        .variant(NcButtonVariant::Outline)
                        .size(NcButtonSize::Sm)
                        .label("Deny")
                        .on_click(cx.listener(move |v, _, w, cx| {
                            on_deny(v, OverlayAction::ExternalMcpDeny(id_deny.clone()), w, cx);
                        })),
                ),
            );
        if !item.requires_fresh_approval {
            footer = footer.child(
                div().debug_selector(move || sel_always.clone()).child(
                    NcButton::new(
                        SharedString::from(format!("ext-mcp-always-{}", item.id)),
                        &ui,
                    )
                    .variant(NcButtonVariant::Secondary)
                    .size(NcButtonSize::Sm)
                    .label("Always Allow")
                    .on_click(cx.listener(move |v, _, w, cx| {
                        on_always(
                            v,
                            OverlayAction::ExternalMcpAlwaysAllow(id_always.clone()),
                            w,
                            cx,
                        );
                    })),
                ),
            );
        }
        footer = footer.child(
            div().debug_selector(move || sel_once.clone()).child(
                NcButton::new(
                    SharedString::from(format!("ext-mcp-approve-{}", item.id)),
                    &ui,
                )
                .variant(NcButtonVariant::Default)
                .size(NcButtonSize::Sm)
                .label("Approve")
                .on_click(cx.listener(move |v, _, w, cx| {
                    on_once(
                        v,
                        OverlayAction::ExternalMcpApproveOnce(id_once.clone()),
                        w,
                        cx,
                    );
                })),
            ),
        );

        let card = div()
            .id(SharedString::from(format!("ext-mcp-approval-{}", item.id)))
            .rounded(px(8.0))
            .border_1()
            .border_color(tokens.border)
            .bg(tokens.card)
            .p(px(12.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.foreground)
                            .child("External MCP Approval"),
                    )
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .bg(tokens.muted)
                            .text_size(px(11.0))
                            .text_color(tokens.muted_foreground)
                            .child(item.tool_name.clone()),
                    ),
            )
            .when(!item.target_label.is_empty(), |el| {
                el.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(tokens.muted_foreground)
                        .child(item.target_label.clone()),
                )
            })
            .child(
                div()
                    .rounded(px(4.0))
                    .bg(tokens.muted)
                    .p(px(6.0))
                    .text_size(px(11.0))
                    .text_color(tokens.foreground)
                    .child(item.arguments_preview.clone()),
            )
            .child(footer);

        stack = stack.child(card);
    }
    deferred(stack).with_priority(3)
}

