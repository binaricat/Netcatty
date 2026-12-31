//! A local, editable snapshot. No model call, clipboard, new session or tool execution.
use super::*;
use netcatty_ui::i18n::Messages;
use std::collections::BTreeSet;

fn excerpt(raw: &str) -> String {
    let plain = netcatty_domain::chat_text_file::split_offers(raw, true).markdown;
    let clean = manager_titles::redact(&plain).split_whitespace().collect::<Vec<_>>().join(" ");
    let short = history_search::prefix(&clean, 600);
    if short.len() == clean.len() {
        clean
    } else {
        format!("{short}...")
    }
}

fn build(messages: &[LiveChatMessage], labels: Messages) -> Option<String> {
    let rows: Vec<_> = messages.iter().filter(|m| {
        matches!(m.role, AiMessageRole::User | AiMessageRole::Assistant)
            && !m.catty_input_rejected && !m.streaming
            && (!m.content.trim().is_empty() || m.error.is_some())
    }).collect();
    let n = rows.len();
    if n == 0 {
        return None;
    }
    let mut selected = BTreeSet::new();
    selected.extend(rows.iter().position(|m| m.role == AiMessageRole::User));
    selected.extend(rows.iter().rposition(|m| m.role == AiMessageRole::User));
    selected.extend(rows.iter().rposition(|m| m.error.is_some()));
    selected.insert(n / 2);
    selected.extend(n.saturating_sub(3)..n);

    let mut lines = Vec::new();
    for index in selected {
        let msg = rows[index];
        let text = excerpt(&msg.content);
        if !text.is_empty() {
            let key = if msg.role == AiMessageRole::User {
                "ai.chat.handoff.request"
            } else {
                "ai.chat.handoff.progress"
            };
            lines.push(format!("> {}: {text}", labels.text(key)));
        }
        if let Some(error) = &msg.error {
            let detail = excerpt(&error.message);
            let detail = history_search::prefix(&detail, 200);
            if !detail.is_empty() {
                lines.push(format!("> {}: {detail}", labels.text("ai.chat.handoff.error")));
            }
        }
    }
    if lines.is_empty() {
        return None;
    }
    Some(format!("{}\n\n{}\n\n{}", labels.text("ai.chat.handoff.intro"),
        lines.join("\n"), labels.text("ai.chat.handoff.next")))
}

