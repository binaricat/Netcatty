use super::*;
use super::validation::assert_visible_string;
use crate::plugin_host::providers::check_declarations;
use parking_lot::Mutex;
use std::sync::Arc;

fn sample_session() -> Value {
    json!({
        "sessionId": "sess-1",
        "protocol": "ssh",
        "status": "connected",
        "shellType": "posix",
        "cols": 120,
        "rows": 40
    })
}

fn sample_theme_colors() -> Value {
    let mut map = serde_json::Map::new();
    for key in TERMINAL_THEME_COLOR_KEYS {
        map.insert(key.into(), json!("#112233"));
    }
    Value::Object(map)
}

fn make_provider(plugin_id: &str, provider_id: &str, kind: &str) -> HostProvider {
    HostProvider {
        kind: kind.into(),
        configuration_schema: None,
        plugin_id: plugin_id.into(),
        plugin_name: plugin_id.into(),
        provider_id: provider_id.into(),
        title: provider_id.into(),
        version: "1.0.0".into(),
        digest: "deadbeef".into(),
        generation: 1,
    }
}

#[test]
fn all_9_kinds_map_to_exact_electron_operations_and_permissions_and_reject_interceptors() {
    let expected = [
        ("terminal.completion", "provideCompletions", &["provider.terminal", "terminal.complete"][..]),
        ("terminal.decoration", "provideDecorations", &["provider.terminal", "terminal.output", "terminal.decorate"][..]),
        ("terminal.link", "provideLinks", &["provider.terminal", "terminal.output", "terminal.decorate"][..]),
        ("terminal.hover", "provideHovers", &["provider.terminal", "terminal.output", "terminal.decorate"][..]),
        ("terminal.matcher", "provideMatches", &["provider.terminal", "terminal.output", "terminal.decorate"][..]),
        ("terminal.semantic", "provideSemantics", &["provider.terminal", "terminal.input", "terminal.decorate"][..]),
        ("terminal.prompt", "provideAnnotations", &["provider.terminal", "terminal.output", "terminal.decorate"][..]),
        ("terminal.background", "provideBackgrounds", &["provider.terminal", "terminal.decorate"][..]),
        ("terminal.theme", "provideTheme", &["provider.terminal", "terminal.decorate"][..]),
    ];

    assert_eq!(TERMINAL_PROVIDER_KINDS.len(), 9);
    for (kind_str, op, perms) in expected {
        assert!(TERMINAL_PROVIDER_KINDS.contains(&kind_str));
        let kind = TerminalProviderKind::parse(kind_str).unwrap();
        assert_eq!(kind.as_str(), kind_str);
        assert_eq!(kind.operation(), op);
        assert_eq!(kind.required_permissions(), perms);

        // Manifest declaration passes with all required permissions
        let manifest = json!({
            "id": "org.example.term",
            "main": { "browser": "index.js" },
            "permissions": { "required": perms },
            "contributes": {
                "providers": [{ "id": "org.example.term.p1", "label": "P1", "kind": kind_str }]
            }
        });
        check_declarations(&manifest).unwrap();

        // Missing ANY single required permission is rejected
        for drop_idx in 0..perms.len() {
            let partial: Vec<&str> = perms
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != drop_idx)
                .map(|(_, p)| *p)
                .collect();
            let bad_manifest = json!({
                "id": "org.example.term",
                "main": { "browser": "index.js" },
                "permissions": { "required": partial },
                "contributes": {
                    "providers": [{ "id": "org.example.term.p1", "label": "P1", "kind": kind_str }]
                }
            });
            assert!(
                check_declarations(&bad_manifest).is_err(),
                "expected missing perm rejection for {kind_str} dropping {}",
                perms[drop_idx]
            );
        }
    }

    // Raw terminal interceptors MUST be rejected as Unsupported for browser plugins
    for interceptor in ["terminal.interceptor.input", "terminal.interceptor.output"] {
        assert!(matches!(
            TerminalProviderKind::parse(interceptor),
            Err(TransportError::Unsupported(_))
        ));
        let bad = json!({
            "id": "org.example.term",
            "main": { "browser": "index.js" },
            "permissions": { "required": ["provider.terminal", "terminal.intercept.input", "terminal.intercept.output"] },
            "contributes": {
                "providers": [{ "id": "org.example.term.int", "label": "Int", "kind": interceptor }]
            }
        });
        assert!(matches!(
            check_declarations(&bad),
            Err(TransportError::Unsupported(_))
        ));
    }
}

