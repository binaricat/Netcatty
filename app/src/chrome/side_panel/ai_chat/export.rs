//! Explicit exports from the header, matching conversationExport.ts.
use super::*;
use serde_json::Value;
use std::path::PathBuf;
fn timestamp(input: &Value) -> Option<chrono::DateTime<chrono::Utc>> {
    // JavaScript Date clips finite numeric timestamps to whole milliseconds.
    let millis = input.as_f64()?;
    chrono::DateTime::from_timestamp_millis(millis.trunc() as i64)
}

fn date(input: &Value, fmt: &str) -> String {
    timestamp(input)
        .map(|v| v.with_timezone(&chrono::Local).format(fmt).to_string())
        .unwrap_or_default()
}
fn filename(record: &Value, ext: &str) -> String {
    let title = record["title"]
        .as_str()
        .filter(|t| !t.is_empty())
        .unwrap_or("chat");
    let collapsed = title
        .to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let day = timestamp(&record["createdAt"])
        .map(|t| t.format("%Y-%m-%d").to_string())
        .unwrap_or_default();
    format!(
        "netcatty-{}-{day}.{ext}",
        collapsed.chars().take(40).collect::<String>()
    )
}
pub(super) fn display(record: &Value, ext: &str) -> String {
    if ext == "json" {
        return serde_json::to_string_pretty(record).unwrap_or_default();
    }
    let md = ext == "md";
    let title = record["title"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(if md { "Untitled Chat" } else { "Untitled" });
    let created = date(&record["createdAt"], "%x %X");
    let mut lines = if md {
        let scope = &record["scope"];
        vec![
            format!("# {title}"),
            String::new(),
            format!(
                "- **Agent:** {}",
                record["agentId"].as_str().unwrap_or("catty")
            ),
            format!(
                "- **Scope:** {}{}",
                scope["type"].as_str().unwrap_or("global"),
                scope["targetId"]
                    .as_str()
                    .map(|s| format!(" ({s})"))
                    .unwrap_or_default()
            ),
            format!("- **Created:** {created}"),
            format!("- **Updated:** {}", date(&record["updatedAt"], "%x %X")),
            String::new(),
            "---".into(),
            String::new(),
        ]
    } else {
        vec![
            format!("Chat: {title}"),
            format!("Date: {created}"),
            "=".repeat(60),
            String::new(),
        ]
    };
    for msg in record["messages"].as_array().into_iter().flatten() {
        let role = msg["role"].as_str().unwrap_or("");
        let time = date(&msg["timestamp"], "%X");
        if matches!(role, "assistant" | "user") {
            let label = if role == "assistant" {
                "Assistant"
            } else if md {
                "User"
            } else {
                "You"
            };
            let model = if role == "assistant" {
                msg["model"]
                    .as_str()
                    .map(|m| format!(" ({m})"))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            lines.push(if md {
                format!("## {label} [{time}]{model}")
            } else {
                format!("[{time}] {label}:")
            });
            if md {
                lines.push(String::new());
            }
            lines.push(msg["content"].as_str().unwrap_or_default().into());
            if let Some(calls) = msg["toolCalls"].as_array().filter(|v| !v.is_empty()) {
                if md {
                    lines.push(String::new());
                }
                for call in calls {
                    let name = call["name"].as_str().unwrap_or("");
                    if md {
                        lines.extend([
                            format!("### Tool Call: `{name}`"),
                            String::new(),
                            "```json".into(),
                            serde_json::to_string_pretty(&call["arguments"]).unwrap_or_default(),
                            "```".into(),
                            String::new(),
                        ]);
                    } else {
                        lines.push(format!("  > Tool: {name}({})", call["arguments"]));
                    }
                }
            }
            lines.push(String::new());
        } else if role == "tool" {
            if let Some(results) = msg["toolResults"].as_array().filter(|v| !v.is_empty()) {
                for result in results {
                    let error = result["isError"].as_bool().unwrap_or(false);
                    let content = result["content"].as_str().unwrap_or("");
                    if md {
                        lines.extend([
                            format!("### Tool Result{}", if error { " (Error)" } else { "" }),
                            String::new(),
                            "```".into(),
                            content.into(),
                            "```".into(),
                            String::new(),
                        ]);
                    } else {
                        lines.extend([
                            format!("  > Result{}:", if error { " [ERROR]" } else { "" }),
                            format!("  {content}"),
                        ]);
                    }
                }
                if !md {
                    lines.push(String::new());
                }
            }
        }
    }
    lines.join("\n")
}
pub(super) fn menu(
    rt: Arc<Mutex<LiveAiPanelRuntime>>,
    state: &AiChatPanelState,
    agent: AiAgentKind,
    composer: &str,
    t: &UiTokens,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let t = *t;
    let heading = labels.text("ai.chat.exportAs").to_uppercase();
    let trigger = rt.lock().menu_trigger_bounds;
    let below = (window.viewport_size().height - trigger.bottom() - px(14.)).max(px(0.));
    let above = (trigger.top() - px(14.)).max(px(0.));
    const MENU_HEIGHT: f32 = 2. + 12. + 23. + 4. * 31.5;
    let open_below = below >= px(MENU_HEIGHT.ceil()) || below >= above;
    let available = if open_below { below } else { above };
    let heading_text = div()
        .id("ai-export-heading")
        .role(Role::Heading)
        .aria_label(heading.clone())
        .debug_selector(|| "ai-export-heading".into())
        .w_full()
        .h(px(23.))
        .flex_shrink_0()
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(1.6))
        .text_size(px(10.))
        .line_height(px(15.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.muted_foreground.alpha(0.7))
        .children(heading.chars().map(|c| {
            if c == ' ' {
                "\u{a0}".to_owned()
            } else {
                c.to_string()
            }
        }));
    let mut menu = div()
        .id("ai-export-menu")
        .debug_selector(|| "ai-export-menu".into())
        .w(px(160.))
        .p(px(6.))
        .flex()
        .flex_col()
        .when(available > px(0.), |menu| {
            menu.max_h(available).overflow_y_scroll()
        })
        .border_1()
        .border_color(t.border.alpha(0.6))
        .rounded(px(netcatty_ui::tokens::RADIUS_XL))
        .bg(t.popover.alpha(0.95))
        .text_color(t.popover_foreground)
        .shadow_lg()
        .child(heading_text);
    for (id, ext, key, icon) in [
        (
            "ai-export-md",
            "md",
            "ai.chat.exportMarkdown",
            IconName::FileText,
        ),
        (
            "ai-export-json",
            "json",
            "ai.chat.exportJSON",
            IconName::FileBraces,
        ),
        (
            "ai-export-txt",
            "txt",
            "ai.chat.exportPlainText",
            IconName::FileType,
        ),
    ] {
        let panel = rt.clone();
        let label = labels.text(key);
        menu = menu.child(
            div()
                .id(id)
                .debug_selector(move || id.into())
                .focusable()
                .tab_index(0)
                .role(Role::Button)
                .aria_label(label)
                .w_full()
                .h(px(31.5))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(8.))
                .rounded(px(netcatty_ui::tokens::RADIUS_LG))
                .cursor_pointer()
                .text_size(px(13.))
                .line_height(px(19.5))
                .hover(move |style| style.bg(t.accent).text_color(t.accent_foreground))
                .child(
                    Icon::new(icon)
                        .size(px(13.))
                        .flex_shrink_0()
                        .text_color(t.muted_foreground),
                )
                .child(label)
                .on_click(move |_, _, cx| {
                    let record = {
                        let mut view = panel.lock();
                        view.close_popovers();
                        let Some(chat) = view
                            .sessions
                            .iter()
                            .find(|s| Some(&s.id) == view.active_session_id.as_ref())
                        else {
                            return;
                        };
                        if let Some(record) = chat.source.as_ref().filter(|_| !view.is_streaming())
                        {
                            record.clone()
                        } else {
                            let mut chat = chat.clone();
                            chat.messages = view.reply.messages.clone();
                            Arc::new(chat.record(&view.scope))
                        }
                    };
                    let dir = dirs::download_dir()
                        .or_else(dirs::home_dir)
                        .unwrap_or_else(|| PathBuf::from("."));
                    let picker = cx.prompt_for_new_path(&dir, Some(&filename(&record, ext)));
                    let runtime = panel.clone();
                    let worker = cx.background_executor().clone();
                    cx.spawn(async move |cx| {
                        let Ok(Ok(Some(path))) = picker.await else {
                            return;
                        };
                        let result = worker
                            .spawn(async move { std::fs::write(path, display(&record, ext)) })
                            .await;
                        if let Err(e) = result {
                            runtime.lock().panel_command_note = Some(e.to_string());
                            let _ = cx.update(|cx| cx.refresh_windows());
                        }
                    })
                    .detach();
                    cx.refresh_windows();
                }),
        );
    }
    let source = rt.lock().draft_stamp();
    let panel = rt.clone();
    let state = state.clone();
    let key = composer.to_owned();
    let label = labels.text("ai.chat.handoff.action");
    menu = menu.child(
        div()
            .id("ai-handoff")
            .debug_selector(|| "ai-handoff".into())
            .focusable()
            .tab_index(0)
            .role(Role::Button)
            .aria_label(label)
            .w_full()
            .h(px(31.5))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .rounded(px(netcatty_ui::tokens::RADIUS_LG))
            .cursor_pointer()
            .text_size(px(13.))
            .hover(move |style| style.bg(t.accent).text_color(t.accent_foreground))
            .child(Icon::new(IconName::MessageSquare).size(px(13.)).flex_shrink_0())
            .child(div().min_w_0().truncate().child(label))
            .on_click(move |_, window, cx| {
                handoff::start(&panel, &source, &state, agent, &key, window, cx);
            }),
    );
    let (anchor, y) = if open_below {
        (Anchor::TopRight, trigger.bottom() + px(6.))
    } else {
        (Anchor::BottomRight, trigger.top() - px(6.))
    };
    let placement = anchored()
        .anchor(anchor)
        .position(point(trigger.right(), y));
    anchored_menu_surface(menu, placement, rt, true, trigger)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn suggested_names_match_the_original_for_unicode_and_fractional_dates() {
        for (title, timestamp, expected) in [
            ("İ Work", 1786147200000.0, "netcatty-i-work-2026-08-08.json"),
            ("中文聊天", 1786147200000.5, "netcatty--2026-08-08.json"),
            ("A B", -1.75, "netcatty-a-b-1969-12-31.json"),
            ("", -0.75, "netcatty-chat-1970-01-01.json"),
            (
                "The quick brown fox jumps over the lazy dog!",
                0.0,
                "netcatty-the-quick-brown-fox-jumps-over-the-lazy--1970-01-01.json",
            ),
        ] {
            assert_eq!(
                filename(
                    &serde_json::json!({"title":title,"createdAt":timestamp}),
                    "json"
                ),
                expected
            );
        }
    }
}
