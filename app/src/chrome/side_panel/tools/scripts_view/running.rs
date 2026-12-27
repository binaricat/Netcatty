use super::super::*;
use crate::chrome::side_panel::state::ScriptRunItem;
use netcatty_ui::tokens::UiTokens;

struct RunningListState {
    layout: ListState,
    keys: Vec<(String, bool)>,
    session: Option<String>,
}

impl RunningListState {
    fn new() -> Self {
        Self {
            layout: ListState::new(0, ListAlignment::Top, px(240.0)),
            keys: Vec::new(),
            session: None,
        }
    }

    fn update(&mut self, next: Vec<(String, bool)>, session: &Option<String>) {
        if &self.session != session {
            self.layout.reset(next.len());
            self.keys = next;
            self.session.clone_from(session);
            return;
        }
        let prefix = self
            .keys
            .iter()
            .zip(&next)
            .take_while(|(a, b)| a == b)
            .count();
        let suffix = self.keys[prefix..]
            .iter()
            .rev()
            .zip(next[prefix..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        if prefix + suffix != self.keys.len() || prefix + suffix != next.len() {
            let new_len = next.len();
            self.layout
                .splice(prefix..self.keys.len() - suffix, new_len - prefix - suffix);
            self.keys = next;
        }
    }
}

fn render_run_row(
    run: &ScriptRunItem,
    tokens: &NetcattyTokens,
    ui: &UiTokens,
    messages: Messages,
    dispatch: SidePanelDispatcher,
) -> AnyElement {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.host_tree_row_hover;
    let focus_ring = tokens.ring;
    let accent_hover = tokens.accent.alpha(0.40);
    let rose: Hsla = rgb(ROSE_500).into();
    let emerald: Hsla = rgb(EMERALD_500).into();
    let stop_label = messages.text("scripts.running.stop");

    let is_active = matches!(
        run.status,
        ScriptRunStatus::Running | ScriptRunStatus::Paused
    );
    let label = if !run.name.trim().is_empty() {
        run.name.clone()
    } else if !run.snippet_id.trim().is_empty() {
        run.snippet_id.clone()
    } else {
        messages.text("scripts.running.unnamed").to_owned()
    };
    let status_key = match run.status {
        ScriptRunStatus::Running => "scripts.running.status.running",
        ScriptRunStatus::Paused => "scripts.running.status.paused",
        ScriptRunStatus::Completed => "scripts.running.status.completed",
        ScriptRunStatus::Stopped => "scripts.running.status.failed",
    };
    let mut meta_parts = vec![messages.text(status_key).to_owned()];
    if run.operations > 0 || is_active {
        meta_parts.push(messages.format(
            "scripts.running.operationsCount",
            &[("count", &run.operations.to_string())],
        ));
    }
    if is_active {
        if let Some((prog_label, current, total)) = run.progress.as_ref().filter(|(_, _, t)| *t > 0)
        {
            let display_label = if prog_label.trim().is_empty() {
                messages.text("scripts.running.progressFallback")
            } else {
                prog_label.as_str()
            };
            meta_parts.push(messages.format(
                "scripts.running.determinateProgress",
                &[
                    ("label", display_label),
                    ("current", &current.to_string()),
                    ("total", &total.to_string()),
                ],
            ));
        } else if !run.activity_label.trim().is_empty() {
            meta_parts.push(run.activity_label.clone());
        } else if let Some(waiting) = run.waiting_for.as_ref().filter(|w| !w.trim().is_empty()) {
            meta_parts.push(messages.format(
                "scripts.running.waitingFor",
                &[("pattern", waiting.as_str())],
            ));
        }
    }
    let elapsed = format_script_run_duration(run.started_at, run.ended_at);
    meta_parts.push(messages.format("scripts.running.elapsed", &[("elapsed", &elapsed)]));
    let meta_line = meta_parts.join(" · ");

    let view_logs_label = messages.text("scripts.running.viewLogs");
    let pause_label = messages.text(if run.status == ScriptRunStatus::Paused {
        "scripts.running.resume"
    } else {
        "scripts.running.pause"
    });

    let run_id_logs = run.id.clone();
    let run_id_logs_dbg = run.id.clone();
    let run_id_stop = run.id.clone();
    let run_id_stop_dbg = run.id.clone();
    let run_id_pause = run.id.clone();
    let run_id_pause_dbg = run.id.clone();
    let row_id_dbg = run.id.clone();
    let on_logs = dispatch.clone();
    let on_stop = dispatch.clone();
    let on_pause = dispatch;

    let status_icon = match run.status {
        ScriptRunStatus::Completed => Icon::new(IconName::Check).size(px(14.0)).text_color(emerald),
        ScriptRunStatus::Stopped => Icon::new(IconName::X).size(px(14.0)).text_color(rose),
        ScriptRunStatus::Running | ScriptRunStatus::Paused => {
            Icon::new(IconName::LoaderCircle)
                .size(px(14.0))
                .text_color(tokens.primary)
        }
    };

    let mut actions_row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .flex_shrink_0()
        .child(
            div()
                .id(SharedString::from(format!("sp-script-logs-tip-{}", run.id)))
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(view_logs_label).build(w, cx)
                })
                .child(
                    div()
                        .debug_selector(move || format!("sp-script-logs-{run_id_logs_dbg}"))
                        .child(
                            NcButton::new(SharedString::from(format!("sp-script-logs-{}", run.id)), ui)
                                .variant(NcButtonVariant::Ghost)
                                .size(NcButtonSize::IconXs)
                                .icon(IconName::FileText)
                                .icon_size(px(14.0))
                                .accessibility_label(view_logs_label)
                                .on_click(move |_, window, cx| {
                                    on_logs(
                                        SidePanelAction::ScriptsViewRunLogs(run_id_logs.clone()),
                                        window,
                                        cx,
                                    );
                                }),
                        ),
                ),
        );

