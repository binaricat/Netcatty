use super::*;
use super::super::state::SystemWorkspaceHost;
use crate::chrome::distro_avatar::{
    render_host_distro_badge_with_override, AvatarSize, HostAvatarOverride,
};

pub(super) const CYAN_500: u32 = 0x06B6D4;
pub(super) const ORANGE_500: u32 = 0xF97316;


pub(super) fn filter_key(state: &SystemManagerPanelState) -> &'static str {
    if state.active_tab == SystemManagerTab::Ports {
        "sp.system.ports.filter"
    } else if state.active_tab == SystemManagerTab::Services {
        "sp.system.services.filter"
    } else if state.active_tab != SystemManagerTab::Docker {
        "sp.system.filter"
    } else if state.docker_runtime == DockerRuntimeKind::Kubernetes {
        "sp.system.container.pods"
    } else if state.docker_sub_tab == DockerSubTab::Images {
        "sp.system.container.images"
    } else {
        "sp.system.container.containers"
    }
}

pub(crate) fn container_matches(
    c: &super::super::state::DockerContainerRow,
    filter: DockerFilter,
    query: &str,
) -> bool {
    let flags = domain::get_container_flags(&c.state, &c.status);
    let matches_status = match filter {
        DockerFilter::All => true,
        DockerFilter::Running => flags.is_running,
        DockerFilter::Stopped => !flags.is_running && !flags.is_paused,
        DockerFilter::Paused => flags.is_paused,
    };
    matches_status && (query.is_empty()
        || c.name.to_ascii_lowercase().contains(query)
        || c.image.to_ascii_lowercase().contains(query)
        || c.id.chars().take(12).collect::<String>().to_ascii_lowercase().contains(query))
}

pub(crate) fn system_filter_query(state: &SystemManagerPanelState, owner: WindowId, cx: &App) -> String {
    let query = UiInputRegistry::value(owner, filter_key(state), cx);
    match state.active_tab {
        SystemManagerTab::Ports | SystemManagerTab::Services => query.trim().to_lowercase(),
        _ => query.trim().to_ascii_lowercase(),
    }
}

pub(super) fn full_refresh_reason(mut error: &str) -> &str {
    const IO: &str = "channel/io error: ";
    while let Some(inner) = error.strip_prefix(IO).filter(|s| s.starts_with(IO)) {
        error = inner;
    }
    error
}

#[::core::prelude::v1::test]
pub(super) fn full_refresh_reason_only_collapses_repeated_leading_io_labels() {
    let cause = "channel/io error: probe failed: channel/io error: timeout";
    assert_eq!(full_refresh_reason(&format!("channel/io error: channel/io error: {cause}")), cause);
    assert_eq!(full_refresh_reason(cause), cause);
    assert_eq!(full_refresh_reason("task cancelled"), "task cancelled");
}

impl SystemWorkspaceHost {
    pub(crate) fn tooltip(&self) -> String {
        let authority = netcatty_domain::host_tree::format_host_port(&self.hostname, Some(self.port));
        format!("{} · {}@{authority}", self.label, self.username)
    }
}

fn workspace_host(
    host: &SystemWorkspaceHost,
    tokens: &NetcattyTokens,
) -> impl IntoElement {
    let endpoint = format!("{}@{}:{}", host.username, host.hostname, host.port);
    div()
        .id("terminal-system-host-header")
        .debug_selector(|| "terminal-system-host-header".into())
        .w_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(12.))
        .py(px(6.))
        .border_b_1()
        .border_color(tokens.border.alpha(0.5))
        .bg(tokens.muted.alpha(0.2))
        .text_size(px(11.))
        .line_height(px(20.))
        .child(render_host_distro_badge_with_override(
            host.distro.as_deref(),
            Some(&host.protocol),
            Some(HostAvatarOverride {
                custom_icon: host.custom_icon,
                custom_color_hex: host.custom_color_hex,
            }),
            AvatarSize::Sm,
        ))
        .child(
            div()
                .id("terminal-system-host-details")
                .flex()
                .overflow_hidden()
                .flex_1()
                .min_w_0()
                .gap(px(4.))
                .items_center()
                .text_color(tokens.muted_foreground)
                .child(
                    div()
                        .flex_shrink_0()
                        .max_w_full()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.foreground)
                        .child(host.label.clone()),
                )
                .child("·")
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(MONO_FONT_FAMILY)
                        .child(endpoint),
                )
                .tooltip({
                    let tooltip = host.tooltip();
                    move |w, cx| Tooltip::new(tooltip.clone()).build(w, cx)
                }),
        )
}

