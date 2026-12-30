use super::*;
use crate::traits::PluginHostService;
use std::io::Write;
use tokio::time::timeout;

const PLUGIN: &str = "org.example.console";
const PROVIDER: &str = "org.example.console.echo";
const TIMEOUT: Duration = Duration::from_secs(8);

const SOURCE: &str = r#"
export default {activate(api) {
    const active = new Map();
    const encoder = new TextEncoder();
    let index = 0;
    function get({payload}) {
        const session = active.get(payload.connectionId);
        if (!session || !payload.operationId) throw Error("Stale control");
        return session;
    }
    const ops = {
        validateConfiguration() { return {valid:true, issues:[]}; },
        probe() { return {available:true}; },
        async open({kind,providerId,payload,input,output}) {
            const reader = await input;
            if(kind !== "connection" || providerId !== api.pluginId+".echo" ||
                !Object.isFrozen(payload.configuration) ||
                payload.credential || payload.authenticationProviderId ||
                payload.columns !== 80 || payload.rows !== 24 ||
                reader.id !== payload.inputStreamId || output.id !== payload.outputStreamId ||
                payload.windowBytes !== 262144) throw Error("Invalid open");
            const mode = payload.configuration.mode;
            if(mode==="bad")return {connectionId:"bad",status:"connected",extra:1};
            if(mode==="early")await output.end();
            if(mode==="stall")return new Promise(()=>{});
            if(mode==="cycle" && active.size!==1) throw Error("Leaked connection");
            const connectionId = String(++index);
            active.set(connectionId,{mode,output,retries:0});
            if(mode==="echo" || mode==="cycle") {
                await output.write(encoder.encode("hello"));
                (async()=>{
                    for (;;) {
                        const chunk = await reader.read();
                        if (chunk === null) return;
                        await output.write(chunk);
                    }
                })().catch(()=>{});
            }
            if(mode==="diagnostics") return {connectionId,status:"connected",diagnostics:[{severity:"warning",message:"Notice"}]};
            return {connectionId,status:mode==="retry"?"connecting":"connected"};
        },
        async resize(req) {
            const {mode,output} = get(req);
            if (mode==="badControl") return {};
            await output.write(encoder.encode(req.payload.columns+"x"+req.payload.rows));
        },
        async signal(req) {
            const {mode,output} = get(req);
            if (mode==="end") return await output.end();
            await output.write(encoder.encode(req.payload.signal));
        },
        getStatus(req) {
            const s = get(req);
            if(s.mode==="retry"&&s.retries===0) return {status:"error",retryable:true};
            if(s.mode==="fail") return {status:"closed",retryable:true,message:"Offline"};
            if(s.mode==="diagnostics") return {status:"error",diagnostics:[{severity:"error",message:"Reason"}]};
            if(s.mode==="badStatus") return {status:"connected",retryable:"yes"};
            return {status:"connected"};
        },
        reconnect(req) { get(req).retries++; },
        close(req) {
            const s = get(req);
            active.delete(req.payload.connectionId);
            if (s.mode==="badClose") return {};
        }
    };
    api.subscriptions.add(api.providers.register(api.pluginId+".echo","connection",ops));
}};
"#;

async fn fixture() -> (tempfile::TempDir, Arc<DefaultPluginHostService>) {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("console.ncpkg");
    let mut pkg = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let manifest = json!({
        "manifestVersion":1,"name":"console","id":PLUGIN,"version":"1.0.0","publisher":"Example",
        "displayName":"Console","engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
        "main":{"browser":"index.js"},"activationEvents":[format!("onProvider:{PROVIDER}")],
        "permissions":{"required":["provider.connection"]},
        "contributes":{"providers":[{"id":PROVIDER,"kind":"connection","label":"Echo",
            "configurationSchema":{"type":"object","properties":{"mode":{"type":"string"}},"required":["mode"],"additionalProperties":false}}]}
    });
    for (name, body) in [
        ("netcatty.plugin.json", manifest.to_string()),
        ("index.js", SOURCE.into()),
    ] {
        pkg.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        pkg.write_all(body.as_bytes()).unwrap();
    }
    pkg.finish().unwrap();
    let host = Arc::new(DefaultPluginHostService::new(tmp.path().join("profile")));
    host.install_ncpkg(&path).await.unwrap();
    host.set_enabled(PLUGIN, true).await.unwrap();
    (tmp, host)
}

