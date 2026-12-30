//! Electron stores inline render data on the tool result. Rebuild a passive
//! view only for visible rows. Never mutate the saved record or replay a call.
use super::*;
use netcatty_transport::plugin_host::{ai_broker::PluginAiSidebarSnapshot, historical_tool_view};
use uuid::Uuid;

enum State {
    Pending,
    Ready(Option<Card>),
}

pub(in super::super) struct Entry {
    id: Uuid,
    mid: String,
    call: String,
    name: String,
    output: SharedString,
    dark: bool,
    registrations: Vec<Uuid>,
    state: State,
    seen: Instant,
}

impl Entry {
    fn matches(&self, mid: &str, call: &LiveToolCall, live: &PluginAiSidebarSnapshot) -> bool {
        self.mid == mid
            && self.call == call.id
            && self.name == call.tool_name
            && eligible(call) == Some(&self.output)
            && self
                .registrations
                .iter()
                .copied()
                .eq(live.tools.iter().map(|t| t.registration))
    }
}

pub(super) fn current(
    reply: &ChatReply,
    mid: &str,
    id: Uuid,
    live: &PluginAiSidebarSnapshot,
) -> bool {
    reply.history_cards.iter().any(|e| {
        e.id == id
            && matches!(e.state, State::Ready(Some(_)))
            && reply
                .messages
                .iter()
                .any(|m| m.id == mid && m.tool_calls.iter().any(|call| e.matches(mid, call, live)))
    })
}

fn eligible(call: &LiveToolCall) -> Option<&SharedString> {
    if call.status != AiToolCallStatus::Completed
        || call.result_in_separate_row
        || !call.tool_name.starts_with("plugin_")
        || call
            .result_tool_name
            .as_ref()
            .is_some_and(|n| n != &call.tool_name)
        || call.command.is_empty()
    {
        return None;
    }
    call.output
        .as_ref()
        .filter(|v| v.len() <= 512 * 1024 && v.contains("_netcattyArtifact"))
}

fn convert(
    raw: &str,
    name: &str,
    view: &str,
    snapshot: &PluginAiSidebarSnapshot,
    dark: bool,
) -> Option<Json> {
    use netcatty_chat_ui::ai::tool_artifacts::{
        parse_plugin_tool_artifact, parse_result_payload_str,
    };
    parse_plugin_tool_artifact(name, raw, false)?;
    let payload = parse_result_payload_str(raw)?;
    historical_tool_view(
        payload.get("_netcattyArtifact")?,
        name,
        view,
        snapshot,
        dark,
    )
}

pub(in super::super) fn preview(
    rt: &Arc<Mutex<LiveAiPanelRuntime>>,
    msg: &LiveChatMessage,
    call: &LiveToolCall,
    position: (usize, usize),
    ui: &UiTokens,
    window: &mut Window,
    cx: &mut App,
) -> Option<Div> {
    let raw = eligible(call)?;
    let mid = call.display_owner.as_ref().map_or(&msg.id, |(id, _)| id);
    let mut panel = rt.lock();
    let binding = panel.plugin.clone()?;
    let chat = panel.active_session_id.clone()?;
    let snapshot = binding.tools.snapshot()?;
    let dark = ui.is_dark;
    let streaming = panel.is_streaming();
    let cache = &mut panel.reply.history_cards;
    if let Some(entry) = cache
        .iter_mut()
        .find(|e| e.dark == dark && e.matches(mid, call, &snapshot))
    {
        entry.seen = Instant::now();
        let State::Ready(Some(card)) = &entry.state else {
            return None;
        };
        return Some(paint(
            card,
            Origin::History(entry.id),
            &format!("history-{}-{}", position.0, position.1),
            rt,
            &chat,
            mid,
            &snapshot,
            binding.mode,
            streaming,
            ui,
            window,
            cx,
        ));
    }
    // Keep at most two outstanding conversions and avoid evicting the current viewport.
    if cache
        .iter()
        .filter(|e| matches!(e.state, State::Pending))
        .count()
        >= 2
    {
        return None;
    }
    if cache.len() >= 12 {
        let (index, _) = cache
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                !matches!(e.state, State::Pending) && e.seen.elapsed().as_millis() > 100
            })
            .min_by_key(|(_, e)| e.seen)?;
        cache.swap_remove(index);
    }
    let id = Uuid::new_v4();
    let name = call.tool_name.clone();
    let raw = raw.clone();
    cache.push(Entry {
        id,
        mid: mid.clone(),
        call: call.id.clone(),
        name: name.clone(),
        output: raw.clone(),
        dark,
        registrations: snapshot.tools.iter().map(|t| t.registration).collect(),
        state: State::Pending,
        seen: Instant::now(),
    });
    drop(panel);
    let weak = Arc::downgrade(rt);
    let view = binding.tools.view_id().to_owned();
    let closed = binding.closed;
    let task = cx.background_executor().spawn(async move {
        if closed.is_cancelled() {
            return None;
        }
        convert(&raw, &name, &view, &snapshot, dark)
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let value = task.await;
        let Some(rt) = weak.upgrade() else { return };
        let mut panel = rt.lock();
        let reply = if panel.active_session_id.as_deref() == Some(&chat) {
            &mut panel.reply
        } else if let Some(reply) = panel.background_replies.get_mut(&chat) {
            reply
        } else {
            return;
        };
        let Some(entry) = reply.history_cards.iter_mut().find(|e| e.id == id) else {
            return;
        };
        entry.state = State::Ready(value.and_then(Card::parse));
        reply.revision = reply.revision.wrapping_add(1);
        drop(panel);
        cx.update(|cx| cx.refresh_windows());
    })
    .detach();
    None
}

