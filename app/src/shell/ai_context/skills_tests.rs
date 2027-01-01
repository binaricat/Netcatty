use super::*;
use crate::shell::ui_test_support::{offline_window, wait};
use gpui_kit::VisualTestContext;

fn file(name: &str) -> ChatFile {
    ChatFile::from_record(
        &json!({"filename":name,"mediaType":"text/markdown","base64Data":"IyBEcmFmdAo="}),
    )
    .unwrap()
}

fn call(
    ui: &mut VisualTestContext,
    dispatcher: &Arc<dyn ExternalMcpToolDispatcher>,
    name: &'static str,
    args: Value,
) -> Result<Value, String> {
    let (tx, rx) = async_channel::bounded(1);
    let d = dispatcher.clone();
    ui.update(|_, cx| {
        crate::tokio_bridge::TokioRuntime::handle(cx).spawn(async move {
            let _ = tx.send(d.call_tool("client", name, args).await).await;
        });
    });
    wait(ui, "skills reply", |_| !rx.is_empty() || rx.is_closed());
    rx.try_recv().unwrap()
}

#[::core::prelude::v1::test]
fn sidebar_codex_injects_mcp_without_public_http_unless_disabled() {
    use gpui_kit::test::TestWindowExt;
    use std::os::unix::fs::PermissionsExt;
    use crate::chrome::side_panel::state::AiAgentKind;
    for mode in ["mcp", "disabled"] {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("isolated-agent-bin");
        std::fs::create_dir(&bin).unwrap();
        let agent = bin.join("codex");
        std::fs::write(&agent, r#"#!/bin/sh
[ "$1" = --version ] && { echo 'codex-cli 0.180.0'; exit; }
[ "$1" = exec ] || exit 1
cat >/dev/null
case "$*" in
  *mcp_servers.netcatty.url=*) test -n "$NETCATTY_MCP_TOKEN" && echo mcp ;;
  *) test -z "$NETCATTY_MCP_TOKEN" && echo disabled ;;
esac > "$0.result"
echo '{"type":"thread.started","thread_id":"fixture"}'
echo '{"type":"turn.completed"}'
"#).unwrap();
        std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut settings = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        settings.update_settings(|s| {
            s.ai.tool_integration_mode = mode.into();
        }).unwrap();
        settings.update_local_ui("netcatty_ai_external_agents_v1", |rows: &mut Value| {
            *rows = json!([{
                "id":"codex", "enabled":true, "sdkBackend":"codex", "command":agent
            }]);
        }).unwrap();
        let (_app, shell, mut ui) = offline_window(dir.path());
        assert!(!netcatty_transport::external_mcp_loopback::shared().is_running());
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem { id: "origin".into(), title: "origin".into(), kind: WorkTabKind::Local,
                distro: None, host_id: None, address: None, status: crate::model::SessionStatus::Disconnected });
            s.set_active_tab_id("origin".into());
            s.side_panel_state.ai.agent = AiAgentKind::Codex;
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        }));
        ui.update(|w, cx| w.render_frame(cx));
        ui.update(|w, cx| shell.update(cx, |s, cx| {
            s.handle_side_panel_action(SidePanelAction::AiSendPromptChip("pwd".into()), w, cx);
        }));
        let result = agent.with_extension("result");
        wait(&mut ui, "Codex launch", |_| result.metadata().is_ok_and(|m| m.len() > 0));
        assert_eq!(std::fs::read_to_string(result).unwrap().trim(), mode);
    }
}

