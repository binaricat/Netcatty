use super::*;

pub struct AiPanelHeaderProps {
    pub labels: netcatty_ui::i18n::Messages,
    pub agent_name: SharedString,
    pub agent_icon: &'static str,
    pub agent_menu_open: bool,
    pub agent_rotate_from: Option<f32>,
    pub can_undo: bool,
    pub can_export: bool,
    pub show_close: bool,
    pub on_toggle_agent_menu: Option<MenuTrigger>,
    pub on_undo: Option<ClickHandler>,
    pub on_export: Option<MenuTrigger>,
    pub on_toggle_history: Option<ClickHandler>,
    pub on_find: Option<ClickHandler>,
    pub on_new_chat: Option<ClickHandler>,
    pub on_close: Option<ClickHandler>,
}

/// Official strict 32px (`h-8`) single-row AI header (`AgentSelector` dropdown left + tiny icon controls right).
pub fn ai_panel_header(
    id: impl Into<ElementId>,
    props: AiPanelHeaderProps,
    tokens: &UiTokens,
) -> AnyElement {
    use gpui_kit::base::A11yDisabledExt as _;
    let t = *tokens;
    let base_id: ElementId = id.into();

    let make_icon_btn = |sub: &'static str,
                         icon: IconName,
                         disabled: bool,
                         primary_tint: bool,
                         cb: Option<ClickHandler>| {
        let fg = if primary_tint {
            t.primary.alpha(0.82)
        } else {
            t.muted_foreground.alpha(0.62)
        };
        let hover_bg = if primary_tint {
            t.primary.alpha(0.10)
        } else {
            hsla(0.0, 0.0, 1.0, 0.05)
        };
        let hover_fg = if primary_tint { t.primary } else { t.foreground };

        let hint=match sub {
            "find"=>"ai.chat.findDialogue",
            "undo"=>"ai.chat.undoLastTurn", "history"=>"ai.chat.sessionHistory",
            "new-chat"=>"ai.chat.newChat", "export"=>"ai.chat.exportConversation", _=>"common.close",
        };
        let glyph=if sub=="history"{ Icon::empty().path("icons/ai/history.svg") }else{ Icon::new(icon) };
    let mut btn = div()
            .id((base_id.clone(), sub))
            .debug_selector(move || format!("ai-header-{sub}"))
            .role(Role::Button).aria_label(props.labels.text(hint))
            .w(px(24.0))
            .h(px(24.0))
            .rounded(px(6.0))
            .text_color(fg)
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .when(disabled, |this| this.opacity(0.5).cursor_default())
            .when(!disabled, |this| {
                this.cursor_pointer()
                    .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
            })
            .tooltip(move |window,cx| netcatty_ui::controls::text_tooltip(netcatty_ui::i18n::Messages::current(cx).text(hint)).build(window,cx))
            .child(glyph.size(px(if sub=="new-chat"||sub=="close"{13.0}else{12.0})));
        if !disabled {
            if let Some(handler) = cb {
                btn = btn.focusable().tab_index(0).on_click(move |ev, window, cx| handler(ev, window, cx));
            }
        }
        btn
    };

    let agent_arrow = Icon::new(IconName::ChevronDown).size(px(10.)).text_color(t.muted_foreground.alpha(0.60));
    let target_angle = if props.agent_menu_open { 0.5 } else { 0. };
    let agent_arrow = if let Some(from) = props.agent_rotate_from {
        agent_arrow.with_animation((base_id.clone(),if props.agent_menu_open { "agent-opening" } else { "agent-closing" }),
            Animation::new(Duration::from_millis(150)).with_easing(ease_in_out),
            move |icon,p| icon.rotate(percentage(from*0.5+(target_angle-from*0.5)*p))).into_any_element()
    } else {
        agent_arrow.rotate(percentage(target_angle)).into_any_element()
    };
    let mut agent_btn = div()
        .id((base_id.clone(), "agent-selector"))
        .debug_selector(|| "ai-agent-selector".into()).aria_expanded(props.agent_menu_open)
        .min_w_0()
        .h(px(24.0))
        .max_w(px(170.0))
        .px(px(6.0))
        .rounded(px(6.0))
        .cursor_pointer()
        .hover(move |s| s.bg(t.muted))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(
            netcatty_ui::agent_icon::plain(props.agent_icon,12.,t.foreground.alpha(0.78)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.foreground.alpha(0.90))
                .child(props.agent_name),
        )
        .child(agent_arrow);
    if let Some(cb) = props.on_toggle_agent_menu {
        agent_btn = bind_menu_trigger(agent_btn, cb);
    }

    div()
        .id(base_id.clone())
        .debug_selector(||"ai-chat-header".into())
        .w_full()
        .h(px(32.0))
        .px(px(8.0))
        .flex_shrink_0()
        .border_b_1()
        .border_color(t.border.alpha(0.5))
        .bg(t.background)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .child(agent_btn)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .flex_shrink_0()
                .when(props.can_undo || props.on_undo.is_some(), |this| {
                    this.child(make_icon_btn(
                        "undo",
                        IconName::Undo2,
                        !props.can_undo,
                        false,
                        props.on_undo,
                    ).a11y_disabled(!props.can_undo))
                })
                .when(props.can_export || props.on_export.is_some(), |this| {
                    let mut export=make_icon_btn("export",IconName::Download,!props.can_export,false,None);
                    if props.can_export {if let Some(cb)=props.on_export{export=bind_menu_trigger(export,cb);}}
                    this.child(export.a11y_disabled(!props.can_export))
                })
                .when_some(props.on_find, |row, action| {
                    row.child(make_icon_btn("find", IconName::Search, false, false, Some(action)))
                })
                .child(make_icon_btn(
                    "history",
                    IconName::ClockFading,
                    false,
                    false,
                    props.on_toggle_history,
                ))
                .child(make_icon_btn(
                    "new-chat",
                    IconName::Plus,
                    false,
                    true,
                    props.on_new_chat,
                ))
                .when(props.show_close, |this| {
                    this.child(make_icon_btn(
                        "close",
                        IconName::X,
                        false,
                        false,
                        props.on_close,
                    ))
                }),
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------
// 4. User Message Bubble (`messageShell.tsx`) — Right-aligned, ZERO avatar/header
// ---------------------------------------------------------------------------


#[derive(Debug, Clone)]
pub struct AiAttachmentChip {
    pub id: SharedString,
    pub preview: Option<Arc<Image>>,
    pub image_dimensions: Option<AiImageDimensions>,
    pub unavailable: bool,
    pub label: SharedString,
    pub icon: IconName,
}

/// Official right-aligned user bubble (`max-w-[95%] ml-auto rounded-lg border-primary/25 bg-primary/12`).
/// Explicitly renders ZERO avatar and ZERO `"You"` role header.
pub fn ai_user_bubble(
    text: impl Into<SharedString>,
    attachments: &[AiAttachmentChip],
    msg_id: SharedString,
    unavailable_text: SharedString,
    open_image: Rc<
        dyn Fn(SharedString, Option<Arc<Image>>, Option<AiImageDimensions>, &mut Window, &mut App),
    >,
    tokens: &UiTokens,
) -> AnyElement {
    let t = *tokens;
    let border_alpha = if t.is_dark { 0.30 } else { 0.25 };
    let bg_alpha = if t.is_dark { 0.18 } else { 0.12 };

    let text = text.into();
    let run_id = SharedString::from(format!("ai-user-text-{msg_id}"));
    let text_selector = run_id.clone();
    let attachment_nodes: Vec<AnyElement> = attachments
        .iter()
        .enumerate()
        .map(|(idx, att)| {
            if !att.unavailable && matches!(att.icon, IconName::Image) {
                let image = att.preview.clone();
                let open = open_image.clone();
                let name = att.label.clone();
                let geometry = att.image_dimensions;
                let image_size = geometry.map(|dimensions| {
                    let width = if text.is_empty()
                        && attachments.len() == 1
                        && dimensions.preferred_width() == 0.
                    {
                        0.
                    } else {
                        198.
                    };
                    dimensions.fit(width, 118.)
                });
                return div()
                    .id((msg_id.clone(), idx))
                    .focusable()
                    .tab_index(0)
                    .role(Role::Button)
                    .aria_label(name.clone())
                    .debug_selector(move || format!("ai-message-file-{idx}"))
                    .max_w(px(200.))
                    .max_h(px(120.))
                    .rounded(px(6.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(t.primary.alpha(0.2))
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.8))
                    .when_some(image_size, |el, (width, height)| {
                        el.w(px(width + 2.)).h(px(height + 2.))
                    })
                    .map(|el| match image.clone() {
                        Some(ready) => el.child(
                            netcatty_ui::preview::image_preview(ready)
                                .max_w(px(200.))
                                .max_h(px(120.))
                                .when_some(image_size, |el, (width, height)| {
                                    el.w(px(width)).h(px(height))
                                })
                                .object_fit(
                                    geometry.map_or(ObjectFit::Contain, |v| v.object_fit()),
                                ),
                        ),
                        None => el.child(
                            div()
                                .debug_selector(move || format!("ai-message-broken-image-{idx}"))
                                .flex()
                                .items_start()
                                .max_w(px(198.))
                                .text_size(px(13.))
                                .line_height(px(21.125))
                                .child(Icon::new(IconName::Image).size(px(16.)).flex_shrink_0())
                                .child(div().min_w_0().child(name.clone())),
                        ),
                    })
                    .on_click(move |_, window, cx| {
                        open(name.clone(), image.clone(), geometry, window, cx)
                    })
                    .into_any_element();
            }
            let terminal = matches!(att.icon, IconName::SquareTerminal);
            let reference = terminal || matches!(att.icon, IconName::BookOpen);
            let icon = if att.unavailable && !terminal {
                IconName::FileText
            } else {
                att.icon
            };
            let hint = unavailable_text.clone();
            let label = att.label.clone();
            let label_id = label.clone();
            div()
                .id((msg_id.clone(), idx))
                .debug_selector(move || format!("ai-message-file-{idx}"))
                .when(att.unavailable, |d| {
                    d.min_h(px(28.)).py(px(4.)).tooltip(move |w, cx| {
                        netcatty_ui::controls::text_tooltip(hint.clone()).build(w, cx)
                    })
                })
                .when(!att.unavailable, |d| d.h(px(28.)))
                .px(px(8.0))
                .rounded(px(6.0))
                .bg(t.background.alpha(0.6))
                .border_1()
                .border_color(t.primary.alpha(0.2))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .text_size(px(11.0))
                .text_color(t.foreground.alpha(0.8))
                .child(
                    div()
                        .flex_shrink_0()
                        .size(px(12.))
                        .debug_selector(move || format!("ai-sent-file-icon-{icon:?}-{idx}"))
                        .child(
                            Icon::new(icon)
                                .size(px(12.))
                                .text_color(t.foreground.alpha(0.6)),
                        ),
                )
                .child(
                    div()
                        .debug_selector(move || format!("ai-sent-file-label-{idx}-{label_id}"))
                        .truncate()
                        .max_w(px(if att.unavailable || reference {
                            150.
                        } else {
                            120.
                        }))
                        .child(label),
                )
                .when(att.unavailable, |el| {
                    el.child(
                        div()
                            .text_color(t.muted_foreground)
                            .child(unavailable_text.clone()),
                    )
                })
                .into_any_element()
        })
        .collect();

    div()
        .w_full()
        .flex()
        .flex_row()
        .justify_end()
        .child(
            div()
                .debug_selector(move || format!("ai-user-bubble-{msg_id}"))
                .ml_auto()
                .max_w(relative(0.95))
                .min_w_0()
                .overflow_hidden()
                .px(px(10.0))
                .py(px(7.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(t.primary.alpha(border_alpha))
                .bg(t.primary.alpha(bg_alpha))
                .text_color(t.foreground)
                .flex()
                .flex_col()
                .gap(px(6.0))
                .when(!attachment_nodes.is_empty(), |this| {
                    this.child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(6.0))
                            .mb(px(4.))
                            .children(attachment_nodes),
                    )
                })
                .when(!text.is_empty(), |el| {
                    el.child(
                        div()
                            .debug_selector(move || text_selector.to_string())
                            .text_size(px(13.0))
                            .line_height(px(13.0 * 1.45))
                            .child(gpui_kit::base::SelectableText::new(run_id, text)),
                    )
                }),
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------
// 5. Assistant Markdown Reply (`messageResponse.tsx`) — ZERO card box/avatar
// ---------------------------------------------------------------------------

pub use super::markdown::table::TableExport;

pub type MarkdownLinkHandler = Arc<dyn Fn(&SharedString, &mut Window, &mut App) + Send + Sync>;

pub struct AiMarkdownReplyProps {
    pub markdown: SharedString,
    pub on_link: MarkdownLinkHandler,
    pub export_table: fn(TableExport, &mut App) -> bool,
    pub is_streaming: bool,
    pub on_copy_code: Option<SyncCodeHandler>,
    pub on_run_code: Option<SyncCodeHandler>,
    pub on_fork: Option<ClickHandler>,
}

/// Official borderless, avatar-free assistant Markdown reply built on `TextView::markdown`
/// with Claude-style `.stream_fade(is_streaming)`, `.selectable(true)`, and code-block Copy/Run buttons.
pub fn ai_markdown_reply(
    id: SharedString,
    props: AiMarkdownReplyProps,
    tokens: &UiTokens,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let t = *tokens;
    let base_id: ElementId = id.clone().into();
    let extensions = markdown::extensions(
        base_id.clone(), props.markdown.clone(),
        markdown::Options { tokens: t, streaming: props.is_streaming, link: props.on_link.clone(), export: props.export_table },
        window, cx,
    );

    let mut md = TextView::markdown((base_id.clone(), "md"), props.markdown)
        .markdown_extensions(extensions)
        .style(markdown::style(t,window))
        .selectable(true)
        .motion(markdown::motion(props.is_streaming))
        .on_link_click(move |url, event, window, cx| {
            if event.standard_click() {
                (props.on_link)(url, window, cx);
            }
        })
        .text_size(px(13.))
        .line_height(px(21.125))
        .text_color(t.foreground.alpha(0.90));

    let copy_cb = props.on_copy_code;
    let run_cb = props.on_run_code;
    if copy_cb.is_some() || run_cb.is_some() {
        let btn_bg = t.background.alpha(0.85);
        let btn_border = t.border.alpha(0.6);
        let btn_fg = t.muted_foreground;
        let btn_hover_fg = t.foreground;
        let primary = t.primary;

        md = md.code_block_actions(move |code_block, _window, _cx| {
            let code_text = code_block.code();
            let copy_cb = copy_cb.clone();
            let run_cb = run_cb.clone();

            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .when_some(run_cb, |this, run| {
                    let cmd = code_text.clone();
                    this.child(
                        div()
                            .id("ai-code-run")
                            .h(px(22.0))
                            .px(px(6.0))
                            .rounded(px(5.0))
                            .bg(btn_bg)
                            .border_1()
                            .border_color(btn_border)
                            .cursor_pointer()
                            .text_color(primary)
                            .hover(move |s| s.bg(primary.alpha(0.14)))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(3.0))
                            .text_size(px(10.5))
                            .font_weight(FontWeight::MEDIUM)
                            .on_click(move |_, window, cx| run(cmd.clone(), window, cx))
                            .child(Icon::new(IconName::Play).size(px(10.0)))
                            .child("Run"),
                    )
                })
                .when_some(copy_cb, |this, copy| {
                    let cmd = code_text.clone();
                    this.child(
                        div()
                            .id("ai-code-copy")
                            .h(px(22.0))
                            .px(px(6.0))
                            .rounded(px(5.0))
                            .bg(btn_bg)
                            .border_1()
                            .border_color(btn_border)
                            .cursor_pointer()
                            .text_color(btn_fg)
                            .hover(move |s| s.text_color(btn_hover_fg))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(3.0))
                            .text_size(px(10.5))
                            .on_click(move |_, window, cx| copy(cmd.clone(), window, cx))
                            .child(Icon::new(IconName::Copy).size(px(10.0)))
                            .child("Copy"),
                    )
                })
        });
    }

    div()
        .id(base_id.clone())
        .debug_selector(move || id.to_string())
        .min_w_0()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(md)
        .when(!props.is_streaming, |this| {
            this.when_some(props.on_fork, |inner, on_fork| {
                inner.child(
                    div()
                        .id((base_id, "fork"))
                        .self_start()
                        .px(px(4.0))
                        .py(px(2.0))
                        .rounded(px(4.0))
                        .cursor_pointer()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .text_size(px(11.0))
                        .text_color(t.muted_foreground.alpha(0.45))
                        .hover(move |s| s.text_color(t.muted_foreground))
                        .on_click(move |ev, window, cx| on_fork(ev, window, cx))
                        .child(Icon::new(IconName::GitFork).size(px(11.0)))
                        .child("Fork from here"),
                )
            })
        })
        .into_any_element()
}

// ---------------------------------------------------------------------------
// 6. Thinking Block (`ThinkingBlock.tsx`) — Borderless + Shimmer + Top-Fade Body
// ---------------------------------------------------------------------------

/// Truncate thinking text to the official 60-character single-line preview.
pub fn thinking_preview_line(thinking: &str) -> String {
    let mut units=0;
    for (offset,ch) in thinking.char_indices(){units+=ch.len_utf16();if units>AI_THINKING_PREVIEW_CHARS{return format!("{}…",&thinking[..offset]);}}
    thinking.to_owned()
}

pub struct AiThinkingBlockProps {
    pub thinking: SharedString,
    pub elapsed_ms: Option<u64>,
    pub labels:netcatty_ui::i18n::Messages,
    pub scroll:ScrollHandle,
    pub rotate_from: Option<f32>,
    pub is_streaming: bool,
    pub expanded: bool,
    pub on_toggle: Option<Rc<dyn Fn(&mut App)>>,
}

/// Official borderless `ThinkingBlock.tsx`:
/// - Streaming: `ChevronDown` + `ShimmerText("Thinking")` + tabular `Xs`
/// - Completed: `ChevronRight` + `"Thought for Xs"` + 60-char preview
/// - Expanded body: conditional scroll area (`max-h-36` = 144px) with 16px top gradient fade while streaming.
pub fn ai_thinking_block(
    id: impl Into<ElementId>,
    props: AiThinkingBlockProps,
    tokens: &UiTokens,
) -> AnyElement {
    let t = *tokens;
    let base_id: ElementId = id.into();
    let hover_bg=hsla(0.,0.,1.,0.03);
    let elapsed_label=props.elapsed_ms.filter(|s|*s>=1000).map(|ms|format_thinking_duration(ms/1000)).unwrap_or_default();
    let debug=base_id.to_string();
    let body_visible = props.expanded && !props.thinking.is_empty();
    let target=if props.expanded {1.0} else {0.0};
    let chevron=Icon::new(IconName::ChevronRight).size(px(12.)).flex_shrink_0().text_color(t.muted_foreground.alpha(if props.expanded{0.5}else{0.25}));
    let disclosure=if let Some(from)=props.rotate_from{
        chevron.with_animation((base_id.clone(),if props.expanded{"opening"}else{"closing"}),Animation::new(Duration::from_millis(200)).with_easing(ease_in_out),
            move|ic,p|ic.rotate(percentage((from+(target-from)*p)*0.25))).into_any_element()
    }else{chevron.rotate(percentage(target*0.25)).into_any_element()};
    let mut trigger = div()
        .id((base_id.clone(), "toggle")).debug_selector({let id=debug.clone();move||format!("{id}-toggle")}).w_full().focusable().tab_index(0)
        .px(px(4.0))
        .py(px(2.0))
        .rounded(px(4.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(disclosure);

    if props.is_streaming {
        trigger = trigger
            .child(
                ai_shimmer_text((base_id.clone(), "shimmer"), props.labels.text("ai.chat.thinking"), &t)
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM),
            )
            .when(!elapsed_label.is_empty(), |this| {
                this.child(
                    div()
                        .text_size(px(11.0))
                        .debug_selector(|| "ai-thinking-elapsed".into()).text_color(t.muted_foreground.alpha(0.40)).font_features(tabular_numbers()).flex_shrink_0()
                        .child(elapsed_label),
                )
            });
    } else {
        let header_title = match props.elapsed_ms.filter(|&s| s > 0) {
            Some(ms) => props.labels.format("ai.chat.thoughtFor",&[("duration",&format_thinking_duration(ms/1000))]),
            None => props.labels.text("ai.chat.thought").to_owned(),
        };
        let preview = if !props.expanded && !props.thinking.is_empty() {
            Some(thinking_preview_line(&props.thinking))
        } else {
            None
        };
        trigger = trigger
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.muted_foreground.alpha(0.70))
                    .flex_shrink_0()
                    .debug_selector(|| "ai-thinking-completed".into()).child(header_title),
            )
            .when_some(preview, |this, prev| {
                this.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(11.0))
                        .text_color(t.muted_foreground.alpha(0.4))
                        .debug_selector(|| "ai-thinking-preview".into()).child(prev),
                )
            });
    }

    if let Some(on_toggle) = props.on_toggle {
        let mouse=on_toggle.clone();trigger=trigger.on_click(move|_,_,cx|mouse(cx)).on_key_down(move|e,_,cx|{if matches!(e.keystroke.key.as_str(),"enter"|"space"){cx.stop_propagation();on_toggle(cx);}});
    }

    let body = div()
        .relative()
        .w_full()

        .child(
            div()
                .id((base_id.clone(), "body-scroll")).debug_selector(move||format!("{debug}-body")).track_scroll(&props.scroll)
                .w_full()
                .max_h(px(144.0))
                .overflow_y_scroll()
                .px(px(20.0))
                .text_size(px(12.0))
                .line_height(px(19.5))
                .text_color(t.muted_foreground.alpha(0.60))
                .child(div().id("thinking-text").debug_selector(|| "ai-thinking-text".into()).child(props.thinking)),
        )
        // Top 16px gradient fade while streaming (`h-4 bg-gradient-to-b from-background to-transparent`)
        .when(props.is_streaming, |this| {
            this.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(16.0))
                    .bg(linear_gradient(
                        180.0,
                        linear_color_stop(t.background, 0.0),
                        linear_color_stop(t.background.alpha(0.0), 1.0),
                    )),
            )
        });

    div().mb(px(2.0)).w_full().child(trigger).when(body_visible,|root|root.child(body))
        .into_any_element()
}

// ---------------------------------------------------------------------------
// 7. ToolCall Card & ToolCallGroup (`tool-call.tsx`, `ToolCallGroup.tsx`)
// ---------------------------------------------------------------------------

