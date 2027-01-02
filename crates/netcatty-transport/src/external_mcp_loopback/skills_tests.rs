use super::*;
use serde_json::{Value, json};
#[tokio::test]
async fn tools_restore_only_the_bound_chat_and_mask_results() {
    use crate::ai_model_privacy::PolicyModelPrivacyBridge;
    use netcatty_domain::ai_privacy::AiPrivacyConfig;
    struct Echo;
    #[async_trait::async_trait]
    impl ExternalMcpToolDispatcher for Echo {
        async fn call_tool(&self, _: &str, _: &str, args: Value) -> Result<Value, String> {
            assert_eq!(args["host"], "10.0.0.8");
            Ok(args)
        }
    }
    let bridge = Arc::new(PolicyModelPrivacyBridge::new());
    bridge
        .set_policy(Some(AiPrivacyConfig {
            enabled: true,
            redact_private_ips: true,
            ..Default::default()
        }))
        .unwrap();
    let (privacy, alias, _) = external::prepare(bridge.clone(), "a", true, "10.0.0.8".into(), None)
        .await
        .unwrap();
    let (other, _, _) = external::prepare(bridge.clone(), "b", true, "hello".into(), None)
        .await
        .unwrap();
    let args = json!({"host":alias});
    let tools = ScopedTools(privacy, Arc::new(Echo));
    assert_eq!(
        tools.call_tool("1", "lookup", args.clone()).await.unwrap(),
        args
    );
    assert!(
        ScopedTools(other, Arc::new(Echo))
            .call_tool("2", "lookup", args.clone())
            .await
            .is_err()
    );
    bridge.set_policy(None).unwrap();
    assert!(tools.call_tool("1", "lookup", args).await.is_err());
}

#[tokio::test]
async fn paused_writes_cannot_revive_and_other_sessions_remain_independent() {
    struct Wait;
    #[async_trait::async_trait]
    impl ExternalMcpToolDispatcher for Wait {
        async fn call_tool(&self, _: &str, name: &str, args: Value) -> Result<Value, String> {
            if name == "terminal_execute" && args["wait"] == true {
                std::future::pending::<()>().await;
            }
            Ok(json!({"ok":true}))
        }
    }
    let make = || TurnActions {
        writes: Default::default(),
        inner: Arc::new(Wait),
    };
    let a = make();
    let b = make();
    let writing = a.call_tool("1", "terminal_execute", json!({"wait":true}));
    tokio::pin!(writing);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(5), &mut writing)
            .await
            .is_err()
    );
    assert_eq!(
        a.call_tool("2", "cancel", json!({})).await.unwrap()["cancelled"],
        true
    );
    assert!(
        a.call_tool("3", "terminal_execute", json!({}))
            .await
            .is_err()
    );
    assert!(
        b.call_tool("4", "terminal_execute", json!({}))
            .await
            .is_ok()
    );
    for read in [
        "get_environment",
        "terminal_poll",
        "terminal_stop",
        "sftp_list",
    ] {
        assert!(a.call_tool("5", read, json!({})).await.is_ok());
    }
    assert!(
        a.call_tool("6", "resume", json!({"chatSessionId":"foreign"}))
            .await
            .is_err()
    );
    assert_eq!(
        a.call_tool("7", "resume", json!({})).await.unwrap()["cancelled"],
        false
    );
    assert!(
        tokio::time::timeout(std::time::Duration::from_secs(1), writing)
            .await
            .unwrap()
            .is_err()
    );
    assert!(
        a.call_tool("8", "terminal_execute", json!({}))
            .await
            .is_ok()
    );
}

struct Fixture;
#[async_trait::async_trait]
impl ExternalMcpToolDispatcher for Fixture {
    async fn call_tool(&self, _: &str, name: &str, _: Value) -> Result<Value, String> {
        assert_eq!(name, "get_environment");
        Ok(json!({"ok":true,"hosts":[]}))
    }
}

#[tokio::test]
async fn mcp_turn_has_private_credentials_without_a_cli_or_public_listener() {
    let run = |chat: &'static str| with_turn(
        Some((chat.into(), Arc::new(Fixture))),
        false,
        CancellationToken::new(),
        async {
            let (url, token) = turn_endpoint().unwrap();
            assert_ne!(Some(&url), super::super::shared().endpoint_url().as_ref());
            let mut cmd = Command::new("agent");
            configure_child(&mut cmd);
            assert!(cmd.as_std().get_envs().all(|(_, value)| value.is_none()));
            tokio::task::yield_now().await;
            assert!(turn_endpoint() == Some((url.clone(), token.clone())));
            Ok((url, token))
        },
    );
    let (a, b) = tokio::try_join!(run("first"), run("second")).unwrap();
    assert_ne!(a.0, b.0);
    assert!(a.1 != b.1);
    with_turn(None, false, CancellationToken::new(), async {
        assert!(turn_endpoint().is_none());
        Ok(())
    }).await.unwrap();
}

