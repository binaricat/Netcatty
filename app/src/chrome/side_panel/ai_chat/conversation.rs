//! Tail paging and scroll following for the conversation viewport.
mod approvals;
pub(super) use approvals::render_gate_approval_card;
mod jump_menu;
pub(super) mod dialogue_find;
use jump_menu::jump_menu;
mod windowing;
mod answer_input;
#[cfg(all(test,feature="ui-tests"))]
mod answer_tests;
use super::*;
use crate::ui_bridge::{ResizeLayoutGlobal, ResizeTarget};
use std::borrow::Cow;
use std::time::{Duration, Instant};

const PAGE: usize = 50;
const NAV_SIZE: f32 = 28.;
const NAV_INSET: f32 = 5.;

#[derive(Default)]
pub(super) struct Transcript {
    pub(super) find: Option<dialogue_find::Find>,
    session: Option<String>,
    visible: usize,
    measurements: windowing::Measurements,
    forks: windowing::Forks,
    bottom: BottomFollow,
    text_focus: Option<FocusHandle>,
    pub(super) menu_open: bool,
    pub(super) pinned: Option<String>,
    pending_jump: bool,
    animation: Option<(Instant, Pixels)>,
    release_at: Option<Instant>,
    left_bottom: bool,
    approval_scroll: approvals::ApprovalScrollState,
}

impl Transcript {
    pub(super) fn release_layout(&mut self) {
        self.measurements = Default::default();
        self.forks = Default::default();
    }
}

mod follow;
use follow::BottomFollow;

fn job_result_alert(call: &LiveToolCall) -> bool {
    if call.status != AiToolCallStatus::Completed
        || call.result_in_separate_row
        || !matches!(call.tool_name.as_str(), "terminal_start" | "terminal_poll" | "terminal_stop")
    {
        return false;
    }
    call.output
        .as_deref()
        .is_some_and(netcatty_catty_core::harness_state::is_tool_result_error_str)
}

