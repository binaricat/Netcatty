use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiToolCallStatus {
    PendingApproval,
    Running,
    Approved,
    Completed,
    Denied,
    Error,
    Cancelled,
}

/// Official `tool-call.tsx:14-18` approval command preview constants.
pub const APPROVAL_COMMAND_COLLAPSED_MAX_HEIGHT_PX: f32 = 144.0;
pub const APPROVAL_COMMAND_EXPANDED_MAX_HEIGHT_PX: f32 = 384.0;
pub const APPROVAL_COMMAND_EXPAND_CHAR_THRESHOLD: usize = 180;

/// Returns true when the pending raw command warrants the Expand/Collapse toggle
/// (`>180` UTF-16 code units or multiline; `tool-call.tsx:353-357`).
pub fn approval_command_needs_expand(command: &str) -> bool {
    command.encode_utf16().count() > APPROVAL_COMMAND_EXPAND_CHAR_THRESHOLD
        || command.contains('\n')
}

/// Extract display command from a tool-call's JSON arguments or raw summary string.
pub fn extract_tool_call_display_command(command_summary: &str) -> Option<String> {
    let args = serde_json::from_str::<serde_json::Value>(command_summary).ok();
    args.as_ref()
        .and_then(|v| {
            let value = &v["command"];
            if let Some(s) = value.as_str() {
                return Some(s.to_owned());
            }
            let argv = value.as_array()?;
            let parts: Vec<_> = argv.iter().filter_map(|p| p.as_str()).collect();
            if parts.len() >= 3
                && matches!(
                    parts[0].rsplit('/').next(),
                    Some("sh" | "ash" | "bash" | "zsh" | "fish" | "dash")
                )
                && matches!(parts[1], "-lc" | "-c")
            {
                return parts.last().map(|v| (*v).to_string());
            }
            Some(parts.join(" "))
        })
        .or_else(|| args.is_none().then(|| command_summary.to_string()))
        .and_then(|s| extract_display_command(s.trim_start_matches("$ ")))
}

pub struct AiToolCallCardProps {
    pub terminal_approval: Option<(SharedString, FocusHandle)>,
    pub labels: netcatty_ui::i18n::Messages,
    pub command_summary: SharedString,
    /// Frozen reviewable command captured on entering `PendingApproval` (`tool-call.tsx:335-345,426-445`).
    pub frozen_review_command: Option<SharedString>,
    pub tool_name: Option<SharedString>,
    pub output: Option<SharedString>,
    pub poll_view: Option<AnyElement>,
    pub approval_hint: Option<SharedString>,
    pub status: AiToolCallStatus,
    pub expanded: bool,
    pub command_expanded: bool,
    pub command_copied: bool,
    pub on_toggle: Option<ClickHandler>,
    pub on_toggle_command_expand: Option<ClickHandler>,
    pub on_copy_command: Option<ClickHandler>,
    pub on_reject: Option<ClickHandler>,
    pub on_approve_once: Option<ClickHandler>,
    pub on_always_allow: Option<ClickHandler>,
}

pub(super) fn format_tool_output(value: &str) -> String {
    let Ok(parsed) = serde_json::from_str::<serde_json::Value>(value) else {
        return value.to_owned();
    };
    if !parsed.is_object() && !parsed.is_array() {
        return value.to_owned();
    }
    if parsed["stdout"].is_string() || parsed["stderr"].is_string() {
        let mut parts: Vec<_> = ["stdout", "stderr"]
            .into_iter()
            .filter_map(|key| {
                parsed[key]
                    .as_str()
                    .filter(|v| !v.is_empty())
                    .map(str::to_owned)
            })
            .collect();
        if let Some(code) = parsed["exitCode"].as_i64().filter(|code| *code != 0) {
            parts.push(format!("exit code: {code}"));
        }
        if !parts.is_empty() {
            return parts.join("\n");
        }
    }
    serde_json::to_string_pretty(&parsed).unwrap_or_else(|_| value.into())
}