#[tokio::test]
async fn cli_environment_is_local_to_driver_and_cancel_revokes_endpoint() {
    let cancel = CancellationToken::new();
    let c = cancel.clone();
    let (tx, rx) = tokio::sync::oneshot::channel();
    let task = tokio::spawn(with_turn(
        Some(("chat-1".into(), Arc::new(Fixture))),
        true,
        c.clone(),
        async move {
            let mut cmd = Command::new("mock-agent");
            configure_child(&mut cmd);
            let env = cmd
                .as_std()
                .get_envs()
                .filter_map(|(k, v)| Some((k.to_str()?, v?.to_str()?)))
                .collect::<std::collections::HashMap<_, _>>();
            assert_eq!(env["NETCATTY_CLI_CHAT_SESSION_ID"], "chat-1");
            let path = std::path::PathBuf::from(env["NETCATTY_TOOL_CLI"]);
            assert!(path.exists());
            let addr = CURRENT.with(|t| t.server.address().unwrap());
            assert_ne!(super::super::shared().address(), Some(addr));
            let (url, token) = turn_endpoint().unwrap();
            assert_eq!(url, format!("http://{addr}/mcp"));
            assert!(token == env["NETCATTY_MCP_BEARER_TOKEN"]);
            tx.send((addr, path)).unwrap();
            c.cancelled().await;
            Ok(())
        },
    ));
    let (addr, path) = rx.await.unwrap();
    assert!(turn_endpoint().is_none());
    let mut other = Command::new("outside");
    configure_child(&mut other);
    assert!(
        other
            .as_std()
            .get_envs()
            .all(|(key, val)| key != "NETCATTY_MCP_BEARER_TOKEN" || val.is_none())
    );
    assert!(tokio::net::TcpStream::connect(addr).await.is_ok());
    cancel.cancel();
    task.await.unwrap().unwrap();
    assert!(!path.exists());
    // Winsock takes just over two seconds to report a refused loopback connection.
    let seconds = if cfg!(windows) { 5 } else { 2 };
    tokio::time::timeout(std::time::Duration::from_secs(seconds), async {
        while tokio::net::TcpStream::connect(addr).await.is_ok() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

#[cfg(unix)]
#[tokio::test]
#[ignore = "set NETCATTY_TEST_BINARY to a local GPUI development build"]
async fn agent_process_uses_real_cli_and_private_turn_listener() {
    use crate::external_agent::{ClaudeRequest, run_claude_turn};
    use std::os::unix::fs::PermissionsExt;
    let binary = std::fs::canonicalize(std::env::var_os("NETCATTY_TEST_BINARY").unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let peer = dir.path().join("mock agent");
    std::fs::write(&peer,r#"#!/usr/bin/env python3
import json,os,sys,subprocess,shutil
def send(**row):print(json.dumps(row),flush=True)
req=json.loads(input())
assert 'netcatty-tool-cli' in json.dumps(req)
send(type='control_response',response={'request_id':req['request_id'],'subtype':'success'})
assert json.loads(input())['type']=='user'
assert os.environ['NETCATTY_CLI_CHAT_SESSION_ID']=='chat-fixture'
skill=os.environ['NETCATTY_CLI_SKILL']
assert 'references/exec.md' in open(skill).read()
assert os.path.isfile(os.path.join(os.path.dirname(skill),'references','exec.md'))
assert shutil.which('netcatty-tool-cli')==os.environ['NETCATTY_TOOL_CLI']
assert '--mcp-config' not in sys.argv
out=subprocess.check_output(['netcatty-tool-cli','env','--json'],text=True,timeout=8)
assert json.loads(out)['hosts']==[]
for action,expected in [('cancel',True),('resume',False)]:
    result=subprocess.check_output(['netcatty-tool-cli',action,'--json'],text=True,timeout=8)
    assert json.loads(result)['cancelled']==expected
assert os.environ['NETCATTY_MCP_BEARER_TOKEN'] not in out
send(type='system',subtype='init',session_id='peer')
send(type='stream_event',session_id='peer',event={'type':'content_block_delta','delta':{'type':'text_delta','text':'CLI OK'}})
send(type='result',subtype='success',session_id='peer',is_error=False,result='CLI OK')
"#).unwrap();
    std::fs::set_permissions(&peer, std::fs::Permissions::from_mode(0o700)).unwrap();
    let cancel = CancellationToken::new();
    let result = with_turn(
        Some(("chat-fixture".into(), Arc::new(Fixture))),
        true,
        cancel.clone(),
        async {
            // The test executable itself has no --tool-cli entry point.
            CURRENT
                .with(|t| write_launcher(&t.bin.as_ref().unwrap().0.path().join(launcher()), &binary))
                .unwrap();
            run_claude_turn(
                ClaudeRequest {
                    command: peer.to_str().unwrap(),
                    cwd: dir.path(),
                    prompt: "test",
                    permission_mode: crate::types::AiPermissionMode::Confirm,
                    model: None,
                    resume_session_id: None,
                    mcp_config_json: None,
                    system_context: Some(INSTRUCTIONS),
                    tool_integration_mode: Some("skills"),
                },
                &cancel,
                None,
            )
            .await
        },
    )
    .await
    .unwrap();
    assert_eq!(result.text, "CLI OK");
}
