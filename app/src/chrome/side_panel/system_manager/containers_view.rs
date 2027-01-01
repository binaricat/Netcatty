use super::*;

/// `DockerImagesPanel.tsx` toolbar trailing buttons: Prune and Prune all.
pub(super) fn docker_images_prune_actions(
    tokens: &NetcattyTokens,
    dispatch: SidePanelDispatcher,
    messages: crate::chrome::i18n::Messages,
) -> AnyElement {
    let muted = tokens.muted_foreground;
    let fg = tokens.foreground;
    let hover_bg = tokens.muted.alpha(0.6);
    let rose: Hsla = rgb(ROSE_500).into();
    let on_prune = dispatch.clone();
    let on_prune_all = dispatch;
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .id("sp-docker-img-prune")
                .h(px(28.0))
                .px(px(8.0))
                .rounded(px(RADIUS_MD))
                .flex()
                .items_center()
                .cursor_pointer()
                .text_size(px(10.0))
                .text_color(muted)
                .hover(move |s| s.bg(hover_bg).text_color(fg))
                .on_click(move |_, w, cx| {
                    on_prune(
                        SidePanelAction::SystemRequestConfirm(
                            SystemConfirmAction::DockerPruneImages { all: false },
                        ),
                        w,
                        cx,
                    );
                })
                .child(messages.text("systemManager.docker.prune")),
        )
        .child(
            div()
                .id("sp-docker-img-prune-all")
                .h(px(28.0))
                .px(px(8.0))
                .rounded(px(RADIUS_MD))
                .flex()
                .items_center()
                .cursor_pointer()
                .text_size(px(10.0))
                .text_color(muted)
                .hover(move |s| s.bg(rose.alpha(0.10)).text_color(rose))
                .on_click(move |_, w, cx| {
                    on_prune_all(
                        SidePanelAction::SystemRequestConfirm(
                            SystemConfirmAction::DockerPruneImages { all: true },
                        ),
                        w,
                        cx,
                    );
                })
                .child(messages.text("systemManager.docker.pruneAll")),
        )
        .into_any_element()
}

pub(super) fn render_docker_tab(
    tokens: &NetcattyTokens,
    state: &SystemManagerPanelState,
    filter_input: &Entity<gpui_kit::component::input::InputState>,
    live_filter: &str,
    dispatch: SidePanelDispatcher,
    messages: crate::chrome::i18n::Messages,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    // Electron shows only the "no container runtime" placeholder once capabilities
    // are known and none of Docker / Podman / nerdctl / kubectl exists.
    if let Some(caps) = state.capabilities.as_ref() {
        if !(caps.has_docker || caps.has_podman || caps.has_nerdctl || caps.has_kubectl) {
            return system_unavailable_state(
                tokens,
                IconName::Box,
                messages.text("systemManager.docker.unavailable"),
            );
        }
    }
    let needs_sudo = match state.docker_sub_tab {
        DockerSubTab::Containers => state.docker_sudo_required,
        DockerSubTab::Images => state.images_sudo_required,
    };
    let body = match state.docker_runtime {
        DockerRuntimeKind::Docker if needs_sudo && state.ssh_session && state.source_attempt.is_some() => {
            use gpui_kit::component::input::InputState;
            use netcatty_ui::prelude::{NcButton, NcButtonSize, NcButtonVariant};
            let attempt = state.source_attempt.unwrap();
            let ui = to_ui_tokens(tokens);
            let input = window.use_keyed_state(
                SharedString::from(format!("docker-sudo-{attempt}")), cx,
                |w, cx| InputState::new(w, cx).masked(true),
            );
            let cancel = input.clone();
            let submit = dispatch.clone();
            div().flex_1().flex().flex_col().justify_center().gap(px(10.)).px(px(24.))
                .text_size(px(13.)).text_color(tokens.foreground)
                .child(messages.text("systemManager.docker.sudo"))
                .child(NcInput::new(&input, &ui).aria_label("sudo").height(px(34.)))
                .child(div().flex().justify_end().gap(px(8.))
                    .child(NcButton::new("docker-sudo-cancel", &ui)
                        .size(NcButtonSize::Sm).variant(NcButtonVariant::Outline)
                        .label(messages.text("common.cancel"))
                        .on_click(move |_, w, cx| {
                            cancel.update(cx, |field, cx| field.set_value("", w, cx));
                            w.blur(cx);
                        }))
                    .child(NcButton::new("docker-sudo-submit", &ui)
                        .size(NcButtonSize::Sm).disabled(state.list_refreshing)
                        .label(messages.text("common.continue"))
                        .on_click(move |_, w, cx| {
                            submit(SidePanelAction::SystemDockerAuthorize(attempt, input.clone()), w, cx);
                            input.update(cx, |field, cx| field.set_value("", w, cx));
                        })))
                .into_any_element()
        }
        DockerRuntimeKind::Kubernetes => render_kubernetes_pods_body(
            tokens,
            state,
            live_filter,
            dispatch.clone(),
            messages,
            window,
            cx,
        ),
        DockerRuntimeKind::Docker | DockerRuntimeKind::Podman | DockerRuntimeKind::Nerdctl => {
            match state.docker_sub_tab {
                DockerSubTab::Containers => render_docker_containers_body(
                    tokens,
                    state,
                    live_filter,
                    dispatch.clone(),
                    messages,
                    window,
                    cx,
                ),
                DockerSubTab::Images => render_docker_images_body(
                    tokens,
                    state,
                    live_filter,
                    dispatch.clone(),
                    messages,
                    window,
                    cx,
                ),
            }
        }
    };

    let images_prune = (state.docker_runtime != DockerRuntimeKind::Kubernetes
        && state.docker_sub_tab == DockerSubTab::Images)
        .then(|| docker_images_prune_actions(tokens, dispatch.clone(), messages));

    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(container_picker::header(state, tokens, messages, dispatch.clone(), window, cx))
        .child(panel_toolbar(tokens, filter_input, dispatch, images_prune, state.list_refreshing))
        .child(body)
        .into_any_element()
}

