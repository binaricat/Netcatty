use super::*;
use gpui_kit::test::TestWindowExt;
use netcatty_transport::{ElicitationAction, ElicitationField};
use serde_json::json;

struct Panel(AiChatPanelState);

impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        render_ai_chat_panel(
            &NetcattyTokens::midnight(),
            &self.0,
            "",
            Rc::new(|_, _, _| {}),
            w,
            cx,
        )
    }
}

fn click(ui: &mut VisualTestContext, id: &'static str) {
    ui.update(|w, cx| w.render_frame(cx));
    let at = ui
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"))
        .center();
    ui.simulate_mouse_move(at, None, Default::default());
    ui.simulate_mouse_down(at, MouseButton::Left, Default::default());
    ui.simulate_mouse_up(at, MouseButton::Left, Default::default());
    ui.run_until_parked();
}

#[::core::prelude::v1::test]
fn acp_answer_sends_only_valid_text_and_removes_completed_cards() {
    let root = tempfile::tempdir().unwrap();
    let state = AiChatPanelState {
        terminal_scope: "answer-fixture".into(),
        vault_dir: Some(root.path().into()),
        ..Default::default()
    };
    let mut app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
        netcatty_ui::init_markdown_editor(cx);
        crate::tokio_bridge::TokioRuntime::init(cx);
    });
    let (_, ui) = app.add_window_view(|_, _| Panel(state.clone()));
    let panel = ui.update(|w, cx| ensure_ai_runtime(w.window_handle().window_id(), &state, cx).0);
    let chat = {
        let mut rt = panel.lock();
        rt.reply.messages.push(LiveChatMessage::new(
            AiMessageRole::Assistant,
            "answer".into(),
            String::new(),
        ));
        rt.sync_active_session_snapshot(AiAgentKind::Codex);
        rt.active_session_id.clone().unwrap()
    };
    let apply = |chunk| {
        panel
            .lock()
            .apply_reply_chunk(&chat, "answer", chunk, AiAgentKind::Codex);
    };
    let ask = |id: &str| {
        let (respond, rx) = async_channel::bounded(1);
        let field:ElicitationField=serde_json::from_value(json!({"id":"q","title":"Comment","fieldType":"string","required":true,"minLength":3,"maxLength":10})).unwrap();
        apply(AiStreamChunk::CodebuddyElicitationRequired {
            elicitation_id: id.into(),
            source: Some("codebuddy-native".into()),
            message: None,
            fields: vec![field],
            respond,
        });
        rx
    };
    let rx = ask("form");
    ui.update(|w, cx| {
        cx.refresh_windows();
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("ai-elicitation-decline-form").is_none());
    click(ui, "ai-answer-form-q");
    ui.update(|w, cx| w.input("ab", cx));
    ui.run_until_parked();
    click(ui, "ai-elicitation-accept-form");
    assert!(rx.try_recv().is_err());
    click(ui, "ai-answer-form-q");
    ui.update(|w, cx| w.input("c", cx));
    ui.run_until_parked();
    click(ui, "ai-elicitation-accept-form");
    let (action, data) = rx.try_recv().unwrap();
    assert_eq!(action, ElicitationAction::Accept);
    assert_eq!(data.unwrap()["q"].as_str().unwrap().len(), 3);
    let withdrawn = ask("withdraw");
    apply(AiStreamChunk::CodebuddyElicitationCompleted(
        "withdraw".into(),
    ));
    assert!(withdrawn.is_closed());
    assert!(panel.lock().reply.pending_elicitations.is_empty());
}
