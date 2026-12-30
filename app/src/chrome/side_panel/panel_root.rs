use super::*;

#[derive(IntoElement)]
pub(super) struct WindowedToolSlot {
    pub(super) render_fn: Option<Box<dyn FnOnce(&mut Window, &mut App) -> AnyElement>>,
}

impl WindowedToolSlot {
    pub(super) fn new(f: impl FnOnce(&mut Window, &mut App) -> AnyElement + 'static) -> Self {
        Self {
            render_fn: Some(Box::new(f)),
        }
    }
}

impl RenderOnce for WindowedToolSlot {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if let Some(f) = self.render_fn.take() {
            f(window, cx)
        } else {
            div().into_any_element()
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct SidePanelChromePalette {
    pub(super) portal: netcatty_ui::tokens::UiTokens,
    pub(super) term_bg: Hsla,
    pub(super) term_fg: Hsla,
    pub(super) muted_fg: Hsla,
    pub(super) separator: Hsla,
    pub(super) accent: Hsla,
    pub(super) hover_bg: Hsla,
}

/// The toolbar uses the original terminal colors. Tool controls use the independently
/// contrast-adjusted palette from terminalAppearanceTokens.ts.
pub(super) struct PanelColorCache(netcatty_terminal::themes::TerminalTheme, TerminalSidePanelHslaTokens);
impl Global for PanelColorCache {}

pub(super) fn side_panel_colors(
    base: NetcattyTokens,
    visual: &netcatty_terminal::themes::ResolvedTerminalVisual,
    cx: &mut App,
) -> (NetcattyTokens, SidePanelChromePalette) {
    let semantic = if let Some(cached) = cx.try_global::<PanelColorCache>().filter(|c| c.0 == visual.theme) {
        cached.1
    } else {
        let colors = TerminalSidePanelHslaTokens::from_domain_theme(&renderer_to_domain_theme(&visual.theme));
        cx.set_global(PanelColorCache(visual.theme.clone(), colors));
        colors
    };
    let surfaces = &visual.surfaces;
    let chrome = SidePanelChromePalette {
        portal: crate::ui_bridge::to_ui_tokens(&base),
        term_bg: surfaces.panel_bg,
        term_fg: surfaces.panel_fg,
        muted_fg: surfaces.panel_muted,
        separator: surfaces.panel_border,
        accent: surfaces.term_cursor,
        hover_bg: surfaces.panel_hover,
    };
    let controls = semantic.apply(NetcattyTokens {
        terminal_bg: surfaces.panel_bg,
        terminal_fg: surfaces.panel_fg,
        terminal_border: surfaces.panel_border,
        terminal_muted: surfaces.panel_muted,
        ..base
    });
    (controls, chrome)
}

pub(super) fn tool_icon(tool: &DomainSidePanelTool, cx: &App) -> IconName {
    if let DomainSidePanelTool::PluginView(id) = tool {
        if let Some(view) = crate::runtime::plugin_host_views::terminal::catalog(cx)
            .and_then(|catalog| catalog.views.iter().find(|v| id.strip_prefix("plugin-view:") == Some(v.view_id.as_str())))
        {
            return crate::chrome::plugins::resolve_plugin_contribution_icon(view.icon.as_deref());
        }
    }
    SidePanelTool::from_domain(tool)
        .map(|t| t.icon())
        .unwrap_or(IconName::Blocks)
}

/// Render the dockable, splittable terminal side panel (`TerminalLayerSidePanelSection.tsx`).
///
/// Layout:
/// - Shared 36px top toolbar (customizable/overflowing tool rail, Magnify, Split H/V,
///   Save Layout as Default, Dock Select popover, Close; right-click toolbar to customize)
/// - Recursive split-pane tree (`SidePanelLayoutTree`) with 1..=8 panes, live drag + keyboard
///   split dividers, 28px multi-pane focus headers (`paneCount > 1`), and magnified overlay.
pub fn render_side_panel<V: 'static>(
    tokens: &NetcattyTokens,
    state: &SidePanelState,
    visual: &netcatty_terminal::themes::ResolvedTerminalVisual,
    sidebar_files: &impl Fn(&NetcattyTokens, f32, &mut Context<V>) -> AnyElement,
    sidebar_notes: &impl Fn(&NetcattyTokens, Option<String>, &mut Context<V>) -> AnyElement,
    browser_address_input: &Entity<InputState>,
    active_host_label: &str,
    on_action: impl Fn(&mut V, SidePanelAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let (panel_tokens, palette) = side_panel_colors(*tokens, visual, cx);
    let tokens = &panel_tokens;
    let weak_view = cx.entity().downgrade();
    let on_action_for_dispatch = on_action.clone();
    let dispatch: SidePanelDispatcher = Rc::new(move |action, window, cx| {
        let _ = weak_view.update(cx, |view, cx| {
            on_action_for_dispatch(view, action, window, cx);
        });
    });

    // Build fallback layout if shell opened `state.open = true` directly without calling `open_tool`.
    let fallback_layout;
    let active_layout: &DomainSidePanelLayout = if let Some(layout) = state.active_layout() {
        layout
    } else {
        let first_pane = state.panes.first();
        let pane_id = first_pane
            .map(|p| p.id.clone())
            .unwrap_or_else(|| "pane-1".to_string());
        let tool = first_pane
            .map(|p| DomainSidePanelTool::from(p.tool))
            .unwrap_or(DomainSidePanelTool::Builtin(
                netcatty_domain::side_panel::BuiltinSidePanelTool::Ai,
            ));
        let mut layout = netcatty_domain::side_panel::create_side_panel_layout(tool, pane_id);
        layout.dock = state.dock.into();
        fallback_layout = layout;
        &fallback_layout
    };

    let pane_count = collect_side_panel_panes(&active_layout.root).len();
    let focused_id = get_focused_side_panel_pane(active_layout)
        .map(|(id, _)| id.to_string())
        .unwrap_or_else(|| active_layout.focused_pane_id.clone());

    let layout_tree = render_side_panel_layout_tree(
        tokens,
        palette,
        state,
        &active_layout.root,
        &focused_id,
        pane_count,
        sidebar_files,
        sidebar_notes,
        browser_address_input,
        active_host_label,
        on_action.clone(),
        dispatch.clone(),
        cx,
    );

    let popover_open = state.toolbar_popover.is_some();
    let magnified = state.magnified_pane_for_active_tab().cloned();
    let on_esc_root = dispatch.clone();
    let selected_action = state.popover_selected_index.and_then(|index| {
        let direction = match state.toolbar_popover? {
            SidePanelToolbarPopover::Overflow => {
                let tool = state.overflow_tools().get(index)?.clone();
                return Some(if state.focused_domain_tool().as_ref() == Some(&tool) {
                    SidePanelAction::CloseToolbarPopover
                } else {
                    SidePanelAction::OpenDomainTool(tool)
                });
            }
            SidePanelToolbarPopover::DockSelect => {
                return Some(SidePanelAction::SetDock(*SidePanelDock::ALL.get(index)?));
            }
            SidePanelToolbarPopover::SplitHorizontal => SplitDirection::Horizontal,
            SidePanelToolbarPopover::SplitVertical => SplitDirection::Vertical,
            _ => return None,
        };
        Some(SidePanelAction::SplitPaneWithDomainTool {
            direction,
            tool: state.available_split_tools().get(index)?.clone(),
            menu_pane_id: Some(focused_id.clone()),
        })
    });

    let shell_size = state.clamped_shell_size();
    let magnified_overlay = magnified.map(|mag| {
        render_magnified_side_panel_overlay(
            tokens,
            palette,
            state,
            &mag,
            sidebar_files,
            sidebar_notes,
            browser_address_input,
            active_host_label,
            dispatch.clone(),
            cx,
        )
    });

    let mut root = div()
        .id("terminal-side-panel-root")
        .debug_selector(|| "terminal-side-panel-root".into())
        .relative()
        .flex_shrink_0()
        .bg(palette.term_bg)
        .text_color(palette.term_fg)
        .border_color(palette.separator)
        .flex()
        .flex_col()
        .overflow_hidden()
        .on_key_down(move |ev, window, cx| {
            if !popover_open {
                return;
            }
            match ev.keystroke.key.as_str() {
                "escape" => {
                    cx.stop_propagation();
                    on_esc_root(SidePanelAction::CloseToolbarPopover, window, cx);
                }
                "enter" | "space" if selected_action.is_some() => {
                    if let Some(action) = selected_action.clone() {
                        cx.stop_propagation();
                        on_esc_root(action, window, cx);
                    }
                }
                "down" => {
                    cx.stop_propagation();
                    on_esc_root(SidePanelAction::StepToolbarPopover(1), window, cx);
                }
                "up" => {
                    cx.stop_propagation();
                    on_esc_root(SidePanelAction::StepToolbarPopover(-1), window, cx);
                }
                _ => {}
            }
        });

    root = match state.dock {
        SidePanelDock::Right => root.w(px(shell_size)).h_full().border_l_1(),
        SidePanelDock::Left => root.w(px(shell_size)).h_full().border_r_1(),
        SidePanelDock::Bottom => root.w_full().h(px(shell_size)).border_t_1(),
    };

    let root = root.child(render_shared_toolbar(
        tokens,
        palette,
        state,
        &focused_id,
        on_action,
        dispatch,
        cx,
    ))
    .child(
        div()
            .id("terminal-side-panel-panes")
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .w_full()
            .overflow_hidden()
            .flex()
            .child(layout_tree),
    )
    .when_some(magnified_overlay, |el, overlay| el.child(overlay));
    WindowedToolSlot::new(move |w, cx| {
        let scope = w.use_keyed_state("side-panel-keyboard", cx, |_, cx| cx.focus_handle());
        root.track_focus(scope.read(cx)).into_any_element()
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_magnified_side_panel_overlay<V: 'static>(
    tokens: &NetcattyTokens,
    palette: SidePanelChromePalette,
    state: &SidePanelState,
    mag: &MagnifiedSidePanelPane,
    sidebar_files: &impl Fn(&NetcattyTokens, f32, &mut Context<V>) -> AnyElement,
    sidebar_notes: &impl Fn(&NetcattyTokens, Option<String>, &mut Context<V>) -> AnyElement,
    browser_address_input: &Entity<InputState>,
    active_host_label: &str,
    dispatch: SidePanelDispatcher,
    cx: &mut Context<V>,
) -> AnyElement {
    let label = localized_tool_label(state, &mag.tool, cx);
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let surface = size(px(state.available_surface_width), px(state.available_surface_height));
    let card_width = (state.available_surface_width - 24.).max(0.);
    let animate = state.show_magnification_hint;
    let hint = state.show_magnification_hint.then(|| MagnificationHint {
        pane: mag.pane_id.clone(),
        label: label.clone(),
        tokens: *tokens,
    });
    let content = render_domain_tool_content(
        tokens,
        palette.portal,
        state,
        &mag.tool,
        card_width,
        sidebar_files,
        sidebar_notes,
        browser_address_input,
        active_host_label,
        dispatch.clone(),
        cx,
    );
    let restore_click = dispatch.clone();
    let restore_esc = dispatch;
    let card = div()
        .id("sp-magnified-card")
        .debug_selector(|| "sp-magnified-card".into())
        .relative()
        .w_full()
        .h_full()
        .rounded(px(6.0))
        .bg(palette.term_bg)
        .text_color(palette.term_fg)
        .shadow_2xl()
        .overflow_hidden()
        .flex()
        .flex_col()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        // 32px header (`h-8`) with label + Minimize2 restore button
        .child(
            div()
                .w_full()
                .h(px(SIDE_PANEL_INNER_HEADER_HEIGHT))
                .px(px(8.0))
                .flex_shrink_0()
                .border_b_1()
                .border_color(palette.separator)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .child(label),
                )
                .child(
                    div()
                        .id("sp-magnified-restore")
                        .role(Role::Button)
                        .aria_label(messages.text("terminal.paneMagnification.restore"))
                        .debug_selector(|| "sp-magnified-restore".into())
                        .w(px(24.0))
                        .h(px(24.0))
                        .flex_shrink_0()
                        .rounded(px(4.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgba(0xffffff1a)))
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            restore_click(
                                SidePanelAction::RestoreMagnifiedPane,
                                window,
                                cx,
                            );
                        })
                        .child(Icon::new(IconName::Minimize2).size(px(14.0))),
                ),
        )
        // Magnified tool content
        .child(
            div()
                .debug_selector(|| "sp-magnified-content".into())
                .flex_1()
                .min_h_0()
                .min_w_0()
                .w_full()
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(content),
        )
        // The inner stroke is painted over the tool, without shrinking its layout.
        .child(div().absolute().inset_0().rounded(px(6.)).border_1().border_color(palette.portal.primary));
    let card = if animate {
        card.with_animation(
            SharedString::from(format!("sp-zoom-entry-{}", mag.pane_id)),
            Animation::new(std::time::Duration::from_millis(150)),
            |card, progress| {
                let scale = relative(0.95 + 0.05 * progress);
                card.w(scale).h(scale).opacity(progress)
            },
        ).into_any_element()
    } else {
        card.into_any_element()
    };
    let backdrop = div()
        .id("sp-magnified-overlay")
        .debug_selector(|| "sp-magnified-overlay".into())
        .occlude()
        .w(surface.width)
        .h(surface.height)
        .p(px(12.))
        .flex()
        .items_center()
        .justify_center()
        .bg(palette.portal.background.alpha(0.55))
        .on_key_down(move |ev, window, cx| {
            if ev.keystroke.key == "escape" {
                cx.stop_propagation();
                restore_esc(SidePanelAction::RestoreMagnifiedPane, window, cx);
            }
        })
        .child(card)
        .when_some(hint, |el, hint| el.child(hint));
    WindowedToolSlot::new(move |window, cx| {
        // Electron portals to terminal-workspace, below the tabs and to
        // the right of the host tree, regardless of the tool dock position.
        let viewport = window.viewport_size();
        let origin = point(viewport.width - surface.width, viewport.height - surface.height);
        let focus = window.use_keyed_state("sp-overlay-focus", cx, |_, cx| cx.focus_handle());
        deferred(anchored().position(origin).child(backdrop.track_focus(focus.read(cx))))
            .with_priority(70)
            .into_any_element()
    }).into_any_element()
}


#[derive(IntoElement)]
struct MagnificationHint {
    pane: String,
    label: String,
    tokens: NetcattyTokens,
}

impl RenderOnce for MagnificationHint {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Tie the timer to the mounted pane so unrelated tool updates cannot
        // extend the hint, and an old timer cannot hide a newly magnified pane.
        let key = SharedString::from(format!("sp-zoom-hint-{}", self.pane));
        let visible = window.use_keyed_state(key, cx, |window, cx| {
            let owner = window.window_handle();
            let timer = cx.background_executor().timer(std::time::Duration::from_millis(1800));
            cx.spawn(async move |weak, cx| {
                timer.await;
                let _ = owner.update(cx, |_, window, cx| {
                    if weak.update(cx, |visible, _| *visible = false).is_ok() {
                        window.refresh();
                    }
                });
            }).detach();
            true
        });
        if !*visible.read(cx) {
            return div().absolute();
        }
        let m = netcatty_ui::i18n::Messages::current(cx);
        let mut label = format!("{}: {}", m.text("terminal.paneMagnification.hint"), self.label);
        if let Some(shortcut) = cx.try_global::<netcatty_terminal::workspace::PaneZoomShortcut>()
            .filter(|s| !s.0.is_empty() && s.0 != "Disabled")
        {
            label.push_str(" · ");
            label.push_str(&shortcut.0);
        }
        div().debug_selector(|| "sp-magnification-hint".into())
            .absolute().bottom(px(16.)).right(px(16.)).rounded(px(4.)).border_1()
            .border_color(self.tokens.border.alpha(0.7)).bg(self.tokens.background.alpha(0.9)).shadow_sm()
            .px(px(8.)).py(px(4.)).text_size(px(10.)).line_height(px(15.))
            .text_color(self.tokens.muted_foreground).child(label)
    }
}
