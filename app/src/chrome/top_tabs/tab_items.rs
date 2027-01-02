use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_root_tab<V: 'static>(
    id: &'static str,
    label: &'static str,
    shortcut_number: Option<usize>,
    icon: IconName,
    is_active: bool,
    suppress_active_bg: bool,
    compact: bool,
    anim_gen: u64,
    tokens: &NetcattyTokens,
    on_click: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let sizing = netcatty_ui::chrome_sizing::GlobalUiChromeSizing::current(cx);
    let tab_height = sizing.top_tab_height();
    let tab_font_size = sizing.top_tab_font_size();
    let tab_icon_size = sizing.top_tab_icon_size();
    let root_label_max_w = sizing.root_tab_label_max_width();
    let hover_bg = tokens.top_tabs_hover_bg;
    let active_fg = tokens.top_tabs_fg;
    let muted_fg = tokens.top_tabs_muted;

    let label_el: AnyElement = {
        let base_label = div()
            .overflow_hidden()
            .whitespace_nowrap()
            .child(netcatty_ui::card::NcIconTitle {
                title: label.into(),
                font_size: px(tab_font_size),
                container: div().line_height(px((tab_font_size + 8.0).round())),
            });
        if anim_gen == 0 || cx.reduce_motion() {
            if compact {
                base_label.w(px(0.0)).max_w(px(0.0)).opacity(0.0).into_any_element()
            } else {
                base_label
                    .max_w(px(root_label_max_w))
                    .ml(px(8.0))
                    .opacity(1.0)
                    .into_any_element()
            }
        } else {
            let anim_id = SharedString::from(format!("{id}-label-anim-{anim_gen}"));
            base_label
                .with_animation(
                    anim_id,
                    Animation::new(Duration::from_millis(ROOT_TAB_COMPACT_ANIM_MS)),
                    move |el, delta| {
                        let width = gpui_kit::base::animation::cubic_bezier(0.4, 0., 0.2, 1.)(delta);
                        let fade = gpui_kit::base::animation::cubic_bezier(0.25, 0.1, 0.25, 1.)(delta);
                        let openness = if compact { 1.0 - width } else { width };
                        let max_w = root_label_max_w * openness;
                        el.max_w(px(max_w))
                            .when(max_w <= 0.5, |this| this.w(px(0.0)))
                            .ml(px(8.0 * openness))
                            .opacity(if compact { 1. - fade } else { fade })
                    },
                )
                .into_any_element()
        }
    };

    div()
        .id(id).debug_selector(move || id.into())
        .h(px(tab_height))
        .flex_shrink_0()
        .when(suppress_active_bg, |this| this.rounded(px(6.0)))
        .when(!suppress_active_bg, |this| this.rounded_t(px(6.0)))
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(compact, |this| this.min_w(px(COMPACT_ROOT_TAB_WIDTH)).px(px(8.0)))
        .when(!compact, |this| this.px(px(12.0)))
        .when(is_active, |this| {
            this.text_color(active_fg)
                .when(!suppress_active_bg, |el| el.bg(tokens.top_tabs_active_bg))
        })
        .when(!is_active, |this| {
            this.text_color(muted_fg)
                .hover(move |s| s.bg(hover_bg).text_color(active_fg))
        })
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_mouse_down(MouseButton::Right, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(cx.listener(move |view, _, window, cx| {
            cx.stop_propagation();
            on_click(view, window, cx);
        }))
        .child(tab_icon(Icon::new(icon).size(px(tab_icon_size)),shortcut_number,tokens))
        .child(label_el)
}