pub(super) fn display_messages(messages: &[LiveChatMessage]) -> Vec<Cow<'_, LiveChatMessage>> {
    let mut display = Vec::<Cow<'_, LiveChatMessage>>::with_capacity(messages.len());
    for message in messages {
        let mut row = Cow::Borrowed(message);
        for (i, call) in message.tool_calls.iter().enumerate() {
            if job_result_alert(call) {
                row.to_mut().tool_calls[i].status = AiToolCallStatus::Error;
            }
        }
        if row.role == AiMessageRole::Tool {
            if let Some(group) = display.last_mut().filter(|m| m.role == AiMessageRole::Tool) {
                for (index, mut call) in row.into_owned().tool_calls.into_iter().enumerate() {
                    call.display_owner = Some((message.id.clone(), index));
                    group.to_mut().tool_calls.push(call);
                }
                continue;
            }
        }
        if row.role == AiMessageRole::Assistant
            && !row.streaming
            && row.error.is_none()
            && row.iteration_limit.is_none()
            && (row.tool_calls.iter().any(|tc| {
                tc.tool_name == "terminal_execute" && tc.status == AiToolCallStatus::Cancelled
            }) || (row.tool_calls.is_empty()
                && !row.content.is_empty()
                && display.last().is_some_and(|prev| {
                    prev.role == AiMessageRole::Tool
                        && prev.tool_calls.iter().any(|tc| tc.tool_name == "terminal_execute")
                })))
        {
            row.to_mut().token_usage.get_or_insert_with(AiTokenUsage::default);
        }
        display.push(row);
    }
    let Some(index) = display.iter().rposition(|m| m.role != AiMessageRole::Tool) else {
        return display;
    };
    let has_trailing_results = index + 1 < display.len();
    let message = &mut display[index];
    // The first result completes the assistant row. Stop only interrupts the remaining calls.
    let interrupted_batch = has_trailing_results
        && message.execution_status == Some("completed")
        && message.tool_calls.iter().any(|call| call.result_in_separate_row)
        && message.tool_calls.iter().any(|call| call.status == AiToolCallStatus::Cancelled);
    if message.role == AiMessageRole::Assistant
        && (interrupted_batch || message.tool_calls.iter().any(|call| {
            !call.result_in_separate_row
                && matches!(
                    call.status,
                    AiToolCallStatus::Running
                        | AiToolCallStatus::PendingApproval
                        | AiToolCallStatus::Approved
                        | AiToolCallStatus::Denied
                )
        }))
    {
        let message = message.to_mut();
        let mut pending = LiveChatMessage::new(
            AiMessageRole::Assistant,
            format!("pending-{}", message.id),
            String::new(),
        );
        pending.tool_group_expanded = message.tool_group_expanded;
        pending.streaming = !interrupted_batch && message.content.is_empty() && message.thinking.is_none();
        if pending.streaming {
            message.streaming = false;
        }
        let mut target_reviews = Vec::new();
        for (i, mut call) in std::mem::take(&mut message.tool_calls).into_iter().enumerate() {
            if !call.result_in_separate_row {
                call.display_owner = Some((message.id.clone(), i));
                if is_plan_review_call(&call) {
                    continue;
                }
                if call.tool_name == "netcatty/jobStart" && call.status == AiToolCallStatus::PendingApproval {
                    let mut standalone = LiveChatMessage::new(
                        AiMessageRole::Tool,
                        format!("job-target-{}", call.id),
                        String::new(),
                    );
                    standalone.tool_group_expanded = true;
                    standalone.streaming = pending.streaming;
                    pending.streaming = false;
                    standalone.tool_calls.push(call);
                    target_reviews.push(standalone);
                } else {
                    pending.tool_calls.push(call);
                }
            }
        }
        if !pending.tool_calls.is_empty() {
            display.push(Cow::Owned(pending));
        }
        display.extend(target_reviews.into_iter().map(Cow::Owned));
    }
    display
}

pub(super) fn plan_review_text(call: &LiveToolCall) -> Option<String> {
    let parsed = serde_json::from_str::<serde_json::Value>(&call.command).ok()?;
    parsed.get("plan").and_then(|v| v.as_str()).map(str::to_owned)
}