/// Render the System Manager side-panel tool with responsive 7-tab strip and active sub-tab body.
pub fn render_system_manager_panel(
    tokens: &NetcattyTokens,
    state: &SystemManagerPanelState,
    panel_width: f32,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let input_owner = window.window_handle().window_id();
    let messages = crate::chrome::i18n::Messages::current(cx);
    let placeholder = filter_placeholder(
        state.active_tab,
        state.docker_runtime,
        state.docker_sub_tab,
        messages,
    );
    let filter_input = UiInputRegistry::ensure(
        filter_key(state),
        if state.active_tab == SystemManagerTab::Docker { "" } else { &state.filter_query },
        placeholder,
        window,
        cx,
    );
    if filter_input.read(cx).presentation().placeholder().as_ref() != placeholder {
        filter_input.update(cx, |input, cx| {
            input.set_placeholder(placeholder, window, cx)
        });
    }
    let live_filter = system_filter_query(state, input_owner, cx);
    let attempt_telemetry = cx
        .try_global::<telemetry::SystemManagerTelemetryGlobal>()
        .and_then(|g| g.attempt(state.source_attempt))
        .cloned();

    let on_overview = state.active_tab == SystemManagerTab::Overview;
    if on_overview && matches!(state.session_state, SystemSessionState::Connecting | SystemSessionState::NoSession) {
        let key = if state.overview_has_session {
            "systemManager.notConnected"
        } else {
            "systemManager.noSession"
        };
        return div()
            .flex_1()
            .flex()
            .flex_col()
            .when_some(state.workspace_host.as_ref(), |el, host| {
                el.child(workspace_host(host, tokens))
            })
            .child(system_unavailable_state(tokens, IconName::Activity, messages.text(key)))
            .into_any_element();
    }
    let tab_bar = (state.session_state == SystemSessionState::Connected).then(||
        render_system_tab_bar(tokens, state, panel_width, dispatch.clone(), window, cx)
    );

    let body = match state.session_state {
        SystemSessionState::NoSession => system_empty_state(
            tokens,
            IconName::Unplug,
            messages.text("systemManager.noSession"),
            "Connect to an SSH, Mosh, ET, or local shell session to inspect system state.",
            None,
        ),
        SystemSessionState::Connecting => system_empty_state(
            tokens,
            IconName::RefreshCw,
            messages.text("systemManager.connecting"),
            "Waiting for the active session to finish connecting.",
            None,
        ),
        SystemSessionState::Unsupported => system_empty_state(
            tokens,
            IconName::TriangleAlert,
            messages.text("systemManager.unsupported"),
            "System Manager requires an SSH, Mosh, ET, or local shell session.",
            None,
        ),
        SystemSessionState::Unavailable => system_error_state(
            tokens,
            "Session not found or not connected".into(),
            dispatch.clone(),
            messages.text("history.action.retry"),
        ),
        SystemSessionState::Connected => {
            if state.active_tab == SystemManagerTab::Gpu {
                render_gpu_tab(
                    tokens,
                    state,
                    attempt_telemetry.as_ref(),
                    dispatch.clone(),
                    messages,
                )
            } else if state.loading
                && !state.loaded
                && state.active_tab != SystemManagerTab::Tmux
                && !state.active_tab.is_system_list()
                && state.active_tab != SystemManagerTab::Overview
            {
                system_empty_state(
                    tokens,
                    IconName::RefreshCw,
                    "Loading system metrics...",
                    "Collecting live telemetry from the connected host.",
                    None,
                )
            } else if let Some(err) = state.error.as_deref().filter(|_| {
                !state.loaded
                    && state.active_tab != SystemManagerTab::Overview
            }) {
                let on_retry = dispatch.clone();
                system_empty_state(
                    tokens,
                    IconName::TriangleAlert,
                    "Failed to load system data",
                    err.to_string(),
                    Some(("Retry", on_retry)),
                )
            } else {
                match state.active_tab {
                    SystemManagerTab::Overview if polling::resolve_poll_target(
                        true, false, state.source_attempt, state
                    ).is_none() && attempt_telemetry.as_ref().is_none_or(|t| t.overview.is_none()) => system_unavailable_state(
                        tokens, IconName::Activity, messages.text("systemManager.overview.empty"),
                    ),
                    SystemManagerTab::Overview => overview::render(
                        tokens,
                        attempt_telemetry.as_ref(),
                        state.local_session,
                        dispatch.clone(),
                        messages,
                        window,
                        cx,
                    ),
                    SystemManagerTab::Processes => render_processes_tab(
                        tokens,
                        state,
                        &filter_input,
                        &live_filter,
                        dispatch.clone(),
                        messages,
                        window,
                        cx,
                    ),
                    SystemManagerTab::Ports => render_ports_tab(
                        tokens,
                        state,
                        &filter_input,
                        &live_filter,
                        dispatch.clone(),
                        messages,
                        window,
                        cx,
                    ),
                    SystemManagerTab::Services => render_services_tab(
                        tokens,
                        state,
                        &filter_input,
                        &live_filter,
                        dispatch.clone(),
                        messages,
                        window,
                        cx,
                    ),
                    SystemManagerTab::Tmux => render_tmux_tab(
                        tokens,
                        state,
                        &filter_input,
                        &live_filter,
                        dispatch.clone(),
                        messages,
                        window,
                        cx,
                    ),
                    SystemManagerTab::Docker => render_docker_tab(
                        tokens,
                        state,
                        &filter_input,
                        &live_filter,
                        dispatch.clone(),
                        messages,
                        window,
                        cx,
                    ),
                    SystemManagerTab::Gpu => unreachable!(),
                }
            }
        }
    };

    let tab_overflow_open = state.tab_overflow_open;
    let on_outside_dismiss = dispatch.clone();
    let tmux_prompt = tmux_prompts::dialog(state, tokens, dispatch.clone(), window, cx);
    let confirm_modal = confirm_dialog::render_confirm_dialog(state, tokens, dispatch.clone(), window, cx);
    let tag_modal = images::tag_dialog(state, tokens, dispatch.clone(), window, cx);
    let port_modal = port_dialog::dialog(state, tokens, dispatch.clone(), window, cx);
    let renice_modal =
        confirm_dialog::render_renice_dialog(state, tokens, dispatch.clone(), window, cx);
    let kube_picker_modal =
        confirm_dialog::render_kube_container_picker(state, tokens, dispatch.clone(), window, cx);
    let on_retry_full = dispatch.clone();
    let on_key_dismiss = dispatch;
    let measured = state.panel_bounds.clone();

    div()
        .id("sp-system-root")
        .relative()
        .child(canvas(move|bounds,_,_|measured.set(Some(bounds)),|_,_,_,_|{}).absolute().inset_0())
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .when(tab_overflow_open, |el| {
            el.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                on_outside_dismiss(SidePanelAction::SystemCloseTabOverflow, window, cx);
            })
            .on_key_down(move |ev, window, cx| {
                if ev.keystroke.key == "escape" {
                    cx.stop_propagation();
                    on_key_dismiss(SidePanelAction::SystemCloseTabOverflow, window, cx);
                }
            })
        })
        .when_some(state.workspace_host.as_ref(), |el, host| {
            el.child(workspace_host(host, tokens))
        })
        .children(tab_bar)
        .when_some(state.error.as_deref().filter(|_| state.loaded), |el, err| {
            let rose: Hsla = rgb(ROSE_500).into();
            let reason = full_refresh_reason(err).to_owned();
            let busy = state.loading || state.list_refreshing;
            el.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .w_full()
                    .px(px(10.0))
                    .py(px(4.0))
                    .flex_shrink_0()
                    .bg(rose.alpha(0.10))
                    .border_b_1()
                    .border_color(rose.alpha(0.35))
                    .text_size(px(11.0))
                    .text_color(rose)
                    .child(
                        div().flex_1().min_w_0()
                            .child(div().child(messages.text("systemManager.errors.fullRefresh")))
                            .child(div().id("sp-system-refresh-reason").truncate()
                                .text_color(tokens.foreground)
                                .child(reason.clone())
                                .tooltip(move |w, cx| Tooltip::new(reason.clone()).build(w, cx))),
                    )
                    .when_some(state.refresh_request, |el, request| {
                        el.child(
                            div().id("sp-system-retry-full").flex_shrink_0()
                                .debug_selector(|| "sp-system-retry-full".into())
                                .px(px(6.0)).py(px(4.0)).rounded(px(4.0))
                                .text_color(tokens.primary)
                                .when(busy, |el| el.opacity(0.5))
                                .when(!busy, |el| {
                                    el.cursor_pointer().hover(move |s| s.bg(rose.alpha(0.10)))
                                        .on_click(move |_, w, cx| {
                                            on_retry_full(SidePanelAction::SystemRetryFullRefresh(request), w, cx);
                                        })
                                })
                                .child(messages.text("systemManager.retryFullRefresh")),
                        )
                    }),
            )
        })
        .when_some(state.action_error.as_deref().filter(|_| {
            !state.active_tab.is_system_list()
        }), |el, err| {
            let rose: Hsla = rgb(ROSE_500).into();
            el.child(
                div()
                    .debug_selector(|| "sp-sys-action-error".into())
                    .w_full()
                    .px(px(10.0))
                    .py(px(4.0))
                    .flex_shrink_0()
                    .bg(rose.alpha(0.10))
                    .border_b_1()
                    .border_color(rose.alpha(0.35))
                    .text_size(px(10.5))
                    .text_color(rose)
                    .truncate()
                    .child(err.to_string()),
            )
        })
        .child(body)
        .children(tmux_prompt)
        .children(confirm_modal)
        .children(tag_modal)
        .children(port_modal)
        .children(renice_modal)
        .children(kube_picker_modal)
        .into_any_element()
}