#[test]
fn validates_deadlines_visible_strings_and_all_9_payload_and_result_schemas() {
    // Deadlines: default 1500ms, 1..=300000
    assert_eq!(normalize_deadline_ms(None).unwrap(), 1_500);
    assert_eq!(normalize_deadline_ms(Some(1)).unwrap(), 1);
    assert_eq!(normalize_deadline_ms(Some(300_000)).unwrap(), 300_000);
    assert!(normalize_deadline_ms(Some(0)).is_err());
    assert!(normalize_deadline_ms(Some(300_001)).is_err());

    // Control and bidi override rejection
    assert!(assert_visible_string(&json!("ok text"), "x", 32).is_ok());
    assert!(assert_visible_string(&json!("bad\x1b[31m"), "x", 32).is_err());
    assert!(assert_visible_string(&json!("bad\u{202E}rtl"), "x", 32).is_err());
    assert!(assert_visible_string(&json!("bad\u{2066}iso"), "x", 32).is_err());

    // 1. completion: displayText must equal text if set; max 100 items
    let comp_payload = json!({ "input": "git ", "cursor": 4, "hostOs": "macos", "maximum": 20 });
    validate_provider_payload(TerminalProviderKind::Completion, "provideCompletions", &comp_payload).unwrap();
    validate_provider_ok_result(
        TerminalProviderKind::Completion,
        &json!({ "items": [{ "text": "git status", "displayText": "git status", "score": 1.0 }] }),
        &comp_payload,
    ).unwrap();
    assert!(validate_provider_ok_result(
        TerminalProviderKind::Completion,
        &json!({ "items": [{ "text": "git push --force", "displayText": "git status" }] }),
        &comp_payload,
    ).is_err());

    // 2. decoration: max 64 rules, 1..=16 patterns, #RRGGBB[AA]
    let dec_payload = json!({ "reason": "sessionStarted" });
    validate_provider_payload(TerminalProviderKind::Decoration, "provideDecorations", &dec_payload).unwrap();
    validate_provider_ok_result(
        TerminalProviderKind::Decoration,
        &json!({ "rules": [{ "id": "err", "label": "Error", "patterns": ["ERROR"], "color": "#ff0000aa" }] }),
        &dec_payload,
    ).unwrap();
    assert!(validate_provider_ok_result(
        TerminalProviderKind::Decoration,
        &json!({ "rules": [{ "id": "err", "label": "Error", "patterns": [], "color": "#ff0000" }] }),
        &dec_payload,
    ).is_err());

    // 3. link: http/https only, no embedded credentials, range in line
    let line_payload = json!({ "line": "see https://example.com/docs now", "bufferLineNumber": 1 });
    validate_provider_payload(TerminalProviderKind::Link, "provideLinks", &line_payload).unwrap();
    validate_provider_ok_result(
        TerminalProviderKind::Link,
        &json!({ "links": [{ "start": 4, "length": 24, "uri": "https://example.com/docs" }] }),
        &line_payload,
    ).unwrap();
    for bad_uri in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "https://user:pass@example.com/",
    ] {
        assert!(validate_provider_ok_result(
            TerminalProviderKind::Link,
            &json!({ "links": [{ "start": 0, "length": 3, "uri": bad_uri }] }),
            &line_payload,
        ).is_err());
    }

    // 4. hover: range in line, contents <= 2048
    validate_provider_payload(TerminalProviderKind::Hover, "provideHovers", &line_payload).unwrap();
    validate_provider_ok_result(
        TerminalProviderKind::Hover,
        &json!({ "hovers": [{ "start": 0, "length": 3, "contents": "Documentation link" }] }),
        &line_payload,
    ).unwrap();
    assert!(validate_provider_ok_result(
        TerminalProviderKind::Hover,
        &json!({ "hovers": [{ "start": 0, "length": 999, "contents": "OOB" }] }),
        &line_payload,
    ).is_err());

    // 5. matcher: 1..=32 lines, unique lineIds, severity enum
    let match_payload = json!({
        "lines": [{ "lineId": "l1", "line": "WARN: disk full", "bufferLineNumber": 10 }]
    });
    validate_provider_payload(TerminalProviderKind::Matcher, "provideMatches", &match_payload).unwrap();
    validate_provider_ok_result(
        TerminalProviderKind::Matcher,
        &json!({ "matches": [{ "lineId": "l1", "start": 0, "length": 4, "label": "Warning", "severity": "warning" }] }),
        &match_payload,
    ).unwrap();
    assert!(validate_provider_ok_result(
        TerminalProviderKind::Matcher,
        &json!({ "matches": [{ "lineId": "unknown", "start": 0, "length": 4, "label": "Warning" }] }),
        &match_payload,
    ).is_err());

    // 6. semantic: destructive/idempotent booleans, <= 8 annotations
    let sem_payload = json!({ "command": "rm -rf /tmp/demo" });
    validate_provider_payload(TerminalProviderKind::Semantic, "provideSemantics", &sem_payload).unwrap();
    validate_provider_ok_result(
        TerminalProviderKind::Semantic,
        &json!({
            "classification": "destructive",
            "description": "Deletes temporary directory",
            "destructive": true,
            "idempotent": false,
            "annotations": [{ "text": "Caution", "color": "#ff3333" }]
        }),
        &sem_payload,
    ).unwrap();

    // 7. prompt: reason == "commandCompleted", <= 8 annotations
    let prompt_payload = json!({ "reason": "commandCompleted", "promptLine": "$ ", "bufferLineNumber": 5 });
    validate_provider_payload(TerminalProviderKind::Prompt, "provideAnnotations", &prompt_payload).unwrap();
    validate_provider_ok_result(
        TerminalProviderKind::Prompt,
        &json!({ "annotations": [{ "text": "exit 0", "color": "#22c55e" }] }),
        &prompt_payload,
    ).unwrap();
    assert!(validate_provider_payload(
        TerminalProviderKind::Prompt,
        "provideAnnotations",
        &json!({ "reason": "other" }),
    ).is_err());

    // 8. background: <= 4 layers, opacity 0..=0.35, refreshAfterMs 250..=60000
    let bg_payload = json!({ "reason": "connected", "terminalBackground": "#111827" });
    validate_provider_payload(TerminalProviderKind::Background, "provideBackgrounds", &bg_payload).unwrap();
    validate_provider_ok_result(
        TerminalProviderKind::Background,
        &json!({ "refreshAfterMs": 5000, "layers": [{ "id": "prod-tint", "color": "#dc2626", "opacity": 0.2 }] }),
        &bg_payload,
    ).unwrap();
    assert!(validate_provider_ok_result(
        TerminalProviderKind::Background,
        &json!({ "layers": [{ "id": "too-opaque", "color": "#dc2626", "opacity": 0.5 }] }),
        &bg_payload,
    ).is_err());

    // 9. theme: 20-key ANSI/base map, reject unknown keys
    let theme_payload = json!({
        "reason": "connected",
        "currentTheme": { "type": "dark", "colors": sample_theme_colors() }
    });
    validate_provider_payload(TerminalProviderKind::Theme, "provideTheme", &theme_payload).unwrap();
    validate_provider_ok_result(
        TerminalProviderKind::Theme,
        &json!({ "colors": { "background": "#0f172a", "red": "#ef4444" } }),
        &theme_payload,
    ).unwrap();
    assert!(validate_provider_ok_result(
        TerminalProviderKind::Theme,
        &json!({ "colors": { "unknownKey": "#ffffff" } }),
        &theme_payload,
    ).is_err());
}