pub(super) fn is_plan_review_call(call: &LiveToolCall) -> bool {
    if call.tool_name.starts_with("plugin_") || call.status != AiToolCallStatus::PendingApproval {
        return false;
    }
    if call.tool_name == "ExitPlanMode" {
        return true;
    }
    if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&call.command) {
        if parsed.get("interactionKind").and_then(|v| v.as_str()) == Some("plan-review")
            || parsed.get("plan").and_then(|v| v.as_str()).is_some()
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod job_cards;

pub(super) fn render(
    session: Option<&str>,
    key: &PanelKey,
    t: &UiTokens,
    rt: Arc<Mutex<LiveAiPanelRuntime>>,
    scroll: ScrollHandle,
    resume: Option<Rc<dyn Fn(&mut App)>>,
    open_snippets: Option<netcatty_chat_ui::ai::tool_artifacts::VaultArtifactNavigate>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let t = *t;
    let measured_width = scroll.bounds().size.width;
    let highlighted = rt.lock().transcript.find.as_ref().and_then(|find| find.active_id()).map(str::to_owned);
    let measured_limit = scroll.max_offset().y;
    let was_at_bottom = measured_limit + scroll.offset().y <= px(70.);
    let resizing = ResizeLayoutGlobal::snapshot(window.window_handle().window_id(), cx)
        .active_drag
        .is_some_and(|drag| {
            matches!(drag.target, ResizeTarget::SidePanelLeft | ResizeTarget::SidePanelRight)
        });
    let now = cx.background_executor().now();
    let pending_gate =
        netcatty_transport::ai::approval_gate::global_approval_gate().pending_approvals();
    let pending_targets = approvals::approval_targets_map(&pending_gate);
    let standalone_mcp = netcatty_transport::ai::approval_gate::select_standalone_mcp_approvals(
        &pending_gate,
        session,
    );
    let (
        hidden,
        following,
        follow_frame,
        target,
        approval_scroll_exec,
        menu_open,
        selected,
        resize_anchor,
        snapshot,
        forkable,
        codex_plan,
    ) = {
        let mut view = rt.lock();
        let streaming = view.is_streaming();
        let forkable = if streaming {
            Default::default()
        } else {
            view.active_record().map(|r| view.transcript.forks.for_record(&r)).unwrap_or_default()
        };
        let LiveAiPanelRuntime { reply, transcript: state, .. } = &mut *view;
        let messages = display_messages(&reply.messages);
        let rendered_pending_ids = approvals::rendered_pending_tool_call_ids(&messages);
        let codex_plan = netcatty_transport::ai::approval_gate::build_codex_approval_render_plan(
            &pending_gate,
            &rendered_pending_ids,
            session,
        );
        let different = state.session.as_deref() != session;
        let initial = different || state.visible == 0;
        if initial {
            state.bottom = BottomFollow::default();
            state.bottom.locked = true;
            state.session = session.map(str::to_owned);
            state.visible = PAGE;
            state.menu_open = false;
            state.pinned = None;
            state.pending_jump = false;
            state.animation = None;
            state.release_at = None;
            state.left_bottom = false;
            state.approval_scroll.reset();
        }
        let explicit_scroll_id = reply.pending_approval_scroll_id.take();
        if let Some(entered) = state.approval_scroll.observe_pending(
            &messages,
            explicit_scroll_id,
            &codex_plan.by_item_id,
            &codex_plan.standalone,
            &standalone_mcp,
        ) {
            // Entering pending approval overrides any prior jump pin and reveals the card (`06b-039`).
            state.pinned = None;
            state.pending_jump = false;
            state.animation = None;
            if let approvals::ApprovalScrollTarget::Row(idx) = entered {
                state.visible = state.visible.max(messages.len().saturating_sub(idx));
            }
        }
        let target = state
            .pinned
            .as_ref()
            .and_then(|id| messages.iter().position(|m| &m.id == id));
        if let Some(index) = target {
            state.visible = state.visible.max(messages.len() - index);
            if !was_at_bottom {
                state.left_bottom = true;
                state.release_at = None;
            } else if state.pending_jump || state.animation.is_some() || streaming {
                state.release_at = None;
            } else if state.left_bottom || state.release_at.is_some_and(|deadline| deadline <= now)
            {
                state.pinned = None;
                state.release_at = None;
                state.bottom.locked = true;
            } else if state.release_at.is_none() {
                let grace = Duration::from_millis(100);
                state.release_at = Some(now + grace);
                let timer = cx.background_executor().timer(grace);
                window
                    .spawn(cx, async move |cx| {
                        timer.await;
                        let _ = cx.update(|w, _| w.refresh());
                    })
                    .detach();
            }
        }
        if state.pending_jump {
            state.approval_scroll.cancel();
        }
        let approval_scroll_exec = state.approval_scroll.pending_target;
        let follow_frame = if approval_scroll_exec.is_some() {
            false
        } else if initial {
            scroll.scroll_to_bottom();
            true
        } else {
            state.bottom.advance(&scroll, now, cx.reduce_motion(), state.pinned.is_some())
        };
        let jump = if std::mem::take(&mut state.pending_jump) {
            // A jump may expose turns that the preceding frame had not laid out.
            state.animation = Some((now, scroll.offset().y));
            window.on_next_frame(|w, _| w.refresh());
            None
        } else {
            target.zip(state.animation)
        };
        let hidden = messages.len().saturating_sub(state.visible);
        let reset = initial
            || state.bottom.selecting
            || state.animation.is_some()
            || approval_scroll_exec.is_some();
        let mut resize_anchor = None;
        if !reset && (resizing || state.measurements.resizing) {
            if state.bottom.locked {
                scroll.scroll_to_bottom();
            } else {
                resize_anchor = Some(scroll.logical_scroll_top());
            }
        }
        let snapshot = state.measurements.snapshot(
            messages, hidden, &scroll, window.rem_size(), reset, resizing,
        );
        (
            hidden,
            state.bottom.locked,
            follow_frame,
            jump,
            approval_scroll_exec,
            state.menu_open,
            state.pinned.clone(),
            resize_anchor,
            snapshot,
            forkable,
            codex_plan,
        )
    };
    if let Some((target, (started, from))) = target {
        let row = target - hidden + usize::from(hidden > 0);
        if let Some(item) = scroll.bounds_for_item(row) {
            let to = (scroll.bounds().top() - item.top()).clamp(-scroll.max_offset().y, px(0.));
            let progress = (now.saturating_duration_since(started).as_secs_f32() / 0.25).min(1.);
            let done = cx.reduce_motion() || from == to || progress >= 1.;
            let next = if done {
                to
            } else {
                from + (to - from) * (1. - (1. - progress).powi(3))
            };
            scroll.set_offset(point(scroll.offset().x, next));
            if done {
                rt.lock().transcript.animation = None;
            }
        }
        window.on_next_frame(|w, _| w.refresh());
    }
    let label = netcatty_ui::i18n::Messages::current(cx);
    let unavailable: SharedString = label.text("ai.chat.attachmentContentUnavailable").into();
    let previous = rt.clone();
    let wheel = rt.clone();
    let press = rt.clone();
    let release = rt.clone();
    let release_outside = rt.clone();
    let measured_scroll = scroll.clone();
    let approval_view = rt.clone();
    let wheel_scroll = scroll.clone();
    let handle = scroll.clone();
    let rows = snapshot.into_iter().enumerate().map(|(index, row)| {
        let i = hidden + index;
        let shell = div()
            .id(SharedString::from(format!("ai-message-{}", row.id())))
            .debug_selector(move || format!("ai-message-row-{i}"))
            .when(highlighted.as_deref() == Some(row.id()), |row| row.bg(t.primary.alpha(0.10)).rounded(px(6.)))
            .w_full()
            .min_w_0()
            .flex_shrink_0();
        match row {
            windowing::Row::Spacer(_, height) => shell.h(height).into_any_element(),
            windowing::Row::Message(m) => shell.child(render_message_row(
                i, &m, forkable.contains(&m.id), resume.clone(), label, &t, rt.clone(),
                unavailable.clone(), session.unwrap_or_default(), key, open_snippets.as_ref(),
                &codex_plan.by_item_id, &pending_targets,
                window, cx,
            )).into_any_element(),
        }
    }).collect::<Vec<_>>();
    let text_focus = rt
        .lock()
        .transcript
        .text_focus
        .get_or_insert_with(|| cx.focus_handle())
        .clone();
    let compaction = {
        let view = rt.lock();
        if view.compacting {
            Some("ai.chat.compactingContext")
        } else {
            view.reply.compaction_status
        }
    };
    let scroll_area = div()
        .id("sp-ai-messages-scroll")
        .track_focus(&text_focus)
        .tab_stop(false)
        .on_action(|_: &gpui_kit::base::input::Copy, w, cx| {
            let selected = gpui_kit::base::TextSelection::selected_text(w, cx);
            if selected.is_empty() {
                cx.propagate();
            } else {
                cx.write_to_clipboard(ClipboardItem::new_string(selected));
            }
        })
        .debug_selector(|| "ai-messages-scroll".into())
        .role(Role::Log)
        .track_scroll(&scroll)
        .size_full()
        .overflow_y_scroll()
        // Keep the same text width and reserve the right gutter for both jump buttons.
        .pl(px(16.))
        .pr(px(NAV_SIZE + 2. * NAV_INSET))
        .py(px(8.))
        .flex()
        .flex_col()
        .gap(px(6.))
        .capture_any_mouse_down(move |event, w, cx| {
            if event.button == MouseButton::Left {
                let selectable =
                    gpui_kit::base::TextSelection::is_selectable_at(event.position, w, cx);
                press.lock().transcript.bottom.selecting = selectable;
                if selectable {
                    text_focus.focus(w, cx);
                }
            }
        })
        .capture_any_mouse_up(move |event, w, _| {
            if event.button == MouseButton::Left
                && std::mem::take(&mut release.lock().transcript.bottom.selecting)
            {
                w.refresh();
            }
        })
        .on_mouse_up_out(MouseButton::Left, move |_, w, _| {
            if std::mem::take(&mut release_outside.lock().transcript.bottom.selecting) {
                w.refresh();
            }
        })
        .on_scroll(move |event, _, _| {
            let mut view = wheel.lock();
            view.transcript.bottom.wheel(
                event.delta.pixel_delta(px(16.)).y,
                wheel_scroll.max_offset().y,
            );
            view.transcript.animation = None;
            view.transcript.pending_jump = false;
            view.transcript.approval_scroll.cancel();
        })
        .when(hidden > 0, |el| {
            el.child(
                div()
                    .id("ai-load-earlier")
                    .focusable()
                    .tab_index(0)
                    .role(Role::Button)
                    .debug_selector(|| "ai-load-earlier".into())
                    .w_full()
                    .text_center()
                    .py(px(8.))
                    .flex_shrink_0()
                    .text_size(px(12.))
                    .cursor_pointer()
                    .text_color(t.muted_foreground.alpha(0.5))
                    .hover(move |s| s.text_color(t.muted_foreground))
                    .on_click(move |_, w, _| {
                        let mut view = previous.lock();
                        view.transcript.visible += PAGE;
                        let size = handle.max_offset().y;
                        let offset = handle.offset();
                        let scroll = handle.clone();
                        w.on_next_frame(move |w, _| {
                            scroll.set_offset(point(
                                offset.x,
                                offset.y - (scroll.max_offset().y - size),
                            ));
                            w.refresh();
                        });
                        w.refresh();
                    })
                    .child(
                        label
                            .text("ai.chat.loadEarlierMessages")
                            .replace("{n}", &hidden.to_string()),
                    ),
            )
        })
        .children(rows)
        .children(
            standalone_mcp
                .iter()
                .enumerate()
                .map(|(idx, (approval_id, req))| {
                    approvals::render_gate_approval_card(
                        SharedString::from(format!("sp-ai-mcp-approval-{idx}")),
                        approval_id,
                        req,
                        &req.tool_name,
                        label,
                        rt.clone(),
                        &t,
                    )
                })
                .collect::<Vec<_>>(),
        )
        .children({
            let pending_plans: Vec<(String, String)> = rt
                .lock()
                .reply
                .messages
                .iter()
                .flat_map(|m| m.tool_calls.iter())
                .filter(|tc| is_plan_review_call(tc))
                .map(|tc| (tc.id.clone(), plan_review_text(tc).unwrap_or_default()))
                .collect();
            pending_plans
                .into_iter()
                .map(|(tc_id, plan_text)| {
                    let rt_keep = rt.clone();
                    let id_keep = tc_id.clone();
                    let rt_ok = rt.clone();
                    let id_ok = tc_id.clone();
                    netcatty_chat_ui::ai::ai_plan_review_card(
                        netcatty_chat_ui::ai::AiPlanReviewProps {
                            id: tc_id.into(),
                            plan_text: plan_text.into(),
                            on_keep_planning: Box::new(move |_, _, cx| {
                                super::resolve_tool_approval(
                                    &rt_keep,
                                    &id_keep,
                                    super::ToolApprovalDecision::Reject,
                                );
                                cx.refresh_windows();
                            }),
                            on_approve: Box::new(move |_, _, cx| {
                                super::resolve_tool_approval(
                                    &rt_ok,
                                    &id_ok,
                                    super::ToolApprovalDecision::ApproveOnce,
                                );
                                cx.refresh_windows();
                            }),
                        },
                        label,
                        &t,
                    )
                })
                .collect::<Vec<_>>()
        })
        .children(
            codex_plan
                .standalone
                .iter()
                .enumerate()
                .map(|(idx, entry)| {
                    approvals::render_gate_approval_card(
                        SharedString::from(format!("sp-ai-codex-standalone-{idx}")),
                        &entry.approval_id,
                        &entry.request,
                        &entry.request.tool_name,
                        label,
                        rt.clone(),
                        &t,
                    )
                })
                .collect::<Vec<_>>(),
        )
        .children({
            let pending_codex: Vec<_> = {
                let guard = rt.lock();
                guard
                    .reply
                    .pending_codex_inputs
                    .iter()
                    .map(|p| {
                        let qs_check: Vec<(String, bool)> = p
                            .questions
                            .iter()
                            .map(|q| (q.id.clone(), q.is_secret))
                            .collect();
                        let complete =
                            netcatty_chat_ui::ai::codex_user_input_is_complete(&qs_check, &p.values);
                        let questions = p
                            .questions
                            .iter()
                            .map(|q| netcatty_chat_ui::ai::AiCodexUserInputQuestionView {
                                id: q.id.clone().into(),
                                header: q.header.clone().map(Into::into),
                                question: q.question.clone().into(),
                                options: q
                                    .options
                                    .iter()
                                    .map(|o| netcatty_chat_ui::ai::AiCodexUserInputOptionView {
                                        label: o.label.clone().into(),
                                        description: o.description.clone().map(Into::into),
                                    })
                                    .collect(),
                                is_other: q.is_other,
                                is_secret: q.is_secret,
                                selected_value: p
                                    .values
                                    .get(&q.id)
                                    .cloned()
                                    .unwrap_or_default()
                                    .into(),
                                input_slot: None,
                            })
                            .collect::<Vec<_>>();
                        (p.interaction_id.clone(), questions, p.auto_resolution_ms, complete)
                    })
                    .collect()
            };
            pending_codex
                .into_iter()
                .map(|(interaction_id, questions, auto_resolution_ms, complete)| {
                    let rt_sel = rt.clone();
                    let id_sel = interaction_id.clone();
                    let rt_skip = rt.clone();
                    let id_skip = interaction_id.clone();
                    let rt_sub = rt.clone();
                    let id_sub = interaction_id.clone();
                    netcatty_chat_ui::ai::ai_codex_user_input_card(
                        netcatty_chat_ui::ai::AiCodexUserInputProps {
                            interaction_id: interaction_id.into(),
                            questions,
                            auto_resolution_ms,
                            complete,
                            on_select_option: Some(std::rc::Rc::new(move |q_id, val, _, cx| {
                                rt_sel.lock().select_codex_user_input_option(
                                    &id_sel,
                                    q_id.as_ref(),
                                    val.to_string(),
                                );
                                cx.refresh_windows();
                            })),
                            on_skip: Box::new(move |_, _, cx| {
                                rt_skip.lock().skip_codex_user_input(&id_skip);
                                cx.refresh_windows();
                            }),
                            on_submit: Box::new(move |_, _, cx| {
                                rt_sub.lock().submit_codex_user_input(&id_sub);
                                cx.refresh_windows();
                            }),
                        },
                        label,
                        &t,
                    )
                })
                .collect::<Vec<_>>()
        })
        .children({
            let pending_elicit: Vec<_> = {
                let guard = rt.lock();
                guard
                    .reply
                    .pending_elicitations
                    .iter()
                    .map(|p| {
                        let complete = LiveAiPanelRuntime::elicitation_is_complete(p);
                        let fields = p
                            .fields
                            .iter()
                            .map(|f| netcatty_chat_ui::ai::AiElicitationFieldView {
                                id: f.id.clone().into(),
                                title: f.title.clone().into(),
                                description: f.description.clone().map(Into::into),
                                field_type: f.field_type.clone().into(),
                                required: f.required,
                                options: f
                                    .options
                                    .iter()
                                    .map(|o| netcatty_chat_ui::ai::AiElicitationOptionView {
                                        key: o.key.clone().into(),
                                        label: o.label.clone().into(),
                                    })
                                    .collect(),
                                selected_keys: p
                                    .values
                                    .get(&f.id)
                                    .cloned()
                                    .unwrap_or_default()
                                    .into_iter()
                                    .map(Into::into)
                                    .collect(),
                                validation_error: (p.values.contains_key(&f.id)
                                    && LiveAiPanelRuntime::elicitation_value(p, f).is_none())
                                    .then(|| label.format(
                                        "ai.codebuddy.elicitation.validation.invalidType",
                                        &[("field", f.title.as_str())],
                                    ).into()),
                                control_slot: f.options.is_empty().then(|| {
                                    answer_input::AnswerInput {
                                        runtime: Arc::downgrade(&rt),
                                        form: p.elicitation_id.clone(),
                                        field: f.id.clone(),
                                        initial: p.values.get(&f.id).and_then(|vs|vs.first()).cloned().unwrap_or_default(),
                                        title: f.title.clone(),
                                    }.into_any_element()
                                }),
                            })
                            .collect::<Vec<_>>();
                        (
                            p.elicitation_id.clone(),
                            p.source.clone(),
                            p.message.clone(),
                            fields,
                            complete,
                            p.submitting,
                            p.error.clone(),
                        )
                    })
                    .collect()
            };
            pending_elicit
                .into_iter()
                .map(|(elicit_id, source, message, fields, complete, submitting, error)| {
                    let rt_tog = rt.clone();
                    let id_tog = elicit_id.clone();
                    let rt_can = rt.clone();
                    let id_can = elicit_id.clone();
                    let rt_dec = rt.clone();
                    let id_dec = elicit_id.clone();
                    let rt_acc = rt.clone();
                    let id_acc = elicit_id.clone();
                    netcatty_chat_ui::ai::ai_codebuddy_elicitation_card(
                        netcatty_chat_ui::ai::AiCodebuddyElicitationProps {
                            elicitation_id: elicit_id.into(),
                            source: source.map(Into::into),
                            message: message.map(Into::into),
                            fields,
                            complete,
                            submitting,
                            error: error.map(Into::into),
                            on_toggle_option: Some(std::rc::Rc::new(move |f_id, key, _, cx| {
                                rt_tog.lock().toggle_elicitation_option(
                                    &id_tog,
                                    f_id.as_ref(),
                                    key.to_string(),
                                );
                                cx.refresh_windows();
                            })),
                            on_cancel: Box::new(move |_, _, cx| {
                                rt_can.lock().respond_elicitation(
                                    &id_can,
                                    netcatty_transport::ElicitationAction::Cancel,
                                );
                                cx.refresh_windows();
                            }),
                            on_decline: Some(Box::new(move |_, _, cx| {
                                rt_dec.lock().respond_elicitation(
                                    &id_dec,
                                    netcatty_transport::ElicitationAction::Decline,
                                );
                                cx.refresh_windows();
                            })),
                            on_accept: Box::new(move |_, _, cx| {
                                rt_acc.lock().respond_elicitation(
                                    &id_acc,
                                    netcatty_transport::ElicitationAction::Accept,
                                );
                                cx.refresh_windows();
                            }),
                        },
                        label,
                        &t,
                    )
                })
                .collect::<Vec<_>>()
        })
        .when_some(compaction, |el, key| {
            el.child(div()
                .debug_selector(|| "ai-compaction-status".into())
                .flex_shrink_0().py(px(4.)).text_size(px(12.))
                .child(ai_shimmer_text("ai-compaction", label.text(key), &t)))
        });
    let jump = jump_menu(
        &rt.lock().reply.messages, rt.clone(), menu_open, selected.as_deref(), window, &t, label,
    );
    div()
        .on_children_prepainted(move |_, w, _| {
            // Rewrapping earlier rows moves the same message to a new pixel offset.
            let offset = measured_scroll.offset();
            if let Some(target) = approval_scroll_exec {
                // Nested card content can grow over several layouts. Stop once its
                // measured end settles, even if the approval is still pending.
                let limit = measured_scroll.max_offset().y;
                let y = match target {
                    approvals::ApprovalScrollTarget::Row(index) => {
                        let row = index.saturating_sub(hidden) + usize::from(hidden > 0);
                        measured_scroll.bounds_for_item(row).map_or(-limit, |item| {
                            (measured_scroll.bounds().bottom() - item.bottom()).clamp(-limit, px(0.))
                        })
                    }
                    approvals::ApprovalScrollTarget::Bottom => -limit,
                };
                let mut view = approval_view.lock();
                let reveal = &mut view.transcript.approval_scroll;
                if reveal.last_offset.replace(y) == Some(y) {
                    reveal.cancel();
                } else {
                    measured_scroll.set_offset(point(offset.x, y));
                    w.on_next_frame(|w, _| w.refresh());
                }
            }
            if let Some((index, inset)) = resize_anchor {
                if let Some(row) = measured_scroll.bounds_for_item(index) {
                    let inset = inset.max(px(1.) - row.size.height);
                    let y = measured_scroll.bounds().top() - row.top() + inset;
                    let y = y.clamp(-measured_scroll.max_offset().y, px(0.));
                    measured_scroll.set_offset(point(offset.x, y));
                }
            }
            if follow_frame
                || offset != measured_scroll.offset()
                || measured_limit != measured_scroll.max_offset().y
                || measured_width != measured_scroll.bounds().size.width
            {
                w.on_next_frame(|w, _| w.refresh());
            }
        })
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_hidden()
        .child(scroll_area)
        .when_some(jump, |el, menu| el.child(menu))
        .when(!was_at_bottom && !following, |el| {
            el.child(
                div()
                    .absolute()
                    .right(px(NAV_INSET))
                    .bottom(px(12.))
                    .child(
                        div()
                            .id("sp-ai-scroll-bottom")
                            .block_mouse_except_scroll()
                            // The window selection listener also sees presses above selectable text.
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                gpui_kit::base::GlobalState::suppress_text_selection(cx);
                            })
                            .focusable()
                            .tab_index(0)
                            .role(Role::Button)
                            .debug_selector(|| "ai-scroll-bottom".into())
                            .size(px(NAV_SIZE))
                            .rounded(px(RADIUS_FULL))
                            .border_1()
                            .border_color(t.border.alpha(0.4))
                            .bg(t.background.alpha(0.9))
                            .shadow(t.card_shadow())
                            .cursor_pointer()
                            .text_color(t.muted_foreground)
                            .hover(move |s| s.bg(t.muted).text_color(t.foreground))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(move |_, w, _| {
                                let mut view = rt.lock();
                                view.transcript.pinned = None;
                                view.transcript.animation = None;
                                view.transcript.pending_jump = false;
                                view.transcript.release_at = None;
                                view.transcript.bottom.locked = true;
                                w.refresh();
                                w.on_next_frame(|w, _| w.refresh());
                            })
                            .child(Icon::new(IconName::ArrowDown).size(px(14.))),
                    ),
            )
        })
        .into_any_element()
}

#[cfg(test)]
#[path = "conversation_tests.rs"]
mod plan_review_tests;