fn filter_placeholder(
    tab: SystemManagerTab,
    runtime: DockerRuntimeKind,
    sub_tab: DockerSubTab,
    messages: crate::chrome::i18n::Messages,
) -> &'static str {
    match tab {
        SystemManagerTab::Overview => "Filter metrics...",
        SystemManagerTab::Processes => messages.text("systemManager.processes.search"),
        SystemManagerTab::Ports => messages.text("systemManager.ports.search"),
        SystemManagerTab::Services => messages.text("systemManager.services.search"),
        SystemManagerTab::Tmux => messages.text("systemManager.tmux.search"),
        SystemManagerTab::Docker => match runtime {
            DockerRuntimeKind::Kubernetes => messages.text("systemManager.k8s.search"),
            DockerRuntimeKind::Docker | DockerRuntimeKind::Podman | DockerRuntimeKind::Nerdctl => {
                match sub_tab {
                    DockerSubTab::Containers => messages.text("systemManager.docker.search"),
                    DockerSubTab::Images => messages.text("systemManager.docker.searchImages"),
                }
            }
        },
        SystemManagerTab::Gpu => "Filter GPUs...",
    }
}

pub(crate) fn visible_system_tabs(state: &SystemManagerPanelState) -> Vec<SystemManagerTab> {
    let has_host_hint = state.host_device_type.is_some()
        || state.host_distro.is_some()
        || state.host_os.is_some();
    let hint = has_host_hint.then(|| domain::SystemHostHint {
        device_type: state.host_device_type.clone(),
        distro: state.host_distro.clone(),
        os: state.host_os.clone(),
    });
    domain::build_system_manager_tabs(hint.as_ref(), state.capabilities.as_ref())
}