    if run.status == ScriptRunStatus::Running || run.status == ScriptRunStatus::Paused {
        let pause_icon = if run.status == ScriptRunStatus::Paused {
            IconName::Play
        } else {
            IconName::Pause
        };
        actions_row = actions_row.child(
            div()
                .id(SharedString::from(format!("sp-script-pause-tip-{}", run.id)))
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(pause_label).build(w, cx)
                })
                .child(
                    div()
                        .debug_selector(move || format!("sp-script-pause-{run_id_pause_dbg}"))
                        .child(
                            NcButton::new(
                                SharedString::from(format!("sp-script-pause-{}", run.id)),
                                ui,
                            )
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::IconXs)
                            .icon(pause_icon)
                            .icon_size(px(14.0))
                            .accessibility_label(pause_label)
                            .on_click(move |_, window, cx| {
                                on_pause(
                                    SidePanelAction::ScriptsTogglePauseRun(run_id_pause.clone()),
                                    window,
                                    cx,
                                );
                            }),
                        ),
                ),
        );
    }

    if is_active {
        actions_row = actions_row.child(
            div()
                .id(SharedString::from(format!("sp-script-stop-tip-{}", run.id)))
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(stop_label).build(w, cx)
                })
                .child(
                    div()
                        .id(SharedString::from(format!("sp-script-stop-{}", run.id)))
                        .debug_selector(move || format!("sp-script-stop-{run_id_stop_dbg}"))
                        .role(Role::Button)
                        .aria_label(stop_label)
                        .focusable()
                        .tab_index(0)
                        .focus_visible(move |style| style.border_1().border_color(focus_ring))
                        .w(px(28.0))
                        .h(px(28.0))
                        .rounded(px(RADIUS_MD))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_color(rose)
                        .hover(move |s| s.bg(hover_bg).text_color(rose))
                        .on_click(move |_, window, cx| {
                            on_stop(
                                SidePanelAction::ScriptsStopRun(run_id_stop.clone()),
                                window,
                                cx,
                            );
                        })
                        .child(Icon::new(IconName::Square).size(px(14.0)).text_color(rose)),
                ),
        );
    }

    div()
        .id(SharedString::from(format!("sp-script-run-row-{}", run.id)))
        .debug_selector(move || format!("sp-script-run-row-{row_id_dbg}"))
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .px(px(8.0))
        .py(px(6.0))
        .rounded(px(6.0))
        .hover(move |s| s.bg(accent_hover))
        .child(status_icon)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(fg)
                        .truncate()
                        .child(label),
                )
                .child(
                    div()
                        .text_size(px(10.0))
                        .text_color(muted)
                        .truncate()
                        .child(meta_line),
                )
                .when_some(run.error.as_ref().filter(|e| !e.trim().is_empty()), |col, err| {
                    col.child(
                        div()
                            .text_size(px(10.0))
                            .text_color(rose)
                            .truncate()
                            .child(err.clone()),
                    )
                }),
        )
        .child(actions_row)
        .into_any_element()
}

pub(super) fn render_running_tab(
    tokens: &NetcattyTokens,
    state: &ScriptsPanelState,
    messages: Messages,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let muted = tokens.muted_foreground;
    let mut filtered_runs: Vec<ScriptRunItem> = state
        .runs
        .iter()
        .filter(|run| {
            state
                .focused_session_id
                .as_ref()
                .is_none_or(|sid| sid == &run.session_id)
        })
        .cloned()
        .collect();
    filtered_runs.sort_by(|a, b| {
        let rank = |status: ScriptRunStatus| match status {
            ScriptRunStatus::Running => 0u8,
            ScriptRunStatus::Paused => 1u8,
            ScriptRunStatus::Completed | ScriptRunStatus::Stopped => 2u8,
        };
        rank(a.status)
            .cmp(&rank(b.status))
            .then_with(|| b.started_at.cmp(&a.started_at))
    });

    let layout_keys: Vec<(String, bool)> = filtered_runs
        .iter()
        .map(|run| {
            (
                run.id.clone(),
                run.error.as_ref().is_some_and(|e| !e.trim().is_empty()),
            )
        })
        .collect();
    let list_entity = window.use_keyed_state(
        SharedString::from("sp-scripts-running-virtual"),
        cx,
        |_, _| RunningListState::new(),
    );
    let layout = list_entity.update(cx, |s, _| {
        s.update(layout_keys, &state.focused_session_id);
        s.layout.clone()
    });

    if filtered_runs.is_empty() {
        return div()
            .id("sp-scripts-running")
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .debug_selector(|| "sp-scripts-empty-runs".into())
                    .px(px(12.0))
                    .pt(px(30.0))
                    .pb(px(32.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(14.0))
                    .text_color(muted)
                    .child(messages.text("scripts.running.empty")),
            )
            .into_any_element();
    }

    let runs = std::rc::Rc::new(filtered_runs);
    let palette = *tokens;
    let ui = to_ui_tokens(tokens);
    div()
        .id("sp-scripts-running")
        .flex_1()
        .min_h_0()
        .w_full()
        .py(px(4.0))
        .flex()
        .flex_col()
        .child(
            gpui_kit::list(layout, move |ix, _, _| {
                render_run_row(&runs[ix], &palette, &ui, messages, dispatch.clone())
            })
            .flex_1()
            .min_h_0()
            .w_full(),
        )
        .into_any_element()
}