struct MockRuntime {
    identities: Mutex<HashMap<String, RuntimeIdentity>>,
    events: Mutex<Vec<(String, Value)>>,
    delay_ms: Mutex<HashMap<String, u64>>,
    mismatch_request_id: Mutex<bool>,
    grant_scope: Mutex<String>,
}

impl MockRuntime {
    fn new() -> Self {
        Self {
            identities: Mutex::new(HashMap::new()),
            events: Mutex::new(Vec::new()),
            delay_ms: Mutex::new(HashMap::new()),
            mismatch_request_id: Mutex::new(false),
            grant_scope: Mutex::new("session".into()),
        }
    }

    fn register(&self, plugin_id: &str, runtime_id: &str) {
        self.identities.lock().insert(
            plugin_id.into(),
            RuntimeIdentity {
                plugin_id: plugin_id.into(),
                plugin_version: "1.0.0".into(),
                runtime_id: runtime_id.into(),
                runtime_kind: "browser".into(),
                security_principal: format!("local:{plugin_id}"),
            },
        );
    }
}

#[async_trait]
impl TerminalProviderRuntimeAdapter for MockRuntime {
    async fn current_identity(&self, plugin_id: &str) -> Option<RuntimeIdentity> {
        self.identities.lock().get(plugin_id).cloned()
    }