pub(super) fn render_docker_containers_body(
    tokens: &NetcattyTokens,
    state: &SystemManagerPanelState,
    live_filter: &str,
    dispatch: SidePanelDispatcher,
    messages: crate::chrome::i18n::Messages,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let palette = *tokens;
    let mut filtered: Vec<_> = state
        .docker_containers
        .iter()
        .filter(|c| container_matches(c, state.docker_filter, live_filter))
        .cloned()
        .collect();

    filtered.sort_by(|a, b| netcatty_domain::collation::compare(&a.name, &b.name));
    let count = filtered.len();
    let on_filter = dispatch.clone();
    let filter_seg = segmented_control(
        "sp-docker-filter",
        &[
            (DockerFilter::All, messages.text("systemManager.docker.filter.all")),
            (DockerFilter::Running, messages.text("systemManager.docker.filter.running")),
            (DockerFilter::Stopped, messages.text("systemManager.docker.filter.stopped")),
            (DockerFilter::Paused, messages.text("systemManager.docker.filter.paused")),
        ],
        state.docker_filter,
        tokens,
        SegmentedSize::Filter,
        move |f, window, cx| {
            on_filter(SidePanelAction::SystemSetDockerFilter(f), window, cx);
        },
    );

    let expanded_id = state.expanded_container_id.clone();
    let expanded_inspect = expanded_id
        .as_deref()
        .and_then(|id| state.container_inspect.get(id))
        .cloned();
    let expanded_stat = expanded_id.as_deref().and_then(|id| {
        let short_id: String = id.chars().take(12).collect();
        state
            .container_stats
            .get(id)
            .or_else(|| state.container_stats.get(&short_id))
            .cloned()
    });
    let row_keys: Vec<String> = filtered
        .iter()
        .map(|c| {
            let expanded = expanded_id.as_deref() == Some(c.id.as_str());
            if expanded {
                let inspect_sig = expanded_inspect.as_ref().map_or(0usize, |rec| {
                    usize::from(rec.loading)
                        + rec.error.as_ref().map_or(0, String::len) * 2
                        + rec.summary_json.as_ref().map_or(0, String::len) * 4
                });
                format!(
                    "{}|1|{}|{}|{}",
                    c.id,
                    !c.ports.is_empty(),
                    expanded_stat.is_some(),
                    inspect_sig
                )
            } else {
                format!("{}|0", c.id)
            }
        })
        .collect();
    let list_state = process_viewport::SyncedListState::for_key(
        SharedString::from(format!(
            "sp-docker-containers-list-{:?}-{:?}",
            state.source_attempt, state.docker_runtime
        )),
        px(228.),
        px(57.),
        window,
        cx,
    )
    .update(cx, |synced, _| synced.sync(row_keys));

    let list_items = std::rc::Rc::new(filtered);
    let row_dispatch = dispatch.clone();
    let virtual_list = (count > 0).then(move || {
        gpui_kit::list(list_state, move |idx, _, _| {
            let c = &list_items[idx];
            let tokens = &palette;
            let fg = tokens.foreground;
            let muted = tokens.muted_foreground;
            let expanded = expanded_id.as_deref() == Some(c.id.as_str());
            let flags = domain::get_container_flags(&c.state, &c.status);
            let cid_pause = c.id.clone();
            let cid_kill = c.id.clone();
            let cid_rm = c.id.clone();
            let on_pause = row_dispatch.clone();
            let on_kill = row_dispatch.clone();
            let on_rm = row_dispatch.clone();
            let inspect_rec = expanded.then_some(expanded_inspect.as_ref()).flatten();
            let stat = expanded.then_some(expanded_stat.as_ref()).flatten();
            div()
                .id(("sp-docker-row", idx))
                .w_full()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .child(container_rows::container(
                    tokens,
                    c,
                    idx,
                    expanded,
                    messages,
                    row_dispatch.clone(),
                ))
                .when(expanded, |el| {
                    let rose: Hsla = rgb(ROSE_500).into();
                    let chip_bg = tokens.secondary.alpha(0.6);
                    el.child(
                        div()
                            .w_full()
                            .px(px(12.))
                            .py(px(8.))
                            .bg(tokens.muted.alpha(0.2))
                            .border_b_1()
                            .border_color(tokens.border.alpha(0.4))
                            .text_size(px(10.))
                            .line_height(px(15.))
                            .text_color(muted)
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .when(!c.ports.is_empty(), |box_el| {
                                box_el.child(div().child(c.ports.clone()))
                            })
                            .when_some(stat, |box_el, st| {
                                box_el.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.))
                                        .child(overview::bar(
                                            ("sp-container-cpu", idx),
                                            "CPU",
                                            Some(st.cpu_percent as f32),
                                            tokens,
                                        ))
                                        .child(overview::bar(
                                            ("sp-container-mem", idx),
                                            "MEM",
                                            Some(st.mem_percent as f32),
                                            tokens,
                                        ))
                                        .child(format!("{} · {}", st.net_io, st.mem_usage)),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(4.0))
                                    .when(flags.is_running, |row| {
                                        row.child(
                                            div()
                                                .id(("sp-docker-chip-pause", idx))
                                                .px(px(6.0))
                                                .h(px(20.0))
                                                .rounded(px(4.0))
                                                .bg(chip_bg)
                                                .text_color(fg)
                                                .text_size(px(10.0))
                                                .flex()
                                                .items_center()
                                                .gap(px(3.0))
                                                .cursor_pointer()
                                                .on_click(move |_, w, cx| {
                                                    on_pause(
                                                        SidePanelAction::SystemDockerAction {
                                                            container_id: cid_pause.clone(),
                                                            action: SystemDockerContainerOp::Pause,
                                                        },
                                                        w,
                                                        cx,
                                                    );
                                                })
                                                .child(Icon::new(IconName::Pause).size(px(10.0)))
                                                .child("Pause"),
                                        )
                                    })
                                    .when(flags.is_running || flags.is_paused, |row| {
                                        row.child(
                                            div()
                                                .id(("sp-docker-chip-kill", idx))
                                                .px(px(6.0))
                                                .h(px(20.0))
                                                .rounded(px(4.0))
                                                .bg(rose.alpha(0.12))
                                                .text_color(rose)
                                                .text_size(px(10.0))
                                                .flex()
                                                .items_center()
                                                .gap(px(3.0))
                                                .cursor_pointer()
                                                .on_click(move |_, w, cx| {
                                                    on_kill(
                                                        SidePanelAction::SystemDockerAction {
                                                            container_id: cid_kill.clone(),
                                                            action: SystemDockerContainerOp::Kill,
                                                        },
                                                        w,
                                                        cx,
                                                    );
                                                })
                                                .child(Icon::new(IconName::Zap).size(px(10.0)))
                                                .child("Kill"),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id(("sp-docker-chip-rm", idx))
                                            .px(px(6.0))
                                            .h(px(20.0))
                                            .rounded(px(4.0))
                                            .bg(rose.alpha(0.12))
                                            .text_color(rose)
                                            .text_size(px(10.0))
                                            .flex()
                                            .items_center()
                                            .gap(px(3.0))
                                            .cursor_pointer()
                                            .on_click(move |_, w, cx| {
                                                on_rm(
                                                    SidePanelAction::SystemDockerAction {
                                                        container_id: cid_rm.clone(),
                                                        action: SystemDockerContainerOp::Remove,
                                                    },
                                                    w,
                                                    cx,
                                                );
                                            })
                                            .child(Icon::new(IconName::Trash).size(px(10.0)))
                                            .child("Remove"),
                                    ),
                            )
                            .when_some(inspect_rec, |box_el, rec| {
                                if rec.loading && rec.summary_json.is_none() {
                                    box_el.child(
                                        div()
                                            .text_size(px(10.0))
                                            .text_color(muted)
                                            .child("Loading inspect details..."),
                                    )
                                } else if let Some(err) = rec.error.as_deref() {
                                    box_el.child(
                                        div()
                                            .text_size(px(10.0))
                                            .text_color(rose)
                                            .child(err.to_string()),
                                    )
                                } else if let Some(json) = rec.summary_json.as_deref() {
                                    box_el.child(
                                        div()
                                            .font_family(MONO_FONT_FAMILY)
                                            .text_size(px(9.5))
                                            .text_color(muted)
                                            .child(
                                                json.lines()
                                                    .take(12)
                                                    .collect::<Vec<_>>()
                                                    .join("\n"),
                                            ),
                                    )
                                } else {
                                    box_el
                                }
                            }),
                    )
                })
                .into_any_element()
        })
        .with_sizing_behavior(ListSizingBehavior::Infer)
        .flex_1()
        .min_h_0()
        .w_full()
    });

    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .overflow_hidden()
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
        .when(state.docker_error.is_none(), |el| el.child(panel_meta_bar(
            tokens,
            messages.format(
                "systemManager.docker.meta",
                &[("count", &count.to_string())],
            ),
            "",
            MetaBottomPad::Six,
        )))
        .when_some(state.docker_error.clone(), |el, err| {
            el.child(system_error_with_retry(
                tokens,
                err.into(),
                dispatch.clone(),
                messages.text("history.action.retry"),
                state.list_refreshing,
            ))
        })
        .child(
            div()
                .id("sp-sys-docker-list")
                .when(state.docker_error.is_none(), |list| list.flex_1())
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .when(count == 0 && state.docker_error.is_none(), |el| {
                    if state.list_refreshing {
                        el.child(list_row::loading_message(tokens, messages.text("systemManager.common.loading")))
                    } else {
                        el.child(system_unavailable_state(tokens, IconName::Box, messages.text("systemManager.docker.empty")))
                    }
                })
                .when_some(virtual_list, |el, list| el.child(list)),
        )
        .into_any_element()
}

