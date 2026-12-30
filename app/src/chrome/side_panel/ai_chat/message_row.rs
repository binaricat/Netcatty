use super::*;

pub(super) fn render_message_row(
    idx: usize,
    msg: &LiveChatMessage,
    can_fork: bool,
    resume: Option<Rc<dyn Fn(&mut App)>>,
    labels: netcatty_ui::i18n::Messages,
    ui: &UiTokens,
    rt_arc: Arc<Mutex<LiveAiPanelRuntime>>,
    unavailable_text: SharedString,
    session:&str, key:&PanelKey, open_snippets: Option<&netcatty_chat_ui::ai::tool_artifacts::VaultArtifactNavigate>,
    codex_by_item_id: &HashMap<String, Vec<netcatty_transport::ai::approval_gate::CodexApprovalRenderEntry>>,
    pending_targets: &HashMap<String, netcatty_chat_ui::ai::AiApprovalTarget>,
    window:&mut Window,cx:&mut App,
) -> AnyElement {
    if msg.role == AiMessageRole::User {
        return ai_user_bubble(msg.content.clone(), &msg.files.iter().map(ChatFile::chip).collect::<Vec<_>>(),msg.id.clone().into(),unavailable_text,Rc::new(move |name,image,svg,window,cx|{
            rt_arc.lock().preview=Some(image_preview::ImagePreview::new(name,image,svg,window,cx));cx.refresh_windows();
        }), ui);
    }

    let group=SharedString::from(format!("ai-reply-actions-{}",msg.id));
    let mut stack = div().debug_selector(move||format!("ai-assistant-content-{idx}")).group(group.clone()).w_full().min_w_0().flex().flex_col().gap(px(6.0));

    // 1. Borderless ThinkingBlock (`ThinkingBlock.tsx`) with 60fps ShimmerText when streaming
    if let Some(thinking) = msg.thinking.as_ref() {
        let rt_t = rt_arc.clone();
        let mid = msg.id.clone();
        let thinking_streaming=msg.streaming&&msg.content.is_empty();
        let (scroll,rotate_from)=thinking::presentation(format!("thinking-scroll:{}:{session}:{}",session.len(),msg.id),thinking.len(),msg.thinking_expanded,thinking_streaming,window,cx);
        let elapsed = msg.thinking_elapsed_ms.or_else(|| {
            msg.thinking_started_at
                .map(|started| started.elapsed().as_millis() as u64)
        });
        stack = stack.child(ai_thinking_block(
            SharedString::from(format!("sp-ai-think-{idx}")),
            AiThinkingBlockProps {
                thinking: thinking.clone().into(),
                elapsed_ms: elapsed,scroll,rotate_from,labels,
                is_streaming: thinking_streaming,
                expanded: msg.thinking_expanded,
                on_toggle: Some(Rc::new(move |cx| {
                    let mut g = rt_t.lock();
                    if let Some(m) = g.reply.messages.iter_mut().find(|m| m.id == mid) {
                        m.thinking_expanded = !m.thinking_expanded;
                    }
                    drop(g);
                    cx.refresh_windows();
                })),
            },
            ui,
        ));
    }

    // 2. AgentActivityGroup & Token usage strip (`AgentActivityGroup.tsx`)
    if netcatty_chat_ui::ai::has_visible_activities(&msg.activities) || msg.token_usage.is_some() {
        let rt_a = rt_arc.clone();
        let mid = msg.id.clone();
        let activity = ai_activity_group(
            SharedString::from(format!("sp-ai-act-{idx}")),
            &msg.activities,
            msg.token_usage,
            msg.activities_expanded,
            labels,
            Some(Rc::new(move |cx| {
                let mut g = rt_a.lock();
                if let Some(m) = g.reply.messages.iter_mut().find(|m| m.id == mid) {
                    m.activities_expanded = !m.activities_expanded;
                }
                drop(g);
                cx.refresh_windows();
            })),
            ui,
        );
        stack = if msg.token_usage.is_some() && msg.activities.is_empty() && !msg.tool_calls.is_empty() {
            stack.child(div().line_height(px(13.33)).child(activity))
        } else {
            stack.child(activity)
        };
    }

    // 4. Borderless Markdown assistant reply (`TextView::markdown().stream_fade()`)
    let (reply,offers)=if msg.role==AiMessageRole::Assistant && !msg.streaming && msg.content.contains("netcatty-file"){delivered_files::render(&msg.content,&msg.id,session,idx,ui,window,cx)}else{(msg.content.clone().into(),Vec::new())};
    if !reply.trim().is_empty() {
        stack = stack.child(ai_markdown_reply(
            SharedString::from(format!("sp-ai-reply-{idx}")),
            AiMarkdownReplyProps {
                markdown: reply,
                export_table: table_files::export,
                on_link: markdown_link::handler(key.clone(),session.to_owned()),
                is_streaming: msg.streaming,
                on_copy_code: Some(Arc::new(|code, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(code.to_string()));
                })),
                on_run_code: None,
                on_fork: None,
            },
            ui,
            window,
            cx,
        ));
    }

    stack=stack.children(offers);
    // 5. Shimmering status text (`ChatMessageList.tsx:865-871`)
    if let Some(status) = msg.status_text.as_ref() {
        stack = stack.child(
            ai_shimmer_text(
                SharedString::from(format!("sp-ai-status-{idx}")),
                status.clone(),
                ui,
            )
            .text_size(px(12.0)),
        );
    }

    // 6. Real ToolCall cards / ToolCallGroup / Artifact Routing (`ChatMessageList.tsx:590-737`)
    if msg.tool_calls.iter().any(|call| !call.result_in_separate_row) {
        let approval = msg.tool_calls.iter().find(|tc| {
            msg.tool_group_expanded && tc.status == AiToolCallStatus::PendingApproval && matches!(tc.tool_name.as_str(), "terminal_execute" | "terminal_start" | "netcatty/jobStart")
        }).and_then(|tc| {
            let key = if tc.tool_name == "netcatty/jobStart" { "target" } else { "sessionId" };
            let target = rt_arc.lock().reply.approvals.get(&tc.id)?.1[key]
                .as_str()?.to_owned();
            let key = SharedString::from(format!("terminal-approval:{session}:{}:{}", msg.id, tc.id));
            Some((&tc.id, SharedString::from(target), terminal_approval_focus(key, window, cx)))
        });
        let mut previews = Vec::new();
        let visible_calls: Vec<(usize, usize, &LiveToolCall)> = msg
            .tool_calls
            .iter()
            .enumerate()
            .filter(|(_, call)| !call.result_in_separate_row && !conversation::is_plan_review_call(call))
            .filter(|(index, call)| {
                if let Some(view) = plugin_cards::history::preview(&rt_arc, msg, call, (idx, *index), ui, window, cx) {
                    previews.push(view);
                    false
                } else {
                    true
                }
            })
            .enumerate()
            .map(|(tc_idx, (source_index, tc))| (tc_idx, source_index, tc))
            .collect();

        let mut build_tool_card = |tc_idx: usize, source_index: usize, tc: &LiveToolCall| -> AnyElement {
            let (mid, index) = tc
                .display_owner
                .clone()
                .unwrap_or_else(|| (msg.id.clone(), source_index));
            let mid_expand = mid.clone();
            let mid_copy = mid.clone();
            let tcid_rej = tc.id.clone();
            let tcid_once = tc.id.clone();
            let tcid_all = tc.id.clone();
            let rt_tog = rt_arc.clone();
            let rt_exp = rt_arc.clone();
            let rt_copy = rt_arc.clone();
            let rt_rej = rt_arc.clone();
            let rt_once = rt_arc.clone();
            let rt_all = rt_arc.clone();
            let cap_id = netcatty_transport::ai::permission_grants::resolve_capability_id(&tc.tool_name);
            let allow_always = tc.tool_name != "netcatty/jobStart" && !netcatty_transport::ai::permission_grants::is_fresh_approval_only_capability(
                Some(&cap_id),
            );
            let copy_text = tc
                .frozen_review_command
                .clone()
                .or_else(|| netcatty_chat_ui::ai::extract_tool_call_display_command(&tc.command))
                .unwrap_or_else(|| tc.command.clone());

            let local_output = if tc.expanded && tc.tool_name == "terminal_poll"
                && (msg.tool_calls.len() == 1 || msg.tool_group_expanded)
            {
                let cards = rt_arc.lock().reply.poll_cards.clone();
                tc.output.as_deref().and_then(|out| {
                    let (text, expiry) = cards.display(session, &mid, out)?;
                    // The row owns the waiter, never the raw text or the job.
                    let key = SharedString::from(format!("poll-expiry:{mid}:{index}"));
                    window.use_keyed_state(key, cx, |window, cx| {
                        window.spawn(cx, async move |cx| {
                            expiry.cancelled().await;
                            let _ = cx.update(|window, _| window.refresh());
                        })
                    });
                    Some(poll_selection::render(text, rt_arc.clone(), session, mid.clone(), index, labels, window, cx))
                })
            } else {
                None
            };
            let card_options = netcatty_chat_ui::ai::AiToolCallCardOptions {
                approval_target: pending_targets.get(&tc.id).cloned(),
                ..Default::default()
            };
            let card = netcatty_chat_ui::ai::ai_tool_call_card_with_options(
                SharedString::from(format!("sp-ai-tc-{idx}-{tc_idx}")),
                AiToolCallCardProps {
                    labels,
                    command_summary: tc.command.clone().into(),
                    frozen_review_command: tc.frozen_review_command.clone().map(Into::into),
                    tool_name: Some(tc.tool_name.clone().into()),
                    output: tc.card_output(),
                    poll_view: local_output,
                    approval_hint: Some(labels.text("ai.chat.toolApprovalHint").into()),
                    terminal_approval: approval.as_ref().filter(|(id, _, _)| *id == &tc.id)
                        .map(|(_, target, focus)| (target.clone(), focus.clone())),
                    status: tc.status,
                    expanded: tc.expanded,
                    command_expanded: tc.command_expanded,
                    command_copied: tc.command_copied,
                    on_toggle: Some(Box::new(move |_, _, cx| {
                        let mut g = rt_tog.lock();
                        if let Some(m) = g.reply.messages.iter_mut().find(|m| m.id == mid) {
                            if let Some(call) = m.tool_calls.get_mut(index) {
                                call.expanded = !call.expanded;
                            }
                        }
                        drop(g);
                        cx.refresh_windows();
                    })),
                    on_toggle_command_expand: Some(Box::new(move |_, _, cx| {
                        let mut g = rt_exp.lock();
                        if let Some(m) = g.reply.messages.iter_mut().find(|m| m.id == mid_expand) {
                            if let Some(call) = m.tool_calls.get_mut(index) {
                                call.command_expanded = !call.command_expanded;
                                if call.status == AiToolCallStatus::PendingApproval {
                                    netcatty_transport::ai::approval_gate::global_approval_gate()
                                        .cancel_approval_timeout(&call.id);
                                }
                            }
                        }
                        drop(g);
                        cx.refresh_windows();
                    })),
                    on_copy_command: Some(Box::new(move |_, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
                        {
                            let mut g = rt_copy.lock();
                            if let Some(m) = g.reply.messages.iter_mut().find(|m| m.id == mid_copy) {
                                if let Some(call) = m.tool_calls.get_mut(index) {
                                    call.command_copied = true;
                                }
                            }
                        }
                        cx.refresh_windows();
                        let rt_reset = rt_copy.clone();
                        let mid_reset = mid_copy.clone();
                        let timer = cx
                            .background_executor()
                            .timer(std::time::Duration::from_millis(1500));
                        window
                            .spawn(cx, async move |cx| {
                                timer.await;
                                {
                                    let mut g = rt_reset.lock();
                                    if let Some(m) =
                                        g.reply.messages.iter_mut().find(|m| m.id == mid_reset)
                                    {
                                        if let Some(call) = m.tool_calls.get_mut(index) {
                                            call.command_copied = false;
                                        }
                                    }
                                }
                                let _ = cx.update(|_, cx| cx.refresh_windows());
                            })
                            .detach();
                    })),
                    on_reject: Some(Box::new(move |_, _, cx| {
                        resolve_tool_approval(&rt_rej, &tcid_rej, ToolApprovalDecision::Reject);
                        cx.refresh_windows();
                    })),
                    on_approve_once: Some(Box::new(move |_, _, cx| {
                        if rt_once.lock().reply.stale_sftp(&tcid_once, cx) { return; }
                        resolve_tool_approval(&rt_once, &tcid_once, ToolApprovalDecision::ApproveOnce);
                        cx.refresh_windows();
                    })),
                    on_always_allow: allow_always.then(|| {
                        let cb: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)> =
                            Box::new(move |_, _, cx| {
                                if rt_all.lock().reply.stale_sftp(&tcid_all, cx) { return; }
                                resolve_tool_approval(
                                    &rt_all,
                                    &tcid_all,
                                    ToolApprovalDecision::AlwaysAllow,
                                );
                                cx.refresh_windows();
                            });
                        cb
                    }),
                },
                card_options,
                ui,
            );
            if approval.as_ref().is_some_and(|(id, _, _)| *id == &tc.id) {
                let id = tc.id.clone();
                let runtime = rt_arc.clone();
                return div().w_full().on_action(move |_: &crate::shell::DismissOverlayAction, _, cx| {
                    cx.stop_propagation();
                    resolve_tool_approval(&runtime, &id, ToolApprovalDecision::Reject);
                    cx.refresh_windows();
                }).child(card).into_any_element();
            }
            card
        };

        if msg.role == AiMessageRole::Tool {
            let routed_items: Vec<((usize, usize, &LiveToolCall), netcatty_chat_ui::ai::tool_artifacts::RoutedToolArtifact)> =
                visible_calls
                    .into_iter()
                    .map(|entry @ (_, _, tc)| {
                        let args = serde_json::from_str::<serde_json::Value>(&tc.command).ok();
                        let routed = netcatty_chat_ui::ai::tool_artifacts::route_tool_result_artifact(
                            Some(&tc.tool_name),
                            tc.result_tool_name.as_deref(),
                            args.as_ref(),
                            tc.output.as_deref().unwrap_or_default(),
                            tc.status == AiToolCallStatus::Error,
                        );
                        (entry, routed)
                    })
                    .collect();

            let mut render_routed = |(tc_idx, source_index, tc): (usize, usize, &LiveToolCall),
                                 routed: &netcatty_chat_ui::ai::tool_artifacts::RoutedToolArtifact|
             -> AnyElement {
                if let Some(el) = netcatty_chat_ui::ai::tool_artifacts::render_routed_artifact_card(
                    SharedString::from(format!("sp-ai-art-{idx}-{tc_idx}")),
                    routed,
                    ui,
                    open_snippets,
                ) {
                    el
                } else {
                    build_tool_card(tc_idx, source_index, tc)
                }
            };

            if routed_items.len() == 1 {
                let (entry, routed) = &routed_items[0];
                stack = stack.child(div().py(px(2.)).mr(px(-2.)).line_height(px(18.)).child(render_routed(*entry, routed)));
            } else {
                let (non_plugin, hoisted_plugins) =
                    netcatty_chat_ui::ai::tool_artifacts::partition_hoisted_plugin_artifacts(routed_items);
                if !non_plugin.is_empty() {
                    let count = non_plugin.len();
                    let cards: Vec<AnyElement> = non_plugin
                        .iter()
                        .map(|(entry, routed)| render_routed(*entry, routed))
                        .collect();
                    let rt_grp = rt_arc.clone();
                    let mid = msg.id.clone();
                    stack = stack.child(div().mr(px(-2.)).line_height(px(16.)).child(ai_tool_call_group(
                        SharedString::from(format!("sp-ai-tcgrp-{idx}")),
                        count,
                        labels,
                        msg.tool_group_expanded,
                        Some(Box::new(move |_, _, cx| {
                            let mut g = rt_grp.lock();
                            if let Some(m) = g.reply.messages.iter_mut().find(|m| m.id == mid) {
                                m.tool_group_expanded = !m.tool_group_expanded;
                            }
                            drop(g);
                            cx.refresh_windows();
                        })),
                        cards,
                        ui,
                    )));
                }
                for ((tc_idx, _, _), plugin) in hoisted_plugins {
                    stack = stack.child(netcatty_chat_ui::ai::tool_artifacts::render_plugin_artifact_card(
                        SharedString::from(format!("sp-ai-plugin-{idx}-{tc_idx}")),
                        &plugin,
                        ui,
                    ));
                }
            }
        } else {
            let (resolved, unresolved): (Vec<_>, Vec<_>) = visible_calls.into_iter()
                .partition(|(_, _, tc)| tc.output.is_some());
            for (tc_idx, source_index, tc) in resolved {
                stack = stack.child(build_tool_card(tc_idx, source_index, tc));
            }
            if let Some((_, _, first)) = unresolved.first() {
                let mid = first.display_owner.as_ref().map(|(id, _)| id).unwrap_or(&msg.id).clone();
                let historical = first.status == AiToolCallStatus::Cancelled;
                let rt_grp = rt_arc.clone();
                let count: usize = unresolved
                    .iter()
                    .map(|(_, _, tc)| {
                        codex_by_item_id
                            .get(&tc.id)
                            .map_or(1, |entries| entries.len().max(1))
                    })
                    .sum();
                let mut cards: Vec<AnyElement> = Vec::new();
                if msg.tool_group_expanded {
                    for (tc_idx, source_index, tc) in unresolved {
                        if let Some(codex_entries) =
                            codex_by_item_id.get(&tc.id).filter(|e| !e.is_empty())
                        {
                            for (sub_idx, entry) in codex_entries.iter().enumerate() {
                                let card = conversation::render_gate_approval_card(
                                    SharedString::from(format!(
                                        "sp-ai-codex-inline-{idx}-{tc_idx}-{sub_idx}"
                                    )),
                                    &entry.approval_id,
                                    &entry.request,
                                    &tc.tool_name,
                                    labels,
                                    rt_arc.clone(),
                                    ui,
                                );
                                cards.push(
                                    div()
                                        .w_full()
                                        .px(px(8.))
                                        .py(px(6.))
                                        .line_height(px(16.5))
                                        .child(card)
                                        .into_any_element(),
                                );
                            }
                        } else {
                            let height = match tc.status {
                                AiToolCallStatus::PendingApproval => 16.5,
                                AiToolCallStatus::Cancelled => 19.5,
                                _ => 18.,
                            };
                            cards.push(
                                div()
                                    .w_full()
                                    .px(px(8.))
                                    .py(px(6.))
                                    .line_height(px(height))
                                    .child(build_tool_card(tc_idx, source_index, tc))
                                    .into_any_element(),
                            );
                        }
                    }
                }
                let group = ai_tool_call_group(
                    SharedString::from(format!("sp-ai-tcgrp-{idx}")),
                    count,
                    labels,
                    msg.tool_group_expanded,
                    Some(Box::new(move |_, _, cx| {
                        let mut g = rt_grp.lock();
                        if let Some(m) = g.reply.messages.iter_mut().find(|m| m.id == mid) {
                            m.tool_group_expanded = !m.tool_group_expanded;
                        }
                        drop(g);
                        cx.refresh_windows();
                    })),
                    cards,
                    ui,
                );
                stack = stack.child(div().mr(px(-2.)).line_height(px(16.))
                    .when(historical, |el| el.max_w(gpui_kit::relative(0.95)))
                    .child(group));
            }
        }
        stack = stack.children(previews);
    }

    if msg.streaming && msg.content.trim().is_empty() && msg.thinking.is_none() {
        stack = stack.child(ai_streaming_dots(
            SharedString::from(format!("sp-ai-dots-{idx}")),
            ui,
        ));
    }

    if msg.output_limit_reached {
        stack = stack.child(
            div().id(("ai-output-limit", idx))
                .debug_selector(move || format!("ai-output-limit-{idx}"))
                .role(Role::Status)
                .w_full().min_w_0().flex().flex_col()
                .rounded(px(6.)).border_1().border_color(ui.border.alpha(0.60))
                .bg(ui.muted.alpha(0.30)).px(px(12.)).py(px(8.))
                .text_size(px(14.)).line_height(px(20.))
                .child(labels.text("ai.chat.outputLimitReached")),
        );
    }

    if let Some(limit) = msg.iteration_limit {
        let button = div()
            .id(("ai-continue", idx))
            .debug_selector(move || format!("ai-continue-{idx}"))
            .role(Role::Button)
            .aria_label(labels.text("ai.chat.continue"))
            .mt(px(8.))
            .self_start()
            .rounded(px(6.))
            .border_1()
            .border_color(ui.border)
            .px(px(8.))
            .py(px(4.))
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .child(labels.text("ai.chat.continue"));
        use gpui_kit::base::A11yDisabledExt as _;
        let button = if let Some(send) = resume {
            let keyboard = send.clone();
            let hover = ui.muted;
            button
                .focusable()
                .tab_index(0)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    send(cx);
                })
                .on_key_down(move |ev, _, cx| {
                    if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                        cx.stop_propagation();
                        keyboard(cx);
                    }
                })
                .into_any_element()
        } else {
            button.opacity(0.5).a11y_disabled(true).into_any_element()
        };
        stack = stack.child(
            div()
                .id(("ai-limit", idx))
                .role(Role::Status)
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .rounded(px(6.))
                .border_1()
                .border_color(ui.border.alpha(0.60))
                .bg(ui.muted.alpha(0.30))
                .px(px(12.))
                .py(px(8.))
                .text_size(px(14.))
                .line_height(px(20.))
                .child(labels.format(
                    "ai.chat.iterationLimitReached",
                    &[("limit", &limit.to_string())],
                ))
                .child(button),
        );
    }

    stack = plugin_cards::append(stack, &rt_arc, msg, ui, window, cx);

    // 7. Error info banner (`ChatMessageList.tsx:886-898`)
    if let Some(error) = &msg.error {
        stack = stack.child(ai_error_banner(error.message.clone(), error.retryable.then(|| labels.text("ai.chat.retryHint").into()), ui));
    }

    if can_fork {
        let id=msg.id.clone();
        stack=stack.child(div().id((SharedString::from("fork"),idx)).debug_selector(move||format!("ai-fork-{idx}"))
            .role(Role::Button).aria_label(labels.text("ai.chat.forkFromHere"))
            .self_start().focusable().tab_index(0).in_focus(|s|s.opacity(1.)).opacity(0.).group_hover(group,|s|s.opacity(1.)).mt(px(-2.)).px(px(6.)).py(px(2.)).rounded(px(6.)).cursor_pointer()
            .flex().items_center().gap(px(4.)).text_size(px(11.)).text_color(ui.muted_foreground.alpha(0.4))
            .hover({let fg=ui.foreground;move |s| s.text_color(fg).bg(gpui_kit::rgb(0xffffff).alpha(0.05))})
            .on_click(move|event,_,cx| {
                if event.click_count()>1 {return;}
                let opened=rt_arc.lock().fork_from_message(&id);
                if opened { crate::chrome::overlays::toast_success(labels.text("ai.chat.forkCreated"),None); }
                cx.refresh_windows();
            })
            .child(Icon::new(IconName::GitFork).size(px(11.))).child(labels.text("ai.chat.forkFromHere")));
    }
    stack.into_any_element()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ToolApprovalDecision {
    ApproveOnce,
    AlwaysAllow,
    Reject,
}

