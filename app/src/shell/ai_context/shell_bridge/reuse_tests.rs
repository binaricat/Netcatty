use super::*;
use crate::shell::ui_test_support::offline_window;
use netcatty_domain::models::{BuiltInHostProtocol, Host, HostProtocol};

#[::core::prelude::v1::test]
fn host_open_reuses_only_the_requested_host_and_focuses_its_split() {
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(dir.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            for id in ["first", "second"] {
                vault
                    .upsert_host(Host {
                        id: id.into(),
                        label: id.into(),
                        hostname: "localhost".into(),
                        protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Local)),
                        local_shell: Some("/bin/cat".into()),
                        ..Default::default()
                    })
                    .unwrap();
            }
            s.groups = vault.to_ui_host_groups();
            let first = s.handle_ai_host_open(&json!({"hostId":"first"}), cx);
            assert_eq!(first["reused"], false);

            let second = s.handle_ai_host_open(&json!({"hostId":"second"}), cx);
            assert_eq!(
                second["reused"], false,
                "identical launch options on another host"
            );
            assert_ne!(first["sessionId"], second["sessionId"]);
            let first_tab = s
                .create_workspace_targets(false, &["first".into()], cx)
                .unwrap()
                .unwrap();
            let base = s
                .workspace_controller
                .focused_session_id(&first_tab, cx)
                .unwrap();
            let split = s.handle_ai_host_open(
                &json!({
                    "hostId":"second","workspaceId":first_tab,"newTab":true
                }),
                cx,
            );
            assert_eq!(split["ok"], true, "{split}");
            let workspace = s.workspace_controller.get_workspace(&first_tab).unwrap();
            workspace.update(cx, |ws, cx| {
                ws.set_focused(base, cx);
                ws.toggle_magnify_focused(cx);
            });
            s.set_active_tab_id(VAULT_TAB_ID.into());
            let reused = s.handle_ai_host_open(
                &json!({
                    "hostId":"second","workspaceId":first_tab
                }),
                cx,
            );
            assert_eq!(reused["reused"], true, "{reused}");
            assert_eq!(reused["sessionId"], split["sessionId"]);
            assert_eq!(s.active_tab_id, first_tab);
            assert_eq!(
                workspace.read(cx).focused_session_id,
                split["sessionId"].as_str().unwrap()
            );
            assert!(workspace.read(cx).magnified_session_id.is_none());

            use netcatty_terminal::SessionStatus as Status;
            let set_status = |id: &Value, status, cx: &mut App| {
                let pane = s.workspace_controller.sessions.get_session(id.as_str().unwrap()).unwrap();
                pane.update(cx, |pane, cx| pane.set_status(status, cx));
            };
            set_status(&second["sessionId"], Status::Reconnecting, cx);
            set_status(&split["sessionId"], Status::Connected, cx);
            let args = json!({"hostId":"second"});
            let best = s.handle_ai_host_open(&args, cx);
            assert_eq!(best["sessionId"], split["sessionId"]);
            assert_eq!(best["connected"], true);
            let pane = s.workspace_controller.sessions.get_session(split["sessionId"].as_str().unwrap()).unwrap();
            pane.update(cx, |pane, cx| pane.set_status(Status::Error, cx));
            let pending = s.handle_ai_host_open(&args, cx);
            assert_eq!(pending["sessionId"], second["sessionId"]);
            assert_eq!(pending["status"], "reconnecting");

            use netcatty_transport::external_mcp_loopback::http_security::EXTERNAL_MCP_CHAT_SESSION_ID;
            let ext = s.open_host_for_chat(&args, true, cx);
            assert_eq!(ext["reused"], false);
            s.catty_opened_sessions.register(EXTERNAL_MCP_CHAT_SESSION_ID, ext["sessionId"].as_str().unwrap());
            let ext_again = s.open_host_for_chat(&args, true, cx);
            assert_eq!(ext_again["reused"], true);
            assert_eq!(ext_again["sessionId"], ext["sessionId"]);
            assert_eq!(s.handle_ai_host_open(&args, cx)["sessionId"], second["sessionId"]);
        });
    });
    app.quit();
}