pub(super) fn render_docker_images_body(
    tokens: &NetcattyTokens,
    state: &SystemManagerPanelState,
    live_filter: &str,
    dispatch: SidePanelDispatcher,
    messages: crate::chrome::i18n::Messages,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let palette = *tokens;
    let filtered: Vec<_> = images::filtered(&state.docker_images, live_filter)
        .into_iter()
        .cloned()
        .collect();
    let count = filtered.len();
    let selected_image = state.selected_image.clone();
    let image_raw = state.image_raw;
    let selected_inspect = selected_image
        .as_ref()
        .and_then(|key| state.image_inspect.get(key))
        .cloned();
    let row_keys: Vec<String> = filtered
        .iter()
        .map(|image| {
            let key = image.key();
            let selected = selected_image.as_ref() == Some(&key);
            if selected {
                let inspect_sig = selected_inspect.as_ref().map_or(0usize, |rec| {
                    usize::from(rec.loading)
                        + rec.error.as_ref().map_or(0, String::len) * 2
                        + rec.summary_json.as_ref().map_or(0, String::len) * 4
                });
                format!(
                    "{}|{}|{}|1|{}|{}",
                    image.id, image.repository, image.tag, image_raw, inspect_sig
                )
            } else {
                format!("{}|{}|{}|0", image.id, image.repository, image.tag)
            }
        })
        .collect();
    let list_state = process_viewport::SyncedListState::for_key(
        SharedString::from(format!(
            "sp-docker-images-list-{:?}-{:?}",
            state.source_attempt, state.docker_runtime
        )),
        px(228.),
        px(57.),
        window,
        cx,
    )
    .update(cx, |synced, _| synced.sync(row_keys));

    let items = std::rc::Rc::new(filtered);
    let row_dispatch = dispatch.clone();
    let virtual_list = (count > 0).then(move || {
        gpui_kit::list(list_state, move |idx, _, _| {
            let image = &items[idx];
            let selected = selected_image.as_ref() == Some(&image.key());
            images::row(
                idx,
                image,
                selected,
                selected.then_some(selected_inspect.as_ref()).flatten(),
                image_raw,
                &palette,
                messages,
                row_dispatch.clone(),
            )
        })
        .with_sizing_behavior(ListSizingBehavior::Infer)
        .flex_1()
        .min_h_0()
        .w_full()
    });

    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .when(state.images_error.is_none(), |el| el.child(panel_meta_bar(
            tokens,
            messages.format(
                "systemManager.docker.imagesMeta",
                &[("count", &count.to_string())],
            ),
            "",
            MetaBottomPad::Six,
        )))
        .when_some(state.images_error.clone(), |el, err| {
            el.child(system_error_with_retry(
                tokens,
                err.into(),
                dispatch.clone(),
                messages.text("history.action.retry"),
                state.list_refreshing,
            ))
        })
        .child(
            div()
                .id("sp-sys-docker-images-list")
                .when(state.images_error.is_none(), |list| list.flex_1())
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .when(count == 0 && state.images_error.is_none(), |el| {
                    if state.list_refreshing {
                        el.child(list_row::loading_message(tokens, messages.text("systemManager.common.loading")))
                    } else {
                        el.child(system_unavailable_state(tokens, IconName::Layers, messages.text("systemManager.docker.imagesEmpty")))
                    }
                })
                .when_some(virtual_list, |el, list| el.child(list)),
        )
        .into_any_element()
}

