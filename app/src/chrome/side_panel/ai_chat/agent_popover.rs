use super::*;

/// ChatInput.tsx keeps the original pointer click on its full-window dismissal layer.
pub(super) fn composer_menu_backdrop(runtime: Arc<Mutex<LiveAiPanelRuntime>>, window: &Window) -> AnyElement {
    let viewport = window.viewport_size();
    let layer = div()
        .id("ai-composer-menu-backdrop")
        .occlude()
        .w(viewport.width)
        .h(viewport.height)
        .on_click(move |_, _, cx| {
            runtime.lock().close_popovers();
            cx.stop_propagation();
            cx.refresh_windows();
        });
    deferred(anchored().position(point(px(0.), px(0.))).child(layer))
        .with_priority(netcatty_ui::overlay::Z_POPOVER - 1)
        .into_any_element()
}

/// Place the menu on the measured trigger and clamp its complete bounds to the window.
pub(super) fn anchored_menu(
    menu: impl IntoElement,
    below: bool,
    runtime: Arc<Mutex<LiveAiPanelRuntime>>,
) -> AnyElement {
    anchored_menu_with_limit(menu, below, runtime, None)
}
pub(super) fn anchored_menu_with_limit(
    menu: impl IntoElement,
    below: bool,
    runtime: Arc<Mutex<LiveAiPanelRuntime>>,
    max_left: Option<Pixels>,
) -> AnyElement {
    let (bounds, is_export) = {
        let panel = runtime.lock();
        (
            panel.menu_trigger_bounds,
            matches!(
                panel.active_popover,
                Some(ActivePopover::Export | ActivePopover::HistoryFiles | ActivePopover::Manager)
            ),
        )
    };
    let placement = if below {
        let (corner, target) = if is_export {
            (Anchor::TopRight, Anchor::BottomRight)
        } else {
            (Anchor::TopLeft, Anchor::BottomLeft)
        };
        anchored()
            .anchor(corner)
            .attach(bounds, target)
            .offset(point(px(0.), px(6.)))
    } else {
        let left = max_left.map_or(bounds.left(), |limit| bounds.left().min(limit).max(px(8.)));
        anchored()
            .anchor(Anchor::BottomLeft)
            .position(point(left, bounds.top() - px(6.)))
    };
    anchored_menu_surface(menu, placement, runtime, below, bounds)
}

pub(super) fn anchored_menu_surface(
    menu: impl IntoElement,
    placement: Anchored,
    runtime: Arc<Mutex<LiveAiPanelRuntime>>,
    header: bool,
    bounds: Bounds<Pixels>,
) -> AnyElement {
    deferred(
        placement.snap_to_window_with_margin(px(8.0)).child(
            div()
                .debug_selector(|| "ai-menu".into())
                .occlude()
                .when(header, |layer| {
                    layer.on_mouse_down_out(move |event, _, cx| {
                        // The trigger owns its click. Closing on mouse-down here would
                        // cause mouse-up to toggle the same menu open a second time.
                        if !bounds.contains(&event.position) {
                            runtime.lock().close_popovers();
                            cx.refresh_windows();
                        }
                    })
                })
                .child(menu),
        ),
    )
    .with_priority(netcatty_ui::overlay::Z_POPOVER)
    .into_any_element()
}