pub(super) fn render_window_controls(tokens: &NetcattyTokens, is_maximized: bool, height: f32, tab_height: f32) -> impl IntoElement {
    let muted_fg = tokens.top_tabs_muted;
    let active_fg = tokens.top_tabs_fg;
    // Matches `[data-section="top-tabs"] .window-control-btn:hover::before` in `index.css`
    let btn_hover_bg = tokens.foreground.alpha(0.10);
    // Matches `.window-control-btn--close:hover::before` (`rgb(239 68 68)` / Tailwind red-500)
    let close_hover_bg = rgb(0xef4444);
    let close_hover_fg = white();
    let max_icon = if is_maximized {
        IconName::Copy
    } else {
        IconName::Square
    };

    // Icons sit centered inside the bottom row while the button & hover fill
    // span the full top bar.
    let top_inset = px((height - tab_height).max(0.0));

    div()
        .id("top-tabs-window-controls")
        .ml(px(10.0))
        .h_full()
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_stretch()
        // Minimize
        .child(
            div()
                .id("window-control-minimize")
                .w(px(WINDOW_CONTROL_WIDTH))
                .h_full()
                .pt(top_inset)
                .flex_shrink_0()
                .rounded_none()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_color(muted_fg)
                .hover(move |s| s.bg(btn_hover_bg).text_color(active_fg))
                .window_control_area(WindowControlArea::Min)
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_mouse_down(MouseButton::Right, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(|_, window, cx| {
                    cx.stop_propagation();
                    window.minimize_window();
                })
                .child(Icon::new(IconName::Minus).size(px(16.0))),
        )
        // Maximize / Restore
        .child(
            div()
                .id("window-control-maximize")
                .w(px(WINDOW_CONTROL_WIDTH))
                .h_full()
                .pt(top_inset)
                .flex_shrink_0()
                .rounded_none()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_color(muted_fg)
                .hover(move |s| s.bg(btn_hover_bg).text_color(active_fg))
                .window_control_area(WindowControlArea::Max)
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_mouse_down(MouseButton::Right, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(|_, window, cx| {
                    cx.stop_propagation();
                    crate::main_window::zoom(window, cx);
                })
                .child(Icon::new(max_icon).size(px(14.0))),
        )
        // Close
        .child(
            div()
                .id("window-control-close")
                .w(px(WINDOW_CONTROL_WIDTH))
                .h_full()
                .pt(top_inset)
                .flex_shrink_0()
                .rounded_none()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_color(muted_fg)
                .hover(move |s| s.bg(close_hover_bg).text_color(close_hover_fg))
                .window_control_area(WindowControlArea::Close)
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_mouse_down(MouseButton::Right, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(|_, window, cx| {
                    cx.stop_propagation();
                    if crate::shell::tray::should_close_shell(window, cx) { window.remove_window(); }
                })
                .child(Icon::new(IconName::X).size(px(16.0))),
        )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_clickable_utility_icon_button<V: 'static>(
    id: &'static str,
    icon: IconName,
    icon_px: f32,
    muted_fg: Hsla,
    hover_bg: Hsla,
    is_open: bool,
    on_click: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    render_utility_button(id, Icon::new(icon).size(px(icon_px)), muted_fg, hover_bg, is_open, on_click, cx)
}

pub(super) fn render_utility_button<V: 'static>(
    id: &'static str,
    icon: impl IntoElement,
    muted_fg: Hsla,
    hover_bg: Hsla,
    is_open: bool,
    on_click: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let btn_size = netcatty_ui::chrome_sizing::GlobalUiChromeSizing::current(cx).utility_button_size();
    div()
        .id(id).debug_selector(move||id.into())
        .h(px(btn_size))
        .w(px(btn_size))
        .flex_shrink_0()
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_color(muted_fg)
        .when(is_open, |el| el.bg(hover_bg))
        .hover(move |s| s.bg(hover_bg))
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_mouse_down(MouseButton::Right, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(cx.listener(move |view, _, window, cx| {
            cx.stop_propagation();
            on_click(view, window, cx);
        }))
        .child(icon)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn coding_agent_icon(tab: &str, provider: &'static str, phase: netcatty_terminal::session_title::Activity, tokens: &NetcattyTokens, icon_px: f32) -> AnyElement {
    use netcatty_terminal::session_title::Activity;
    let inline = match provider {
        "claude" => Some("ai/terminal-agents/claude.svg"),
        "opencode" => Some("ai/terminal-agents/opencode.svg"),
        "gemini" => Some("ai/terminal-agents/gemini.svg"),
        "kimi" => Some("ai/terminal-agents/kimi.svg"),
        _ => None,
    };
    let color = match (inline.is_some(),phase) {
        (true,Activity::Busy) => rgb(0x0ea5e9).into(),
        (true,Activity::Waiting) => rgb(0xf59e0b).into(),
        (true,Activity::Idle) => tokens.foreground,
        (false,_) if provider=="copilot" || tokens.resolved_mode==crate::theme::ResolvedThemeMode::Light => rgb(0x000000).into(),
        _ => rgb(0xffffff).into(),
    };
    let icon = svg().path(inline.unwrap_or_else(||netcatty_ui::agent_icon::asset(provider))).size(px(icon_px)).text_color(color);
    let id = SharedString::from(format!("tab-agent-{tab}-{provider}-{phase:?}"));
    let image = match phase {
        Activity::Idle => icon.into_any_element(),
        _ => {
            let period = if phase == Activity::Busy { 1100 } else { 1600 };
            icon.with_animation(id.clone(), Animation::new(Duration::from_millis(period)).repeat(), move |icon,delta| {
                let pulse = (1.0 - (delta * std::f32::consts::TAU).cos()) * 0.5;
                icon.size(px(icon_px * (1. + 0.08 * pulse))).opacity(0.72 + 0.28 * pulse)
            }).into_any_element()
        }
    };
    div().id(id).debug_selector(move||format!("tab-agent-{provider}-{phase:?}")).size(px(icon_px)).flex_shrink_0().flex().items_center().justify_center().child(image).into_any_element()
}

pub(super) fn sortable_tab<V: 'static>(
    tile: Stateful<Div>, id: &str, title: &str, tokens: &NetcattyTokens,
    sibling_offset: Option<Pixels>,
    entry: Option<f32>,
    menu_index: Option<(usize, usize)>,
    close: TopTabsAction,
    is_active: bool,
    on_action: impl Fn(&mut V, TopTabsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let target = id.to_owned();
    let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    let measured = bounds.clone();
    let accent = tokens.primary;
    // Electron's drag image keeps the dragged tab's own rendered background: the active tab
    // colour for the active tab, the tab bar colour behind an inactive one.
    let payload = TopTabDrag {
        tab_id: target.clone(),
        title: title.to_owned(),
        bg: if is_active { tokens.top_tabs_active_bg } else { tokens.top_tabs_bg },
        fg: tokens.top_tabs_fg,
        border: tokens.border.alpha(0.75),
    };
    let key_id = target.clone();
    let key_bounds = bounds.clone();
    let key_action = on_action.clone();
    let drag_state = cx.try_global::<TopTabDragHover>().cloned().unwrap_or_default();
    let active_drag = cx.has_active_drag();
    let is_dragged_self = active_drag && drag_state.dragged_id.as_deref() == Some(target.as_str());
    let drop_side = active_drag
        .then(|| {
            drag_state
                .hover
                .as_ref()
                .filter(|(hovered, _)| hovered == &target && !is_dragged_self)
                .map(|(_, after)| *after)
        })
        .flatten();
    let pane_drag_position = cx
        .try_global::<netcatty_terminal::workspace::PaneDragPointer>()
        .map(|pointer| pointer.position);
    let pane_insert_side = pane_drag_position
        .and_then(|position| pane_insertion_target(cx, position))
        .filter(|(id, _)| id == &target)
        .map(|(_, after)| after);
    let hit_target = target.clone();
    let dragged_id = target.clone();
    let on_middle_click = on_action.clone();
    tile.relative()
        .when_some(entry, |tile, t| tile.left(px(-12. * (1. - t))).opacity(t))
        // TopTabItems suppresses autoscroll on press. Only a completed
        // auxiliary click on this same tab requests a close.
        .on_mouse_down(MouseButton::Middle, |_, window, _| window.prevent_default())
        .on_aux_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
            if event.is_middle_click() {
                window.prevent_default();
                cx.stop_propagation();
                on_middle_click(view, close.clone(), window, cx);
            }
        }))
        .when_some(sibling_offset, |tile, x| {
            let tile = tile.left(x);
            // Keep the original outer edge droppable while the hovered tab
            // slides away from the pointer. Only the target owns this gap.
            let Some(after) = drop_side else { return tile };
            let target_id = target.clone();
            let reorder = on_action.clone();
            tile.child(div().absolute().top_0().bottom_0().w(px(8.))
                .when(after, |gap| gap.right(px(-8.)))
                .when(!after, |gap| gap.left(px(-8.)))
                .on_drop(cx.listener(move |view, drag: &TopTabDrag, window, cx| {
                    cx.set_global(TopTabDragHover::default());
                    cx.stop_propagation();
                    reorder(view, TopTabsAction::ReorderTab {
                        dragged_id: drag.tab_id.clone(), target_id: target_id.clone(), after,
                    }, window, cx);
                })))
        })
        .when(is_dragged_self, |el| el.opacity(0.40))
        .when_some(menu_index, |tile, (tab_index, total_tabs)| {
            tile.role(gpui_kit::Role::Tab).aria_label(title.to_owned())
                .on_key_down(cx.listener(move |view, event: &gpui_kit::KeyDownEvent, window, cx| {
                    if netcatty_ui::overlay::is_context_menu_key(&event.keystroke) {
                        if let Some(bounds) = key_bounds.get() {
                            window.prevent_default();
                            cx.stop_propagation();
                            key_action(view, TopTabsAction::OpenTabContextMenu {
                                anchor: bounds.center(), tab_id: key_id.clone(), tab_index, total_tabs,
                            }, window, cx);
                        }
                    }
                }))
        })
        .child(canvas({
            let registry_id = target.clone();
            move |b, _window, cx| {
                measured.set(Some(b));
                if let Some(registry) = cx.try_global::<TopTabBounds>() {
                    registry.record(&registry_id, b);
                }
            }
        }, |_,_,_,_|{}).absolute().inset_0().size_full())
        .on_drag(payload, {
            let ghost_bounds = bounds.clone();
            move |drag, _cursor_offset, _window, cx| {
                cx.set_global(TopTabDragHover {
                    dragged_id: Some(dragged_id.clone()),
                    hover: None,
                });
                let width = ghost_bounds.get().map(|b| f32::from(b.size.width));
                let drag = drag.clone();
                cx.new(move |_| TopTabDragGhost { drag, width })
            }
        })
        .on_drag_move::<TopTabDrag>(move |event, window, cx| {
            if event.drag(cx).tab_id != hit_target && event.bounds.contains(&event.event.position) {
                let after = event.event.position.x >= event.bounds.center().x;
                let next = Some((hit_target.clone(), after));
                let cur = cx.try_global::<TopTabDragHover>().cloned().unwrap_or_default();
                if cur.hover != next {
                    cx.set_global(TopTabDragHover {
                        dragged_id: cur.dragged_id,
                        hover: next,
                    });
                    window.refresh();
                }
            }
        })
        .when_some(pane_insert_side, |tile, after| {
            // Electron pane-detach insertion line: 2px accent bar, 24px tall, no pulse.
            tile.child(
                div()
                    .id(SharedString::from(format!("pane-insert-indicator-{target}")))
                    .debug_selector({
                        let selector_target = target.clone();
                        move || {
                            let side = if after { "after" } else { "before" };
                            format!("pane-insert-indicator-{side}-{selector_target}")
                        }
                    })
                    .absolute()
                    .top(px(3.0))
                    .h(px(24.0))
                    .w(px(2.0))
                    .rounded_full()
                    .bg(accent)
                    .shadow(vec![
                        BoxShadow::new(px(0.0), px(0.0), accent.alpha(0.70))
                            .blur_radius(px(10.0)),
                    ])
                    .when(after, |el| el.right(px(-1.0)))
                    .when(!after, |el| el.left(px(-1.0))),
            )
        })
        .when_some(drop_side, |tile, after| {
            let selector_target = target.clone();
            let anim_id = SharedString::from(format!("tab-drop-pulse-{target}-{}", usize::from(after)));
            tile.child(
                div()
                    .id(SharedString::from(format!("tab-drop-indicator-{target}")))
                    .debug_selector(move || {
                        let side = if after { "after" } else { "before" };
                        format!("tab-drop-indicator-{side}-{selector_target}")
                    })
                    .absolute()
                    .top(px(4.0))
                    .bottom(px(4.0))
                    .w(px(2.0))
                    .rounded_full()
                    .bg(accent)
                    .shadow(vec![
                        BoxShadow::new(px(0.0), px(0.0), accent.alpha(0.50))
                            .blur_radius(px(8.0))
                            .spread_radius(px(2.0)),
                    ])
                    .when(after, |el| el.right(px(0.0)))
                    .when(!after, |el| el.left(px(0.0)))
                    .with_animation(
                        anim_id,
                        Animation::new(Duration::from_millis(900)).repeat(),
                        |el, delta| {
                            let pulse = (1.0 - (delta * std::f32::consts::TAU).cos()) * 0.5;
                            el.opacity(0.45 + 0.55 * pulse)
                        },
                    ),
            )
        })
        .on_drop(cx.listener(move |view, drag: &TopTabDrag, window, cx| {
            cx.set_global(TopTabDragHover::default());
            if drag.tab_id != target {
                let after = bounds.get().is_some_and(|b| window.mouse_position().x >= b.center().x);
                on_action(view, TopTabsAction::ReorderTab { dragged_id: drag.tab_id.clone(), target_id: target.clone(), after }, window, cx);
            }
        }))
}

/// Closing a tab must not also select or start dragging its parent.
pub(super) fn tab_close_button(
    button: Stateful<Div>,
    destructive: Hsla,
    icon_px: f32,
    close: impl Fn(&(), &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let close = Rc::new(close);
    let keyboard_close = close.clone();
    button
        .focusable()
        .tab_stop(true)
        .role(Role::Button)
        .size(px((icon_px + 8.0).max(20.0)))
        .flex_shrink_0()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .hover(move |s| s.bg(destructive.alpha(0.10)).text_color(destructive))
        .on_key_down(move |event, window, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                window.prevent_default();
                cx.stop_propagation();
                keyboard_close(&(), window, cx);
            }
        })
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            close(&(), window, cx);
        })
        .child(Icon::new(IconName::X).size(px(icon_px)))
}