pub(super) fn render_kubernetes_pods_body(
    tokens: &NetcattyTokens,
    state: &SystemManagerPanelState,
    live_filter: &str,
    dispatch: SidePanelDispatcher,
    messages: crate::chrome::i18n::Messages,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let palette = *tokens;
    let filtered: Vec<_> = state
        .kube_pods
        .iter()
        .filter(|pod| {
            live_filter.is_empty()
                || pod.name.to_ascii_lowercase().contains(live_filter)
                || pod.namespace.to_ascii_lowercase().contains(live_filter)
                || pod.status.to_ascii_lowercase().contains(live_filter)
                || pod
                    .containers
                    .iter()
                    .any(|c| c.to_ascii_lowercase().contains(live_filter))
        })
        .cloned()
        .collect();
    let count = filtered.len();
    let scroll = window
        .use_keyed_state(
            SharedString::from(format!(
                "sp-k8s-pods-scroll-{:?}-{:?}-{:?}",
                state.source_attempt, state.kube_context, state.kube_namespace
            )),
            cx,
            |_, _| UniformListScrollHandle::new(),
        )
        .read(cx)
        .clone();
    let pods = std::rc::Rc::new(filtered);
    let row_dispatch = dispatch.clone();
    let virtual_list = (count > 0).then(move || {
        uniform_list("sp-sys-k8s-pods-virtual", count, move |range, _, _| {
            range
                .map(|idx| {
                    container_rows::pod(
                        &palette,
                        &pods[idx],
                        idx,
                        messages,
                        row_dispatch.clone(),
                    )
                    .into_any_element()
                })
                .collect()
        })
        .track_scroll(&scroll)
        .with_sizing_behavior(ListSizingBehavior::Infer)
        .flex_1()
        .min_h_0()
        .w_full()
    });

    let visible_error = state
        .kube_scope_error
        .as_deref()
        .or(state.kube_error.as_deref());

    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(panel_meta_bar(
            tokens,
            messages.format(
                "systemManager.k8s.meta",
                &[("count", &count.to_string())],
            ),
            "",
            MetaBottomPad::Seven,
        ))
        .when_some(visible_error, |el, err| {
            el.child(system_error_with_retry(
                tokens,
                SharedString::from(err),
                dispatch.clone(),
                messages.text("history.action.retry"),
                state.list_refreshing,
            ))
        })
        .child(
            div()
                .id("sp-sys-k8s-list")
                .when(visible_error.is_none(), |list| list.flex_1())
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .when(count == 0 && visible_error.is_none(), |el| {
                    if state.list_refreshing {
                        el.child(list_row::loading_message(tokens, messages.text("systemManager.common.loading")))
                    } else {
                        el.child(system_unavailable_state(tokens, IconName::Box, messages.text(if state.kube_context.is_none() { "systemManager.k8s.noContext" } else { "systemManager.k8s.empty" })))
                    }
                })
                .when_some(virtual_list, |el, list| el.child(list)),
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------
// 7. GPU Tab (`GpuManagerTab.tsx` + `GpuVendorBadge.tsx`)
// ---------------------------------------------------------------------------