fn config(mode: &str) -> PluginConnectionConfig {
    PluginConnectionConfig {
        provider_id: PROVIDER.into(),
        configuration: json!({"mode":mode}),
        authentication_provider_id: None,
        credential_id: None,
        extras: [("credential".into(), json!("must not reach guest"))].into(),
    }
}

async fn connect(
    host: &Arc<DefaultPluginHostService>,
    mode: &str,
) -> Result<Arc<dyn TerminalTransport>, TransportError> {
    timeout(
        TIMEOUT,
        host.connect_terminal(
            "test".into(),
            config(mode),
            80,
            24,
            CancellationToken::new(),
        ),
    )
    .await
    .unwrap()
}

async fn event(events: &Receiver<TransportEvent>) -> TransportEvent {
    timeout(TIMEOUT, events.recv()).await.unwrap().unwrap()
}

async fn output(events: &Receiver<TransportEvent>) -> Bytes {
    match event(events).await {
        TransportEvent::Output(data) => data,
        e => panic!("Expected output, received {e:?}"),
    }
}

#[tokio::test]
async fn installed_echo_reuses_terminal_transport_and_bounds_large_pastes() {
    let (_tmp, host) = fixture().await;
    let t = connect(&host, "echo").await.unwrap();
    assert_eq!(t.session_id(), "test");
    let events = t.events();
    assert!(matches!(
        event(&events).await,
        TransportEvent::Status(SessionStatus::Connected)
    ));
    assert_eq!(output(&events).await, "hello");
    assert!(connect(&host, "echo").await.is_err());
    assert!(t.resize(0, 30).await.is_err());
    t.resize(132, 30).await.unwrap();
    assert_eq!(output(&events).await, "132x30");
    t.interrupt().await.unwrap();
    assert_eq!(output(&events).await, "interrupt");
    let data = Bytes::from((0..(WINDOW * 4 + 3)).map(|i| i as u8).collect::<Vec<_>>());
    let read = async {
        let mut actual = Vec::new();
        while actual.len() < data.len() {
            let chunk = output(&events).await;
            assert!(chunk.len() <= CHUNK);
            actual.extend_from_slice(&chunk);
        }
        assert_eq!(actual, data);
    };
    timeout(TIMEOUT, async {
        let (write, ()) = tokio::join!(t.write(data.clone()), read);
        write.unwrap();
    })
    .await
    .unwrap();
    t.close().await.unwrap();
    assert!(host.connection_ids.lock().is_empty());
    let other = connect(&host, "silent").await.unwrap();
    assert!(t.interrupt().await.is_err());
    t.close().await.unwrap();
    other.resize(120, 30).await.unwrap();
    other.close().await.unwrap();
}

#[tokio::test]
async fn polls_silent_connections_retries_once_and_reports_failure() {
    let (_tmp, host) = fixture().await;
    let t = connect(&host, "retry").await.unwrap();
    for expected in [
        SessionStatus::Connecting,
        SessionStatus::Reconnecting,
        SessionStatus::Connected,
    ] {
        assert!(matches!(event(&t.events()).await,TransportEvent::Status(s) if s==expected));
    }
    t.close().await.unwrap();
    let t = connect(&host, "fail").await.unwrap();
    let _ = event(&t.events()).await;
    assert!(matches!(
        event(&t.events()).await,
        TransportEvent::Status(SessionStatus::Reconnecting)
    ));
    assert!(matches!(event(&t.events()).await,TransportEvent::Error(s) if s.contains("Offline")));
    assert!(matches!(
        event(&t.events()).await,
        TransportEvent::Exited(SessionExit::Unexpected)
    ));
    assert!(host.connection_ids.lock().is_empty());
}

#[tokio::test]
async fn rejects_bad_input_and_provider_replies_and_handles_end() {
    let (_tmp, host) = fixture().await;
    let mut invalid = config("silent");
    invalid.configuration = json!({});
    assert!(host
        .connect_terminal("test".into(), invalid, 80, 24, CancellationToken::new())
        .await
        .is_err());
    for mode in ["bad", "early"] {
        assert!(connect(&host, mode).await.is_err());
        assert!(host.connection_ids.lock().is_empty());
    }
    let t = connect(&host, "badControl").await.unwrap();
    assert!(t.resize(81, 24).await.is_err());
    t.close().await.unwrap();
    let t = connect(&host, "badClose").await.unwrap();
    assert!(t.close().await.is_err());
    let t = connect(&host, "badStatus").await.unwrap();
    let _ = event(&t.events()).await;
    assert!(matches!(event(&t.events()).await, TransportEvent::Error(_)));
    let t = connect(&host, "end").await.unwrap();
    let _ = event(&t.events()).await;
    t.interrupt().await.unwrap();
    assert!(matches!(
        event(&t.events()).await,
        TransportEvent::Exited(SessionExit::Exited(Some(0)))
    ));
}

