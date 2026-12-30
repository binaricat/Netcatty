use super::*;

/// `ProcessManagerTab.tsx` `compareProcesses`: text keys use ICU collation, numeric keys
/// compare as numbers (NaN compares equal), the direction is applied to that result and ties
/// always fall back to the pid ascending.
pub(super) fn compare_processes(
    a: &ProcessRow,
    b: &ProcessRow,
    sort: ProcessSortField,
    asc: bool,
) -> Ordering {
    let ord = match sort {
        ProcessSortField::Cpu => a.cpu_pct.partial_cmp(&b.cpu_pct).unwrap_or(Ordering::Equal),
        ProcessSortField::Mem => a.mem_pct.partial_cmp(&b.mem_pct).unwrap_or(Ordering::Equal),
        ProcessSortField::Pid => a.pid.cmp(&b.pid),
        ProcessSortField::Command => netcatty_domain::collation::compare(&a.name, &b.name),
        ProcessSortField::User => netcatty_domain::collation::compare(&a.user, &b.user),
    };
    let primary = if asc { ord } else { ord.reverse() };
    primary.then_with(|| a.pid.cmp(&b.pid))
}

pub(super) fn render_processes_tab(
    tokens: &NetcattyTokens,
    state: &SystemManagerPanelState,
    filter_input: &Entity<gpui_kit::component::input::InputState>,
    live_filter: &str,
    dispatch: SidePanelDispatcher,
    messages: crate::chrome::i18n::Messages,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.primary.alpha(0.5);
    let query = live_filter.to_lowercase();
    let mut filtered: Vec<_> = state
        .processes
        .iter()
        .filter(|p| match state.process_filter {
            ProcessFilter::All => true,
            ProcessFilter::Running => domain::is_process_running(&p.state),
        })
        .filter(|p| {
            query.is_empty()
                || p.name.to_lowercase().contains(&query)
                || p.user.to_lowercase().contains(&query)
                || p.pid.to_string().contains(&query)
                || p.ppid.to_string().contains(&query)
        })
        .collect();

    let token = format!(
        "{:?}|{}|{:?}|{}",
        state.process_sort, state.process_sort_asc, state.process_filter, live_filter
    );
    state
        .process_order
        .borrow_mut()
        .apply(&mut filtered, &token, |a, b| {
            compare_processes(a, b, state.process_sort, state.process_sort_asc)
        });

    let on_filter_seg = dispatch.clone();
    let filter_seg = segmented_control(
        "sp-proc-filter",
        &[
            (ProcessFilter::All, ProcessFilter::All.label()),
            (ProcessFilter::Running, ProcessFilter::Running.label()),
        ],
        state.process_filter,
        tokens,
        SegmentedSize::Filter,
        move |f, window, cx| {
            on_filter_seg(SidePanelAction::SystemSetProcessFilter(f), window, cx);
        },
    );

    let sort_chips: Vec<AnyElement> = ProcessSortField::ALL
        .iter()
        .enumerate()
        .map(|(idx, &field)| {
            let active = state.process_sort == field;
            let on_sort = dispatch.clone();
            let arrow = if active {
                if state.process_sort_asc {
                    " ↑"
                } else {
                    " ↓"
                }
            } else {
                ""
            };
            div()
                .id(("sp-proc-sort", idx))
                .flex_shrink_0()
                .px(px(6.0))
                .py(px(2.0))
                .rounded(px(4.0))
                .cursor_pointer()
                .text_size(px(10.0))
                .line_height(px(15.0))
                .when(active, |el| el.text_color(fg).bg(tokens.muted.alpha(0.6)))
                .when(!active, |el| {
                    el.text_color(muted).hover(move |s| s.text_color(fg))
                })
                .on_click(move |_, window, cx| {
                    on_sort(SidePanelAction::SystemSetProcessSort(field), window, cx);
                })
                .child(format!("{}{}", messages.text(field.message_key()), arrow))
                .into_any_element()
        })
        .collect();

    let meta_left = messages.format(
        "systemManager.processes.meta",
        &[("count", &filtered.len().to_string())],
    );

    let empty = filtered.is_empty();
    let viewport = process_viewport::ProcessViewport::new(
        state.source_attempt, &filtered, state.selected_pid, window, cx,
    );
    let rows = filtered[viewport.range.clone()]
        .iter()
        .map(|proc_row| {
            let pid = proc_row.pid;
            let is_selected = state.selected_pid == Some(pid);
            let flags = domain::get_process_flags(&proc_row.state);
            let state_tone = domain::get_process_tone(&proc_row.state);
            let status_label = messages.text(domain::get_process_status_label_key(&proc_row.state));
            let on_select = dispatch.clone();
            let user = if proc_row.user.is_empty() {
                "—"
            } else {
                &proc_row.user
            };
            let button = |id: &'static str, icon, label, action| {
                list_action(
                    (id, pid as usize),
                    icon,
                    messages.text(label),
                    tokens,
                    dispatch.clone(),
                    action,
                )
            };
            let signal = |signal| SidePanelAction::SystemSignalProcess { pid, signal };
            let actions = div()
                .id(("sp-proc-actions", pid as usize))
                .w(px(112.))
                .flex_shrink_0()
                .flex()
                .justify_end()
                .items_center()
                .gap(px(4.))
                .on_click(|_, _, cx| cx.stop_propagation())
                .when(!flags.is_zombie, |el| {
                    el.child(if flags.is_stopped {
                        button(
                            "sp-proc-pause",
                            IconName::Play,
                            "systemManager.processes.cont",
                            signal("CONT"),
                        )
                    } else {
                        button(
                            "sp-proc-pause",
                            IconName::Pause,
                            "systemManager.processes.stop",
                            signal("STOP"),
                        )
                    })
                })
                .child(button(
                    "sp-proc-term",
                    IconName::CircleX,
                    "systemManager.processes.term",
                    signal("TERM"),
                ))
                .child(button(
                    "sp-proc-kill",
                    IconName::Skull,
                    "systemManager.processes.kill",
                    signal("KILL"),
                ))
                .child(button(
                    "sp-proc-renice",
                    IconName::Gauge,
                    "systemManager.processes.renice",
                    SidePanelAction::SystemOpenRenicePrompt(pid),
                ));
            div()
                .id(("sp-proc-row", pid as usize))
                .debug_selector(move || format!("sp-proc-row-{pid}"))
                .w_full()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .child(
                    list_row(tokens, proc_row.name.clone(), format!("{user} · PID {pid}"))
                        .id(("sp-proc-row-hdr", pid as usize))
                        .h(px(process_viewport::ROW_HEIGHT))
                        .role(Role::Button)
                        .focusable()
                        .tab_index(0)
                        .cursor_pointer()
                        .when(is_selected, |el| el.bg(tokens.primary.alpha(0.3)))
                        .hover(move |s| s.bg(hover_bg))
                        .on_click(move |_, window, cx| {
                            on_select(SidePanelAction::SystemSelectProcess(pid), window, cx);
                        })
                        .child(
                            div()
                                .w(px(88.))
                                .flex_shrink_0()
                                .flex()
                                .justify_end()
                                .child(list_badge(status_label, state_tone, tokens)),
                        )
                        .child(actions),
                )
                .when(is_selected, |el| {
                    el.child(process_detail(proc_row, tokens, messages))
                })
                .into_any_element()
        });
    let list = viewport.render(rows, muted, window);

    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(panel_toolbar(
            tokens,
            filter_input,
            dispatch.clone(),
            None,
            state.list_refreshing || state.loading,
        ))
        .child(
            div()
                .w_full()
                .px(px(8.0))
                .py(px(4.0))
                .flex_shrink_0()
                .border_b_1()
                .border_color(tokens.border.alpha(0.3))
                .child(filter_seg),
        )
        .child(panel_meta_bar_with_trailing(
            tokens,
            meta_left,
            Some(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(2.0))
                    .children(sort_chips)
                    .into_any_element(),
            ),
            MetaBottomPad::Six,
        ))
        .when_some(state.action_error.clone(), |el, err| {
            el.child(system_inline_error(tokens, err))
        })
        .when_some(
            state
                .processes_error
                .clone()
                .filter(|_| !state.list_refreshing && !empty),
            |el, err| el.child(system_inline_error(tokens, err)),
        )
        .child(
            if (state.list_refreshing || state.loading) && empty {
                list_row::loading_message(tokens, messages.text("systemManager.processes.loading"))
            } else if let Some(err) = state.processes_error.as_ref().filter(|_| empty) {
                system_error_with_retry(
                    tokens,
                    err.clone().into(),
                    dispatch,
                    messages.text("history.action.retry"),
                    state.list_refreshing,
                )
            } else if empty {
                system_unavailable_state(
                    tokens,
                    IconName::LayoutList,
                    messages.text("systemManager.empty"),
                )
            } else {
                list
            },
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------
// 3. Ports Tab (`PortsManagerTab.tsx`)
// ---------------------------------------------------------------------------

pub(super) fn render_ports_tab(
    tokens: &NetcattyTokens,
    state: &SystemManagerPanelState,
    filter_input: &Entity<gpui_kit::component::input::InputState>,
    live_filter: &str,
    dispatch: SidePanelDispatcher,
    messages: crate::chrome::i18n::Messages,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    // Port and protocol are part of the identity. Keep ties in poll order
    // even while a filter temporarily hides both endpoints.
    let viewport_h = f32::from(window.viewport_size().height);
    let (filtered, scroll) = poll_list::PollList::for_panel(state, window, cx).update(cx, |list, _| {
        list.arrange(
            state.listening_ports.iter().collect(),
            String::new(),
            process_viewport::POLL_ROW_HEIGHT,
            viewport_h,
            |p| format!("{}|{}|{}|{}", p.proto, p.bind_addr, p.port, p.pid),
            |a, b| a.port.cmp(&b.port).then_with(|| a.proto.cmp(&b.proto)),
            |p| {
                let protocol = p.proto.to_ascii_lowercase();
                let matches = match state.ports_filter {
                    PortsFilter::All => true,
                    PortsFilter::Tcp => protocol.starts_with("tcp"),
                    PortsFilter::Udp => protocol.starts_with("udp"),
                };
                matches && (live_filter.is_empty()
                    || p.port.to_string().contains(live_filter)
                    || (p.pid > 0 && p.pid.to_string().contains(live_filter))
                    || protocol.contains(live_filter)
                    || p.process.to_lowercase().contains(live_filter)
                    || p.bind_addr.to_lowercase().contains(live_filter))
            },
        )
    });
    let host_hint = domain::SystemHostHint {
        device_type: state.host_device_type.clone(),
        distro: state.host_distro.clone(),
        os: state.host_os.clone(),
    };
    let allow_mutations = domain::allow_system_manager_mutations(Some(&host_hint));

    let forwarded_count = filtered.iter()
        .filter(|row| state.can_forward_ports && row.forwarded)
        .filter_map(|row| state.port_endpoints.get(&(row.proto.clone(), row.bind_addr.clone(), row.port)))
        .flat_map(|rule| &rule.rule_ids)
        .collect::<std::collections::HashSet<_>>()
        .len();
    let on_seg = dispatch.clone();
    let seg = segmented_control(
        "sp-ports-filter",
        &[
            (PortsFilter::All, PortsFilter::All.label()),
            (PortsFilter::Tcp, PortsFilter::Tcp.label()),
            (PortsFilter::Udp, PortsFilter::Udp.label()),
        ],
        state.ports_filter,
        tokens,
        SegmentedSize::Filter,
        move |f, window, cx| {
            on_seg(SidePanelAction::SystemSetPortsFilter(f), window, cx);
        },
    );

    let empty = filtered.is_empty();
    let list = (!empty).then(|| {
        let viewport = process_viewport::FixedListViewport::new(
            filtered.len(),
            process_viewport::POLL_ROW_HEIGHT,
            scroll,
            window,
        );
        let rows = viewport.range.clone().map(|idx| {
            let row = filtered[idx];
            let port = row.port;
            let pid = row.pid;
            let can_forward = state.can_forward_ports
                && port_forward_quick::is_forwardable_listening_port(&row.proto, port);
            let address = port_forward_quick::format_host_port(&row.bind_addr, port);
            let subtitle = match (row.process.is_empty(), pid) {
                (true, 0) => messages
                    .text("systemManager.ports.unknownProcess")
                    .to_string(),
                (true, _) => format!("PID {pid}"),
                (false, 0) => row.process.clone(),
                (false, _) => format!("{} · PID {pid}", row.process),
            };
            let can_terminate = allow_mutations && pid > 0;
            let forward = state
                .port_endpoints
                .get(&(row.proto.clone(), row.bind_addr.clone(), port))
                .filter(|_| can_forward && row.forwarded);
            list_row(tokens, address.clone(), subtitle)
                .id(("sp-port-row", idx))
                .h(px(process_viewport::POLL_ROW_HEIGHT))
                .child(if let Some(rule) = forward {
                    let endpoint = rule.address.clone();
                    let hint = messages.text(if rule.connecting {
                        "systemManager.ports.forwarding"
                    } else {
                        "systemManager.ports.clickToCopy"
                    });
                    let remote = port_forward_quick::resolve_forward_remote_host(&row.proto, &row.bind_addr);
                    let tip = format!("{endpoint} → {}\n{hint}", port_forward_quick::format_host_port(&remote, port));
                    let copied = messages.format("systemManager.ports.copiedEndpoint", &[("endpoint", &endpoint)]);
                    let tone = if rule.connecting {
                        domain::SystemStatusTone::Warning
                    } else {
                        domain::SystemStatusTone::Success
                    };
                    let mut label = format!("→ :{}", rule.local);
                    if rule.rule_ids.len() > 1 {
                        label.push_str(&format!(" +{}", rule.rule_ids.len() - 1));
                    }
                    list_badge(label, tone, tokens)
                        .id(("sp-port-copy", idx))
                        .role(Role::Button)
                        .tab_index(0)
                        .aria_label(messages.format("systemManager.ports.copyEndpointAria", &[("endpoint", &endpoint)]))
                        .cursor_pointer()
                        .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(tip.clone()).build(w, cx))
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(endpoint.clone()));
                            crate::chrome::overlays::toast_success(copied.clone(), None);
                        })
                        .into_any_element()
                } else {
                    list_badge(
                        row.proto.to_ascii_uppercase(),
                        domain::SystemStatusTone::Muted,
                        tokens,
                    )
                    .into_any_element()
                })
                .when(can_forward || can_terminate, |el| {
                    el.child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(2.))
                            .when(can_forward, |el| {
                                let stop = forward.and_then(|rule| rule.saved_rule.clone());
                                if stop.as_ref().is_some_and(|id| state.stopping_ports.contains(id)) {
                                    return el.child(div().size(px(24.)).flex().items_center().justify_center()
                                        .child(list_row::spinning_icon(("sp-stop-port", idx), IconName::RefreshCw, 12.)));
                                }
                                let label = messages.text(if row.forwarded {
                                    "systemManager.ports.stopForward"
                                } else {
                                    "systemManager.ports.forward"
                                });
                                el.child(
                                    list_action(
                                        ("sp-port-fwd", idx),
                                        if row.forwarded {
                                            IconName::Square
                                        } else {
                                            IconName::ArrowRightLeft
                                        },
                                        label,
                                        tokens,
                                        dispatch.clone(),
                                        SidePanelAction::SystemForwardListener {
                                            attempt: state.source_attempt,
                                            row: (*row).clone(),
                                            stop,
                                        },
                                    )
                                    .aria_label(format!("{label}: {address}")),
                                )
                            })
                            .when(can_terminate, |el| {
                                el.child(list_action(
                                    ("sp-port-kill", idx),
                                    IconName::Skull,
                                    messages.text("systemManager.ports.terminate"),
                                    tokens,
                                    dispatch.clone(),
                                    SidePanelAction::SystemSignalProcess {
                                        pid,
                                        signal: "TERM",
                                    },
                                ))
                            }),
                    )
                })
                .into_any_element()
        });
        viewport.render("sp-sys-ports-list", rows, window)
    });

    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(panel_toolbar(
            tokens,
            filter_input,
            dispatch.clone(),
            None,
            state.list_refreshing || state.loading,
        ))
        .child(
            div()
                .w_full()
                .px(px(8.0))
                .py(px(4.0))
                .flex_shrink_0()
                .border_b_1()
                .border_color(tokens.border.alpha(0.3))
                .flex()
                .flex_row()
                .items_center()
                .child(seg),
        )
        .child(panel_meta_bar_with_trailing(
            tokens,
            if forwarded_count > 0 {
                messages.format(
                    "systemManager.ports.meta",
                    &[("count", &filtered.len().to_string())],
                ) + " · "
                    + &messages.format(
                        "systemManager.ports.forwardedMeta",
                        &[("count", &forwarded_count.to_string())],
                    )
            } else {
                messages.format(
                    "systemManager.ports.meta",
                    &[("count", &filtered.len().to_string())],
                )
            },
            None,
            MetaBottomPad::Seven,
        ))
        .when_some(state.action_error.clone(), |el, err| {
            el.child(system_inline_error(tokens, err))
        })
        .child(
            if let Some(err) = state
                .ports_error
                .as_ref()
                .filter(|_| state.listening_ports.is_empty())
            {
                system_error_with_retry(
                    tokens,
                    err.clone().into(),
                    dispatch,
                    messages.text("history.action.retry"),
                    state.list_refreshing,
                )
            } else if (state.list_refreshing || state.loading) && state.listening_ports.is_empty() {
                list_row::loading_message(tokens, messages.text("systemManager.ports.loading"))
            } else if let Some(list) = list {
                list
            } else {
                system_unavailable_state(
                    tokens,
                    IconName::Network,
                    messages.text("systemManager.ports.empty"),
                )
            },
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------
// 4. Services Tab (`ServicesManagerTab.tsx`)
// ---------------------------------------------------------------------------

pub(super) fn render_services_tab(
    tokens: &NetcattyTokens,
    state: &SystemManagerPanelState,
    filter_input: &Entity<gpui_kit::component::input::InputState>,
    live_filter: &str,
    dispatch: SidePanelDispatcher,
    messages: crate::chrome::i18n::Messages,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let host_hint = (state.host_device_type.is_some()
        || state.host_distro.is_some()
        || state.host_os.is_some())
    .then(|| domain::SystemHostHint {
        device_type: state.host_device_type.clone(),
        distro: state.host_distro.clone(),
        os: state.host_os.clone(),
    });
    let allow_mutations = domain::allow_system_manager_mutations(host_hint.as_ref());

    let filtered: Vec<_> = state
        .services
        .iter()
        .filter(|s| {
            let st = s.active_state.as_str();
            match state.services_filter {
                ServicesFilter::All => true,
                ServicesFilter::Running => st.eq_ignore_ascii_case("active"),
                ServicesFilter::Failed => st.eq_ignore_ascii_case("failed"),
                ServicesFilter::Inactive => st.eq_ignore_ascii_case("inactive"),
            }
        })
        .filter(|s| {
            live_filter.is_empty()
                || s.unit.to_lowercase().contains(live_filter)
                || s.description.to_lowercase().contains(live_filter)
                || s.sub_state.to_lowercase().contains(live_filter)
                || s.scope.as_str().contains(live_filter)
        })
        .collect();
    let viewport_h = f32::from(window.viewport_size().height);
    let (filtered, scroll) = poll_list::PollList::for_panel(state, window, cx).update(cx, |list, _| {
        list.arrange(
            filtered,
            format!("{:?}|{live_filter}", state.services_filter),
            process_viewport::POLL_ROW_HEIGHT,
            viewport_h,
            |s| format!("{}:{}", s.scope.as_str(), s.unit),
            |a, b| {
                let a_fail = a.active_state.eq_ignore_ascii_case("failed");
                let b_fail = b.active_state.eq_ignore_ascii_case("failed");
                b_fail.cmp(&a_fail)
                    .then_with(|| netcatty_domain::collation::compare(&a.unit, &b.unit))
            },
            |_| true,
        )
    });

    let on_seg = dispatch.clone();
    let seg = segmented_control(
        "sp-svc-filter",
        &[
            (ServicesFilter::All, ServicesFilter::All.label()),
            (ServicesFilter::Running, ServicesFilter::Running.label()),
            (ServicesFilter::Failed, ServicesFilter::Failed.label()),
            (ServicesFilter::Inactive, ServicesFilter::Inactive.label()),
        ],
        state.services_filter,
        tokens,
        SegmentedSize::Filter,
        move |f, window, cx| {
            on_seg(SidePanelAction::SystemSetServicesFilter(f), window, cx);
        },
    );

    let empty = filtered.is_empty();
    let list = (!empty).then(|| {
        let viewport = process_viewport::FixedListViewport::new(
            filtered.len(),
            process_viewport::POLL_ROW_HEIGHT,
            scroll,
            window,
        );
        let rows = viewport.range.clone().map(|idx| {
            let svc = filtered[idx];
            let is_active = svc.active_state.eq_ignore_ascii_case("active");
            let tone = if is_active {
                domain::SystemStatusTone::Success
            } else if svc.active_state.eq_ignore_ascii_case("failed")
                || svc.active_state.eq_ignore_ascii_case("deactivating")
            {
                domain::SystemStatusTone::Warning
            } else {
                domain::SystemStatusTone::Muted
            };
            let is_user = svc.scope == netcatty_transport::system_manager::ServiceScope::User;
            let subtitle = if !svc.description.is_empty() {
                if is_user {
                    format!(
                        "{} · {}",
                        svc.description,
                        messages.text("systemManager.services.scope.user")
                    )
                } else {
                    svc.description.clone()
                }
            } else if is_user {
                messages
                    .text("systemManager.services.scope.user")
                    .to_string()
            } else {
                svc.sub_state.clone()
            };
            let action = |action| {
                SidePanelAction::SystemRequestConfirm(SystemConfirmAction::ServiceAction {
                    unit: svc.unit.clone(),
                    scope: svc.scope,
                    action,
                })
            };
            list_row(tokens, svc.unit.clone(), subtitle)
                .id(("sp-svc-row", idx))
                .h(px(process_viewport::POLL_ROW_HEIGHT))
                .child(list_badge(svc.active_state.clone(), tone, tokens))
                .when(allow_mutations, |el| {
                    use netcatty_transport::types::SystemdAction;
                    let (icon, title, toggle) = if is_active {
                        (
                            IconName::Square,
                            "systemManager.services.stop",
                            SystemdAction::Stop,
                        )
                    } else {
                        (
                            IconName::Play,
                            "systemManager.services.start",
                            SystemdAction::Start,
                        )
                    };
                    el.child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .gap(px(4.))
                            .child(list_action(
                                ("sp-svc-toggle", idx),
                                icon,
                                messages.text(title),
                                tokens,
                                dispatch.clone(),
                                action(toggle),
                            ))
                            .child(list_action(
                                ("sp-svc-restart", idx),
                                IconName::RefreshCw,
                                messages.text("systemManager.services.restart"),
                                tokens,
                                dispatch.clone(),
                                action(SystemdAction::Restart),
                            )),
                    )
                })
                .into_any_element()
        });
        viewport.render("sp-sys-services-list", rows, window)
    });

    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(panel_toolbar(
            tokens,
            filter_input,
            dispatch.clone(),
            None,
            state.list_refreshing || state.loading,
        ))
        .child(
            div()
                .w_full()
                .px(px(8.0))
                .py(px(4.0))
                .flex_shrink_0()
                .border_b_1()
                .border_color(tokens.border.alpha(0.3))
                .flex()
                .flex_row()
                .items_center()
                .child(seg),
        )
        .child(panel_meta_bar_with_trailing(
            tokens,
            messages.format(
                "systemManager.services.meta",
                &[("count", &filtered.len().to_string())],
            ),
            None,
            MetaBottomPad::Seven,
        ))
        .when_some(state.action_error.clone(), |el, err| {
            el.child(system_inline_error(tokens, err))
        })
        .child(
            if let Some(err) = state
                .services_error
                .as_ref()
                .filter(|_| state.services.is_empty())
            {
                system_error_with_retry(
                    tokens,
                    err.clone().into(),
                    dispatch,
                    messages.text("history.action.retry"),
                    state.list_refreshing,
                )
            } else if (state.list_refreshing || state.loading) && state.services.is_empty() {
                list_row::loading_message(tokens, messages.text("systemManager.services.loading"))
            } else if let Some(list) = list {
                list
            } else {
                system_unavailable_state(
                    tokens,
                    IconName::Cog,
                    messages.text("systemManager.services.empty"),
                )
            },
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------
// 5. Tmux Tab (`TmuxManagerTab.tsx` + `TmuxSessionCard.tsx`)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// 6. Docker Tab (`DockerManagerTab.tsx` + `DockerContainersPanel` + `DockerImagesPanel` + `KubernetesPodsPanel`)
// ---------------------------------------------------------------------------