pub(super) fn render_work_tab<V: 'static>(
    tab: &WorkTabItem,
    avatar: TabAvatar,
    tab_index: usize,
    total_tabs: usize,
    sibling_offset: Option<Pixels>,
    entry: Option<f32>,
    is_active: bool,
    shortcut_number: Option<usize>,
    tokens: &NetcattyTokens,
    on_action: impl Fn(&mut V, TopTabsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    const SESSION_TAB_MAX_WIDTH: f32 = TOP_TAB_MAX_WIDTH.max(240.0);
    let sizing = netcatty_ui::chrome_sizing::GlobalUiChromeSizing::current(cx);
    let tab_height = sizing.top_tab_height();
    let tab_font_size = sizing.top_tab_font_size();
    let tab_icon_size = sizing.top_tab_icon_size();
    let close_icon_size = sizing.top_tab_close_icon_size();
    let extra_w = sizing.tab_extra_width();
    let hover_bg = tokens.top_tabs_hover_bg;
    let active_fg = tokens.top_tabs_fg;
    let muted_fg = tokens.top_tabs_muted;

    let id_sel = tab.id.clone();
    let id_copy = tab.id.clone();
    let id_ctx = tab.id.clone();
    let id_cls = tab.id.clone();
    let on_sel = on_action.clone();
    let on_copy = on_action.clone();
    let on_ctx = on_action.clone();

    let on_cls = on_action;
    let is_workspace_tab = avatar.is_workspace || avatar.pane_count > 1;
    let is_log_tab = tab.kind == WorkTabKind::Log;
    let title_tooltip = SharedString::from(tab.title.clone());

    if is_workspace_tab {
        let pane_count = avatar.pane_count;
        let ws_id = tab.id.clone();
        let ws_badge_id = tab.id.clone();
        let workspace_id = tab.id.clone();
        let owner = cx.weak_entity();
        let on_append = on_cls.clone();
        return div()
            .debug_selector({
                let id = ws_id.clone();
                move || format!("workspace-tab-{id}")
            })
            .id(SharedString::from(tab.id.clone()))
            .h(px(tab_height))
            .min_w(px(150.0 + extra_w))
            .max_w(px(260.0 + extra_w * 1.5))
            .flex_shrink_0()
            .rounded_t(px(6.0))
            .pl(px(12.0))
            .pr(px(8.0))
            .gap(px(8.0))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .cursor_pointer()
            .when(is_active, |this| {
                this.bg(tokens.top_tabs_active_bg)
                    .text_color(tokens.top_tabs_fg)
            })
            .when(!is_active, |this| {
                this.text_color(tokens.top_tabs_muted)
                    .hover(move |s| s.bg(hover_bg).text_color(active_fg))
            })
            .tooltip(move |window, cx| {
                netcatty_ui::controls::text_tooltip(title_tooltip.clone())
                    .build(window, cx)
            })
            .map(|tile| sortable_tab(tile, &tab.id, &tab.title, tokens, sibling_offset, entry, (!is_log_tab).then_some((tab_index, total_tabs)), TopTabsAction::CloseTab(tab.id.clone()), is_active, on_cls.clone(), cx))
            .map(|tile| crate::chrome::vault::host_drag::workspace_tab_target(
                tile, tokens.ring, move |host_id, window, cx| {
                    let _ = owner.update(cx, |view, cx| {
                        on_append(view, TopTabsAction::AppendHost {
                            workspace_id: workspace_id.clone(), host_id,
                        }, window, cx);
                    });
                },
            ))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |view, ev: &MouseDownEvent, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    on_ctx(
                        view,
                        TopTabsAction::OpenTabContextMenu {
                            anchor: ev.position,
                            tab_id: id_ctx.clone(),
                            tab_index,
                            total_tabs,
                        },
                        window,
                        cx,
                    );
                }),
            )
            .on_click(cx.listener(move |view, ev: &ClickEvent, window, cx| {
                cx.stop_propagation();
                if ev.click_count() == 2 {
                    on_copy(view, TopTabsAction::CopyTab(id_copy.clone()), window, cx);
                } else {
                    on_sel(view, TopTabsAction::SelectTab(id_sel.clone()), window, cx);
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .min_w_0()
                    .flex_1()
                    .child(tab_icon(
                        Icon::new(IconName::LayoutGrid)
                            .size(px(tab_icon_size))
                            .text_color(if is_active {
                                tokens.primary
                            } else {
                                tokens.top_tabs_muted
                            }),
                        shortcut_number,
                        tokens,
                    ))
                    .child(if let Some(field) = avatar.inline_rename_field.clone() {
                        let on_commit_cb = on_cls.clone();
                        let on_cancel_cb = on_cls.clone();
                        let view_commit = cx.weak_entity();
                        let view_cancel = cx.weak_entity();
                        let inline_tokens = netcatty_terminal::inline_rename::SessionInlineRenameTokens {
                            primary: tokens.accent,
                            background: tokens.background,
                            foreground: tokens.foreground,
                        };
                        div()
                            .id("tab-inline-rename-ws")
                            .debug_selector(|| "tab-inline-rename".into())
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                netcatty_terminal::inline_rename::SessionInlineRenameInput::new(
                                    "session-inline-rename-input",
                                    field,
                                    inline_tokens,
                                )
                                .min_width(96.0)
                                .on_commit(move |_name, w, cx| {
                                    let _ = view_commit.update(cx, |view, cx| {
                                        on_commit_cb(view, TopTabsAction::CommitInlineRename, w, cx);
                                    });
                                })
                                .on_cancel(move |w, cx| {
                                    let _ = view_cancel.update(cx, |view, cx| {
                                        on_cancel_cb(view, TopTabsAction::CancelInlineRename, w, cx);
                                    });
                                }),
                            )
                            .into_any_element()
                    } else {
                        div()
                            .min_w_0()
                            .flex_shrink(1.0)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(tab_font_size))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tab.title.clone())
                            .into_any_element()
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .flex_shrink_0()
                    .when(avatar.has_activity, |el| {
                        el.child(render_session_status_dot(&tab.id, SessionStatus::Connected, true, tokens))
                    })
                    // Official `WorkspaceTopTab` pane count pill (`TopTabItems.tsx:1200-1208`)
                    .child(
                        div()
                            .debug_selector(move || {
                                format!("workspace-tab-pane-count-{ws_badge_id}")
                            })
                            .text_size(px(10.0))
                            // Inherits text-xs line-height (16/12) and font-semibold.
                            .line_height(px(10.0 * 16.0 / 12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded_full()
                            .min_w(px(22.0))
                            .text_center()
                            .border_1()
                            .border_color(tokens.top_tabs_fg.alpha(0.18))
                            .bg(tokens.top_tabs_active_bg.alpha(0.60))
                            .child(pane_count.to_string()),
                    ),
            )
            .test_support()
            .into_any_element();
    }

    let icon_el = render_session_tab_icon(tab, &avatar, is_active, tokens, sizing);

    div()
        .debug_selector({let id=tab.id.clone();move||format!("work-tab-{id}")}).id(SharedString::from(tab.id.clone()))
        .h(px(tab_height))
        .min_w(px(TOP_TAB_MIN_WIDTH + extra_w))
        .max_w(px(SESSION_TAB_MAX_WIDTH + extra_w * 1.5))
        .flex_shrink_0()
        .rounded_t(px(6.0))
        .pl(px(12.0))
        .pr(px(8.0))
        .gap(px(8.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .cursor_pointer()
        .when(is_active, |this| {
            this.bg(tokens.top_tabs_active_bg)
                .text_color(tokens.top_tabs_fg)
        })
        .when(!is_active, |this| {
            this.text_color(tokens.top_tabs_muted)
                .hover(move |s| s.bg(hover_bg).text_color(active_fg))
        })
        .when(is_log_tab, |tile| tile.tooltip(move |window, cx| {
            netcatty_ui::controls::text_tooltip(title_tooltip.clone()).build(window, cx)
        }))
        .when_some(avatar.endpoint.clone().filter(|_| !is_log_tab), |tile, address| {
            let tokens = crate::ui_bridge::to_ui_tokens(tokens);
            let address = SharedString::from(address);
            tile.tooltip(move |_, cx| cx.new(|_| SessionEndpointTooltip {
                address: address.clone(), tokens,
            }).into())
        })
        .map(|tile| sortable_tab(tile, &tab.id, &tab.title, tokens, sibling_offset, entry, (!is_log_tab).then_some((tab_index, total_tabs)), TopTabsAction::CloseTab(tab.id.clone()), is_active, on_cls.clone(), cx))
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        // Right-click opens session context menu
        .when(tab.kind != WorkTabKind::Log, |row| row.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |view, ev: &MouseDownEvent, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                on_ctx(
                    view,
                    TopTabsAction::OpenTabContextMenu {
                        anchor: ev.position,
                        tab_id: id_ctx.clone(),
                        tab_index,
                        total_tabs,
                    },
                    window,
                    cx,
                );
            }),
        ) )
        .on_click(cx.listener(move |view, ev: &ClickEvent, window, cx| {
            cx.stop_propagation();
            if ev.click_count() == 2 && !is_log_tab {
                on_copy(view, TopTabsAction::CopyTab(id_copy.clone()), window, cx);
            } else {
                on_sel(view, TopTabsAction::SelectTab(id_sel.clone()), window, cx);
            }
        }))
        // Left cluster: optional 1-9 shortcut badge + 16x16 DistroAvatar + title + 8px status dot
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .min_w_0()
                .flex_1()
                .child(tab_icon(icon_el,shortcut_number,tokens))
                .child(if let Some(field) = avatar.inline_rename_field.clone() {
                    let on_commit_cb = on_cls.clone();
                    let on_cancel_cb = on_cls.clone();
                    let view_commit = cx.weak_entity();
                    let view_cancel = cx.weak_entity();
                    let inline_tokens = netcatty_terminal::inline_rename::SessionInlineRenameTokens {
                        primary: tokens.accent,
                        background: tokens.background,
                        foreground: tokens.foreground,
                    };
                    div()
                        .id("tab-inline-rename")
                        .debug_selector(|| "tab-inline-rename".into())
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            netcatty_terminal::inline_rename::SessionInlineRenameInput::new(
                                "session-inline-rename-input",
                                field,
                                inline_tokens,
                            )
                            .min_width(96.0)
                            .on_commit(move |_name, w, cx| {
                                let _ = view_commit.update(cx, |view, cx| {
                                    on_commit_cb(view, TopTabsAction::CommitInlineRename, w, cx);
                                });
                            })
                            .on_cancel(move |w, cx| {
                                let _ = view_cancel.update(cx, |view, cx| {
                                    on_cancel_cb(view, TopTabsAction::CancelInlineRename, w, cx);
                                });
                            }),
                        )
                        .into_any_element()
                } else {
                    netcatty_ui::card::NcIconTitle {
                        title: tab.title.clone().into(),
                        font_size: px(tab_font_size),
                        container: div()
                            .min_w_0()
                            .flex_shrink(1.0)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis(),
                    }
                    .into_any_element()
                })
                .when(tab.kind != WorkTabKind::Log, |r| {
                    r.child(render_session_status_dot(&tab.id, tab.status, avatar.has_activity, tokens))
                }),
        )
        .child(tab_close_button(
            div()
                .debug_selector({ let id = tab.id.clone(); move || format!("work-tab-close-{id}") })
                .id(SharedString::from(format!("{}-close", tab.id)))
                .aria_label(netcatty_ui::i18n::Messages::current(cx).text(
                    if is_log_tab { "tabs.closeLogViewAria" } else { "tabs.closeSessionAria" },
                ))
                .text_color(muted_fg),
            tokens.destructive,
            close_icon_size,
            cx.listener(move |view, _, window, cx| {
                on_cls(view, TopTabsAction::CloseTab(id_cls.clone()), window, cx);
            }),
        ))
        .test_support()
        .into_any_element()
}