pub(super) fn terminal_approval_focus(key: SharedString, window: &mut Window, cx: &mut App) -> FocusHandle {
    let state = window.use_keyed_state(key, cx, |window, cx| {
        let handle = cx.focus_handle();
        let weak = handle.downgrade();
        let previous = window.focused(cx).map(|focus| focus.downgrade());
        let delay = cx.background_executor().timer(std::time::Duration::from_millis(100));
        window.spawn(cx, async move |cx| {
            delay.await;
            let _ = cx.update(|window, cx| {
                let current = window.focused(cx).map(|focus| focus.downgrade());
                if window.is_window_active() && (current.is_none() || current == previous) {
                    if let Some(handle) = weak.upgrade() {
                        handle.focus(window, cx);
                    }
                }
            });
        }).detach();
        handle
    });
    state.read(cx).clone()
}

pub(super) fn resolve_tool_approval(
    rt_arc: &Arc<Mutex<LiveAiPanelRuntime>>,
    tool_call_id: &str,
    decision: ToolApprovalDecision,
) {
    let allow = matches!(
        decision,
        ToolApprovalDecision::ApproveOnce | ToolApprovalDecision::AlwaysAllow
    );
    let mut g = rt_arc.lock();
    let Some((capability, arguments)) = g.reply.approvals.remove(tool_call_id) else {
        return;
    };
    let command_grant = netcatty_transport::ai::permission_grants::capability_supports_command_pattern_grant(&capability);
    let has_command = arguments["command"].as_str().is_some_and(|value| !value.trim().is_empty());
    let grants_to_persist = if decision == ToolApprovalDecision::AlwaysAllow && (!command_grant || has_command) {
        netcatty_transport::ai::permission_grants::build_grants_from_approval(
            &capability, &arguments, g.active_session_id.as_deref(),
        )
    } else {
        Vec::new()
    };

    let dir = g.settings_dir.clone();
    let has_registered_persister = g.grant_persister_unsub.is_some();
    let gate_opts = match decision {
        ToolApprovalDecision::ApproveOnce => {
            netcatty_transport::ai::approval_gate::ResolveApprovalOptions::approve_once()
        }
        ToolApprovalDecision::AlwaysAllow => {
            netcatty_transport::ai::approval_gate::ResolveApprovalOptions::always_allow(
                grants_to_persist.clone(),
            )
        }
        ToolApprovalDecision::Reject => {
            netcatty_transport::ai::approval_gate::ResolveApprovalOptions::reject()
        }
    };
    let resolved_via_gate = netcatty_transport::ai::approval_gate::global_approval_gate()
        .resolve_approval(tool_call_id, gate_opts);

    if resolved_via_gate && !has_registered_persister {
        for rule in grants_to_persist {
            netcatty_transport::ai::permission_grants::add_permission_grant_to_dir(
                dir.as_deref(),
                rule,
            );
        }
    }

    for msg in &mut g.reply.messages {
        msg.tool_calls.retain(|call| call.id != tool_call_id || call.tool_name != "netcatty/jobStart");
        if let Some(call) = msg.tool_calls.iter_mut().find(|call| call.id == tool_call_id && call.status == AiToolCallStatus::PendingApproval) {
            call.status = if !resolved_via_gate {
                AiToolCallStatus::Cancelled
            } else if allow {
                AiToolCallStatus::Approved
            } else {
                AiToolCallStatus::Denied
            };
            call.frozen_review_command = None;
            call.command_expanded = false;
        }
    }
}

// ---------------------------------------------------------------------------
// AgentSelector Popover (`components/ai/AgentSelector.tsx:233-304`)
// ---------------------------------------------------------------------------

