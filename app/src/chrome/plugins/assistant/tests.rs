use super::*;
use crate::runtime::settings_runtime::SettingsRuntime;
use gpui_kit::test::TestWindowExt;
use netcatty_transport::{plugin_host::DefaultPluginHostService, traits::PluginHostService};
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    time::Duration,
};

const SQL: &str = "SELECT tier, COUNT(*) AS total FROM customers GROUP BY tier ORDER BY total DESC";

#[::core::prelude::v1::test]
fn suggested_prompt_keeps_word_boundaries() {
    assert_eq!(input_prompt("x\nFROM\r用户"), "x\nFROM\r用户");
    assert_eq!(input_prompt(&"行".repeat(8200)).chars().count(), 8192);
}

fn find_demo(
    view: &netcatty_domain::plugin_semantic::SemanticView,
    id: &str,
    parent: Option<String>,
) -> Option<String> {
    let node = view.node(id)?;
    let parent = if node.events.iter().any(|e| e == "click") {
        Some(id.into())
    } else {
        parent
    };
    if node.props["title"] == "Launch Sample SQLite" || node.text.contains("Launch Sample SQLite") {
        return parent;
    }
    node.children
        .iter()
        .find_map(|id| find_demo(view, id, parent.clone()))
}

fn contains_widget(
    view: &netcatty_domain::plugin_semantic::SemanticView,
    id: &str,
    kind: &str,
    title: &str,
) -> bool {
    view.node(id).is_some_and(|n| {
        (if kind == "dashboard" {
            n.text == title || n.props["title"] == title
        } else {
            n.kind == "Textarea" && n.props["value"].as_str().is_some_and(|s| s.contains(SQL))
        }) || n
            .children
            .iter()
            .any(|child| contains_widget(view, child, kind, title))
    })
}

fn model(listener: TcpListener) {
    let mut step = 0;
    while step < 2 {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(6)))
            .unwrap();
        let mut reader = BufReader::new(&socket);
        let mut request = String::new();
        reader.read_line(&mut request).unwrap();
        let mut len = 0;
        for line in reader.by_ref().lines() {
            let line = line.unwrap().to_ascii_lowercase();
            if line.is_empty() {
                break;
            }
            if let Some(n) = line.strip_prefix("content-length:") {
                len = n.trim().parse().unwrap();
            }
        }
        if request.starts_with("GET /v1/models ") {
            let body =
                json!({"object":"list","data":[{"id":"local","object":"model"}]}).to_string();
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",body.len()).unwrap();
            continue;
        }
        assert!(
            request.starts_with("POST /v1/chat/completions "),
            "{request}"
        );
        let mut bytes = vec![0; len];
        reader.read_exact(&mut bytes).unwrap();
        let body: Json = serde_json::from_slice(&bytes).unwrap();
        let tools = body["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 7);
        assert!(tools.iter().all(|t| {
            t["function"]["name"]
                .as_str()
                .unwrap()
                .starts_with("plugin_")
        }));
        let delta = if step == 0 {
            assert!(body.to_string().contains("Active Database Connection:"));
            let name = tools
                .iter()
                .find(|t| {
                    t["function"]["name"]
                        .as_str()
                        .unwrap()
                        .ends_with("_db_run_readonly_sql")
                })
                .unwrap()["function"]["name"]
                .clone();
            let args = json!({"title":"Customer tiers","sql":SQL});
            json!({"tool_calls":[{"index":0,"id":"chart","type":"function","function":{"name":name,"arguments":args.to_string()}}]})
        } else {
            let content = body["messages"].as_array().unwrap().last().unwrap()["content"]
                .as_str()
                .unwrap();
            let result: Json = serde_json::from_str(content).unwrap();
            assert_eq!(result["rows"], json!([["enterprise", 2], ["pro", 1]]));
            assert!(!content.contains("pinAction") && !content.contains("_netcattyArtifact"));
            json!({"content":"# Enterprise leads."})
        };
        step += 1;
        let event = json!({"choices":[{"delta":delta}]});
        let body = format!("data: {event}\n\ndata: [DONE]\n\n");
        write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",body.len()).unwrap();
    }
}

