use super::super::state::TmuxPrompt;
use super::tmux_prompts::prompt_button;
use super::*;

pub(super) fn render_tmux_tab(
    tokens: &NetcattyTokens,
    state: &SystemManagerPanelState,
    filter_input: &Entity<gpui_kit::component::input::InputState>,
    live_filter: &str,
    dispatch: SidePanelDispatcher,
    messages: crate::chrome::i18n::Messages,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let palette = *tokens;

    let mut filtered: Vec<_> = state
        .tmux_sessions
        .iter()
        .filter(|s| live_filter.is_empty() || s.name.to_ascii_lowercase().contains(live_filter))
        .cloned()
        .collect();
    filtered.sort_by(|a, b| netcatty_domain::collation::compare(&a.name, &b.name));
    let count = filtered.len();

    let on_create = dispatch.clone();
    let create_btn = div()
        .debug_selector(|| "sp-tmux-create".into())
        .child(toolbar_icon_btn(
            "sp-tmux-create",
            IconName::Plus,
            tokens,
            move |_, window, cx| {
                on_create(
                    SidePanelAction::SystemCreateTmuxSession(String::new()),
                    window,
                    cx,
                );
            },
        ))
        .into_any_element();

    let row_keys: Vec<String> = filtered
        .iter()
        .map(|sess| {
            let expanded = state.expanded_tmux.contains(&sess.name);
            let has_action_err = state.tmux_action_errors.contains_key(&sess.name);
            if expanded {
                let rec = state.tmux_details.get(&sess.name);
                let loading = rec.is_some_and(|r| r.loading);
                let win_len = rec.map_or(0, |r| r.windows.len());
                let clients_len = rec.map_or(0, |r| r.clients.len());
                let has_err = rec.is_some_and(|r| r.error.is_some());
                format!(
                    "{}|1|{}|{}|{}|{}|{}",
                    sess.name, has_action_err, loading, win_len, clients_len, has_err
                )
            } else {
                format!("{}|0|{}", sess.name, has_action_err)
            }
        })
        .collect();
    let list_state = process_viewport::SyncedListState::for_key(
        SharedString::from(format!("sp-tmux-sessions-{:?}", state.source_attempt)),
        px(220.),
        px(54.),
        window,
        cx,
    )
    .update(cx, |synced, _| synced.sync(row_keys));

    let sessions = std::rc::Rc::new(filtered);
    let expanded_tmux = std::rc::Rc::new(state.expanded_tmux.clone());
    let tmux_busy = std::rc::Rc::new(state.tmux_busy.clone());
    let tmux_action_errors = std::rc::Rc::new(state.tmux_action_errors.clone());
    let tmux_details = std::rc::Rc::new(state.tmux_details.clone());
    let row_dispatch = dispatch.clone();

    let virtual_list = (count > 0).then(move || {
        gpui_kit::list(list_state, move |idx, _, _| {
            let tokens = &palette;
            let fg = tokens.foreground;
            let muted = tokens.muted_foreground;
            let hover_bg = tokens.host_tree_row_hover;
            let sess = &sessions[idx];
            let expanded = expanded_tmux.contains(&sess.name);
            let selector = format!("sp-tmux-card-{}", sess.name);
            let name_exp = sess.name.clone();
            let keys_exp = row_dispatch.clone();
            let keys_name = sess.name.clone();
            let name_att = sess.name.clone();
            let busy = tmux_busy.contains(&sess.name);
            let on_exp = row_dispatch.clone();
            let on_att = row_dispatch.clone();

            div()
                .id(("sp-tmux-card", idx))
                .w_full()
                .border_b_1()
                .border_color(tokens.border.alpha(0.3))
                .flex()
                .flex_col()
                .child(
                    div()
                        .id(("sp-tmux-card-hdr", idx))
                        .debug_selector(move || selector.clone())
                        .focusable()
                        .tab_index(0)
                        .role(Role::Button)
                        .aria_expanded(expanded)
                        .aria_label(sess.name.clone())
                        .on_key_down(move |e, w, cx| {
                            if matches!(e.keystroke.key.as_str(), "enter" | "space" | " ") {
                                cx.stop_propagation();
                                keys_exp(
                                    SidePanelAction::SystemToggleExpandTmux(keys_name.clone()),
                                    w,
                                    cx,
                                );
                            }
                        })
                        .when(expanded, |el| el.bg(tokens.secondary.alpha(0.4)))
                        .w_full()
                        .min_h(px(44.0))
                        .pl(px(12.0))
                        .pr(px(10.0))
                        .py(px(10.0))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .on_click(move |_, window, cx| {
                            on_exp(
                                SidePanelAction::SystemToggleExpandTmux(name_exp.clone()),
                                window,
                                cx,
                            );
                        })
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div().flex().flex_row().items_center().gap(px(5.0)).child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(fg)
                                            .truncate()
                                            .child(sess.name.clone()),
                                    ),
                                )
                                .child(div().text_size(px(10.0)).text_color(muted).child(
                                    messages.format(
                                        "systemManager.tmux.windows",
                                        &[("count", &sess.windows.to_string())],
                                    ),
                                )),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .child(status_badge(
                                    messages.text(if sess.attached {
                                        "systemManager.tmux.attached"
                                    } else {
                                        "systemManager.tmux.detached"
                                    }),
                                    if sess.attached {
                                        BadgeTone::Success
                                    } else {
                                        BadgeTone::Muted
                                    },
                                    tokens,
                                ))
                                .child(round_icon_btn(
                                    ("sp-tmux-attach", idx),
                                    IconName::Play,
                                    RoundBtnTone::Accent,
                                    tokens,
                                    move |_, window, cx| {
                                        on_att(
                                            SidePanelAction::SystemAttachTmux(name_att.clone()),
                                            window,
                                            cx,
                                        );
                                    },
                                ))
                                .child(prompt_button(
                                    tokens,
                                    format!("sp-tmux-rename-{}", sess.name),
                                    IconName::Pencil,
                                    messages.text("systemManager.tmux.rename"),
                                    TmuxPrompt::RenameSession(sess.name.clone()),
                                    busy,
                                    row_dispatch.clone(),
                                ))
                                .when(sess.attached, |el| {
                                    el.child(prompt_button(
                                        tokens,
                                        format!("sp-tmux-detach-{}", sess.name),
                                        IconName::Unplug,
                                        messages.text("systemManager.tmux.detach"),
                                        TmuxPrompt::DetachSession(sess.name.clone()),
                                        busy,
                                        row_dispatch.clone(),
                                    ))
                                })
                                .child(prompt_button(
                                    tokens,
                                    format!("sp-tmux-kill-{}", sess.name),
                                    IconName::Trash,
                                    messages.text("systemManager.tmux.killSession"),
                                    TmuxPrompt::KillSession(sess.name.clone()),
                                    busy,
                                    row_dispatch.clone(),
                                )),
                        ),
                )
                .when_some(tmux_action_errors.get(&sess.name), |card, error| {
                    card.child(
                        div()
                            .px(px(12.))
                            .py(px(6.))
                            .text_size(px(11.))
                            .text_color(rgb(ROSE_500))
                            .child(error.clone()),
                    )
                })
                .when(expanded, |card| {
                    let record = tmux_details.get(&sess.name);
                    let windows = record.map(|r| r.windows.as_slice()).unwrap_or_default();
                    let loading = record.is_some_and(|r| r.loading);
                    let body = div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .text_size(px(10.0))
                        .text_color(muted);
                    let win_count = if windows.is_empty() {
                        String::new()
                    } else {
                        format!(" · {}", windows.len())
                    };
                    let body = body
                        .when(loading && windows.is_empty(), |el| {
                            let selector = format!("sp-tmux-loading-{}", sess.name);
                            el.child(
                                div()
                                    .debug_selector(move || selector.clone())
                                    .px(px(12.))
                                    .py(px(8.))
                                    .child(messages.text("systemManager.tmux.loadingDetails")),
                            )
                        })
                        .when_some(record.filter(|r| !r.clients.is_empty()), |el, r| {
                            el.child(div().px(px(12.)).py(px(8.)).child(format!(
                                "{}: {}",
                                messages.text("systemManager.tmux.clients"),
                                r.clients.join(", ")
                            )))
                        })
                        .child(
                            div()
                                .px(px(12.))
                                .py(px(4.))
                                .border_b_1()
                                .border_color(tokens.border.alpha(0.3))
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(format!(
                                    "{}{win_count}",
                                    messages.text("systemManager.tmux.windowList")
                                ))
                                .child(prompt_button(
                                    tokens,
                                    format!("sp-tmux-add-window-{}", sess.name),
                                    IconName::Plus,
                                    messages.text("systemManager.tmux.newWindow"),
                                    TmuxPrompt::NewWindow(sess.name.clone()),
                                    busy,
                                    row_dispatch.clone(),
                                )),
                        )
                        .children(windows.iter().map(|w| {
                            let name = if w.name.is_empty() {
                                messages.text("systemManager.tmux.unnamedWindow")
                            } else {
                                w.name.as_str()
                            };
                            let index = w.index;
                            let window_owner = sess.name.clone();
                            let attach = row_dispatch.clone();
                            let selector = format!("sp-tmux-window-{}-{}", sess.name, w.index);
                            div()
                                .id(SharedString::from(selector.clone()))
                                .debug_selector(move || selector.clone())
                                .pl(px(26.))
                                .pr(px(10.))
                                .py(px(10.))
                                .min_h(px(44.))
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .border_b_1()
                                .border_color(tokens.border.alpha(0.3))
                                .text_size(px(11.))
                                .text_color(fg)
                                .when(w.active, |el| {
                                    el.child(div().size(px(5.)).rounded_full().bg(tokens.primary))
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .truncate()
                                        .child(format!("#{} {name}", w.index)),
                                )
                                .child(
                                    div()
                                        .debug_selector({
                                            let id = format!(
                                                "sp-tmux-attach-window-{}-{index}",
                                                sess.name
                                            );
                                            move || id.clone()
                                        })
                                        .child(round_icon_btn(
                                            SharedString::from(format!(
                                                "sp-tmux-window-attach-{}-{index}",
                                                sess.name
                                            )),
                                            IconName::Play,
                                            RoundBtnTone::Default,
                                            tokens,
                                            move |_, w, cx| {
                                                attach(
                                                    SidePanelAction::SystemAttachTmuxWindow(
                                                        window_owner.clone(),
                                                        index,
                                                    ),
                                                    w,
                                                    cx,
                                                )
                                            },
                                        )),
                                )
                                .child(prompt_button(
                                    tokens,
                                    format!("sp-tmux-rename-window-{}-{}", sess.name, w.index),
                                    IconName::Pencil,
                                    messages.text("systemManager.tmux.renameWindow"),
                                    TmuxPrompt::RenameWindow(
                                        sess.name.clone(),
                                        w.index,
                                        w.name.clone(),
                                    ),
                                    busy,
                                    row_dispatch.clone(),
                                ))
                                .child(prompt_button(
                                    tokens,
                                    format!("sp-tmux-kill-window-{}-{}", sess.name, w.index),
                                    IconName::Trash,
                                    messages.text("systemManager.tmux.killWindow"),
                                    TmuxPrompt::KillWindow(
                                        sess.name.clone(),
                                        w.index,
                                        w.name.clone(),
                                    ),
                                    busy,
                                    row_dispatch.clone(),
                                ))
                        }))
                        .when(!loading && windows.is_empty(), |el| {
                            let text = record.and_then(|r| r.error.clone()).unwrap_or_else(|| {
                                messages.text("systemManager.tmux.noWindows").to_owned()
                            });
                            let selector = format!(
                                "sp-tmux-{}-{}",
                                if record.is_some_and(|r| r.error.is_some()) {
                                    "error"
                                } else {
                                    "empty"
                                },
                                sess.name
                            );
                            el.child(
                                div()
                                    .debug_selector(move || selector.clone())
                                    .px(px(12.))
                                    .py(px(8.))
                                    .border_b_1()
                                    .border_color(tokens.border.alpha(0.3))
                                    .child(text),
                            )
                        });
                    card.child(body)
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
        .child(panel_toolbar(
            tokens,
            filter_input,
            dispatch.clone(),
            Some(create_btn),
            false,
        ))
        .child(panel_meta_bar(
            tokens,
            messages.format(
                "systemManager.tmux.meta",
                &[("count", &count.to_string())],
            ),
            state.tmux_version.clone().unwrap_or_default(),
            MetaBottomPad::Seven,
        ))
        .child(
            div()
                .id("sp-sys-tmux-list")
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .when_some(state.tmux_error.clone(), |el, error| {
                    el.child(system_empty_state(
                        tokens,
                        IconName::Terminal,
                        error,
                        "",
                        Some((messages.text("history.action.retry"), dispatch.clone())),
                    ))
                })
                .when(count == 0 && state.tmux_error.is_none(), |el| {
                    let key = if state.loading {
                        "systemManager.common.loading"
                    } else {
                        "systemManager.tmux.empty"
                    };
                    el.child(system_empty_state(
                        tokens,
                        IconName::Terminal,
                        messages.text(key),
                        "",
                        None,
                    ))
                })
                .when_some(virtual_list, |el, list| el.child(list)),
        )
        .into_any_element()
}