pub(super) enum DocumentTab<'a>{
    Editor(&'a EditorTopTabItem),
    Plugin(&'a str,&'a netcatty_transport::plugin_host::HostViewContribution),
}

pub(super) fn render_document_top_tab<V: 'static>(
    tab:DocumentTab<'_>,
    duplicate_name: bool,
    tab_index: usize,
    total_tabs: usize,
    sibling_offset: Option<Pixels>,
    entry: Option<f32>,
    shortcut_number: Option<usize>,
    is_active: bool,
    tokens: &NetcattyTokens,
    on_action: impl Fn(&mut V, TopTabsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let sizing = netcatty_ui::chrome_sizing::GlobalUiChromeSizing::current(cx);
    let tab_height = sizing.top_tab_height();
    let tab_font_size = sizing.top_tab_font_size();
    let tab_icon_size = sizing.top_tab_icon_size();
    let close_icon_size = sizing.top_tab_close_icon_size();
    let extra_w = sizing.tab_extra_width();
    let hover_bg = tokens.top_tabs_hover_bg;
    let active_fg = tokens.top_tabs_fg;
    let color=if is_active {tokens.primary}else{tokens.top_tabs_muted};
    let (full_id,title,tooltip,path,dirty,detached,icon,select,close,selector,close_selector,close_label)=match tab{
        DocumentTab::Editor(ed)=>{
            let icon=if is_code_file_extension(&ed.file_name){ IconName::FileCode } else { IconName::FileText };
            (format!("{EDITOR_TAB_ID_PREFIX}{}",ed.id),ed.file_name.clone(),ed.tooltip.clone(),ed.path.as_str(),ed.dirty,ed.detached,
             Icon::new(icon).size(px(tab_icon_size)).text_color(color).into_any_element(),
             TopTabsAction::SelectEditorTab(ed.id.clone()),TopTabsAction::CloseEditorTab(ed.id.clone()),
             format!("editor-top-tab-{}",ed.id),format!("editor-top-tab-close-{}",ed.id),"Close editor tab")
        }
        DocumentTab::Plugin(key,v)=>(
            key.to_owned(),v.title.clone(),format!("{} — {}",v.title,v.plugin_name),"",false,false,
            crate::chrome::plugins::render_plugin_contribution_icon(Some(&v.icon),tab_icon_size,color).into_any_element(),
            TopTabsAction::SelectTab(key.into()),TopTabsAction::CloseTab(key.into()),
            format!("plugin-tab-{}",v.view_id),format!("plugin-tab-close-{}",v.view_id),"Close plugin tab")
    };
    let on_sel = on_action.clone();
    let on_cls = on_action.clone();
    let context_id=full_id.clone();
    let on_context=on_action.clone();
    div()
        .id(SharedString::from(selector.clone())).debug_selector(move||selector.clone())
        .tooltip(move |window,cx| netcatty_ui::controls::text_tooltip(tooltip.clone()).build(window,cx))
        .map(|tile| sortable_tab(tile, &full_id, &title, tokens, sibling_offset, entry, Some((tab_index, total_tabs)), close.clone(), is_active, on_action, cx))
        .on_mouse_down(MouseButton::Right, cx.listener(move |view, ev: &MouseDownEvent, w, cx| {
            w.prevent_default(); cx.stop_propagation();
            on_context(view, TopTabsAction::OpenTabContextMenu {anchor:ev.position, tab_id:context_id.clone(), tab_index, total_tabs},w,cx);
        }))
        .h(px(tab_height))
        .min_w(px(TOP_TAB_MIN_WIDTH + extra_w))
        .max_w(px(240.0 + extra_w * 1.5))
        .flex_shrink_0()
        .rounded_t(px(6.0))
        .pl(px(12.0))
        .pr(px(8.0))
        .gap(px(8.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .cursor_pointer()
        .when(is_active, |this| {
            this.bg(tokens.top_tabs_active_bg)
                .text_color(tokens.top_tabs_fg)
        })
        .when(!is_active, |this| {
            this.text_color(tokens.top_tabs_muted)
                .hover(move |s| s.bg(hover_bg).text_color(active_fg))
        })
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(cx.listener(move |view, _, window, cx| {
            cx.stop_propagation();
            on_sel(view, select.clone(), window, cx);
        }))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .min_w_0()
                .flex_1()
                .child(tab_icon(icon,shortcut_number,tokens))
                .child(div().min_w_0().flex().items_center().gap(px(2.)).overflow_hidden().whitespace_nowrap()
                    .when(dirty, |el| el.child(div().mr(px(2.)).text_color(tokens.primary).child("●")))
                    .child(div().min_w_0().text_ellipsis().text_size(px(tab_font_size)).font_weight(FontWeight::SEMIBOLD).child(title.clone()))
                    .when(duplicate_name, |el| {
                        let parent = path.rsplit('/').nth(1).filter(|name| !name.is_empty()).unwrap_or("/");
                        el.child(div().ml(px(4.)).text_size(px(tab_font_size)).text_color(tokens.top_tabs_muted).child(format!(" · {parent}")))
                    }))
                .when(detached,|el|el.child(Icon::new(IconName::ExternalLink).size(px(11.)).text_color(tokens.top_tabs_muted))),
        )
        .child(tab_close_button(
            div()
                .id(SharedString::from(close_selector.clone()))
                .debug_selector(move||close_selector.clone())
                .aria_label(close_label)
                .cursor_pointer(),
            tokens.destructive,
            close_icon_size,
            cx.listener(move |view, _, window, cx| {
                on_cls(view, close.clone(), window, cx);
            }),
        ))
}