pub(super) fn start(
    rt: &Arc<Mutex<LiveAiPanelRuntime>>,
    source: &draft_scope::Stamp,
    state: &AiChatPanelState,
    agent: AiAgentKind,
    composer: &str,
    window: &mut Window,
    cx: &mut App,
) {
    let labels = Messages::current(cx);
    let owner = window.window_handle().window_id();
    let mut panel = rt.lock();
    if !panel.owns_draft(source) || panel.active_session_id.is_none() {
        return;
    }
    panel.close_popovers();
    if panel.blank_draft_busy(owner, composer, cx) {
        panel.panel_command_note = Some(labels.text("ai.chat.handoff.busy").into());
        cx.refresh_windows();
        return;
    }
    let Some(text) = build(&panel.reply.messages, labels) else {
        panel.panel_command_note = Some(labels.text("ai.chat.handoff.empty").into());
        cx.refresh_windows();
        return;
    };
    // The regular new-chat button moves on even when persistence failed.
    // Do not replace the source view or its error banner in that case.
    let selected = panel.visible_agent_id(agent).to_owned();
    if !panel.sync_active_session_snapshot(agent) {
        cx.refresh_windows();
        return;
    }
    panel.selected_agent_id = Some(selected);
    panel.open_blank_after_snapshot();
    panel.update_visible_scope(owner, state, cx);
    panel.panel_command_note = Some(labels.text("ai.chat.handoff.review").into());
    drop(panel);
    replace_composer_text(composer, &text, window, cx);
    cx.refresh_windows();
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(role: AiMessageRole, content: &str) -> LiveChatMessage {
        LiveChatMessage::new(role, "id".into(), content.into())
    }

    #[::core::prelude::v1::test]
    fn handoff_samples_dialogue_and_errors_without_private_payloads() {
        let mut first = row(AiMessageRole::User, "Fix webdav password=secret42");
        first.thinking = Some("private-trace".into());
        let mut last = row(AiMessageRole::Assistant, "");
        last.error = Some(netcatty_domain::ai_error::classify("Timeout Bearer failure-secret"));
        let draft = build(&[
            first,
            row(AiMessageRole::Tool, "tool-data"),
            row(AiMessageRole::Assistant,
                "Verified block\n~~~netcatty-file\n{\"name\":\"x.txt\",\"content\":\"file-data\"}\n~~~\n"),
            row(AiMessageRole::User, "Now retry"),
            last,
        ], Messages::for_locale("en")).unwrap();
        for expected in ["Fix webdav", "Verified block", "Now retry", "Timeout"] {
            assert!(draft.contains(expected), "{expected} missing");
        }
        for hidden in ["private-trace", "secret42", "tool-data", "file-data", "failure-secret"] {
            assert!(!draft.contains(hidden));
        }
    }

    #[::core::prelude::v1::test]
    fn handoff_omits_rejected_input_and_bounds_long_chats() {
        let mut user = row(AiMessageRole::User, "rejected");
        user.catty_input_rejected = true;
        let labels = Messages::for_locale("zh-CN");
        assert!(build(&[user, row(AiMessageRole::Tool, "tool")], labels).is_none());
        let mut chat = vec![row(AiMessageRole::User, "first")];
        chat.extend((0..50).map(|_| row(AiMessageRole::Assistant, &"长".repeat(1800))));
        chat.push(row(AiMessageRole::User, "latest"));
        let draft = build(&chat, labels).unwrap();
        assert!(draft.contains("first") && draft.contains("latest"));
        assert!(draft.encode_utf16().count() < 6500);
    }

    #[cfg(feature = "ui-tests")]
    #[::core::prelude::v1::test]
    fn handoff_respects_parked_drafts_and_preserves_source_files() {
        let mut app = TestAppContext::single();
        app.update(|cx| {
            gpui_kit::init(cx);
            netcatty_ui::init_markdown_editor(cx);
        });
        let window = app.add_empty_window();
        window.update(|w, cx| {
            let owner = w.window_handle().window_id();
            let state = AiChatPanelState { terminal_scope: "local".into(), ..Default::default() };
            let key = composer_input_key(&state, "local");
            let mut panel = LiveAiPanelRuntime { scope: state.history_scope(), ..Default::default() };
            panel.update_visible_scope(owner, &state, cx);
            panel.reply.messages.push(row(AiMessageRole::User, "handoff request"));
            assert!(panel.sync_active_session_snapshot(AiAgentKind::Catty));
            let id = panel.active_session_id.clone();
            panel.active_session_id = None;
            panel.update_visible_scope(owner, &state, cx);
            UiInputRegistry::ensure_textarea(&key, "parked", "", w, cx);
            panel.active_session_id = id.clone();
            panel.update_visible_scope(owner, &state, cx);
            UiInputRegistry::ensure_textarea(&key, "source text", "", w, cx);
            panel.draft_files.push(ChatFile::terminal_selection("attachment").unwrap());
            let source = panel.draft_stamp();
            let rt = Arc::new(Mutex::new(panel));
            start(&rt, &source, &state, AiAgentKind::Catty, &key, w, cx);
            let mut panel = rt.lock();
            assert_eq!(panel.active_session_id, id);
            assert_eq!(UiInputRegistry::value(owner, &key, cx), "source text");
            panel.active_session_id = None;
            panel.update_visible_scope(owner, &state, cx);
            assert_eq!(UiInputRegistry::value(owner, &key, cx), "parked");
            assert!(panel.draft_files.is_empty());
            UiInputRegistry::set_value(&key, "", w, cx);
            panel.active_session_id = id.clone();
            panel.update_visible_scope(owner, &state, cx);
            assert_eq!(UiInputRegistry::value(owner, &key, cx), "source text");
            assert_eq!(panel.draft_files.len(), 1);
            drop(panel);
            start(&rt, &source, &state, AiAgentKind::Catty, &key, w, cx);
            let mut panel = rt.lock();
            assert_eq!(panel.sessions.len(), 1);
            assert!(panel.active_session_id.is_none());
            assert!(panel.reply.messages.is_empty());
            assert!(panel.draft_files.is_empty());
            assert!(UiInputRegistry::value(owner, &key, cx).contains("handoff request"));
            panel.active_session_id = id;
            panel.update_visible_scope(owner, &state, cx);
            assert_eq!(UiInputRegistry::value(owner, &key, cx), "source text");
            assert_eq!(panel.draft_files.len(), 1);
        });
    }
}