#[::core::prelude::v1::test]
fn chat_scope_filters_other_terminals_attachments_and_cancelled_calls() {
    if crate::shell::ai_privacy_tests::ran_in_privacy_child() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(dir.path());
    let cancel = CancellationToken::new();
    let (dispatcher, other) = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            for id in ["origin", "owned", "unrelated"] {
                s.tabs.push(WorkTabItem {
                    id: id.into(),
                    title: id.into(),
                    kind: WorkTabKind::Local,
                    distro: None,
                    host_id: None,
                    address: None,
                    status: crate::model::SessionStatus::Connected,
                });
                s.workspace_controller.open_workspace_session(
                    id,
                    id,
                    id,
                    "local",
                    TerminalLaunchSpec::Local(netcatty_transport::LocalPtyConfig {
                        program: Some("/bin/cat".into()),
                        ..Default::default()
                    }),
                    None,
                    TerminalConfig::default(),
                    cx,
                );
            }
            s.catty_opened_sessions.register("first", "owned");
        });
        let s = shell.read(cx);
        let bridge = s.side_panel_state.ai.read_tools.clone().unwrap();
        let mode = s.command_policy(true).unwrap().0;
        (
            bridge
                .skills_dispatcher(
                    "origin",
                    "first",
                    vec![file("first.md")],
                    mode,
                    true,
                    cancel.clone(),
                    cx,
                )
                .unwrap(),
            bridge
                .skills_dispatcher(
                    "unrelated",
                    "second",
                    vec![file("second.md")],
                    mode,
                    true,
                    CancellationToken::new(),
                    cx,
                )
                .unwrap(),
        )
    });
    assert!(!netcatty_transport::external_mcp_loopback::shared().is_running());
    let env = call(&mut ui, &dispatcher, "get_environment", json!({})).unwrap();
    assert_eq!(env["hostCount"], 2, "{env}");
    assert_eq!(env["hosts"][0]["sessionId"], "origin");
    assert_eq!(env["hosts"][1]["sessionId"], "owned");
    call(&mut ui, &dispatcher, "vault_hosts_list", json!({})).unwrap();
    assert!(call(&mut ui, &dispatcher, "session_close", json!({"sessionId":"unrelated"})).is_err());
    assert!(call(&mut ui, &dispatcher, "terminal_execute_bulk",
        json!({"sessionIds":["origin", "unrelated"], "command":"pwd"})).is_err());
    let screen = call(&mut ui, &dispatcher, "terminal_read_context", json!({"sessionId":"origin"})).unwrap();
    assert_eq!(screen["sessionId"], "origin");
    assert!(call(&mut ui, &other, "terminal_read_context", json!({"sessionId":"origin"})).is_err());
    assert!(
        call(
            &mut ui,
            &dispatcher,
            "sftp_list",
            json!({"sessionId":"unrelated","path":"/"})
        )
        .is_err()
    );
    assert!(
        call(
            &mut ui,
            &dispatcher,
            "get_environment",
            json!({"chatSessionId":"second"})
        )
        .is_err()
    );
    assert_eq!(
        call(&mut ui, &dispatcher, "list_attachments", json!({})).unwrap()["attachments"][0]["filename"],
        "first.md"
    );
    assert!(
        call(
            &mut ui,
            &dispatcher,
            "read_attachment",
            json!({"filename":"second.md"})
        )
        .is_err()
    );
    let args = json!({"filename":"first.md"});
    assert_eq!(
        call(&mut ui, &dispatcher, "read_attachment", args.clone()).unwrap()["text"],
        "# Draft\n"
    );
    assert!(call(&mut ui, &other, "read_attachment", args).is_err());
    cancel.cancel();
    assert!(call(&mut ui, &dispatcher, "get_environment", json!({})).is_err());
    assert_eq!(
        call(&mut ui, &other, "get_environment", json!({})).unwrap()["hostCount"],
        1
    );
}

#[::core::prelude::v1::test]
fn markdown_import_only_resolves_registered_index() {
    let scope = ChatScope {
        chat: "id".into(),
        origin: "work".into(),
        mode: AiPermissionMode::Confirm,
        use_mcp: false,
        cancel: CancellationToken::new(),
        initial: Vec::new(),
        files: Arc::new(vec![file("a.txt"), file("b.MD")]),
    };
    let read = |args| scope.prepare("vault_notes_import", args);
    assert_eq!(
        read(json!({"attachmentIndex":1})).unwrap(),
        json!({"content":"# Draft\n","fileName":"b.MD"})
    );
    assert!(read(json!({"attachmentIndex":0})).is_err());
    assert!(read(json!({"attachmentIndex":2})).is_err());
    assert!(read(json!({"attachmentIndex":1,"content":"ignored"})).is_err());
}

#[::core::prelude::v1::test]
fn cancellation_withdraws_pending_skills_approval_and_does_not_run_it() {
    withdrawn_approval(true);
}

#[::core::prelude::v1::test]
fn abandoned_cli_call_withdraws_approval_without_stopping_chat() {
    withdrawn_approval(false);
}

