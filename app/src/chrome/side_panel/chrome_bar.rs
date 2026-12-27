use super::*;
use crate::chrome::toolbar_customization::{self, Change};

pub(super) fn localized_tool_label(state: &SidePanelState, tool: &DomainSidePanelTool, cx: &App) -> String {
    let m = crate::chrome::i18n::Messages::current(cx);
    let key = match SidePanelTool::from_domain(tool) {
        Some(SidePanelTool::Sftp) => "terminal.layer.sftp",
        Some(SidePanelTool::HostBrowser) => "terminal.browser.title",
        Some(SidePanelTool::Scripts) => "terminal.layer.scripts",
        Some(SidePanelTool::History) => "terminal.layer.history",
        Some(SidePanelTool::ThemeFont) => "terminal.layer.theme",
        Some(SidePanelTool::SystemManager) => "terminal.layer.system",
        Some(SidePanelTool::Notes) => "terminal.layer.notes",
        Some(SidePanelTool::AiCatty) => "terminal.layer.aiChat",
        None => return state.tool_label(tool),
    };
    m.text(key).into()
}

#[derive(Clone)]
struct ToolDrag {
    id: String,
    icon: IconName,
    accent: Hsla,
}

impl Render for ToolDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size(px(28.))
            .rounded(px(6.))
            .bg(self.accent.alpha(0.2))
            .flex()
            .items_center()
            .justify_center()
            .child(
                Icon::new(self.icon.clone())
                    .size(px(15.))
                    .text_color(self.accent),
            )
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_shared_toolbar<V: 'static>(
    tokens: &NetcattyTokens,
    palette: SidePanelChromePalette,
    state: &SidePanelState,
    focused_pane_id: &str,
    on_action: impl Fn(&mut V, SidePanelAction, &mut Window, &mut Context<V>) + Clone + 'static,
    dispatch: SidePanelDispatcher,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let ui = to_ui_tokens(tokens);
    let fg = palette.term_fg;
    let muted = palette.muted_fg;
    let hover_bg = palette.hover_bg;
    let accent = palette.accent;
    let focused_tool = state.focused_domain_tool();
    let can_split_h = state.can_split_axis(SplitDirection::Horizontal);
    let can_split_v = state.can_split_axis(SplitDirection::Vertical);
    let available_split_tools = state.available_split_tools();

    // Bottom dock uses full terminalLayerWidth for tab overflow fitting (`sidepanel-116`).
    let fit_width = state.toolbar_fit_width();
    let (visible_tools, overflow_tools) = state.visible_and_overflow_domain_tools(fit_width);

    // Match the flex row in TerminalLayerSidePanelSection. Six actions follow
    // the spacer. Dock and Close stay at 28px; all other buttons shrink together.
    let tools = visible_tools.len() + usize::from(!overflow_tools.is_empty());
    let edge = if state.dock == SidePanelDock::Bottom { 0. } else { 1. };
    let gaps = (tools + 6) as f32 * 4.;
    let button_width = ((fit_width - edge - 12. - gaps - 2. * 28.) / (tools + 4) as f32)
        .clamp(16., 28.);
    let tool_buttons: Vec<AnyElement> = visible_tools
        .iter()
        .map(|tool| {
            let icon = tool_icon(tool, cx);
            let tool = tool.clone();
            let tool_id = domain_tool_id(&tool).to_string();
            let is_active = focused_tool.as_ref() == Some(&tool);
            let on_open = on_action.clone();
            let selector = format!("sp-toolbar-tool-{tool_id}");
            let selector_debug = selector.clone();

            let tool_label = localized_tool_label(state, &tool, cx);
            let reorder = on_action.clone();
            let center = Rc::new(std::cell::Cell::new(px(0.)));
            let measured = center.clone();
            let indicator_center = center.clone();
            let indicator_id = tool_id.clone();
            div()
                .id(SharedString::from(selector))
                .debug_selector(move || selector_debug)
                .role(Role::Button)
                .aria_label(tool_label.clone())
                .tooltip(netcatty_ui::controls::nc_tooltip_builder(tool_label, ui))
                .w(px(button_width))
                .h(px(28.0))
                .flex_shrink_0()
                .rounded(px(6.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .when(is_active, |el| {
                    // Official active styling: color-mix(accent 24%, transparent) + termFg (`sidepanel-090`)
                    el.bg(accent.alpha(0.24)).text_color(fg)
                })
                .when(!is_active, |el| {
                    el.text_color(muted)
                })
                .relative()
                .child(
                    canvas(move |b, _, _| measured.set(b.center().x), |_, _, _, _| {})
                        .absolute()
                        .inset_0(),
                )
                .on_drag(
                    ToolDrag {
                        id: tool_id.clone(),
                        icon: icon.clone(),
                        accent,
                    },
                    |drag, _, _, cx| cx.new(|_| drag.clone()),
                )
                .child(
                    div()
                        .id("drop-indicator")
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(px(4.))
                        .bottom(px(4.))
                        .drag_over::<ToolDrag>(move |style, drag, w, _| {
                            if drag.id == indicator_id {
                                style
                            } else if w.mouse_position().x >= indicator_center.get() {
                                style.border_r_2().border_color(accent)
                            } else {
                                style.border_l_2().border_color(accent)
                            }
                        }),
                )
                .on_drop(cx.listener(move |v, drag: &ToolDrag, w, cx| {
                    if drag.id != tool_id {
                        reorder(
                            v,
                            SidePanelAction::ReorderTab {
                                dragged_id: drag.id.clone(),
                                target_id: tool_id.clone(),
                                after: w.mouse_position().x >= center.get(),
                            },
                            w,
                            cx,
                        );
                    }
                }))
                .on_click(cx.listener(move |view, _, window, cx| {
                    if is_active { return; }
                    // Official sidepanel-113: clicking an already-focused tool inside the rail
                    // is a no-op (use Close X to close); clicking another tool focuses/switches.
                    on_open(
                        view,
                        SidePanelAction::OpenDomainTool(tool.clone()),
                        window,
                        cx,
                    );
                }))
                .child(Icon::new(icon).size(px(15.0)))
                .into_any_element()
        })
        .collect();

    let trigger = netcatty_ui::overlay::MenuTriggerBounds::default();
    let overflow_open = state.toolbar_popover == Some(SidePanelToolbarPopover::Overflow);
    let split_h_open = state.toolbar_popover == Some(SidePanelToolbarPopover::SplitHorizontal);
    let split_v_open = state.toolbar_popover == Some(SidePanelToolbarPopover::SplitVertical);
    let dock_open = state.toolbar_popover == Some(SidePanelToolbarPopover::DockSelect);

    let overflow_btn = (!overflow_tools.is_empty()).then(|| {
        let on_toggle_overflow = on_action.clone();
        let overflow_items: Vec<AnyElement> = overflow_tools
            .iter()
            .enumerate()
            .map(|(index, tool)| {
                let selected = state.popover_selected_index == Some(index);
                let icon = tool_icon(tool, cx);
                let tool = tool.clone();
                let tool_id = domain_tool_id(&tool).to_string();
                let label = localized_tool_label(state, &tool, cx);
                let is_active = focused_tool.as_ref() == Some(&tool);
                let on_pick = on_action.clone();
                div()
                    .id(SharedString::from(format!("sp-overflow-item-{tool_id}")))
                    .debug_selector(move || format!("sp-overflow-item-{tool_id}"))
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .w_full()
                    .h(px(28.))
                    .px(px(8.))
                    .rounded(px(RADIUS_SM))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .text_size(px(12.0))
                    .line_height(px(16.))
                    .text_color(palette.portal.popover_foreground)
                    .when(is_active, |el| el.font_weight(FontWeight::MEDIUM))
                    .when(is_active || selected, |el| el.bg(palette.portal.secondary))
                    .hover(move |s| s.bg(palette.portal.secondary))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        cx.stop_propagation();
                        let action = if is_active {
                            SidePanelAction::CloseToolbarPopover
                        } else {
                            SidePanelAction::OpenDomainTool(tool.clone())
                        };
                        on_pick(view, action, window, cx);
                    }))
                    .child(Icon::new(icon).size(px(15.0)))
                    .child(div().flex_1().min_w_0().truncate().child(label))
                    .into_any_element()
            })
            .collect();

        div()
            .relative()
            .flex_shrink_0()
            .child(
                div()
                    .id("sp-toolbar-overflow")
                    .debug_selector(|| "sp-toolbar-overflow".into())
                    .role(Role::Button)
                    .aria_label(messages.text("common.more"))
                    .tooltip(netcatty_ui::controls::nc_tooltip_builder(
                        messages.text("common.more"),
                        ui,
                    ))
                    .w(px(button_width))
                    .h(px(28.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_color(fg)
                    .when(overflow_open, |el| el.relative().child(trigger.marker()))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        cx.stop_propagation();
                        let action = if overflow_open {
                            SidePanelAction::CloseToolbarPopover
                        } else {
                            SidePanelAction::ToggleToolbarPopover(SidePanelToolbarPopover::Overflow)
                        };
                        on_toggle_overflow(view, action, window, cx);
                    }))
                    .child(Icon::new(IconName::Ellipsis).size(px(14.0))),
            )
            .when(overflow_open, |el| {
                let close_ovf = dispatch.clone();
                // End-align with the trigger, shifting inward at the window edge.
                let end = 6. + visible_tools.len() as f32 * (button_width + 4.) + button_width;
                let offset = if state.dock == SidePanelDock::Right { 0. } else { (end - 170.).min(0.) };
                el.child(
                    div().absolute().right(px(offset)).top(px(32.0)).child(
                        NcPopover::new("sp-overflow-popover", &palette.portal)
                            .trigger(&trigger)
                            .width(170.0)
                            .shadow_md()
                            .p(4.0)
                            .on_close(move |window, cx| {
                                close_ovf(SidePanelAction::CloseToolbarPopover, window, cx);
                            })
                            .child(div().flex().flex_col().w_full().children(overflow_items)),
                    ),
                )
            })
            .into_any_element()
    });

    // Official SidePanelSplitMenu (`w-52 p-1`, header "Open in new split", ONLY unoccupied tools!)
    let build_split_popover =
        |direction: SplitDirection, pop_id: &'static str, cx: &mut Context<V>| {
            let items: Vec<AnyElement> = available_split_tools
                .iter()
                .enumerate()
                .map(|(idx, tool)| {
                    let icon = tool_icon(tool, cx);
                    let tool = tool.clone();
                    let tool_id = domain_tool_id(&tool).to_string();
                    let label = localized_tool_label(state, &tool, cx);
                    let source = focused_pane_id.to_string();
                    let on_pick = on_action.clone();
                    let kb_selected = Some(idx) == state.popover_selected_index;
                    div()
                        .id(SharedString::from(format!(
                            "sp-split-{}-{tool_id}",
                            direction.id()
                        )))
                        .debug_selector(move || format!("sp-split-{}-{tool_id}", direction.id()))
                        .role(Role::Button)
                        .aria_label(label.clone())
                        .w_full()
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded(px(RADIUS_SM))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .text_size(px(12.0))
                        .line_height(px(16.0))
                        .cursor_pointer()
                        .text_color(fg)
                        .when(kb_selected, |el| el.bg(hover_bg))
                        .hover(move |s| s.bg(hover_bg))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            cx.stop_propagation();
                            on_pick(
                                view,
                                SidePanelAction::SplitPaneWithDomainTool {
                                    direction,
                                    tool: tool.clone(),
                                    menu_pane_id: Some(source.clone()),
                                },
                                window,
                                cx,
                            );
                        }))
                        .child(Icon::new(icon).size(px(15.0)).text_color(fg))
                        .child(div().flex_1().min_w_0().truncate().child(label))
                        .into_any_element()
                })
                .collect();

            let close_split = dispatch.clone();
            div().absolute().right_0().top(px(32.0)).child(
                NcPopover::new(pop_id, &palette.portal)
                    .trigger(&trigger)
                    .width(208.0)
                    .p(4.0)
                    .on_close(move |window, cx| {
                        close_split(SidePanelAction::CloseToolbarPopover, window, cx);
                    })
                    .child(
                        div().flex().flex_col().w_full()
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(6.0))
                                    .text_size(px(12.0))
                                    .line_height(px(16.0))
                                    .text_color(palette.portal.muted_foreground)
                                    .child(messages.text("terminal.layer.openInNewSplit")),
                            )
                            .children(items),
                    ),
            )
        };

    let customize_popover = if let Some(SidePanelToolbarPopover::Customize { x, y, selected }) =
        state.toolbar_popover
    {
        let available = state.available_domain_tools();
        let items: Vec<_> = state
            .tab_layout
            .order
            .iter()
            .filter(|tool| available.contains(tool))
            .map(|tool| {
                (
                    domain_tool_id(tool).to_owned(),
                    localized_tool_label(state, tool, cx).into(),
                    tool_icon(tool, cx),
                    state.tab_layout.placement_of(tool),
                    false,
                )
            })
            .collect();
        let select = dispatch.clone();
        let close = on_action.clone();
        let update = on_action.clone();
        let entries = toolbar_customization::entries(
            &items,
            selected,
            move |item, w, cx| {
                if item != selected {
                    select(
                        SidePanelAction::ToggleToolbarPopover(SidePanelToolbarPopover::Customize {
                            x,
                            y,
                            selected: item,
                        }),
                        w,
                        cx,
                    );
                }
            },
            move |v, w, cx| close(v, SidePanelAction::CloseToolbarPopover, w, cx),
            move |v, change, w, cx| {
                update(
                    v,
                    match change {
                        Change::Set(tool_id, placement) => {
                            SidePanelAction::SetTabPlacement { tool_id, placement }
                        }
                        Change::Move(tool_id, later) => SidePanelAction::MoveTab {
                            tool_id,
                            delta: if later { 1 } else { -1 },
                        },
                        Change::Reset => SidePanelAction::ResetTabLayout,
                    },
                    w,
                    cx,
                )
            },
            cx,
        );
        let dismiss = dispatch.clone();
        Some(toolbar_customization::popup(
            point(px(x as f32), px(y as f32)),
            netcatty_ui::prelude::NcContextMenu::new("sp-customize-popover", entries, &ui)
                .on_close(move |w, cx| dismiss(SidePanelAction::CloseToolbarPopover, w, cx)),
        ))
    } else {
        None
    };

    let layout_menu = if let Some(SidePanelToolbarPopover::DefaultLayout { x, y }) = state.toolbar_popover {
        use netcatty_ui::prelude::{NcContextMenu, NcContextMenuEntry};
        let entries = [
            ("sp-layout-save", "terminal.layer.saveLayoutAsDefault", SidePanelAction::SaveLayoutAsDefault),
            ("sp-layout-clear", "settings.terminal.sidePanel.clearDefaultLayout", SidePanelAction::ClearDefaultLayout),
        ].into_iter().map(|(id, key, action)| {
            let pick = dispatch.clone();
            NcContextMenuEntry::item(id, messages.text(key))
                .on_click(move |_, w, cx| pick(action.clone(), w, cx))
        }).collect();
        let close = dispatch.clone();
        Some(NcContextMenu::new("sp-default-layout-menu", entries, &ui)
            .position(x as f32, y as f32)
            .on_close(move |w, cx| close(SidePanelAction::CloseToolbarPopover, w, cx)))
    } else {
        None
    };

    let dock_menu_items: Vec<AnyElement> = SidePanelDock::ALL
        .iter()
        .enumerate()
        .map(|(index, &dock)| {
            let active = state.dock == dock;
            let highlighted = state.popover_selected_index == Some(index) && !active;
            let label = messages.text(dock.label_key());
            let on_dock = on_action.clone();
            div()
                .id(SharedString::from(format!("sp-toolbar-dock-{}", dock.id())))
                .debug_selector(move || format!("sp-toolbar-dock-{}", dock.id()))
                .role(Role::Button)
                .aria_label(label)
                .w_full()
                .h(px(32.))
                .pl(px(8.))
                .pr(px(8.))
                .rounded(px(RADIUS_SM))
                .flex()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .text_size(px(14.))
                .line_height(px(20.))
                .text_color(palette.portal.popover_foreground)
                .when(highlighted, |el| el.bg(palette.portal.accent))
                .hover(move |s| s.bg(palette.portal.accent))
                .on_click(cx.listener(move |view, _, window, cx| {
                    cx.stop_propagation();
                    on_dock(view, SidePanelAction::SetDock(dock), window, cx);
                }))
                .child(div().w(px(16.)).flex_shrink_0().flex().justify_center()
                    .when(active, |el| el.child(Icon::new(IconName::Check).size(px(16.)))))
                .child(div().min_w_0().truncate().child(label))
                .into_any_element()
        })
        .collect();

    let split_h_popover = split_h_open
        .then(|| build_split_popover(SplitDirection::Horizontal, "sp-split-h-popover", cx));
    let split_v_popover = split_v_open
        .then(|| build_split_popover(SplitDirection::Vertical, "sp-split-v-popover", cx));

    let focused_id_for_mag = focused_pane_id.to_string();
    let on_magnify = on_action.clone();
    let on_split_h = on_action.clone();
    let on_split_v = on_action.clone();
    let on_save_default = on_action.clone();
    let can_save = state.active_layout().is_some();
    let on_dock_toggle = on_action.clone();
    let on_close = on_action.clone();
    let on_right_click_bar = dispatch.clone();

    div()
        .id("terminal-side-panel-toolbar")
        .debug_selector(|| "terminal-side-panel-toolbar".into())
        .relative()
        .w_full()
        .h(px(SIDE_PANEL_TOOLBAR_HEIGHT))
        .flex_shrink_0()
        .px(px(6.0))
        .bg(palette.term_bg)
        .border_b_1()
        .border_color(palette.separator)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
            on_right_click_bar(
                SidePanelAction::ToggleToolbarPopover(SidePanelToolbarPopover::Customize {
                    x: event.position.x.as_f32() as i32,
                    y: event.position.y.as_f32() as i32,
                    selected: None,
                }),
                window,
                cx,
            );
        })
        // Left: responsive tool icons + overflow `...` popover; one flat row with the right cluster
        // so every item shrinks evenly to fit the rail (Electron `TerminalLayerSidePanelSection`).
        .children(tool_buttons)
        .when_some(overflow_btn, |el, btn| el.child(btn))
        // Flexible spacer
        .child(div().flex_1().min_w_0())
        // Right action cluster (`sidepanel-118`): Magnify, Split H, Split V, Save Default, Dock Select, Close
        // Magnify focused pane (`Maximize2`, 28x28)
        .child(
            div()
                .id("sp-toolbar-magnify")
                .role(Role::Button)
                .aria_label(messages.text("terminal.paneMagnification.magnify"))
                .tooltip(netcatty_ui::controls::nc_tooltip_builder(
                    messages.text("terminal.paneMagnification.magnify"), ui,
                ))
                .debug_selector(|| "sp-toolbar-magnify".into())
                .w(px(button_width))
                .h(px(28.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_color(muted)
                .hover(move |s| s.bg(hover_bg).text_color(fg))
                .on_click(cx.listener(move |view, _, window, cx| {
                    cx.stop_propagation();
                    on_magnify(
                        view,
                        SidePanelAction::MagnifyPane(focused_id_for_mag.clone()),
                        window,
                        cx,
                    );
                }))
                .child(Icon::new(IconName::Maximize2).size(px(15.0))),
        )
        // Split Horizontal (`SquareSplitVertical`, 28x28)
        .child(
            div()
                .relative()
                .child(
                    div()
                        .id("sp-toolbar-split-horizontal")
                        .debug_selector(|| "sp-toolbar-split-horizontal".into())
                        .when(split_h_open, |el| el.relative().child(trigger.marker()))
                        .role(Role::Button)
                        .aria_label(messages.text("terminal.layer.splitHorizontal"))
                        .tooltip(netcatty_ui::controls::nc_tooltip_builder(
                            messages.text("terminal.layer.splitHorizontal"),
                            ui,
                        ))
                        .w(px(button_width))
                        .h(px(28.0))
                        .rounded(px(6.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(can_split_h, |el| el.cursor_pointer().text_color(muted))
                        .when(can_split_h, |el| {
                            el.on_click(cx.listener(move |view, _, window, cx| {
                                cx.stop_propagation();
                                let action = if split_h_open {
                                    SidePanelAction::CloseToolbarPopover
                                } else {
                                    SidePanelAction::ToggleToolbarPopover(
                                        SidePanelToolbarPopover::SplitHorizontal,
                                    )
                                };
                                on_split_h(view, action, window, cx);
                            }))
                        })
                        .when(!can_split_h, |el| el.opacity(0.35).text_color(muted))
                        .child(Icon::new(SplitDirection::Horizontal.icon()).size(px(15.0))),
                )
                .when_some(split_h_popover, |el, pop| el.child(pop)),
        )
        // Split Vertical (`SquareSplitHorizontal`, 28x28)
        .child(
            div()
                .relative()
                .child(
                    div()
                        .id("sp-toolbar-split-vertical")
                        .debug_selector(|| "sp-toolbar-split-vertical".into())
                        .when(split_v_open, |el| el.relative().child(trigger.marker()))
                        .role(Role::Button)
                        .aria_label(messages.text("terminal.layer.splitVertical"))
                        .tooltip(netcatty_ui::controls::nc_tooltip_builder(
                            messages.text("terminal.layer.splitVertical"),
                            ui,
                        ))
                        .w(px(button_width))
                        .h(px(28.0))
                        .rounded(px(6.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(can_split_v, |el| el.cursor_pointer().text_color(muted))
                        .when(can_split_v, |el| {
                            el.on_click(cx.listener(move |view, _, window, cx| {
                                cx.stop_propagation();
                                let action = if split_v_open {
                                    SidePanelAction::CloseToolbarPopover
                                } else {
                                    SidePanelAction::ToggleToolbarPopover(
                                        SidePanelToolbarPopover::SplitVertical,
                                    )
                                };
                                on_split_v(view, action, window, cx);
                            }))
                        })
                        .when(!can_split_v, |el| el.opacity(0.35).text_color(muted))
                        .child(Icon::new(SplitDirection::Vertical.icon()).size(px(15.0))),
                )
                .when_some(split_v_popover, |el, pop| el.child(pop)),
        )
        // Save layout as default (`Save`, 28x28)
        .child(
            div()
                .id("sp-toolbar-save-default")
                .debug_selector(|| "sp-toolbar-save-default".into())
                .role(Role::Button)
                .aria_label(messages.text("terminal.layer.saveLayoutAsDefault"))
                .tooltip(netcatty_ui::controls::nc_tooltip_builder(
                    messages.text("terminal.layer.saveLayoutAsDefault"),
                    ui,
                ))
                .w(px(button_width))
                .h(px(28.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .justify_center()
                .text_color(muted)
                .when(!can_save, |el| el.opacity(0.5))
                .when(can_save, |el| {
                    el.cursor_pointer().on_click(cx.listener(move |view, _, window, cx| {
                        cx.stop_propagation();
                        let pos = window.mouse_position();
                        let menu = SidePanelToolbarPopover::DefaultLayout {
                            x: pos.x.as_f32() as i32,
                            y: pos.y.as_f32() as i32,
                        };
                        on_save_default(view, SidePanelAction::ToggleToolbarPopover(menu), window, cx);
                    }))
                })
                .child(Icon::new(IconName::Save).size(px(15.0))),
        )
        // Official single SidePanelDockSelect (`h-7 w-7` popover with Left/Right/Bottom)
        .child(
            div()
                .relative()
                .child(
                    div()
                        .id("sp-toolbar-dock-select")
                        .debug_selector(|| "sp-toolbar-dock-select".into())
                        .role(Role::Button)
                        .aria_label(messages.text("terminal.layer.choosePanelPosition"))
                        .when(dock_open, |el| el.relative().child(trigger.marker()))
                        .tooltip(netcatty_ui::controls::nc_tooltip_builder(
                            messages.text("terminal.layer.choosePanelPosition"),
                            ui,
                        ))
                        .w(px(28.0))
                        .flex_shrink_0()
                        .h(px(28.0))
                        .rounded(px(6.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_color(muted)
                        .hover(|s| s.opacity(0.8))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            cx.stop_propagation();
                            let action = if dock_open {
                                SidePanelAction::CloseToolbarPopover
                            } else {
                                SidePanelAction::ToggleToolbarPopover(
                                    SidePanelToolbarPopover::DockSelect,
                                )
                            };
                            on_dock_toggle(view, action, window, cx);
                        }))
                        .child(Icon::new(IconName::PanelsTopLeft).size(px(15.0))),
                )
                .when(dock_open, |el| {
                    let close_dock = dispatch.clone();
                    el.child(
                        div().absolute().right_0().top(px(32.0)).child(
                            NcPopover::new("sp-dock-select-popover", &palette.portal)
                                .trigger(&trigger)
                                .width(112.0)
                                .shadow_md()
                                .p(4.0)
                                .on_close(move |window, cx| {
                                    close_dock(SidePanelAction::CloseToolbarPopover, window, cx);
                                })
                                .child(div().flex().flex_col().w_full().children(dock_menu_items)),
                        ),
                    )
                }),
        )
        // Close panel (`X` 15px, `28x28 shrink_0`)
        .child(
            div()
                .id("sp-toolbar-close")
                .debug_selector(|| "sp-toolbar-close".into())
                .role(Role::Button)
                .aria_label(messages.text("terminal.layer.closePanel"))
                .tooltip(netcatty_ui::controls::nc_tooltip_builder(
                    messages.text("terminal.layer.closePanel"),
                    ui,
                ))
                .w(px(28.0))
                .h(px(28.0))
                .flex_shrink_0()
                .rounded(px(6.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_color(muted)
                .on_click(cx.listener(move |view, _, window, cx| {
                    on_close(view, SidePanelAction::ClosePanel, window, cx);
                }))
                .child(Icon::new(IconName::X).size(px(15.0))),
        )
        .when_some(layout_menu, |el, menu| el.child(menu))
        .when_some(customize_popover, |el, pop| el.child(pop))
}
