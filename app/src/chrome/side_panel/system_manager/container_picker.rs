use super::*;
use crate::chrome::i18n::Messages;

struct Picker {
    bounds: Bounds<Pixels>,
    focus: FocusHandle,
    active: Option<usize>,
    scroll: UniformListScrollHandle,
}

fn compact_select(
    id: &'static str,
    label: &'static str,
    choices: Vec<(String, SidePanelAction)>,
    selected: usize,
    tokens: &NetcattyTokens,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let state = window.use_keyed_state(id, cx, |_, cx| Picker {
        bounds: Bounds::default(),
        focus: cx.focus_handle(),
        active: None,
        scroll: UniformListScrollHandle::new(),
    });
    let picker = state.read(cx);
    let active = picker.active.filter(|&i| i < choices.len());
    let open = active.is_some();
    let focus = picker.focus.clone();
    let measure = state.clone();
    let toggle = state.clone();
    let dismiss = state.clone();
    let keys = state.clone();
    let on_key = dispatch.clone();
    let items = std::rc::Rc::new(choices);
    let options = items.clone();
    let muted = tokens.muted_foreground;
    let context = id == "sp-k8s-context-select";
    let mut trigger = div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::ComboBox)
        .aria_label(label)
        .aria_expanded(open)
        .track_focus(&focus)
        .tab_index(0)
        .relative()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(4.))
        .h(px(24.))
        .px(px(8.))
        .border_1()
        .border_color(tokens.border.alpha(0.4))
        .rounded(px(4.))
        .cursor_pointer()
        .text_color(tokens.foreground)
        .text_size(px(11.))
        .line_height(px(16.5))
        .when(context, |el| el.flex_1().min_w_0())
        .when(!context, |el| el.flex_shrink_0().max_w(px(152.)))
        .child(div().min_w_0().truncate().child(items[selected].0.clone()))
        .child(
            Icon::new(IconName::ChevronDown)
                .size(px(16.))
                .text_color(muted),
        )
        .child(
            canvas(
                move |bounds, _, cx| {
                    let bounds = bounds.dilate(px(1.));
                    if measure.read(cx).bounds != bounds {
                        measure.update(cx, |p, cx| {
                            p.bounds = bounds;
                            if open {
                                cx.notify();
                            }
                        });
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .on_click(move |event, w, cx| {
            cx.stop_propagation();
            if matches!(event, ClickEvent::Keyboard(_)) {
                return;
            }
            focus.focus(w, cx);
            toggle.update(cx, |p, cx| {
                p.active = (!open).then_some(selected);
                p.scroll.scroll_to_item(selected, ScrollStrategy::Nearest);
                cx.notify();
            });
        })
        .when(open, |el| {
            el.on_action(move |_: &crate::shell::DismissOverlayAction, _, cx| {
                cx.stop_propagation();
                dismiss.update(cx, |p, cx| {
                    p.active = None;
                    cx.notify();
                });
            })
        })
        .on_key_down(move |event, w, cx| {
            let key = event.keystroke.key.as_str();
            let length = options.len();
            let next = match (key, active) {
                ("escape" | "tab", Some(_)) => None,
                ("up" | "down" | "enter" | "space", None) => Some(selected),
                ("up", Some(i)) => Some(i.saturating_sub(1)),
                ("down", Some(i)) => Some((i + 1).min(length - 1)),
                ("home", Some(_)) => Some(0),
                ("end", Some(_)) => Some(length - 1),
                ("enter" | "space", Some(_)) => None,
                _ => return,
            };
            cx.stop_propagation();
            w.prevent_default();
            keys.update(cx, |p, cx| {
                p.active = next;
                if let Some(i) = next {
                    p.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
                }
                cx.notify();
            });
            if matches!(key, "enter" | "space") {
                if let Some(i) = active.filter(|&i| i != selected) {
                    on_key(options[i].1.clone(), w, cx);
                }
            }
        });
    if let Some(active) = active {
        let close = state.clone();
        let bounds = picker.bounds;
        let picker_scroll = picker.scroll.clone();
        let bg = tokens.primary;
        let fg = tokens.primary_foreground;
        let count = items.len();
        let list_h = px((count as f32 * 28.).min(350.));
        let list_items = items.clone();
        let list_state = state.clone();
        let list_dispatch = dispatch.clone();
        let menu = div()
            .id((ElementId::from(id), "menu"))
            .role(Role::ListBox)
            .occlude()
            .w(bounds.size.width.max(px(128.)))
            .max_h(px(360.))
            .border_1()
            .border_color(tokens.border.alpha(0.6))
            .p(px(4.))
            .rounded(px(8.4))
            .bg(tokens.popover)
            .text_color(tokens.popover_foreground)
            .text_size(px(12.))
            .line_height(px(16.))
            .shadow(to_ui_tokens(tokens).popover_shadow())
            .on_mouse_down_out(move |e, _, cx| {
                if !bounds.contains(&e.position) {
                    close.update(cx, |p, cx| {
                        p.active = None;
                        cx.notify();
                    });
                }
            })
            .on_mouse_down(MouseButton::Left, |_, w, cx| {
                w.prevent_default();
                cx.stop_propagation();
            })
            .child(
                uniform_list((ElementId::from(id), "options"), count, move |range, _, _| {
                    range
                        .map(|i| {
                            let (name, action) = &list_items[i];
                            let hover = list_state.clone();
                            let choose = list_state.clone();
                            let on_pick = list_dispatch.clone();
                            let action = action.clone();
                            div()
                                .id((id, i))
                                .role(Role::ListBoxOption)
                                .aria_selected(i == selected)
                                .w_full()
                                .h(px(28.))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .px(px(8.))
                                .rounded(px(6.4))
                                .cursor_pointer()
                                .when(i == active, |r| r.bg(bg).text_color(fg))
                                .child(
                                    div()
                                        .size(px(16.))
                                        .flex_shrink_0()
                                        .when(i == selected, |el| {
                                            el.child(Icon::new(IconName::Check).size(px(16.)))
                                        }),
                                )
                                .child(div().min_w_0().truncate().child(name.clone()))
                                .on_mouse_move(move |_, _, cx| {
                                    if hover.read(cx).active != Some(i) {
                                        hover.update(cx, |p, cx| {
                                            p.active = Some(i);
                                            cx.notify();
                                        });
                                    }
                                })
                                .on_click(move |_, w, cx| {
                                    cx.stop_propagation();
                                    choose.update(cx, |p, cx| {
                                        p.active = None;
                                        cx.notify();
                                    });
                                    if selected != i {
                                        on_pick(action.clone(), w, cx);
                                    }
                                })
                                .into_any_element()
                        })
                        .collect()
                })
                .track_scroll(&picker_scroll)
                .h(list_h)
                .w_full(),
            );
        trigger = trigger.child(
            deferred(
                anchored()
                    .attach(bounds, Anchor::BottomLeft)
                    .offset(point(px(0.), px(4.)))
                    .snap_to_window_with_margin(px(4.))
                    .child(menu),
            )
            .with_priority(10),
        );
    }
    trigger.into_any_element()
}

pub(super) fn header(
    state: &SystemManagerPanelState,
    tokens: &NetcattyTokens,
    messages: Messages,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let kube = state.docker_runtime == DockerRuntimeKind::Kubernetes;
    let mut bar = div()
        .w_full()
        .px(px(8.))
        .py(px(4.))
        .flex_shrink_0()
        .border_b_1()
        .border_color(tokens.border.alpha(0.3))
        .flex()
        .items_center()
        .gap(px(4.));
    if !kube {
        for (i, (tab, icon, label)) in [
            (
                DockerSubTab::Containers,
                IconName::Box,
                "systemManager.docker.subTabs.containers",
            ),
            (
                DockerSubTab::Images,
                IconName::Layers,
                "systemManager.docker.subTabs.images",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let on_tab = dispatch.clone();
            let fg = tokens.foreground;
            bar = bar.child(
                div()
                    .id(("sp-docker-sub", i))
                    .role(Role::Button)
                    .tab_index(0)
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(8.))
                    .h(px(25.))
                    .rounded(px(4.))
                    .text_size(px(11.))
                    .line_height(px(16.5))
                    .text_color(tokens.muted_foreground)
                    .cursor_pointer()
                    .hover(move |s| s.text_color(fg))
                    .when(state.docker_sub_tab == tab, |el| {
                        el.bg(tokens.muted)
                            .text_color(fg)
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .on_click(move |_, w, cx| {
                        on_tab(SidePanelAction::SystemSetDockerSubTab(tab), w, cx)
                    })
                    .child(Icon::new(icon).size(px(12.)))
                    .child(messages.text(label)),
            );
        }
    }
    let sources = &state.detected_container_sources;
    if let Some(index) = sources
        .iter()
        .position(|&s| s == state.docker_runtime)
        .filter(|_| sources.len() > 1)
    {
        let values = sources
            .iter()
            .map(|&source| {
                let key = match source {
                    DockerRuntimeKind::Docker => "systemManager.runtime.docker",
                    DockerRuntimeKind::Podman => "systemManager.runtime.podman",
                    DockerRuntimeKind::Nerdctl => "systemManager.runtime.nerdctl",
                    DockerRuntimeKind::Kubernetes => "systemManager.runtime.kubernetes",
                };
                (
                    messages.text(key).into(),
                    SidePanelAction::SystemSetDockerRuntime(source),
                )
            })
            .collect();
        bar = bar.child(compact_select(
            "sp-docker-rt",
            messages.text("systemManager.runtime.switch"),
            values,
            index,
            tokens,
            dispatch.clone(),
            window,
            cx,
        ));
    }
    if kube {
        for (id, label, items, value, action) in [
            (
                "sp-k8s-context-select",
                "systemManager.k8s.context",
                &state.kube_contexts,
                &state.kube_context,
                SidePanelAction::SystemSelectKubeContext as fn(String) -> SidePanelAction,
            ),
            (
                "sp-k8s-namespace-select",
                "systemManager.k8s.namespace",
                &state.kube_namespaces,
                &state.kube_namespace,
                SidePanelAction::SystemSelectKubeNamespace,
            ),
        ] {
            if let Some(index) = items.iter().position(|s| Some(s) == value.as_ref()) {
                bar = bar.child(compact_select(
                    id,
                    messages.text(label),
                    items
                        .iter()
                        .map(|s| (s.clone(), action(s.clone())))
                        .collect(),
                    index,
                    tokens,
                    dispatch.clone(),
                    window,
                    cx,
                ));
            }
        }
    }
    bar
}