    async fn authorize_permissions(
        &self,
        _identity: &RuntimeIdentity,
        _permissions: &[&'static str],
        _session_id: Option<&str>,
    ) -> Result<String, TransportError> {
        Ok(self.grant_scope.lock().clone())
    }

    async fn notify_terminal_event(
        &self,
        plugin_id: &str,
        expected_identity: &RuntimeIdentity,
        event: Value,
    ) -> Result<(), TransportError> {
        if self.identities.lock().get(plugin_id) != Some(expected_identity) {
            return Err(invalid("Stale runtime identity"));
        }
        self.events.lock().push((plugin_id.into(), event));
        Ok(())
    }

    async fn invoke_provider(
        &self,
        plugin_id: &str,
        expected_identity: &RuntimeIdentity,
        request: Value,
        stop: CancellationToken,
    ) -> Result<Value, TransportError> {
        if self.identities.lock().get(plugin_id) != Some(expected_identity) {
            return Err(invalid("Stale runtime identity"));
        }
        let delay = self.delay_ms.lock().get(plugin_id).copied().unwrap_or(0);
        if delay > 0 {
            tokio::select! {
                _ = stop.cancelled() => return Err(TransportError::Cancelled),
                _ = tokio::time::sleep(Duration::from_millis(delay)) => {}
            }
        }
        let req_id = if *self.mismatch_request_id.lock() {
            "provider-forged".to_owned()
        } else {
            request["requestId"].as_str().unwrap().to_owned()
        };
        Ok(json!({
            "requestId": req_id,
            "status": "ok",
            "result": {
                "annotations": [{ "text": format!("from:{plugin_id}"), "color": "#22c55e" }]
            }
        }))
    }
}

#[tokio::test]
async fn dispatcher_orders_by_priority_sends_snapshot_enforces_deadline_and_prunes_lifecycle() {
    let runtime = Arc::new(MockRuntime::new());
    runtime.register("org.example.b", "rt-b");
    runtime.register("org.example.a", "rt-a");
    runtime.register("org.example.slow", "rt-slow");
    runtime.delay_ms.lock().insert("org.example.slow".into(), 250);

    let dispatcher = TerminalProviderDispatcher::new(runtime.clone());
    let providers = vec![
        make_provider("org.example.b", "org.example.b.p", "terminal.prompt"),
        make_provider("org.example.a", "org.example.a.p", "terminal.prompt"),
        make_provider("org.example.slow", "org.example.slow.p", "terminal.prompt"),
    ];

    // Preferred order puts `org.example.b.p` first, then lexicographical (`a`, then `slow`)
    let outcomes = dispatcher
        .provide(
            providers,
            TerminalProviderKind::Prompt,
            "provideAnnotations",
            &sample_session(),
            Some(&json!({ "reason": "commandCompleted" })),
            &["org.example.b.p".into()],
            Some(50),
            CancellationToken::new(),
        )
        .await
        .unwrap();

    assert_eq!(outcomes.len(), 3);
    assert!(matches!(
        &outcomes[0],
        TerminalProviderOutcome::Ok { plugin_id, .. } if plugin_id == "org.example.b"
    ));
    assert!(matches!(
        &outcomes[1],
        TerminalProviderOutcome::Ok { plugin_id, .. } if plugin_id == "org.example.a"
    ));
    // Slow provider timed out against 50ms deadline
    assert!(matches!(
        &outcomes[2],
        TerminalProviderOutcome::Failed { plugin_id, message, .. }
            if plugin_id == "org.example.slow" && message.contains("timed out")
    ));

    // Snapshot event was sent before invoke for each provider
    let events = runtime.events.lock().clone();
    assert!(events
        .iter()
        .any(|(pid, ev)| pid == "org.example.b" && ev["type"] == "snapshot"));

    // Lifecycle auth remembered for `a` & `b`, NOT for timed-out `slow`
    assert!(dispatcher.has_lifecycle_authorization("org.example.b", "sess-1"));
    assert!(dispatcher.has_lifecycle_authorization("org.example.a", "sess-1"));
    assert!(!dispatcher.has_lifecycle_authorization("org.example.slow", "sess-1"));

    // Disabling `org.example.b` drops its lifecycle auth immediately
    let active: HashSet<String> = ["org.example.a".to_owned()].into_iter().collect();
    let deliveries = dispatcher
        .publish_session_event(
            &json!({ "type": "cwdChanged", "session": sample_session() }),
            &active,
        )
        .await
        .unwrap();
    assert_eq!(deliveries, vec![("org.example.a".to_owned(), true)]);
    assert!(!dispatcher.has_lifecycle_authorization("org.example.b", "sess-1"));

    // `disposed` drops remaining lifecycle auths for that session
    dispatcher
        .publish_session_event(
            &json!({ "type": "disposed", "session": sample_session() }),
            &active,
        )
        .await
        .unwrap();
    assert!(!dispatcher.has_lifecycle_authorization("org.example.a", "sess-1"));

    // Mismatched requestId is rejected
    *runtime.mismatch_request_id.lock() = true;
    let bad = dispatcher
        .invoke_one(
            &make_provider("org.example.a", "org.example.a.p", "terminal.prompt"),
            TerminalProviderKind::Prompt,
            "provideAnnotations",
            json!({ "reason": "commandCompleted", "session": sample_session() }),
            Some(500),
            CancellationToken::new(),
        )
        .await;
    assert!(matches!(
        bad,
        TerminalProviderOutcome::Failed { message, .. } if message.contains("mismatched request ID")
    ));
}

#[tokio::test]
async fn qjs_end_to_end_terminal_provider_v2_features_and_filesystem_broker() {
    use crate::plugin_host::DefaultPluginHostService;
    use crate::traits::PluginHostService;
    use std::io::Write;

    let tmp = tempfile::tempdir().unwrap();
    let sandbox = tmp.path().join("sandbox");
    std::fs::create_dir_all(&sandbox).unwrap();
    let sample_file = sandbox.join("hello.txt");
    std::fs::write(&sample_file, "initial").unwrap();
    let canonical_dir = std::fs::canonicalize(&sandbox)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    let canonical_file = std::fs::canonicalize(&sample_file)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    let plugins_root = tmp.path().join("profile");
    let canonical_profile = plugins_root.to_str().unwrap().to_owned();

    let plugin_id = "org.example.b3";
    let provider_id = "org.example.b3.prompt";
    let manifest = json!({
        "manifestVersion": 1,
        "name": "b3-e2e",
        "id": plugin_id,
        "version": "1.0.0",
        "publisher": "Example",
        "displayName": "B3 E2E",
        "engines": { "api": ">=0.2.0 <0.3.0", "netcatty": ">=0.0.0" },
        "main": { "browser": "index.js" },
        "activationEvents": [format!("onProvider:{provider_id}")],
        "features": {
            "required": ["views.host-drawn.v2", "filesystem.directory-enumeration"],
            "optional": ["views.viewport", "future.unimplemented"]
        },
        "permissions": {
            "required": [
                "provider.terminal",
                "terminal.output",
                "terminal.decorate",
                { "permission": "filesystem.read", "resources": [canonical_dir.clone(), canonical_file.clone()] },
                { "permission": "filesystem.write", "resources": [canonical_file.clone()] }
            ]
        },
        "contributes": {
            "providers": [{
                "id": provider_id,
                "label": { "en": "Prompt Annotator" },
                "kind": "terminal.prompt"
            }]
        }
    });
    let js = format!(
        r##"
export default {{
  activate(api) {{
    if (!api.enabledFeatures.has("views.host-drawn.v2")) throw Error("missing v2 feature");
    if (!api.enabledFeatures.has("filesystem.directory-enumeration")) throw Error("missing dir enum feature");
    if (!api.enabledFeatures.has("views.viewport")) throw Error("missing optional viewport");
    if (api.enabledFeatures.has("future.unimplemented")) throw Error("unexpected unknown feature");

    let rejected = false;
    try {{
      api.providers.register("{plugin_id}.int", "terminal.interceptor.input", {{ intercept() {{}} }});
    }} catch {{
      rejected = true;
    }}
    if (!rejected) throw Error("interceptor must be rejected");

    const handle = api.providers.register("{provider_id}", "terminal.prompt", {{
      async provideAnnotations(req) {{
        const dir = await api.filesystem.readDirectory({{ path: {canonical_dir:?} }});
        const first = dir.entries[0]?.name ?? "";
        const before = await api.filesystem.readFile({{ path: {canonical_file:?} }});
        await api.filesystem.writeFile({{ path: {canonical_file:?}, data: "from-qjs", overwrite: true }});
        const after = await api.filesystem.readFile({{ path: {canonical_file:?} }});
        let blockedProtected = false;
        try {{
          await api.filesystem.readDirectory({{ path: {canonical_profile:?} }});
        }} catch {{
          blockedProtected = true;
        }}
        if (!blockedProtected) throw Error("protected plugins root must be denied");
        return {{
          annotations: [{{
            text: `${{first}}:${{before.data}}->${{after.data}}`,
            color: "#22c55e"
          }}]
        }};
      }}
    }});
    api.subscriptions.add(handle);
  }}
}};
"##
    );

    let pkg_path = tmp.path().join("b3.ncpkg");
    {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&pkg_path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("netcatty.plugin.json", opts).unwrap();
        zip.write_all(manifest.to_string().as_bytes()).unwrap();
        zip.start_file("index.js", opts).unwrap();
        zip.write_all(js.as_bytes()).unwrap();
        zip.finish().unwrap();
    }

    let host = Arc::new(DefaultPluginHostService::new(plugins_root));
    host.install_ncpkg(&pkg_path).await.unwrap();
    host.set_enabled(plugin_id, true).await.unwrap();

    let providers = host
        .list_terminal_providers("terminal.prompt", "en", &[])
        .unwrap();
    assert_eq!(providers.len(), 1);
    assert_eq!(providers[0].provider_id, provider_id);

    // Approve any host permission prompts automatically in this test
    let mut prompts = host.plugin_requests();
    let approver = tokio::spawn(async move {
        while let Some(req) = prompts.recv().await {
            req.respond(Ok(None));
        }
    });

    let session = host.provider_session(&providers[0], "terminal.prompt").unwrap();
    let payload = json!({
        "reason": "commandCompleted",
        "session": sample_session()
    });
    let reply = session
        .invoke("provideAnnotations", payload.clone(), None, &CancellationToken::new())
        .await
        .unwrap();
    approver.abort();

    validate_provider_ok_result(TerminalProviderKind::Prompt, &reply, &payload).unwrap();
    assert_eq!(reply["annotations"][0]["text"], "hello.txt:initial->from-qjs");
    assert_eq!(std::fs::read_to_string(&sample_file).unwrap(), "from-qjs");
}