fn withdrawn_approval(stop_chat: bool) {
    if crate::shell::ai_privacy_tests::ran_in_privacy_child() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(dir.path());
    let cancel = CancellationToken::new();
    let (tx, rx) = async_channel::bounded(1);
    let abandon = CancellationToken::new();
    let abandoned = abandon.clone();
    ui.update(|_, cx| {
        let s = shell.read(cx);
        let bridge = s.side_panel_state.ai.read_tools.clone().unwrap();
        let mode = s.command_policy(true).unwrap().0;
        assert_eq!(mode, AiPermissionMode::Confirm);
        let dispatcher = bridge
            .skills_dispatcher(
                VAULT_TAB_ID,
                "first",
                vec![file("test.md")],
                mode,
                false,
                cancel.clone(),
                cx,
            )
            .unwrap();
        crate::tokio_bridge::TokioRuntime::handle(cx).spawn(async move {
            let result = tokio::select!{
                result=dispatcher.call_tool("peer", "vault_notes_import", json!({"attachmentIndex":0}))=>result,
                _=abandoned.cancelled()=>Err("CLI paused".into())
            };
            tx.send(result).await.unwrap();
        });
    });
    wait(&mut ui, "pending approval", |ui| {
        ui.update(|_, cx| !shell.read(cx).pending_external_mcp_approvals.is_empty())
    });
    ui.update(|_, cx| {
        let pending = &shell.read(cx).pending_external_mcp_approvals[0];
        assert!(pending.requires_fresh_approval);
        assert!(pending.arguments_preview.contains("test.md"));
    });
    if stop_chat {
        cancel.cancel();
    } else {
        abandon.cancel();
    }
    wait(&mut ui, "withdrawn approval", |ui| {
        ui.update(|_, cx| {
            !rx.is_empty() && shell.read(cx).pending_external_mcp_approvals.is_empty()
        })
    });
    assert!(rx.try_recv().unwrap().is_err());
    ui.update(|_, cx| {
        let s = shell.read(cx);
        let notes = s.read_chat_tool(VAULT_TAB_ID, "vault_notes_list", &json!({}), cx);
        assert!(!notes.to_string().contains("test.md"));
    });
}

#[::core::prelude::v1::test]
fn bound_workspace_open_creates_only_an_owned_pane() {
    use netcatty_domain::models::{BuiltInHostProtocol, Host, HostProtocol};
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(dir.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            vault
                .upsert_host(Host {
                    id: "fixture".into(),
                    label: "Fixture".into(),
                    protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Local)),
                    local_shell: Some("/bin/cat".into()),
                    ..Default::default()
                })
                .unwrap();
            s.ungrouped_hosts = vault
                .to_ui_host_groups()
                .into_iter()
                .find(|g| g.path.is_empty())
                .unwrap()
                .hosts;
            let origin = s
                .create_workspace_targets(false, &["fixture".to_owned()], cx)
                .unwrap()
                .unwrap();
            let ws = s.workspace_controller.get_workspace(&origin).unwrap();
            let initial = ws.read(cx).root.collect_session_ids();
            assert_eq!(initial.len(), 1);
            let scope = ChatScope {
                origin: origin.clone(),
                initial: initial.clone(),
                chat: "one".into(),
                files: Default::default(),
                mode: AiPermissionMode::Auto,
                use_mcp: false,
                cancel: CancellationToken::new(),
            };
            let unavailable = scope
                .local(
                    s,
                    "host_open",
                    &json!({"hostId":"fixture","workspaceId":"gone","newTab":true}),
                    cx,
                )
                .unwrap();
            assert_eq!(unavailable["ok"], false);
            let opened = scope
                .local(
                    s,
                    "host_open",
                    &json!({"hostId":"fixture","newTab":true}),
                    cx,
                )
                .unwrap();
            assert_eq!(opened["workspaceId"], origin, "{opened}");
            assert_eq!(s.tabs.len(), 1);
            assert_eq!(ws.read(cx).root.collect_session_ids().len(), 2);
            let sid = opened["sessionId"].as_str().unwrap();
            assert!(s.catty_opened_sessions.validate("one", sid).is_ok());
            assert!(
                s.catty_opened_sessions
                    .validate("one", &initial[0])
                    .is_err()
            );
            assert_eq!(s.session_close(&origin, "one", sid, cx)["ok"], true);
            assert_eq!(ws.read(cx).root.collect_session_ids(), initial);
        })
    });
}
