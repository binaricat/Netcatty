use super::*;

mod divider;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_side_panel_layout_tree<V: 'static>(
    tokens: &NetcattyTokens,
    palette: SidePanelChromePalette,
    state: &SidePanelState,
    node: &DomainSidePanelNode,
    focused_pane_id: &str,
    pane_count: usize,
    sidebar_files: &impl Fn(&NetcattyTokens, f32, &mut Context<V>) -> AnyElement,
    sidebar_notes: &impl Fn(&NetcattyTokens, Option<String>, &mut Context<V>) -> AnyElement,
    browser_address_input: &Entity<InputState>,
    active_host_label: &str,
    on_action: impl Fn(&mut V, SidePanelAction, &mut Window, &mut Context<V>) + Clone + 'static,
    dispatch: SidePanelDispatcher,
    cx: &mut Context<V>,
) -> AnyElement {
    match node {
        DomainSidePanelNode::Pane { id, tool } => render_side_panel_pane_node(
            tokens,
            palette,
            state,
            id,
            tool,
            id == focused_pane_id,
            pane_count,
            sidebar_files,
            sidebar_notes,
            browser_address_input,
            active_host_label,
            on_action,
            dispatch,
            cx,
        ),
        DomainSidePanelNode::Split {
            id: split_id,
            direction,
            children,
            sizes,
        } => {
            // Official semantics (`TerminalLayerSidePanelSection.tsx:289-291`):
            // `vertical` -> `flex-row` (columns side-by-side)
            // `horizontal` -> `flex-col` (rows stacked)
            let is_vertical = *direction == DomainSplitDirection::Vertical;
            let norm_sizes = normalized_split_sizes(children.len(), sizes);
            let split_bounds_map = state.split_bounds.clone();
            let split_id_canvas = split_id.clone();

            let mut panes = Vec::with_capacity(children.len());
            for child in children {
                let child_el = render_side_panel_layout_tree(
                    tokens,
                    palette,
                    state,
                    child,
                    focused_pane_id,
                    pane_count,
                    sidebar_files,
                    sidebar_notes,
                    browser_address_input,
                    active_host_label,
                    on_action.clone(),
                    dispatch.clone(),
                    cx,
                );
                panes.push(child_el);
            }
            let bounds = state.split_bounds.clone();
            let key = SharedString::from(format!("sp-drag-{}-{split_id}", state.active_tab_id));
            let split_id = split_id.clone();
            let node = node.clone();
            WindowedToolSlot::new(move |window, cx| {
                let drag = window.use_keyed_state(key, cx, |_, _| None::<divider::Drag>);
                let norm_sizes = divider::preview(&drag, norm_sizes, cx);
                let count = panes.len();
                let mut split_items = Vec::with_capacity(count * 2);
                for (idx, child_el) in panes.into_iter().enumerate() {
                    let grow = norm_sizes[idx];
                    split_items.push(
                        div()
                            .id(SharedString::from(format!("sp-split-slot-{split_id}-{idx}")))
                            .relative()
                            .flex_basis(px(0.0))
                            .flex_grow(grow)
                            .min_h_0()
                            .min_w_0()
                            .overflow_hidden()
                            .flex()
                            .child(child_el)
                            .into_any_element(),
                    );

                    if idx + 1 < count {
                        let bounds = bounds.clone();
                        let key = split_id.clone();
                        split_items.push(divider::Divider {
                            drag: drag.clone(),
                            id: split_id.clone(),
                            node: node.clone(),
                            sizes: norm_sizes.clone(),
                            index: idx,
                            vertical: is_vertical,
                            axis: Box::new(move || {
                                let rect = bounds.lock().get(&key).copied()?;
                                Some(if is_vertical { rect.size.width } else { rect.size.height })
                            }),
                            color: palette.separator,
                            accent: palette.accent,
                            dispatch: dispatch.clone(),
                        }.into_any_element());
                    }
                }

                div()
                    .id(SharedString::from(format!("sp-split-{split_id}")))
                    .relative()
                    .size_full()
                    .min_h_0()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .when(is_vertical, |el| el.flex_row())
                    .when(!is_vertical, |el| el.flex_col())
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                split_bounds_map.lock().insert(split_id_canvas.clone(), bounds);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .children(split_items)
                    .into_any_element()
            }).into_any_element()
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_domain_tool_content<V: 'static>(
    tokens: &NetcattyTokens,
    portal: netcatty_ui::tokens::UiTokens,
    state: &SidePanelState,
    tool: &DomainSidePanelTool,
    effective_pane_width: f32,
    sidebar_files: &impl Fn(&NetcattyTokens, f32, &mut Context<V>) -> AnyElement,
    sidebar_notes: &impl Fn(&NetcattyTokens, Option<String>, &mut Context<V>) -> AnyElement,
    browser_address_input: &Entity<InputState>,
    active_host_label: &str,
    dispatch: SidePanelDispatcher,
    cx: &mut Context<V>,
) -> AnyElement {
    let Some(builtin) = SidePanelTool::from_domain(tool) else {
        let Some(page) = state.plugin_pages.iter().find(|page| &page.tool == tool).cloned() else {
            return div().into_any_element();
        };
        let Some(session) = state.live_store.snapshot_for_tab(&state.active_tab_id, true)
            .and_then(|snapshot| snapshot.focused_session_id.clone()) else {
            return div().child(crate::chrome::i18n::Messages::current(cx).text("plugins.sidebar.selectTerminal")).into_any_element();
        };
        let tab = state.active_tab_id.clone();
        let ui = crate::ui_bridge::to_ui_tokens(tokens);
        return WindowedToolSlot::new(move |window, cx| {
            let Some(key) = crate::runtime::plugin_host_views::terminal::ensure(
                &page, &tab, &session, serde_json::json!({}), cx
            ) else { return div().into_any_element(); };
            div()
                .id(SharedString::from(format!("terminal-sidebar-{}", page.view_id)))
                .debug_selector(||format!("plugin-terminal-sidebar-{}", page.view_id))
                .flex().flex_col().flex_1().size_full().min_h_0().min_w_0()
                .overflow_hidden()
                .child(crate::chrome::plugins::remote_surface::render_mounted_view(&key, &ui, window, cx))
                .into_any_element()
        }).into_any_element();
    };

    match builtin {
        SidePanelTool::Sftp => {
            sidebar_files(tokens, effective_pane_width, cx)
        }
        SidePanelTool::HostBrowser => {
            let tokens_owned = tokens.clone();
            let browser_state = state.browser.clone();
            let addr_input = browser_address_input.clone();
            WindowedToolSlot::new(move |window, cx| {
                tools::render_host_browser_panel(
                    &tokens_owned,
                    &browser_state,
                    &addr_input,
                    effective_pane_width,
                    dispatch,
                    window,
                    cx,
                )
            })
            .into_any_element()
        }
        SidePanelTool::Scripts => {
            let tokens_owned = tokens.clone();
            let scripts_state = state.scripts.clone();
            WindowedToolSlot::new(move |window, cx| {
                tools::render_scripts_panel(&tokens_owned, &scripts_state, dispatch, window, cx)
            })
            .into_any_element()
        }
        SidePanelTool::History => {
            let tokens_owned = tokens.clone();
            let history_state = state.history.clone();
            WindowedToolSlot::new(move |window, cx| {
                tools::render_history_panel(&tokens_owned, &history_state, dispatch, window, cx)
            })
            .into_any_element()
        }
        SidePanelTool::ThemeFont => {
            let tokens_owned = tokens.clone();
            let theme_state = state.theme_font.clone();
            let theme_tab=state.active_tab_id.clone();
            WindowedToolSlot::new(move |window, cx| {
                let global = netcatty_terminal::themes::GlobalTerminalAppearance::current(cx);
                let global_theme_id = global.global.theme_id.clone();
                let follow_app = global.follow_app_terminal_theme;
                let (global_font_family_id, _global_font_size, global_font_weight) = cx
                    .try_global::<crate::theme::AppearanceStoreHandle>()
                    .map(|h| {
                        let s = h.0.read(cx);
                        (
                            s.terminal_font_family.clone(),
                            s.terminal_font_size,
                            s.terminal_font_weight,
                        )
                    })
                    .unwrap_or_else(|| ("jetbrains-mono".to_string(), 14.0, 400));
                let current_theme_id = if theme_state.selected_theme_id.is_empty() {
                    global_theme_id.clone()
                } else {
                    theme_state.selected_theme_id.clone()
                };
                let current_font_family_id = if theme_state.font_family.is_empty() {
                    global_font_family_id.clone()
                } else {
                    theme_state.font_family.clone()
                };
                let current_font_size = theme_state.font_size;
                let current_font_weight = if theme_state.font_weight_overridden {
                    theme_state.font_weight
                } else {
                    global_font_weight
                };
                let props = theme_panel::ThemeSidePanelProps {
                    tab_id:theme_tab.clone(),
                    can_reset_theme: !follow_app && theme_state.theme_overridden,
                    can_reset_font_family: theme_state.font_family_overridden,
                    can_reset_font_size: theme_state.font_size_overridden,
                    can_reset_font_weight: theme_state.font_weight_overridden,
                    current_theme_id,
                    global_theme_id: global_theme_id.clone(),
                    follow_app_terminal_theme: follow_app,
                    current_font_family_id,
                    global_font_family_id: global_font_family_id.clone(),
                    current_font_size,
                    current_font_weight,
                };
                let on_theme_event: theme_panel::ThemePanelCallback =
                    Rc::new(move |ev, window, cx| match ev {
                        theme_panel::ThemePanelEvent::SelectTheme(id) => {
                            dispatch(SidePanelAction::ThemeSelect(id), window, cx);
                        }
                        theme_panel::ThemePanelEvent::ResetTheme => {
                            dispatch(
                                SidePanelAction::ThemeResetSelection,
                                window,
                                cx,
                            );
                        }
                        theme_panel::ThemePanelEvent::ToggleFollowAppTheme(_) => {
                            dispatch(SidePanelAction::ThemeToggleFollowApp, window, cx);
                        }
                        theme_panel::ThemePanelEvent::SelectFontFamily(fid) => {
                            dispatch(SidePanelAction::ThemeSelectFont(fid), window, cx);
                        }
                        theme_panel::ThemePanelEvent::ResetFontFamily => {
                            dispatch(
                                SidePanelAction::ThemeResetFontFamily,
                                window,
                                cx,
                            );
                        }
                        theme_panel::ThemePanelEvent::SetFontSize(sz) => {
                            dispatch(
                                SidePanelAction::ThemeFontSizeDelta(sz - current_font_size),
                                window,
                                cx,
                            );
                        }
                        theme_panel::ThemePanelEvent::ResetFontSize => {
                            dispatch(
                                SidePanelAction::ThemeResetFontSize,
                                window,
                                cx,
                            );
                        }
                        theme_panel::ThemePanelEvent::SetFontWeight(w) => {
                            dispatch(SidePanelAction::ThemeSetFontWeight(w), window, cx);
                        }
                        theme_panel::ThemePanelEvent::ResetFontWeight => {
                            dispatch(SidePanelAction::ThemeResetFontWeight, window, cx);
                        }
                    });
                theme_panel::render_theme_side_panel(
                    &tokens_owned,
                    &props,
                    on_theme_event,
                    window,
                    cx,
                )
            })
            .into_any_element()
        }
        SidePanelTool::AiCatty => {
            let tokens_owned = tokens.clone();
            let ai_state = state.ai.clone();
            let host = active_host_label.to_string();
            WindowedToolSlot::new(move |window, cx| {
                ai_chat::render_terminal_chat(&tokens_owned, &portal, &ai_state, &host, dispatch, window, cx)
            })
            .into_any_element()
        }
        SidePanelTool::SystemManager => {
            let tokens_owned = tokens.clone();
            let sys_state = state.system.clone();
            WindowedToolSlot::new(move |window, cx| {
                system_manager::render_system_manager_panel(
                    &tokens_owned,
                    &sys_state,
                    effective_pane_width,
                    dispatch,
                    window,
                    cx,
                )
            })
            .into_any_element()
        }
        SidePanelTool::Notes => {
            let editor = state.notes.open_by_tab.get(&state.active_tab_id)
                .filter(|id| state.notes.notes.iter().any(|note| &note.id == *id))
                .cloned();
            sidebar_notes(tokens, editor, cx)
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_side_panel_pane_node<V: 'static>(
    tokens: &NetcattyTokens,
    palette: SidePanelChromePalette,
    state: &SidePanelState,
    pane_id: &str,
    tool: &DomainSidePanelTool,
    is_focused: bool,
    pane_count: usize,
    sidebar_files: &impl Fn(&NetcattyTokens, f32, &mut Context<V>) -> AnyElement,
    sidebar_notes: &impl Fn(&NetcattyTokens, Option<String>, &mut Context<V>) -> AnyElement,
    browser_address_input: &Entity<InputState>,
    active_host_label: &str,
    on_action: impl Fn(&mut V, SidePanelAction, &mut Window, &mut Context<V>) + Clone + 'static,
    dispatch: SidePanelDispatcher,
    cx: &mut Context<V>,
) -> AnyElement {
    let fg = palette.term_fg;
    let muted = palette.muted_fg;
    let hover_bg = rgba(0xffffff1a);
    let header_id = format!("sp-pane-hdr-{}", domain_tool_id(tool));
    let close_id = format!("sp-pane-close-{}", domain_tool_id(tool));

    let pane_id_focus = pane_id.to_string();
    let pane_id_close = pane_id.to_string();
    let pane_id_canvas = pane_id.to_string();
    let pane_bounds_map = state.pane_bounds.clone();
    let on_focus = on_action.clone();
    let on_close = on_action.clone();

    let effective_pane_width = state
        .pane_bounds
        .lock()
        .get(pane_id)
        .map(|b| b.size.width.as_f32())
        .filter(|w| *w > 0.0)
        .unwrap_or_else(|| match state.dock {
            SidePanelDock::Bottom => state.terminal_layer_width / (pane_count.max(1) as f32),
            SidePanelDock::Left | SidePanelDock::Right => state.clamped_shell_size(),
        });

    // The overlay hosts this tool until restore. Keep its dock slot for
    // measurement, but never mount a second input, browser or file pane.
    let magnified = state.tab_magnified_pane.get(&state.active_tab_id)
        .is_some_and(|target| target.pane_id == pane_id);
    let content = (!magnified).then(|| {
        render_domain_tool_content(
            tokens,
            palette.portal,
            state,
            tool,
            effective_pane_width,
            sidebar_files,
            sidebar_notes,
            browser_address_input,
            active_host_label,
            dispatch.clone(),
            cx,
        )
    });

    let show_pane_header = pane_count > 1;
    let label = state.tool_label(tool);
    let close_label = format!(
        "{}: {label}",
        netcatty_ui::i18n::Messages::current(cx).text("terminal.layer.closePane"),
    );

    div()
        .id(SharedString::from(format!("sp-pane-{pane_id}")))
        .relative()
        .size_full()
        .min_w_0()
        .min_h_0()
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(
            canvas(
                move |bounds, window, _| {
                    let old = pane_bounds_map.lock().insert(pane_id_canvas.clone(), bounds);
                    // The toolbar renders before layout. Refresh only when a
                    // split trigger changes availability, not on every pixel.
                    if is_focused {
                        let availability = |b: Bounds<Pixels>| {
                            use netcatty_domain::side_panel::can_split_side_panel_pane_at_size;
                            (
                                can_split_side_panel_pane_at_size(b.size.width.as_f32()),
                                can_split_side_panel_pane_at_size(b.size.height.as_f32()),
                            )
                        };
                        if old.map(availability).unwrap_or_default() != availability(bounds) {
                            window.on_next_frame(|w, _| w.refresh());
                        }
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        // PluginTerminalSidebarPageHost supplies a single-pane title when
        // there is no shared split header.
        .when(pane_count == 1 && matches!(tool, DomainSidePanelTool::PluginView(_)), |this| {
            let title = state.plugin_pages.iter().find(|p| &p.tool == tool)
                .map(|p| p.title.clone()).unwrap_or_else(|| label.clone());
            this.child(div().id("plugin-sidebar-title")
                .debug_selector(|| "plugin-sidebar-title".into())
                .h(px(SIDE_PANEL_PANE_HEADER_HEIGHT)).px(px(8.0)).gap(px(8.0))
                .flex().items_center().flex_shrink_0().border_b_1().border_color(palette.separator)
                .child(Icon::new(tool_icon(tool, cx)).size(px(12.0)).text_color(muted))
                .child(div().flex_1().min_w_0().truncate().text_size(px(12.0)).text_color(fg).child(title)))
        })
        // Official multi-pane header (`TerminalLayerSidePanelSection.tsx:161-183`):
        // rendered ONLY when `paneCount > 1`, `h-7 px-2 gap-2`, inset 2px focus bar (zero text shift),
        // truncated 11px label, `20x20 shrink_0` close X stopping both mousedown and click.
        .when(show_pane_header, |this| {
            this.child(
                div()
                    .id(SharedString::from(format!("sp-pane-hdr-{pane_id}")))
                    .debug_selector(move || header_id.clone())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |view, _, window, cx| {
                            on_focus(
                                view,
                                SidePanelAction::FocusPane(pane_id_focus.clone()),
                                window,
                                cx,
                            );
                        }),
                    )
                    .relative()
                    .w_full()
                    .h(px(SIDE_PANEL_PANE_HEADER_HEIGHT))
                    .px(px(8.0))
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(palette.separator)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .when(is_focused, |el| {
                        el.child(
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .bottom_0()
                                .w(px(2.0))
                                .bg(palette.accent),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(fg)
                            .truncate()
                            .child(label),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("sp-pane-close-{pane_id}")))
                            .debug_selector(move || close_id.clone())
                            .role(Role::Button)
                            .aria_label(close_label)
                            .w(px(20.0))
                            .h(px(20.0))
                            .flex_shrink_0()
                            .rounded(px(4.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .opacity(0.70)
                            .text_color(fg)
                            .hover(move |s| s.opacity(1.0).bg(hover_bg).text_color(fg))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .on_click(cx.listener(move |view, _, window, cx| {
                                cx.stop_propagation();
                                on_close(
                                    view,
                                    SidePanelAction::ClosePane(pane_id_close.clone()),
                                    window,
                                    cx,
                                );
                            }))
                            .child(Icon::new(IconName::X).size(px(12.0))),
                    ),
            )
        })
        .when_some(content, |pane, content| {
            pane.child(pane_body(
                pane_id.to_owned(), domain_tool_id(tool), content, dispatch, state.toolbar_popover.is_none(),
            ))
        })
        .into_any_element()
}

// Inputs and buttons can consume pointer events. Observe the body before
// children handle them, and track keyboard focus independently of clicks.
// The header stays outside this scope so closing a sibling never selects it.
fn pane_body(
    id: String,
    tool: &str,
    content: AnyElement,
    dispatch: SidePanelDispatcher,
    capture: bool,
) -> WindowedToolSlot {
    let selector = format!("sp-pane-content-{tool}");
    WindowedToolSlot::new(move |window, cx| {
        let key = SharedString::from(format!("sp-pane-focus-{id}"));
        let tracker = window.use_keyed_state(key, cx, |window, cx| {
            let focus = cx.focus_handle();
            let target = id.clone();
            let activate = dispatch.clone();
            let watch = window.on_focus_in(&focus, cx, move |w, cx| {
                activate(SidePanelAction::FocusPane(target.clone()), w, cx);
            });
            (focus, watch)
        });
        div()
            .id(SharedString::from(format!("sp-pane-content-{id}")))
            .debug_selector(move || selector.clone())
            .track_focus(&tracker.read(cx).0)
            // A toolbar popup overlaps the body. Let it consume the
            // event first so choosing a menu item cannot dismiss it early.
            .map(|body| {
                let activate = move |_: &MouseDownEvent, w: &mut Window, cx: &mut App| {
                    dispatch(SidePanelAction::FocusPane(id.clone()), w, cx);
                };
                if capture {
                    body.capture_any_mouse_down(activate)
                } else {
                    body.on_any_mouse_down(activate)
                }
            })
            .flex_1()
            .min_h_0()
            .min_w_0()
            .w_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(content)
            .into_any_element()
    })
}
