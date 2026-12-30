//! A card is a bounded static view. Its buttons can only request tools
//! registered on this page. The host displays and confirms the real call.
use super::*;
use crate::chrome::plugins::semantic_renderer::passive::Snapshot;
use netcatty_ui::prelude::{NcButton, NcButtonSize, NcButtonVariant};
use serde_json::Value as Json;

pub(super) mod history;

#[derive(Clone)]
enum Origin {
    Current(Arc<str>),
    History(uuid::Uuid),
}

pub(super) struct Card {
    pub(super) content: Snapshot,
    actions: Vec<Action>,
    details: Option<(String, Snapshot)>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Action {
    tool_name: String,
    label: String,
    args: Json,
}

impl Card {
    pub(super) fn parse(mut value: Json) -> Option<Self> {
        if value["kind"] != "view"
            || value.to_string().len() > 256 * 1024
            || value.as_object()?.len() != 3 + usize::from(value.get("details").is_some())
            || value["actions"].as_array()?.len() > 6
        {
            return None;
        }
        let actions: Vec<Action> = serde_json::from_value(value["actions"].take()).ok()?;
        for a in &actions {
            if !(1..=64).contains(&a.tool_name.len())
                || !a
                    .tool_name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
                || !(1..=64).contains(&a.label.chars().count())
                || a.label.chars().any(char::is_control)
                || !a.args.is_object()
                || a.args.to_string().len() > 32 * 1024
            {
                return None;
            }
        }
        let details = if let Some(details) = value.get_mut("details") {
            let label = details["label"].as_str()?.trim().to_owned();
            if details.as_object()?.len() != 2
                || !(1..=64).contains(&label.chars().count())
                || label.chars().any(char::is_control)
            {
                return None;
            }
            Some((label, Snapshot::parse(details["content"].take())?))
        } else {
            None
        };
        Some(Self {
            content: Snapshot::parse(value["content"].take())?,
            actions,
            details,
        })
    }
}

#[::core::prelude::v1::test]
fn static_cards_reject_active_content_and_invalid_actions() {
    let mut data = serde_json::json!({"kind":"view","content":{"id":"a","kind":"Stack","props":{}},"actions":[]});
    assert!(Card::parse(data.clone()).is_some());
    let mut disclosure = data.clone();
    disclosure["details"] = serde_json::json!({"label":"More","content":data["content"]});
    assert!(Card::parse(disclosure.clone()).is_some());
    disclosure["details"]["content"]["events"] = serde_json::json!(["click"]);
    assert!(Card::parse(disclosure).is_none());
    data["content"]["events"] = serde_json::json!(["click"]);
    assert!(Card::parse(data.clone()).is_none());
    data["content"]["events"] = serde_json::json!([]);
    data["actions"] = serde_json::json!([{"label":"Go","toolName":"foreign.tool","args":{}}]);
    assert!(Card::parse(data.clone()).is_none());
    data["actions"][0]["toolName"] = serde_json::json!("A-".repeat(32));
    assert!(Card::parse(data.clone()).is_some());
    data["actions"][0]["toolName"] = serde_json::json!("A".repeat(65));
    assert!(Card::parse(data).is_none());
}

pub(super) fn collect(
    panel: &mut LiveAiPanelRuntime,
    chat: &str,
    message: &str,
    rx: &async_channel::Receiver<Json>,
) {
    let reply = if panel.active_session_id.as_deref() == Some(chat) {
        &mut panel.reply
    } else if let Some(other) = panel.background_replies.get_mut(chat) {
        other
    } else {
        return;
    };
    if reply.cancel.is_none() {
        return;
    }
    let Some(row) = reply.messages.iter_mut().find(|m| m.id == message) else {
        return;
    };
    while let Ok(value) = rx.try_recv() {
        let raw: Arc<str> = Arc::from(value.to_string());
        if let Some(card) = Card::parse(value) {
            if row.plugin_views.len() >= 3 {
                row.plugin_views.remove(0);
            }
            row.plugin_views.push(raw.clone());
            if reply.plugin_cards.len() >= 3 {
                reply.plugin_cards.remove(0);
            }
            reply.plugin_cards.push((raw, card));
            reply.revision = reply.revision.wrapping_add(1);
        }
    }
}

pub(super) fn append(
    mut stack: Div,
    rt: &Arc<Mutex<LiveAiPanelRuntime>>,
    message: &LiveChatMessage,
    ui: &UiTokens,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    if message.plugin_views.is_empty() {
        return stack;
    }
    let mut panel = rt.lock();
    let Some(binding) = panel.plugin.clone() else {
        return stack;
    };
    let Some(chat) = panel.active_session_id.clone() else {
        return stack;
    };
    let Some(snapshot) = binding.tools.snapshot() else {
        return stack;
    };
    let start: usize = panel
        .reply
        .messages
        .iter()
        .take_while(|row| row.id != message.id)
        .map(|row| row.plugin_views.len())
        .sum();
    for (offset, raw) in message.plugin_views.iter().enumerate() {
        let id = start + offset;
        let cache = &mut panel.reply.plugin_cards;
        // Parsing loaded history grants no authority. Validate on display and
        // resolve actions against the current view again on each click.
        let index = if let Some(i) = cache.iter().position(|(v, _)| v == raw) {
            i
        } else {
            let Some(card) = serde_json::from_str(raw).ok().and_then(Card::parse) else {
                continue;
            };
            if cache.len() >= 3 {
                cache.remove(0);
            }
            cache.push((raw.clone(), card));
            cache.len() - 1
        };
        let card = &panel.reply.plugin_cards[index].1;
        stack = stack.child(paint(
            card,
            Origin::Current(raw.clone()),
            &id.to_string(),
            rt,
            &chat,
            &message.id,
            &snapshot,
            binding.mode,
            panel.is_streaming(),
            ui,
            window,
            cx,
        ));
    }
    stack
}

#[allow(clippy::too_many_arguments)]
fn paint(
    card: &Card,
    origin: Origin,
    id: &str,
    rt: &Arc<Mutex<LiveAiPanelRuntime>>,
    chat: &str,
    mid: &str,
    snapshot: &netcatty_transport::plugin_host::ai_broker::PluginAiSidebarSnapshot,
    mode: AiPermissionMode,
    streaming: bool,
    ui: &UiTokens,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let mut body = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(px(8.))
        .p(px(10.))
        .rounded(px(8.))
        .bg(ui.card)
        .border_1()
        .border_color(ui.border)
        .min_w_0()
        .child(
            card.content
                .paint(ui, window, cx)
                .id(SharedString::from(format!("card-{id}-content")))
                .overflow_x_scroll(),
        );
    let mut buttons = div().flex().flex_wrap().gap(px(6.));
    if let Some((label, details)) = &card.details {
        // Expanding a disclosure is entirely local. No plugin or model request.
        let key = SharedString::from(format!(
            "card-details:{}:{chat}:{}:{mid}:{id}",
            chat.len(),
            mid.len()
        ));
        let open = window.use_keyed_state(key, cx, |_, _| false);
        let expanded = *open.read(cx);
        buttons = buttons.child(
            NcButton::new(SharedString::from(format!("card-{id}-details")), ui)
                .size(NcButtonSize::Sm)
                .variant(NcButtonVariant::Ghost)
                .label(label.clone())
                .icon(if expanded {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .on_click(move |_, _, cx| {
                    open.update(cx, |v, _| *v = !*v);
                    cx.refresh_windows();
                }),
        );
        if expanded {
            let selector = format!("card-{id}-expanded");
            body = body.child(
                details
                    .paint(ui, window, cx)
                    .debug_selector(move || selector.clone()),
            );
        }
    }
    for (index, action) in card.actions.iter().enumerate() {
        let Some(tool) = snapshot
            .tools
            .iter()
            .find(|tool| tool.name == action.tool_name)
        else {
            continue;
        };
        let blocked = mode == AiPermissionMode::Observer && tool.risk != "read";
        let weak = Arc::downgrade(rt);
        let (chat, mid, source) = (chat.to_owned(), mid.to_owned(), origin.clone());
        let qualified = tool.qualified_name.clone();
        let args = action.args.clone();
        let key = format!("card-{id}-{index}");
        buttons = buttons.child(
            NcButton::new(SharedString::from(key.clone()), ui)
                .size(NcButtonSize::Sm)
                .variant(NcButtonVariant::Outline)
                .label(action.label.clone())
                .disabled(blocked || streaming)
                .on_click(move |_, _, cx| {
                    if let Some(rt) = weak.upgrade() {
                        request(
                            rt,
                            &chat,
                            &mid,
                            &source,
                            qualified.clone(),
                            args.clone(),
                            cx,
                        );
                    }
                }),
        );
    }
    body = body.child(buttons);
    body
}

// A card click is local. Feed the same approval and result events as a
// streamed tool call into Catty. Never send the button arguments to a model.
fn request(
    rt: Arc<Mutex<LiveAiPanelRuntime>>,
    chat: &str,
    mid: &str,
    source: &Origin,
    qualified: String,
    args: Json,
    cx: &mut App,
) {
    let mut panel = rt.lock();
    let Some(binding) = panel.plugin.clone() else {
        return;
    };
    if binding.closed.is_cancelled()
        || panel.is_streaming()
        || panel.active_session_id.as_deref() != Some(chat)
    {
        return;
    }
    let Some(turn) = plugin_tools::Turn::new(&binding.tools) else {
        return;
    };
    let current = match source {
        Origin::Current(raw) => panel
            .reply
            .messages
            .iter()
            .any(|m| m.id == mid && m.plugin_views.contains(raw)),
        Origin::History(id) => history::current(&panel.reply, mid, *id, turn.snapshot()),
    };
    if !current {
        return;
    }
    // Local actions restored from a saved card always require a fresh click and
    // confirmation. In Observer, reject a write even if the toolbar just changed.
    if !turn.specs().iter().any(|spec| {
        spec.name == qualified
            && (!spec.is_write_tool || binding.mode != AiPermissionMode::Observer)
    }) {
        return;
    }
    let call = format!("local-{}", uuid::Uuid::new_v4());
    let assistant = format!("ai-msg-{}", uuid::Uuid::new_v4());
    let (respond, answer) = async_channel::bounded(1);
    let cancel = binding.closed.child_token();
    panel.reply.cancel = Some(cancel.clone());
    panel.reply.messages.push(LiveChatMessage {
        streaming: true,
        tool_group_expanded: true,
        ..LiveChatMessage::new(AiMessageRole::Assistant, assistant.clone(), String::new())
    });
    panel.apply_reply_chunk(
        chat,
        &assistant,
        AiStreamChunk::ToolApprovalRequired {
            tool_call_id: call.clone(),
            tool_name: qualified.clone(),
            arguments_json: args.to_string(),
            respond,
        },
        AiAgentKind::Catty,
    );
    drop(panel);
    cx.refresh_windows();
    let (tx, rx) = async_channel::bounded(1);
    let (send, artifacts) = async_channel::bounded(1);
    let stop = cancel.clone();
    crate::tokio_bridge::TokioRuntime::handle(cx).spawn(async move {
        let perform = async {
            if answer.recv().await != Ok(true) {
                return None;
            }
            let result = turn.executor(send)(qualified, args).await;
            Some(result.and_then(|output| {
                let parsed = serde_json::from_str::<Json>(&output)
                    .map_err(|_| "Invalid response".to_string())?;
                match parsed["error"].as_str() {
                    Some(e) => Err(e.to_string()),
                    None => Ok(()),
                }
            }))
        };
        tokio::select! { _=stop.cancelled()=>{}, result=perform=>{let _=tx.send(result).await;} }
    });
    let chat = chat.to_owned();
    let zh = crate::chrome::i18n::Messages::current(cx)
        .locale()
        .starts_with("zh");
    cx.spawn(async move |cx: &mut AsyncApp| {
        let Ok(result) = rx.recv().await else { return };
        if cancel.is_cancelled() {
            return;
        }
        let mut panel = rt.lock();
        if let Some(status) = result {
            collect(&mut panel, &chat, &assistant, &artifacts);
            let is_error = status.is_err();
            let output = status.err().unwrap_or_else(|| {
                if zh {
                    "已收到插件回复".into()
                } else {
                    "Plugin responded".into()
                }
            });
            panel.apply_reply_chunk(
                &chat,
                &assistant,
                AiStreamChunk::ToolResult {
                    tool_call_id: call,
                    output: output.clone(),
                    is_error,
                },
                AiAgentKind::Catty,
            );
            panel.apply_reply_chunk(
                &chat,
                &assistant,
                // Keep the plugin's diagnostic on the local tool row only.
                // A plugin error can echo private arguments into the transcript.
                AiStreamChunk::TextDelta(if is_error {
                    if zh {
                        "插件操作失败".into()
                    } else {
                        "Plugin action failed".into()
                    }
                } else {
                    output
                }),
                AiAgentKind::Catty,
            );
        }
        panel.apply_reply_chunk(&chat, &assistant, AiStreamChunk::Done, AiAgentKind::Catty);
        drop(panel);
        cx.update(|cx| cx.refresh_windows());
    })
    .detach();
}