// A nested/malformed envelope containing the private field is not safe to
// replay. Retain ordinary text and the public siblings of an inline card.
pub(in super::super) fn for_model(body: &str) -> Option<std::borrow::Cow<'_, str>> {
    if !body.contains("_netcattyArtifact") && !body.contains("\\u") {
        return Some(body.into());
    }
    let mut payload = netcatty_chat_ui::ai::tool_artifacts::parse_result_payload_str(body)?;
    payload.remove("_netcattyArtifact");
    let safe = Json::Object(payload).to_string();
    (!safe.contains("\"_netcattyArtifact\"") && !safe.contains("\\\"_netcattyArtifact\\\""))
        .then_some(safe.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use netcatty_transport::plugin_host::ai_broker::{
        sidebar::build_qualified_tool_name, PluginAiToolSpec,
    };
    use serde_json::json;
    const PLUGIN: &str = "org.example.rain";
    const VIEW: &str = "org.example.rain.now";
    fn tool(name: &str) -> PluginAiToolSpec {
        PluginAiToolSpec {
            registration: Uuid::new_v4(),
            plugin_id: PLUGIN.into(),
            plugin_name: "Rain".into(),
            name: name.into(),
            qualified_name: build_qualified_tool_name(PLUGIN, name),
            description: String::new(),
            input_schema: json!({"type":"object"}),
            risk: "write".into(),
            view_id: Some(VIEW.into()),
        }
    }

    #[::core::prelude::v1::test]
    fn electron_preview_requires_live_original_view_tool_and_matching_result() {
        let mut snap = PluginAiSidebarSnapshot {
            tools: vec![tool("forecast"), tool("bookmark")],
            ..Default::default()
        };
        let name = &snap.tools[0].qualified_name;
        let payload = json!({"_netcattyArtifact":{
            "_netcattyPluginId":PLUGIN,"_netcattyToolName":"forecast","_netcattyViewId":VIEW,
            "kind":"bi-chart","title":"Rain","chartSpec":{"type":"bar","categories":["Tue"],"series":[{"name":"rain","id":"rain","values":[4]}]},
            "pinAction":{"toolName":"bookmark","label":"Save","args":{"city":"Shanghai"}}}});
        let rows = vec![
            json!({"id":"a","role":"assistant","toolCalls":[{"id":"one","name":name,"arguments":{}}]}),
            json!({"id":"b","role":"tool","toolResults":[{"toolCallId":"one","toolName":name,"content":payload}]}),
        ];
        let mut reply = ChatReply {
            messages: LiveChatSession::paired_messages(&rows),
            ..Default::default()
        };
        assert!(eligible(&reply.messages[0].tool_calls[0]).is_none());
        let call = &reply.messages[1].tool_calls[0];
        let raw = eligible(call).unwrap();
        let card = Card::parse(convert(raw, name, VIEW, &snap, false).unwrap()).unwrap();
        assert_eq!(card.actions[0].tool_name, "bookmark");
        let id = Uuid::new_v4();
        reply.history_cards.push(Entry {
            id,
            mid: "b".into(),
            call: "one".into(),
            name: name.clone(),
            output: raw.clone(),
            dark: false,
            registrations: snap.tools.iter().map(|t| t.registration).collect(),
            state: State::Ready(Some(card)),
            seen: Instant::now(),
        });
        assert!(current(&reply, "b", id, &snap));
        assert!(!current(&reply, "a", id, &snap));
        snap.tools[1].registration = Uuid::new_v4();
        assert!(!current(&reply, "b", id, &snap));
        let call = &mut reply.messages[1].tool_calls[0];
        call.result_tool_name = Some("other".into());
        assert!(eligible(call).is_none());
        call.result_tool_name = None;
        call.status = AiToolCallStatus::Error;
        assert!(eligible(call).is_none());
    }
}