#[::core::prelude::v1::test]
#[ignore = "set NETCATTY_DATABASE_NCPKG to the unmodified Database source package"]
fn sqlite_bi_in_a_gpui_window() {
    exercise_bi(None);
}

#[::core::prelude::v1::test]
#[ignore = "isolated local Qwen and SQLite sample only"]
fn local_qwen_with_sample_database() {
    let port: u16 = std::env::var("NETCATTY_TEST_LOCAL_QWEN_PORT")
        .unwrap()
        .parse()
        .unwrap();
    assert_ne!(port, 0);
    exercise_bi(Some(port));
}

fn exercise_bi(port: Option<u16>) {
    let package = std::env::var_os("NETCATTY_DATABASE_NCPKG").unwrap();
    // Only the cross-process dashboard check keeps a fixture. Even there
    // create a fresh profile, never install into a supplied profile.
    let output = std::env::var_os("NETCATTY_TEST_BI_SAVE_PARENT");
    let temp = match &output {
        Some(parent) => tempfile::tempdir_in(parent),
        None => tempfile::tempdir(),
    }
    .unwrap();
    let host = DefaultPluginHostService::new(temp.path().join("plugins"));
    let mut app = TestAppContext::single();
    let handle = app.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(ai_chat::codex_model::FixtureHome(
            temp.path().join("isolated-codex-config"),
        ));
        cx.set_global(ai_chat::agent_discovery::FixtureDirectory(
            temp.path().join("isolated-agent-bin"),
        ));
        netcatty_ui::init_markdown_editor(cx);
        crate::ui_bridge::UiInputRegistry::init(cx);
        crate::ui_bridge::ResizeLayoutGlobal::init(cx);
        TokioRuntime::init(cx);
        TokioRuntime::handle(cx)
    });
    host.set_tokio_handle(handle.clone());
    let (session, storage) = handle.block_on(async {
        let plugin = host
            .install_ncpkg(std::path::Path::new(&package))
            .await
            .unwrap();
        host.set_enabled(&plugin.id, true).await.unwrap();
        let session = host
            .open_host_view(
                &plugin.id,
                &format!("{}.workbench", plugin.id),
                "main",
                json!({}),
            )
            .unwrap();
        let updates=session.updates();
        let tools=session.sidebar_tools();
        tokio::time::timeout(Duration::from_secs(10),async {
            let mut launched=false;
            loop {
                if tools.snapshot().is_some_and(|s|s.contexts.iter().any(|c|c.summary.as_deref().is_some_and(|v|v.contains("Active Database Connection:")))){break}
                tokio::select!{
                    result=updates.recv()=>match result.unwrap(){
                        netcatty_transport::plugin_host::HostViewUpdate::Semantic(view)=>{
                            if !launched {
                                if let Some(id)=view.roots().iter().find_map(|r|find_demo(&view,r,None)){
                                    assert!(session.send_event(json!({"eventId":1,"type":"click","nodeId":id})));
                                    launched=true;
                                    eprintln!("Launched sample SQLite");
                                }
                            }
                        }
                        netcatty_transport::plugin_host::HostViewUpdate::Failed(reason)=>panic!("{reason}"),
                    },
                    _=tokio::time::sleep(Duration::from_millis(20))=>{},
                }
            }
        }).await.expect("Sample SQLite did not connect");
        (session, temp.path().join("plugins/data").join(&plugin.id).join("storage.json"))
    });
    let tools = session.sidebar_tools();
    assert_eq!(tools.snapshot().unwrap().tools.len(), 7);
    assert!(handle
        .block_on(tools.call(
            "db_create_bi_chart".into(),
            json!({"sql":"DROP TABLE orders"})
        ))
        .is_err());
    let (url, server, prompt, model_name) = if let Some(port) = port {
        let snapshot = tools.snapshot().unwrap();
        let name = &snapshot
            .tools
            .iter()
            .find(|tool| tool.name == "db_run_readonly_sql")
            .unwrap()
            .qualified_name;
        (
            format!("http://127.0.0.1:{port}/v1"),
            None,
            format!(
                "Call {name} once. Count customers by tier using the customers table. Select tier, then COUNT(*) AS total. Group by tier. Sort by total descending.\nAfter receiving the tool result report the counts for the two tiers in one short sentence. Do not use other tools. /no_think"
            ),
            "netcatty-qa",
        )
    } else {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || model(listener));
        (
            url,
            Some(server),
            "Count customers by tier".to_owned(),
            "local",
        )
    };
    // Go through Catty's settings, prompt, model picker, tool approval and
    // message rendering. Only the provider endpoint and user data are local.
    let dir = temp.path().to_path_buf();
    SettingsRuntime::open_in_dir(dir.clone())
        .unwrap()
        .update_settings(|s| {
            s.ai.extras.insert("autoLlmTitle".into(), json!(false));
            s.ai.providers = vec![json!({
                "id":"local-proof","providerId":"openai-compatible","enabled":true,
                "baseUrl":url,"apiKey":"fixture","defaultModel":model_name,"models":[model_name],
            })];
            s.ai.active_provider_id = Some("local-proof".into());
            s.ai.active_model_id = Some(model_name.into());
        })
        .unwrap();
    let window = app.open_window(size(px(1100.), px(1100.)), |w, cx| {
        Assistant::new(
            "Database".into(),
            NetcattyTokens::midnight(),
            tools.clone(),
            Some(dir.clone()),
            Some(dir),
            &prompt,
            w,
            cx,
        )
    });
    let panel = window.root(&mut app).unwrap();
    let mut ui = VisualTestContext::from_window(window.into(), &app);
    ui.update(|w, cx| {
        w.activate_window();
        w.render_frame(cx);
    });
    let snapshot = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            let state = panel.read(cx).state.clone();
            let owner = w.window_handle().window_id();
            let (messages, running) = ai_chat::visible_chat_messages(owner, &state, cx);
            let (pending, cards) = ai_chat::plugin_test_state(owner, &state, cx);
            (messages, running, pending, cards)
        })
    };
    let click = |ui: &mut VisualTestContext, id: &'static str| {
        // Catty inserts separate result and pending rows. Find the actual
        // decision button without assuming a model-specific reply length.
        macro_rules! decision {
            ($name:literal) => { decision!($name, 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16) };
            ($name:literal, $($n:literal),+) => {{
                [$(concat!("sp-ai-tc-",stringify!($n),"-0-",$name)),+]
                    .into_iter().find_map(|key|ui.debug_bounds(key))
            }}
        }
        let started = std::time::Instant::now();
        let mut previous = None;
        let pos = loop {
            ui.cx
                .background_executor
                .advance_clock(Duration::from_millis(32));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            let bounds = match id {
                "allow" => decision!("approve-once"),
                "deny" => decision!("reject"),
                _ => ui.debug_bounds(id),
            };
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "missing or clipped Catty control {id}: {bounds:?}"
            );
            let Some(bounds) = bounds else { continue };
            let pos = bounds.center();
            if id.starts_with("ai-") {
                break pos;
            }
            // Catty animates the tool group and follows the bottom of the transcript.
            // Wait until the control stops moving before pressing it once.
            if previous.replace(pos) != Some(pos) {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            let viewport = ui.debug_bounds("ai-messages-scroll").unwrap();
            if (viewport.top() + px(5.)..viewport.bottom() - px(5.)).contains(&pos.y) {
                break pos;
            }
            let center = viewport.center();
            let dy = (center.y - pos.y).clamp(px(-430.), px(430.));
            ui.simulate_event(ScrollEvent {
                position: point(viewport.left() + px(10.), center.y),
                delta: ScrollDelta::Pixels(point(px(0.), dy)),
                ..Default::default()
            });
        };
        eprintln!("Click {id} at {pos:?}");
        ui.simulate_click(pos, Modifiers::default());
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    for (id, expected) in [
        ("ai-permission-observer", "observer"),
        ("ai-permission-auto", "auto"),
        ("ai-permission-confirm", "confirm"),
    ] {
        click(&mut ui, "ai-perm");
        assert!(ui.debug_bounds("ai-permission-menu").is_some());
        click(&mut ui, id);
        assert_eq!(ui.update(|_, cx| panel.read(cx).state.permission_mode.setting()), expected);
        assert!(ui.debug_bounds("ai-permission-menu").is_none());
    }
    click(&mut ui, "ai-model");
    assert!(ui.debug_bounds("ai-model-providers").is_some());
    let wait = std::time::Instant::now();
    while ui.debug_bounds("ai-model-loading").is_some()
        || ui.debug_bounds("ai-model-all-0").is_none()
    {
        assert!(
            wait.elapsed() < Duration::from_secs(5),
            "waiting for the model list"
        );
        std::thread::sleep(Duration::from_millis(10));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    }
    // The local Ollama catalog also includes the base model. Keep the seeded QA
    // model selected there. In the one-model fixture exercise selection itself.
    click(
        &mut ui,
        if port.is_some() {
            "ai-model"
        } else {
            "ai-model-all-0"
        },
    );
    assert!(ui.debug_bounds("ai-model-providers").is_none());
    let mut actions = 0;
    let mut title = String::new();
    for (id, expected) in [
        ("ai-send", "Enterprise leads."),
        ("card-0-0", ""),
        ("deny", "Denied"),
        ("card-0-0", ""),
        ("allow", "Plugin responded"),
        ("card-1-0", ""),
        ("allow", "Plugin responded"),
        ("card-1-1", ""),
        ("allow", "Plugin responded"),
    ] {
        click(&mut ui, id);
        let live_query = port.is_some() && (id == "ai-send" || expected == "Enterprise leads.");
        let timeout = Duration::from_secs(if live_query { 60 } else { 6 });
        let started = std::time::Instant::now();
        let (messages, pending, cards) = loop {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            let (messages, running, pending, cards) = snapshot(&mut ui);
            let done = if expected.is_empty() {
                pending.is_some()
            } else {
                !running
                    && pending.is_none()
                    && match expected {
                        "Plugin responded" => {
                            messages.join("\n").matches(expected).count() == actions + 1
                        }
                        "Denied" => true,
                        _ => live_query || messages.iter().any(|text| text.contains(expected)),
                    }
            };
            if done {
                break (messages, pending, cards);
            }
            assert!(
                started.elapsed() < timeout,
                "failed {id}, running={running}, pending={pending:?}, messages={messages:?}"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        if id == "ai-send" {
            assert!(pending.is_none(), "approved plugin reads need no additional write prompt");
            let (tool, args) = ui.update(|w, cx| {
                ai_chat::first_plugin_model_call(w.window_handle().window_id(), &panel.read(cx).state.clone(), cx)
            }).expect("recorded plugin query");
            assert!(tool.ends_with("_db_run_readonly_sql"));
            // Some providers terminate the same single statement with a semicolon.
            let query = args["sql"].as_str().unwrap().trim();
            assert_eq!(query.strip_suffix(';').unwrap_or(query), SQL);
            eprintln!("Verified read-only query: {SQL}");
            if let Some(limit) = args.get("limit") {
                assert!(limit.as_u64().is_some_and(|n| (2..=500).contains(&n)));
            }
            if let Some(connection) = args.get("connectionId") {
                let snapshot = tools.snapshot().unwrap();
                let summary = snapshot.contexts[0].summary.as_deref().unwrap();
                let id = connection.as_str().unwrap();
                assert!(id.starts_with("conn-") && summary.contains(&format!("(id={id})")));
            }
            assert!(args
                .as_object()
                .unwrap()
                .keys()
                .all(|key| matches!(key.as_str(), "sql" | "title" | "limit" | "connectionId")));
        }
        if expected == "Enterprise leads." {
            assert_eq!(cards, 1);
            if port.is_none() {
                assert!(ui.debug_bounds("card-0-expanded").is_none());
                click(&mut ui,"card-0-details");
                assert!(ui.debug_bounds("card-0-expanded").is_some());
                click(&mut ui,"card-0-details");
                assert!(ui.debug_bounds("card-0-expanded").is_none());
                assert!(snapshot(&mut ui).2.is_none());
            }
            if live_query {
                let answer = messages.last().unwrap().to_lowercase();
                assert!(
                    (answer.contains("2 enterprise") || answer.contains("enterprise: 2"))
                        && (answer.contains("1 pro") || answer.contains("pro: 1")),
                    "unexpected sample answer {answer:?}"
                );
                eprintln!("Local model response on sample data: {answer:?}");
            } else {
                assert!(ui.debug_bounds("ai-markdown-heading-0").is_some());
            }
        }
        if expected == "Denied" {
            assert_eq!(cards, 1);
            assert!(!messages
                .iter()
                .any(|text| text.contains("Plugin responded")));
        }
        if id.starts_with("card-") {
            let (tool, args) = pending.as_ref().unwrap();
            assert!(tool.ends_with(match id {
                "card-0-0" => "db_create_bi_chart",
                "card-1-0" => "db_pin_chart_to_dashboard",
                _ => "db_open_sql_tab",
            }));
            assert!(args.to_string().contains(SQL));
            if id == "card-1-0" {
                title = args["title"].as_str().unwrap().to_owned();
                assert!(!title.trim().is_empty());
                if port.is_none() {
                    assert_eq!(title, "Customer tiers");
                }
            }
        }
        if expected != "Plugin responded" {
            continue;
        }
        actions += 1;
        if actions == 1 {
            assert!(ui.debug_bounds("plugin-drawing").is_some());
            continue;
        }
        let kind = if actions == 2 { "dashboard" } else { "editor" };
        handle.block_on(async {
            let updates = session.updates();
            tokio::time::timeout(Duration::from_secs(3), async {
                loop {
                    match updates.recv().await.unwrap() {
                        netcatty_transport::plugin_host::HostViewUpdate::Semantic(view) => {
                            if view
                                .roots()
                                .iter()
                                .any(|r| contains_widget(&view, r, kind, &title))
                            {
                                break;
                            }
                        }
                        netcatty_transport::plugin_host::HostViewUpdate::Failed(reason) => {
                            panic!("{reason}")
                        }
                    }
                }
            })
            .await
            .unwrap_or_else(|_| panic!("missing {kind} in the original plugin"));
        });
    }
    // Re-read the pinned card from the isolated profile. A successful
    // response or matching tab name alone does not establish persistence.
    handle.block_on(async {
        tokio::time::timeout(Duration::from_secs(4), async {
            loop {
                if let Ok(bytes) = std::fs::read(&storage) {
                    let store: Json = serde_json::from_slice(&bytes).unwrap();
                    if let Some((_, value)) = store
                        .as_object()
                        .unwrap()
                        .iter()
                        .find(|(key, _)| key.starts_with("netcatty.database.bi.dashboards.v1."))
                    {
                        let data: Json = serde_json::from_str(value.as_str().unwrap()).unwrap();
                        let cards = data["cards"].as_array().unwrap();
                        if !cards.is_empty() {
                            assert_eq!(cards.len(), 1);
                            assert_eq!(cards[0]["title"], title);
                            assert!(cards[0]["sql"].as_str().unwrap().starts_with(SQL));
                            assert!(cards[0].get("result").is_none());
                            break;
                        }
                    }
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await
        .expect("missing saved BI card");
    });
    if let Some(server) = server {
        server.join().unwrap();
    }
    let (messages, running, pending, cards) = snapshot(&mut ui);
    assert!(!running && pending.is_none());
    assert_eq!(cards, 2);
    assert_eq!(messages.join("\n").matches("Plugin responded").count(), 3);
    assert!(ui.debug_bounds("plugin-drawing").is_some());
    let old_mount = ui.update(|_, cx| panel.read(cx).state.chat_scope.tab.clone());
    let weak = panel.downgrade();
    ui.update(|w, _| w.remove_window());
    drop(panel);
    ui.run_until_parked();
    assert!(weak.upgrade().is_none());
    // Use the shared store, then mount the same page again. A different
    // plugin's chat in the same vault must not appear in this drawer.
    let dir = temp.path().to_owned();
    let store = crate::runtime::vault_runtime::chat_sessions::ChatSessionStore::new(dir.clone());
    let chats = store.read().unwrap();
    assert_eq!(chats.len(), 1);
    assert_eq!(chats[0]["scope"]["type"], "global");
    assert_eq!(
        chats[0]["scope"]["targetId"],
        format!("plugin-view:{}", tools.view_id())
    );
    store.save(json!({
        "id":"same-page-foreign-owner","title":"Other plugin","agentId":"catty","createdAt":1,"updatedAt":1,
        "scope":{"type":"global","targetId":chats[0]["scope"]["targetId"],"pluginId":"other.owner"},
        "messages":[{"id":"private-message","role":"user","content":"Private to other plugin","timestamp":1}]
    }), None).unwrap();
    assert_eq!(chats[0]["scope"]["pluginId"], tools.plugin_id());
    store.save(json!({
        "id":"foreign-chat","title":"Unrelated chat","agentId":"catty","createdAt":1,"updatedAt":1,
        "scope":{"type":"global","targetId":"plugin-view:other.page"},
        "messages":[{"id":"foreign-message","role":"user","content":"Private to other page","timestamp":1}]
    }), None).unwrap();
    let reopened = app.open_window(size(px(1100.), px(1100.)), |w, cx| {
        Assistant::new(
            "Database".into(),
            NetcattyTokens::midnight(),
            tools.clone(),
            Some(dir.clone()),
            Some(dir),
            "",
            w,
            cx,
        )
    });
    let restored = reopened.root(&mut app).unwrap();
    let mut later = VisualTestContext::from_window(reopened.into(), &app);
    later.update(|w, cx| {
        w.activate_window();
        w.render_frame(cx);
        assert_ne!(old_mount, restored.read(cx).state.chat_scope.tab);
    });
    let read = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            let state = restored.read(cx).state.clone();
            let owner = w.window_handle().window_id();
            let (contents, running) = ai_chat::visible_chat_messages(owner, &state, cx);
            let (pending, _) = ai_chat::plugin_test_state(owner, &state, cx);
            assert!(!running && pending.is_none());
            contents
                .into_iter()
                .filter(|s| !s.trim().is_empty())
                .collect::<Vec<_>>()
        })
    };
    let saved: Vec<_> = messages
        .into_iter()
        .filter(|s| !s.trim().is_empty())
        .collect();
    let verify_chart = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(read(ui), saved);
        assert!(ui.debug_bounds("plugin-drawing").is_some());
        assert!(ui.debug_bounds("card-1-0").is_some());
        assert!(ui.debug_bounds("card-1-1").is_some());
    };
    verify_chart(&mut later);
    click(&mut later, "ai-header-new-chat");
    assert!(read(&mut later).is_empty());
    assert!(later.debug_bounds("plugin-drawing").is_none());
    click(&mut later, "ai-header-history");
    assert!(later.debug_bounds("ai-history-row-1").is_none());
    click(&mut later, "ai-history-row-0");
    verify_chart(&mut later);
    let weak = restored.downgrade();
    later.update(|w, _| w.remove_window());
    drop(restored);
    later.run_until_parked();
    assert!(weak.upgrade().is_none());
    eprintln!("Shared Catty history restored with only this page's chat");
    if port.is_none() {
        // Emulate the separate assistant/tool rows Electron saved. This profile
        // contains no native pluginViews and has never granted an approval.
        let legacy = tempfile::tempdir().unwrap();
        let dir = legacy.path().to_owned();
        let history = crate::runtime::vault_runtime::chat_sessions::ChatSessionStore::new(dir.clone());
        let snap = tools.snapshot().unwrap();
        let source = snap.tools.iter().find(|t|t.name == "db_create_bi_chart").unwrap();
        let card = json!({
            "kind":"bi-chart", "title":"Previous chart","sql":SQL,
            "_netcattyPluginId":source.plugin_id,"_netcattyToolName":source.name,"_netcattyViewId":source.view_id,
            "chartSpec":{"type":"bar","categories":["enterprise","pro"],"series":[{"id":"sales","name":"Total","values":[2,1]}]},
            "openAction":{"label":"Open","toolName":"db_open_sql_tab","args":{"title":"Previous chart","sql":SQL}}
        });
        history.save(json!({
            "id":"previous","title":"Previous","agentId":"catty","createdAt":1,"updatedAt":1,
            "scope":{"type":"global","targetId":format!("plugin-view:{}",tools.view_id())},
            "messages":[
                {"id":"one","role":"user","content":"Totals","timestamp":1},
                {"id":"two","role":"assistant","toolCalls":[{"id":"report","name":source.qualified_name,"arguments":{"sql":SQL}}],"timestamp":2},
                {"id":"three","role":"tool","toolResults":[{"toolCallId":"report","toolName":source.qualified_name,"content":{"_netcattyArtifact":card}}],"timestamp":3},
            ]
        }),None).unwrap();
        let historical = app.open_window(size(px(1100.), px(1100.)), |w, cx| {
            Assistant::new("Database".into(), NetcattyTokens::midnight(), tools.clone(), Some(dir.clone()), Some(dir), "", w, cx)
        });
        let root = historical.root(&mut app).unwrap();
        let mut old = VisualTestContext::from_window(historical.into(), &app);
        old.update(|w,cx|{ w.activate_window(); w.render_frame(cx); });
        let started=std::time::Instant::now();
        let button=loop {
            old.run_until_parked();
            old.update(|w,cx|w.render_frame(cx));
            if let Some(button) = ["card-history-2-0-0","card-history-1-0-0","card-history-3-0-0"].into_iter().find(|id| old.debug_bounds(*id).is_some()) {
                break button;
            }
            assert!(started.elapsed()<Duration::from_secs(5),"missing old chart or action");
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(old.debug_bounds("plugin-drawing").is_some());
        let pending = |ui:&mut VisualTestContext|ui.update(|w,cx| {
            ai_chat::plugin_test_state(w.window_handle().window_id(),&root.read(cx).state.clone(),cx).0
        });
        assert!(pending(&mut old).is_none());
        for action in ["deny","allow"] {
            click(&mut old,button);
            let (name,args)=pending(&mut old).expect("fresh approval");
            assert!(name.ends_with("_db_open_sql_tab"));
            assert_eq!(args["sql"],SQL);
            click(&mut old,action);
            let began=std::time::Instant::now();
            loop {
                old.run_until_parked();
                old.update(|w,cx|w.render_frame(cx));
                let (messages,running)=old.update(|w,cx|ai_chat::visible_chat_messages(w.window_handle().window_id(),&root.read(cx).state.clone(),cx));
                if !running {
                    assert_eq!(messages.iter().any(|v|v.contains("Plugin responded")),action=="allow");
                    break;
                }
                assert!(began.elapsed()<Duration::from_secs(5),"old chart action timed out");
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        let weak=root.downgrade();
        old.update(|w,_|w.remove_window());
        drop(root);
        old.run_until_parked();
        assert!(weak.upgrade().is_none());
        eprintln!("Old Electron chart restored, denied, approved once and released");
    }
    drop(session);
    assert!(tools.snapshot().is_none());
    eprintln!("Shared Catty BI verified and released");
    if output.is_some() {
        // The invoking test owns and removes the entire temporary parent.
        let _ = temp.keep();
    }
}