/// Official status-tinted `ToolCall` card (`rounded-md border text-[12px]`) with inline mono `$ <cmd>`
/// and 3 equal-width `h-7` approval buttons (`Reject` / `Approve Once` / `Always Allow`).
pub fn ai_tool_call_card(
    id: impl Into<ElementId>,
    props: AiToolCallCardProps,
    tokens: &UiTokens,
) -> AnyElement {
    ai_tool_call_card_with_options(id, props, AiToolCallCardOptions::default(), tokens)
}

/// Extended `ToolCall` card accepting approval target (`label + hostname`), custom
/// session-allow label (Codex App Server), and review interaction callbacks (`06b-044`, `06b-069`, `06b-070`).
pub fn ai_tool_call_card_with_options(
    id: impl Into<ElementId>,
    props: AiToolCallCardProps,
    options: AiToolCallCardOptions,
    tokens: &UiTokens,
) -> AnyElement {
    let t = *tokens;
    let base_id: ElementId = id.into();

    let yellow = t.yellow();
    let green = t.green();
    let red = t.red();

    let (border_col, bg_col) = match props.status {
        AiToolCallStatus::PendingApproval => (yellow.alpha(0.30), yellow.alpha(0.04)),
        AiToolCallStatus::Approved => (green.alpha(0.20), green.alpha(0.03)),
        AiToolCallStatus::Denied => (red.alpha(0.20), red.alpha(0.03)),
        _ => (t.border.alpha(0.25), t.muted.alpha(0.10)),
    };
    let status_icon = match props.status {
        AiToolCallStatus::PendingApproval => Some((IconName::ShieldAlert, yellow.alpha(0.70))),
        AiToolCallStatus::Error => Some((IconName::CircleX, red.alpha(0.70))),
        AiToolCallStatus::Cancelled => Some((IconName::Slash, t.muted_foreground.alpha(0.55))),
        _ if props.output.is_some() => Some((IconName::CircleCheck, green.alpha(0.70))),
        _ => None,
    };
    let args = serde_json::from_str::<serde_json::Value>(&props.command_summary).ok();
    let live_command = extract_tool_call_display_command(&props.command_summary);
    let is_pending = props.status == AiToolCallStatus::PendingApproval;
    let host_review = is_pending && props.tool_name.as_deref() == Some("netcatty/jobStart");
    let review_command = if is_pending {
        props
            .frozen_review_command
            .as_ref()
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .or(live_command)
    } else {
        live_command
    };
    let header_command = review_command.as_deref().map(tool_command_header);
    let show_approval_command = is_pending && review_command.as_ref().is_some_and(|s| !s.is_empty());
    let execution_context = args.as_ref().and_then(extract_approval_execution_context);
    let show_args_alongside_command =
        should_show_approval_invocation(args.as_ref(), show_approval_command, review_command.as_deref());
    let mut title = div()
        .id((base_id.clone(), "title"))
        .min_w_0()
        .truncate()
        .font_family(MONO_FONT_FAMILY)
        .text_size(px(12.))
        .text_color(t.muted_foreground.alpha(0.70));
    title = if let Some(normalized) = header_command {
        let label = format!("$ {normalized}");
        let tooltip: SharedString = if normalized.encode_utf16().count() > 240 {
            let mut units = 0;
            let text: String = normalized
                .chars()
                .take_while(|c| {
                    units += c.len_utf16();
                    units < 240
                })
                .collect();
            format!("{}…", text.trim_end()).into()
        } else {
            normalized.into()
        };
        title.child(label).tooltip(move |w, cx| {
            netcatty_ui::controls::text_tooltip(tooltip.clone()).build(w, cx)
        })
    } else {
        title.child(props.tool_name.unwrap_or_default())
    };
    let debug = base_id.to_string();
    let mut header = div()
        .id((base_id.clone(), "header"))
        .debug_selector({
            let debug = debug.clone();
            move || format!("{debug}-header")
        })
        .w_full()
        .px(px(12.))
        .py(px(6.))
        .when(host_review, |header| header.py(px(4.5)))
        .cursor_pointer()
        .flex()
        .items_center()
        .gap(px(8.))
        .hover(move |s| s.bg(t.muted.alpha(0.2)))
        .child(
            Icon::new(if props.expanded {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .size(px(12.))
            .text_color(t.muted_foreground.alpha(0.40)),
        )
        .child(title)
        .child(div().flex_1())
        .when(props.status == AiToolCallStatus::Approved, |this| {
            this.child(
                div()
                    .px(px(6.0))
                    .py(px(1.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(green.alpha(0.30))
                    .bg(green.alpha(0.18))
                    .text_size(px(10.0))
                    .text_color(green)
                    .flex_shrink_0()
                    .child(props.labels.text("ai.chat.toolApproved")),
            )
        })
        .when(props.status == AiToolCallStatus::Denied, |this| {
            this.child(
                div()
                    .px(px(6.0))
                    .py(px(1.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(red.alpha(0.30))
                    .bg(red.alpha(0.18))
                    .text_size(px(10.0))
                    .text_color(red)
                    .flex_shrink_0()
                    .child(props.labels.text("ai.chat.toolDenied")),
            )
        })
        .when(props.status == AiToolCallStatus::Running, |el| {
            el.child(Spinner::new().color(gpui_kit::rgb(0x60a5fa).alpha(0.70).into()))
        })
        .when_some(status_icon, |el, (icon, color)| {
            el.child(Icon::new(icon).size(px(12.)).text_color(color))
        });
    if let Some(on_toggle) = props.on_toggle {
        header = header.on_click(move |ev, window, cx| on_toggle(ev, window, cx));
    }

    let make_approval_btn = |sub: &'static str,
                             icon: IconName,
                             label: SharedString,
                             accent: Hsla,
                             cb: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>| {
        let mut btn = div()
            .id((base_id.clone(), sub))
            .debug_selector({
                let debug = debug.clone();
                move || format!("{debug}-{sub}")
            })
            .focusable()
            .when_some(props.terminal_approval.as_ref().filter(|_| sub == "approve-once"), |button, (_, focus)| {
                button.track_focus(focus)
            })
            .tab_index(0)
            .flex_1()
            .min_w_0()
            .h(px(28.0))
            .px(px(6.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(accent.alpha(0.30))
            .bg(accent.alpha(0.06))
            .text_color(accent)
            .when(host_review, |btn| btn.bg(t.background).border_color(accent.alpha(0.25)))
            .text_size(px(11.0))
            .font_weight(FontWeight::NORMAL)
            .cursor_pointer()
            .hover(move |s| s.bg(accent.alpha(0.14)).border_color(accent.alpha(0.45)))
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(4.0))
            .when(cb.is_none(), |button| button.on_key_down(|ev, _, cx| {
                if ev.keystroke.key == "enter" {
                    cx.stop_propagation();
                }
            }))
            .child(Icon::new(icon).size(px(12.0)))
            .child(div().truncate().child(label));
        if let Some(handler) = cb {
            let key_handler = handler.clone();
            btn = btn
                .on_click(move |ev, window, cx| handler(ev, window, cx))
                .on_key_down(move |ev, window, cx| {
                    if ev.keystroke.key == "enter" {
                        cx.stop_propagation();
                        key_handler(&ClickEvent::default(), window, cx);
                    }
                });
        }
        btn
    };

    // Expanded pending `Raw command` block (`tool-call.tsx:581-631`)
    let raw_command_block = show_approval_command
        .then(|| review_command.as_ref())
        .flatten()
        .map(|cmd| {
            let needs_expand = approval_command_needs_expand(cmd);
            let max_h_px = if props.command_expanded {
                APPROVAL_COMMAND_EXPANDED_MAX_HEIGHT_PX
            } else {
                APPROVAL_COMMAND_COLLAPSED_MAX_HEIGHT_PX
            };
            let expand_label = if props.command_expanded {
                props.labels.text("ai.chat.collapse")
            } else {
                props.labels.text("ai.chat.expand")
            };
            let copy_label = if props.command_copied {
                props.labels.text("ai.chat.commandCopied")
            } else {
                props.labels.text("ai.chat.copyCommand")
            };
            let toggle_cb: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>> =
                props.on_toggle_command_expand.map(Rc::from);
            let copy_cb: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>> =
                props.on_copy_command.map(Rc::from);

            let expand_btn = needs_expand.then(|| {
                let mut el = div()
                    .id((base_id.clone(), "cmd-expand"))
                    .debug_selector({
                        let debug = debug.clone();
                        move || format!("{debug}-cmd-expand")
                    })
                    .focusable()
                    .tab_index(0)
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .text_size(px(10.0))
                    .text_color(t.muted_foreground.alpha(0.55))
                    .hover(move |s| s.text_color(t.muted_foreground).bg(t.muted.alpha(0.30)))
                    .child(expand_label);
                if let Some(cb) = toggle_cb {
                    let cb_key = cb.clone();
                    el = el
                        .on_click(move |ev, window, cx| cb(ev, window, cx))
                        .on_key_down(move |ev, window, cx| {
                            if ev.keystroke.key == "enter" {
                                cx.stop_propagation();
                                cb_key(&ClickEvent::default(), window, cx);
                            }
                        });
                } else {
                    el = el.on_key_down(|ev, _, cx| {
                        if ev.keystroke.key == "enter" {
                            cx.stop_propagation();
                        }
                    });
                }
                el
            });

            let mut copy_btn = div()
                .id((base_id.clone(), "cmd-copy"))
                .debug_selector({
                    let debug = debug.clone();
                    move || format!("{debug}-cmd-copy")
                })
                .focusable()
                .tab_index(0)
                .px(px(6.0))
                .py(px(2.0))
                .rounded(px(4.0))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(px(4.0))
                .text_size(px(10.0))
                .text_color(t.muted_foreground.alpha(0.55))
                .hover(move |s| s.text_color(t.muted_foreground).bg(t.muted.alpha(0.30)))
                .child(Icon::new(IconName::Copy).size(px(10.0)))
                .child(copy_label);
            if let Some(cb) = copy_cb {
                let cb_key = cb.clone();
                copy_btn = copy_btn
                    .on_click(move |ev, window, cx| cb(ev, window, cx))
                    .on_key_down(move |ev, window, cx| {
                        if ev.keystroke.key == "enter" {
                            cx.stop_propagation();
                            cb_key(&ClickEvent::default(), window, cx);
                        }
                    });
            } else {
                copy_btn = copy_btn.on_key_down(|ev, _, cx| {
                    if ev.keystroke.key == "enter" {
                        cx.stop_propagation();
                    }
                });
            }

            let context_strip: Option<AnyElement> = if host_review {
                props.terminal_approval.as_ref().map(|(target, _)| {
                    div()
                        .debug_selector({
                            let debug = debug.clone();
                            move || format!("{debug}-exec-context")
                        })
                        .flex()
                        .flex_wrap()
                        .items_baseline()
                        .gap_x(px(12.))
                        .gap_y(px(2.))
                        .text_size(px(11.))
                        .line_height(px(16.5))
                        .font_weight(FontWeight::MEDIUM)
                        .child(
                            div()
                                .text_color(t.muted_foreground.alpha(0.60))
                                .child(props.labels.text("ai.chat.targetLabel").to_uppercase()),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .whitespace_normal()
                                .text_color(t.foreground.alpha(0.90))
                                .child(target.clone()),
                        )
                        .into_any_element()
                })
            } else if options.approval_target.is_some() || execution_context.is_some() {
                let mut strip = div()
                    .debug_selector({
                        let debug = debug.clone();
                        move || format!("{debug}-exec-context")
                    })
                    .flex()
                    .flex_wrap()
                    .items_baseline()
                    .gap_x(px(12.))
                    .gap_y(px(2.))
                    .text_size(px(11.))
                    .text_color(t.muted_foreground)
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.muted_foreground.alpha(0.60))
                            .child(props.labels.text("ai.chat.targetLabel").to_uppercase()),
                    );
                if let Some(target) = options.approval_target.as_ref() {
                    let show_host =
                        !target.hostname.is_empty() && target.hostname != target.label;
                    strip = strip.child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_wrap()
                            .items_baseline()
                            .gap(px(4.))
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.foreground.alpha(0.90))
                                    .child(target.label.clone()),
                            )
                            .when(show_host, |d| {
                                d.child(
                                    div()
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(t.muted_foreground)
                                        .child(format!("({})", target.hostname)),
                                )
                            }),
                    );
                } else if let Some(sid) = execution_context
                    .as_ref()
                    .and_then(|c| c.session_id.as_deref())
                    .or_else(|| props.terminal_approval.as_ref().map(|(s, _)| s.as_ref()))
                {
                    strip = strip.child(
                        div()
                            .font_family(MONO_FONT_FAMILY)
                            .truncate()
                            .child(format!(
                                "{}: {sid}",
                                props.labels.text("ai.chat.approvalSession")
                            )),
                    );
                }
                if let Some(ctx) = execution_context.as_ref() {
                    if let Some(shell) = ctx.shell.as_deref() {
                        strip = strip.child(div().font_family(MONO_FONT_FAMILY).child(format!(
                            "{}: {shell}",
                            props.labels.text("ai.chat.approvalShell")
                        )));
                    }
                    if let Some(cwd) = ctx.cwd.as_deref() {
                        strip = strip.child(
                            div()
                                .font_family(MONO_FONT_FAMILY)
                                .truncate()
                                .child(format!(
                                    "{}: {cwd}",
                                    props.labels.text("ai.chat.approvalCwd")
                                )),
                        );
                    }
                    if let Some(reason) = ctx.reason.as_deref() {
                        strip = strip.child(div().truncate().child(format!(
                            "{}: {reason}",
                            props.labels.text("ai.chat.approvalReason")
                        )));
                    }
                }
                Some(strip.into_any_element())
            } else {
                props.terminal_approval.as_ref().map(|(target, _)| {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(10.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.muted_foreground)
                                .child(props.labels.text("ai.chat.targetLabel").to_uppercase()),
                        )
                        .child(
                            div()
                                .font_family(MONO_FONT_FAMILY)
                                .text_size(px(11.))
                                .child(format!(
                                    "{}: {target}",
                                    props.labels.text("ai.chat.approvalSession")
                                )),
                        )
                        .into_any_element()
                })
            };

            div()
                .px(px(12.0))
                .py(px(8.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .when(host_review, |block| block.w_full().min_w_0().line_height(px(15.)))
                .children(context_strip)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(10.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.muted_foreground.alpha(0.35))
                                .child(props.labels.text("ai.chat.rawCommand").to_uppercase()),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .children(expand_btn)
                                .child(copy_btn),
                        ),
                )
                .child(
                    div()
                        .id((base_id.clone(), "raw-cmd-scroll"))
                        .debug_selector({
                            let debug = debug.clone();
                            move || format!("{debug}-raw-cmd")
                        })
                        .max_h(px(max_h_px))
                        .overflow_scroll()
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(t.border.alpha(0.25))
                        .bg(t.muted.alpha(0.20))
                        .px(px(10.0))
                        .py(px(8.0))
                        .when(host_review, |preview| {
                            // GPUI counts the trailing space that CSS pre-wrap hangs outside the line.
                            preview.w_full().min_w_0().whitespace_normal().line_height(px(17.875)).pr(px(4.))
                        })
                        .font_family(MONO_FONT_FAMILY)
                        .text_size(px(11.0))
                        .text_color(t.foreground.alpha(0.80))
                        .child(cmd.clone()),
                )
        });

    let args_block = args
        .as_ref()
        .filter(|v| {
            v.as_object().is_some_and(|o| !o.is_empty())
                && (!show_approval_command || show_args_alongside_command)
        })
        .map(|v| {
            let heading = if show_args_alongside_command {
                props.labels.text("ai.chat.approvalInvocation").to_uppercase()
            } else {
                "ARGUMENTS".to_owned()
            };
            let suffix = if show_args_alongside_command {
                "invocation"
            } else {
                "args"
            };
            div()
                .border_t_1()
                .border_color(t.border.alpha(0.20))
                .px(px(12.))
                .py(px(8.))
                .child(
                    div()
                        .mb(px(4.))
                        .text_size(px(10.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.muted_foreground.alpha(0.30))
                        .child(heading),
                )
                .child(
                    div()
                        .id((base_id.clone(), "args-scroll"))
                        .debug_selector({
                            let debug = debug.clone();
                            move || format!("{debug}-{suffix}")
                        })
                        .max_h(px(256.))
                        .overflow_scroll()
                        .whitespace_nowrap()
                        .font_family(MONO_FONT_FAMILY)
                        .text_size(px(11.))
                        .text_color(t.muted_foreground.alpha(0.50))
                        .child(serde_json::to_string_pretty(v).unwrap_or_default()),
                )
        });
    let output_block = if let Some(out) = props.output {
        let text = props.poll_view.unwrap_or_else(|| format_tool_output(&out).into_any_element());
        Some(
            div()
                .px(px(12.))
                .py(px(8.))
                .border_t_1()
                .border_color(t.border.alpha(0.20))
                .child(
                    div()
                        .mb(px(4.))
                        .text_size(px(10.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.muted_foreground.alpha(0.30))
                        .child("RESULT"),
                )
                .child(
                    div()
                        .id((base_id.clone(), "result-scroll"))
                        .debug_selector({
                            let debug = debug.clone();
                            move || format!("{debug}-result")
                        })
                        .max_h(px(256.))
                        .overflow_scroll()
                        .whitespace_nowrap()
                        .font_family(MONO_FONT_FAMILY)
                        .text_size(px(11.))
                        .text_color(if props.status == AiToolCallStatus::Error {
                            red.alpha(0.60)
                        } else {
                            t.muted_foreground.alpha(0.50)
                        })
                        .child(text),
                ),
        )
    } else if props.status == AiToolCallStatus::Cancelled {
        Some(
            div()
                .px(px(12.))
                .py(px(8.))
                .border_t_1()
                .border_color(t.border.alpha(0.20))
                .child(
                    div()
                        .mb(px(4.))
                        .text_size(px(10.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.muted_foreground.alpha(0.30))
                        .child("STATUS"),
                )
                .child(
                    div()
                        .debug_selector({
                            let debug = debug.clone();
                            move || format!("{debug}-interrupted")
                        })
                        .text_size(px(11.))
                        .text_color(t.muted_foreground.alpha(0.50))
                        .child("Interrupted"),
                ),
        )
    } else {
        None
    };

    let reject_cb: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>> =
        props.on_reject.map(Rc::from);
    let approve_once_cb: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>> =
        props.on_approve_once.map(Rc::from);
    let always_allow_cb: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>> =
        props.on_always_allow.map(Rc::from);
    let key_approve = approve_once_cb.clone();
    let key_reject = reject_cb.clone();

    let standalone_target_strip = (is_pending && !show_approval_command)
        .then(|| options.approval_target.as_ref())
        .flatten()
        .map(|target| {
            let show_host = !target.hostname.is_empty() && target.hostname != target.label;
            div()
                .debug_selector({
                    let debug = debug.clone();
                    move || format!("{debug}-target-strip")
                })
                .min_w_0()
                .border_t_1()
                .border_color(t.border.alpha(0.20))
                .px(px(12.0))
                .py(px(6.0))
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .flex()
                .flex_wrap()
                .items_baseline()
                .gap(px(4.0))
                .child(format!("{}:", props.labels.text("ai.chat.targetLabel")))
                .child(target.label.clone())
                .when(show_host, |d| {
                    d.child(
                        div()
                            .font_weight(FontWeight::NORMAL)
                            .text_color(t.muted_foreground)
                            .child(format!("({})", target.hostname)),
                    )
                })
        });
    let always_allow_label = options
        .always_allow_label
        .unwrap_or_else(|| props.labels.text("ai.chat.alwaysAllow").into());

    div()
        .id(base_id.clone())
        .w_full()
        .min_w_0()
        .rounded(px(6.0))
        .border_1()
        .border_color(border_col)
        .bg(bg_col)
        .overflow_hidden()
        .flex()
        .flex_col()
        .when(is_pending, |card| {
            // Standalone cards must contribute the full action row to the transcript's scroll range.
            card.flex_shrink_0().focusable().tab_index(0).on_key_down(move |ev, window, cx| {
                if ev.keystroke.key == "enter" {
                    if let Some(cb) = &key_approve {
                        cx.stop_propagation();
                        cb(&ClickEvent::default(), window, cx);
                    }
                } else if ev.keystroke.key == "escape" {
                    if let Some(cb) = &key_reject {
                        cx.stop_propagation();
                        cb(&ClickEvent::default(), window, cx);
                    }
                }
            })
        })
        .child(
            Collapsible::new()
                .motion_id((base_id.clone(), "out"))
                .open(
                    props.expanded
                        && (raw_command_block.is_some()
                            || output_block.is_some()
                            || args_block.is_some()),
                )
                .child(div().flex().flex_col().child(header).children(standalone_target_strip))
                .content(
                    div()
                        .flex()
                        .flex_col()
                        .when(host_review || (show_approval_command && (props.terminal_approval.is_some() || options.approval_target.is_some() || execution_context.is_some())), |content| {
                            content.w_full().min_w_0()
                        })
                        .children(raw_command_block)
                        .children(args_block)
                        .children(output_block),
                ),
        )
        .when(is_pending, |this| {
            this.child(
                div()
                    .w_full()
                    .px(px(12.0))
                    .pb(px(10.0))
                    .pt(px(4.0))
                    .border_t_1()
                    .border_color(yellow.alpha(0.20))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .when(host_review, |footer| {
                        footer.py(px(8.)).gap(px(8.)).line_height(px(13.75)).border_color(t.border.alpha(0.20))
                    })
                    .when_some(props.approval_hint, |inner, hint| {
                        inner.child(
                            div()
                                .text_size(px(10.0))
                                .text_color(t.muted_foreground.alpha(0.55))
                                .child(hint),
                        )
                    })
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(make_approval_btn(
                                "reject",
                                IconName::X,
                                props.labels.text("ai.chat.reject").into(),
                                red,
                                reject_cb,
                            ))
                            .child(make_approval_btn(
                                "approve-once",
                                IconName::Check,
                                props.labels.text("ai.chat.approveOnce").into(),
                                green,
                                approve_once_cb,
                            ))
                            .when_some(always_allow_cb, |row, cb| {
                                row.child(make_approval_btn(
                                    "always-allow",
                                    IconName::Check,
                                    always_allow_label.clone(),
                                    t.emerald(),
                                    Some(cb),
                                ))
                            }),
                    ),
            )
        })
        .into_any_element()
}