#[tokio::test]
async fn cancelling_open_dropping_and_revoking_release_ownership_and_blocked_writes() {
    let (_tmp, host) = fixture().await;
    let stop = CancellationToken::new();
    let opening = host.connect_terminal("test".into(), config("stall"), 80, 24, stop.clone());
    let cancel = async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        stop.cancel();
    };
    let (result, ()) = timeout(TIMEOUT, async { tokio::join!(opening, cancel) })
        .await
        .unwrap();
    assert!(result.is_err());
    assert!(host.connection_ids.lock().is_empty());

    let t = connect(&host, "silent").await.unwrap();
    let events = t.events();
    drop(t);
    timeout(TIMEOUT, async { while events.recv().await.is_ok() {} })
        .await
        .unwrap();
    assert!(host.connection_ids.lock().is_empty());

    let t = connect(&host, "silent").await.unwrap();
    let paste = t.write(Bytes::from(vec![1; WINDOW * 8]));
    tokio::pin!(paste);
    assert!(timeout(Duration::from_millis(60), &mut paste)
        .await
        .is_err());
    host.revoke_grants(PLUGIN).unwrap();
    assert!(timeout(TIMEOUT, paste).await.unwrap().is_err());
    let _ = event(&t.events()).await;
    assert!(matches!(event(&t.events()).await, TransportEvent::Error(_)));
    assert!(t.interrupt().await.is_err());
    assert!(host.connection_ids.lock().is_empty());
}

#[tokio::test]
async fn repeated_open_and_close_releases_session_ids() {
    let (_tmp, host) = fixture().await;
    // Pin the same worker so a fresh JS context cannot conceal stale state.
    let pin = host
        .connect_terminal(
            "pin".into(),
            config("silent"),
            80,
            24,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    for n in 0..100 {
        let t = connect(&host, "cycle").await.unwrap();
        let _ = event(&t.events()).await;
        assert_eq!(output(&t.events()).await, "hello");
        let data = Bytes::from(vec![n; 1024]);
        t.write(data.clone()).await.unwrap();
        assert_eq!(output(&t.events()).await, data);
        t.close().await.unwrap();
        assert_eq!(host.connection_ids.lock().len(), 1);
    }
    pin.close().await.unwrap();
    assert!(host.connection_ids.lock().is_empty());
}

#[tokio::test]
async fn approval_is_limited_to_one_session_and_never_reused_for_a_new_connection() {
    let (_tmp, host) = fixture().await;
    let revision = host
        .permission_snapshot(PLUGIN, "1.0.0")
        .unwrap()
        .policy_revision;
    host.set_permission_mode(PLUGIN, "provider.connection", "ask", &revision)
        .unwrap();
    let mut prompts = host.plugin_requests();
    for grant in [true, false] {
        let host_copy = host.clone();
        let opening = tokio::spawn(async move { connect(&host_copy, "silent").await });
        let prompt = timeout(TIMEOUT, prompts.recv()).await.unwrap().unwrap();
        assert!(prompt.ask);
        assert_eq!(prompt.plugin_id, PLUGIN);
        assert_eq!(prompt.args, json!([PROVIDER, "open"]));
        if grant {
            prompt.respond(Ok(None));
            let t = opening.await.unwrap().unwrap();
            timeout(TIMEOUT, async {
                t.resize(120, 45).await.unwrap();
                t.interrupt().await.unwrap();
                t.close().await.unwrap();
            })
            .await
            .unwrap();
        } else {
            prompt.deny();
            assert!(opening.await.unwrap().is_err());
        }
        assert!(host.connection_ids.lock().is_empty());
    }
}

#[tokio::test]
async fn provider_diagnostics_reach_open_log_and_explain_silent_failures() {
    let (_tmp, host) = fixture().await;
    let t = connect(&host, "diagnostics").await.unwrap();
    let events = t.events();
    assert!(
        matches!(event(&events).await,TransportEvent::ConnectionProgress(p) if p.log_line=="[Plugin warning] Notice")
    );
    assert!(matches!(
        event(&events).await,
        TransportEvent::Status(SessionStatus::Connected)
    ));
    assert!(
        matches!(event(&events).await,TransportEvent::Error(e) if e.contains("[Plugin error] Reason"))
    );
}