// ---------------------------------------------------------------------------
// Official h-8 Sub-Tab Bar (`SystemManagerSidePanel.tsx:144-240`)
// ---------------------------------------------------------------------------

pub(super) fn render_system_tab_bar(
    tokens: &NetcattyTokens,
    state: &SystemManagerPanelState,
    panel_width: f32,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let ui = to_ui_tokens(tokens);
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.host_tree_row_hover;

    let messages = crate::chrome::i18n::Messages::current(cx);
    let layout = tab_layout::Layout::available(state);
    let (visible_tabs, overflow_tabs) = layout.partition();
    let menu = tab_layout::customize_menu(tokens, state, layout, dispatch.clone(), window, cx);
    let on_customize = dispatch.clone();
    let required = visible_tabs.iter().map(|&tab| {
        let label = tab_layout::label(tab, messages);
        let mut style = window.text_style();
        if tab == state.active_tab { style.font_weight = FontWeight::MEDIUM; }
        34. + window.text_system()
            .shape_line(label.into(), px(11.), &[style.to_run(label.len())], None)
            .width.as_f32()
    }).sum::<f32>() + 16. + if overflow_tabs.is_empty() { 0. } else { 24. };
    let show_label = required <= panel_width;
    // Keep the selected tab visible without undoing wheel scrolling on subsequent frames.
    let scroll = window.use_keyed_state("sp-sys-tab-scroll", cx, |_, _| {
        (ScrollHandle::new(), None)
    }).update(cx, |(handle, last), _| {
        let key = (state.active_tab, visible_tabs.clone(), panel_width, show_label);
        if last.as_ref() != Some(&key) {
            if let Some(i) = visible_tabs.iter().position(|t| *t == state.active_tab) {
                handle.scroll_to_item(i);
            }
            *last = Some(key);
        }
        handle.clone()
    });

    let tab_buttons: Vec<AnyElement> = visible_tabs
        .into_iter()
        .map(|tab| {
            let active = state.active_tab == tab;
            let label = tab_layout::label(tab, messages);
            let on_sel = dispatch.clone();
            let ui_tokens = crate::ui_bridge::to_ui_tokens(tokens);
            div()
                .id(SharedString::from(format!("sp-sys-tab-{}", tab.id())))
                .debug_selector(move || format!("sp-sys-tab-{}", tab.id()))
                .role(Role::Tab)
                .aria_selected(active)
                .aria_label(label)
                .tooltip(netcatty_ui::controls::nc_tooltip_builder(label, ui_tokens))
                .h(px(24.0))
                .when(show_label, |el| el.px(px(8.0)))
                .when(!show_label, |el| el.w(px(24.0)).justify_center())
                .rounded(px(5.0))
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .cursor_pointer()
                .text_size(px(11.0))
                .when(active, |el| el.bg(tokens.secondary).text_color(fg).font_weight(FontWeight::MEDIUM))
                .when(!active, |el| {
                    el.text_color(muted)
                        .hover(move |s| s.bg(hover_bg).text_color(fg))
                })
                .on_click(move |_, window, cx| {
                    on_sel(SidePanelAction::SystemSelectTab(tab), window, cx);
                })
                .child(Icon::new(tab.icon()).size(px(12.0)))
                .when(show_label, |el| {
                    el.child(div().whitespace_nowrap().child(label))
                })
                .into_any_element()
        })
        .collect();

    let trigger = netcatty_ui::overlay::MenuTriggerBounds::default();
    let overflow_el = (!overflow_tabs.is_empty()).then(|| {
        let on_toggle = dispatch.clone();
        let tab_overflow_is_open = state.tab_overflow_open;
        let items: Vec<AnyElement> = overflow_tabs
            .into_iter()
            .map(|tab| {
                let on_pick = dispatch.clone();
                div()
                    .id(SharedString::from(format!("sp-sys-tab-ovf-{}", tab.id())))
                    .debug_selector(move || format!("sp-sys-tab-ovf-{}", tab.id()))
                    .when(tab == state.active_tab, |el| el.bg(tokens.secondary).font_weight(FontWeight::MEDIUM))
                    .w_full()
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded(px(RADIUS_SM))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(7.0))
                    .cursor_pointer()
                    .text_size(px(11.5))
                    .text_color(fg)
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        on_pick(SidePanelAction::SystemSelectTab(tab), window, cx);
                    })
                    .child(Icon::new(tab.icon()).size(px(12.0)).text_color(muted))
                    .child(tab_layout::label(tab, messages))
                    .into_any_element()
            })
            .collect();

        div()
            .relative()
            .flex_shrink_0()
            .child(
                div()
                    .id("sp-sys-tab-overflow")
                    .debug_selector(|| "sp-sys-tab-overflow".into())
                    .aria_label(messages.text("common.more"))
                    .relative().child(trigger.marker())
                    .w(px(24.0))
                    .h(px(24.0))
                    .rounded(px(5.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_color(muted)
                    .hover(move |s| s.bg(hover_bg).text_color(fg))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        let action = if tab_overflow_is_open {
                            SidePanelAction::SystemCloseTabOverflow
                        } else {
                            SidePanelAction::SystemToggleTabOverflow
                        };
                        on_toggle(action, window, cx);
                    })
                    .child(Icon::new(IconName::Ellipsis).size(px(13.0))),
            )
            .when(state.tab_overflow_open, |el| {
                let on_close_pop = dispatch.clone();
                el.child(
                    div()
                        .absolute()
                        .right_0()
                        .top(px(28.0))
                        .child(
                            NcPopover::new("sp-sys-tab-overflow-pop", &ui).trigger(&trigger)
                                .width(160.0)
                                .p(4.0)
                                .on_close(move |window, cx| {
                                    on_close_pop(
                                        SidePanelAction::SystemCloseTabOverflow,
                                        window,
                                        cx,
                                    );
                                })
                                .children(items),
                        ),
                )
            })
            .into_any_element()
    });

    div()
        .id("sp-sys-tabs-bar")
        .debug_selector(|| "sp-sys-tabs-bar".into())
        .role(Role::TabList)
        .aria_label(messages.text("systemManager.tabs.ariaLabel"))
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            cx.stop_propagation();
            window.prevent_default();
            on_customize(SidePanelAction::SystemCustomizeTabs(Some((event.position, None))), window, cx);
        })
        .overflow_x_scroll()
        .track_scroll(&scroll)
        .w_full()
        .h(px(32.0))
        .flex_shrink_0()
        .px(px(8.0))
        .border_b_1()
        .border_color(tokens.border.alpha(0.5))
        .flex()
        .flex_row()
        .items_center()
        .children(tab_buttons)
        .child(div().flex_1())
        .when_some(overflow_el, |el, ovf| el.child(ovf))
        .children(menu)
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Shared SystemPanelUi Primitives (`SystemPanelUi.tsx` + `ResourceBar.tsx`)
// ---------------------------------------------------------------------------