pub(super) fn render_agent_popover(
    open: bool,
    current_agent: AiAgentKind,
    labels: netcatty_ui::i18n::Messages,
    ui: &UiTokens,
    rt_arc: Arc<Mutex<LiveAiPanelRuntime>>,
    dispatch: SidePanelDispatcher,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    if !open {
        return None;
    }
    let t = *ui;
    let close_rt = rt_arc.clone();
    let bounds = rt_arc.lock().menu_trigger_bounds;
    let above = bounds.top() - px(14.);
    let below = window.viewport_size().height - bounds.bottom() - px(14.);
    let available = below.max(above);

    let current_id = rt_arc.lock().visible_agent_id(current_agent).to_owned();
    let external: Vec<_> = rt_arc
        .lock()
        .external_agent_info
        .iter()
        .filter(|agent| {
            agent["enabled"] == true
                && ["sdkBackend", "acpCommand"]
                    .iter()
                    .any(|key| agent[key].as_str().is_some_and(|v| !v.is_empty()))
        })
        .filter_map(|a| {
            Some((
                a["id"].as_str()?.to_owned(),
                a["name"].as_str()?.to_owned(),
                a["command"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
            ))
        })
        .collect();
    let make_agent_row = |id: String, name: String, subtitle: Option<String>, removable: bool| {
        let active = current_id == id;
        let d = dispatch.clone();
        let rt = rt_arc.clone();
        let icon = rt.lock().agent_icon(&id);
        let selector = format!("sp-ai-agent-opt-{id}");
        let disable_btn = removable.then(|| {
            let disable_selector = format!("ai-agent-disable-{id}");
            let disable_rt = rt_arc.clone();
            let disable_dispatch = dispatch.clone();
            let disable_id = id.clone();
            let is_current = active;
            div()
                .id(SharedString::from(format!("ai-agent-disable-{id}")))
                .debug_selector(move || disable_selector.clone())
                .role(Role::Button)
                .aria_label("Disable agent")
                .size(px(20.0))
                .flex_shrink_0()
                .rounded(px(4.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_color(t.muted_foreground.alpha(0.7))
                .hover(move |s| s.bg(t.muted))
                .child(Icon::new(IconName::X).size(px(11.0)))
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    let dir = disable_rt.lock().settings_dir.clone();
                    let Some(dir) = dir else {
                        return;
                    };
                    if let Err(error) = agent_discovery::set_enabled(&dir, &disable_id, false) {
                        disable_rt.lock().panel_command_note = Some(error);
                        cx.refresh_windows();
                        return;
                    }
                    disable_rt.lock().settings_mtime = None;
                    if is_current {
                        disable_rt.lock().fallback_to_catty(current_agent);
                        disable_dispatch(SidePanelAction::AiSelectAgent(AiAgentKind::Catty), w, cx);
                    }
                    cx.refresh_windows();
                })
        });
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .focusable().tab_index(0).role(Role::Button).aria_label(name.clone())
            .h(px(36.0)).flex_shrink_0()
            .w_full()
            .px(px(12.0))
            .cursor_pointer()
            .when(active, |this| this.bg(t.muted))
            .hover(move |s| s.bg(t.muted))
            .on_click(move |_, w, cx| {
                if !active {
                    let agent = match id.as_str() {
                        "catty" => AiAgentKind::Catty,
                        "claude" => AiAgentKind::Claude,
                        _ => AiAgentKind::Codex,
                    };
                    {
                        let mut panel = rt.lock();
                        panel.show_blank_chat(current_agent);
                        panel.selected_agent_id = Some(id.clone());
                    }
                    d(SidePanelAction::AiSelectAgent(agent), w, cx);
                } else {
                    rt.lock().close_popovers();
                }
                cx.refresh_windows();
            })
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .child(netcatty_ui::agent_icon::plain(
                icon,
                14.,
                t.foreground.alpha(0.86 * 0.78),
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.0))
                            .text_color(t.foreground.alpha(0.86))
                            .child(name),
                    )
                    .when_some(subtitle, |this, sub| {
                        this.child(
                            div()
                                .truncate()
                                .text_size(px(10.0))
                                .text_color(t.muted_foreground.alpha(0.40))
                                .child(sub),
                        )
                    }),
            )
            .when_some(disable_btn, |row, button| row.child(button))
            .into_any_element()
    };

    let external_section = (!external.is_empty()).then(|| {
        div()
            .flex()
            .flex_col().flex_shrink_0()
            .child(div().my(px(4.)).h(px(1.)).bg(t.border.alpha(0.50)))
            .child(
                div()
                    .px(px(12.))
                    .py(px(6.))
                    .text_size(px(10.)).line_height(px(15.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.muted_foreground.alpha(0.52))
                    .child(labels.text("ai.chat.agents")),
            )
            .children(
                external
                    .into_iter()
                    .map(|(id, name, cmd)| make_agent_row(id, name, cmd, true)),
            )
    });
    let manage_rt = rt_arc.clone();

    Some(anchored_menu(
        div()
            .id("sp-ai-agent-popover").debug_selector(|| "ai-agent-menu".into())
            .w(px(256.)).border_1().border_color(t.border.alpha(0.5))
            .rounded(px(RADIUS_MD)).bg(t.popover).text_color(t.foreground).shadow_lg()
            .overflow_hidden()
            .child(div().id("ai-agent-menu-scroll").debug_selector(|| "ai-agent-menu-scroll".into())
            .w_full().flex().flex_col().overflow_y_scroll()
            .when(available > px(2.), |list| list.max_h(available - px(2.)))
            .child(make_agent_row("catty".into(), "Catty Agent".into(), None, false))
            .children(external_section)
            .children(agent_discovery::section(&rt_arc,current_agent,labels,t,dispatch.clone(),cx))
            .child(div().my(px(4.)).h(px(1.)).flex_shrink_0().w_full().bg(t.border.alpha(0.50)))
            .child(
                div()
                    .id("sp-ai-agent-manage")
                    .debug_selector(|| "sp-ai-agent-manage".into())
                    .focusable().tab_index(0).role(Role::Button).aria_label(labels.text("ai.agentSettings"))
                    .h(px(36.0)).flex_shrink_0()
                    .w_full()
                    .px(px(12.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(t.muted))
                    .on_click(move |_, w, cx| {
                        manage_rt.lock().close_popovers();
                        dispatch(SidePanelAction::AiOpenSettings, w, cx);
                    })
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .text_size(px(12.0))
                    .text_color(t.foreground.alpha(0.82))
                    .child(
                        Icon::new(IconName::Settings)
                            .size(px(14.0))
                            .text_color(t.foreground.alpha(0.72)),
                    )
                    .child(labels.text("ai.agentSettings")),
            )),
        true,
        close_rt,
    ))
}

// ---------------------------------------------------------------------------
// Composer Footer Popovers (Model / Thinking / Permission / Attach / @ / /)
// ---------------------------------------------------------------------------

