use super::{
    ui_test_support::{click, scroll_click, window},
    *,
};
use gpui_kit::test::TestWindowExt;
use netcatty_transport::web_search::Provider;
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    time::{Duration, Instant},
};

#[::core::prelude::v1::test]
fn search_settings_keep_keys_private_and_catty_calls_the_selected_service() {
    let dir = tempfile::tempdir().unwrap();
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", server.local_addr().unwrap());
    let http = std::thread::spawn(move || {
        let (mut socket, _) = server.accept().unwrap();
        let mut request = vec![0u8; 8192];
        let n = socket.read(&mut request).unwrap();
        let headers = String::from_utf8_lossy(&request[..n]);
        assert!(headers.starts_with("GET /search?"));
        assert!(!headers.to_lowercase().contains("authorization:"));
        let body = r#"{"results":[{"title":"native lookup","url":"https://example.org/lookup","content":"found"}]}"#;
        write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
    });
    let model = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let base_url = format!("http://{}/v1", model.local_addr().unwrap());
    SettingsRuntime::open_in_dir(dir.path().into()).unwrap().update_settings(|s| {
        s.ai.providers=vec![json!({"id":"search-fixture","providerId":"openai-compatible","enabled":true,"apiKey":"local-model-fixture","baseUrl":base_url,"defaultModel":"fixture"})];
        s.ai.active_provider_id=Some("search-fixture".into());
        s.ai.active_model_id=Some("fixture".into());
    }).unwrap();
    let model_server = std::thread::spawn(move || {
        for step in 0..2 {
            let (mut socket, _) = model.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(8)))
                .unwrap();
            let mut reader = BufReader::new(socket.try_clone().unwrap());
            let mut len = None;
            loop {
                let mut line = String::new();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = Some(n.trim().parse::<usize>().unwrap());
                }
            }
            let mut bytes = vec![0; len.unwrap()];
            reader.read_exact(&mut bytes).unwrap();
            let request: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert!(!request.to_string().contains("fixture-for-exa-only"));
            let delta = if step == 0 {
                assert!(
                    request["tools"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|t| t["function"]["name"] == "web_search")
                );
                json!({"tool_calls":[{"index":0,"id":"lookup","type":"function","function":{"name":"web_search","arguments":json!({"query":"native search","maxResults":1}).to_string()}}]})
            } else {
                let reply = request["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|m| m["role"] == "tool" && m["tool_call_id"] == "lookup")
                    .unwrap();
                let body: serde_json::Value =
                    serde_json::from_str(reply["content"].as_str().unwrap()).unwrap();
                assert_eq!(body["results"][0]["title"], "native lookup");
                assert_eq!(body["results"][0]["content"], "found");
                json!({"content":"Found the native lookup."})
            };
            let data = format!(
                "data: {}\n\ndata: [DONE]\n\n",
                json!({"choices":[{"delta":delta}]})
            );
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{data}",data.len()).unwrap();
        }
    });
    let (app, shell, mut main) = window(dir.path());
    app.background_executor.allow_parking();
    let open = |main: &mut VisualTestContext| {
        main.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_settings(w, cx);
                s.settings_window(cx).unwrap()
            })
        })
    };
    let bridge = main.update(|_, cx| {
        shell
            .read(cx)
            .side_panel_state
            .ai
            .read_tools
            .clone()
            .unwrap()
    });
    let available = || {
        bridge
            .offered_tools(None)
            .iter()
            .any(|s| s.name == "web_search")
    };
    assert!(!available());
    let mut ui = VisualTestContext::from_window(open(&mut main), &app);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-ai");
    scroll_click(&mut ui, "settings-ai-subtabs-search");
    assert_eq!(
        ui.debug_bounds("select-art-ai/search/tavily.svg")
            .unwrap()
            .size
            .width,
        px(16.)
    );
    scroll_click(&mut ui, "ai-web-search-provider");
    assert!(ui.debug_bounds("select-art-ai/search/zhipu.png").is_some());
    scroll_click(&mut ui, "ai-web-search-provider-popover-option-1");
    scroll_click(&mut ui, "ai-web-search-enable");
    assert!(!available());
    scroll_click(&mut ui, "ai-search-edit");
    let key_control = ui.debug_bounds("ai-web-search-api-key").unwrap();
    assert_eq!(key_control.size.width, px(256.));
    assert_eq!(key_control.size.height, px(36.));
    let eye = ui.debug_bounds("ai-web-search-key-visibility").unwrap();
    assert_eq!(eye.left() - key_control.right(), px(6.));
    scroll_click(&mut ui, "ai-web-search-key-visibility");
    scroll_click(&mut ui, "ai-web-search-key-visibility");
    scroll_click(&mut ui, "ai-web-search-api-key");
    ui.simulate_input("fixture-for-exa-only");
    click(&mut ui, "ai-search-save");
    scroll_click(&mut ui, "ai-web-search-max-results");
    ui.run_until_parked();
    let read = || {
        crate::runtime::web_search::config(
            SettingsRuntime::open_in_dir(dir.path().into())
                .unwrap()
                .settings(),
        )
    };
    let exa = read();
    assert!(
        available(),
        "availability: provider {}, enabled {}, key stored {}",
        exa.provider_id.id(),
        exa.enabled,
        exa.credential_slot.is_some()
    );
    assert_eq!(exa.provider_id, Provider::Exa);
    assert_eq!(
        main.update(|_, cx| crate::runtime::web_search::key(
            shell.read(cx).vault_runtime.as_ref().unwrap(),
            &exa
        )
        .unwrap()),
        Some("fixture-for-exa-only".into())
    );
    let files = std::fs::read_dir(dir.path()).unwrap();
    for file in files
        .flatten()
        .filter(|f| f.path().extension().is_some_and(|e| e == "json"))
    {
        assert!(
            !std::fs::read_to_string(file.path())
                .unwrap()
                .contains("fixture-for-exa-only")
        );
    }
    scroll_click(&mut ui, "ai-web-search-provider");
    scroll_click(&mut ui, "ai-web-search-provider-popover-option-5");
    assert!(ui.debug_bounds("ai-web-search-api-key").is_none());
    assert!(!available());
    assert!(main.update(|_, cx| {
        crate::runtime::web_search::key(shell.read(cx).vault_runtime.as_ref().unwrap(), &exa)
            .unwrap()
            .is_none()
    }));
    scroll_click(&mut ui, "ai-search-edit");
    assert!(ui.debug_bounds("ai-web-search-api-key").is_none());
    scroll_click(&mut ui, "ai-web-search-api-host");
    ui.simulate_input(&endpoint);
    click(&mut ui, "ai-search-save");
    ui.run_until_parked();
    assert!(available());
    assert_eq!(read().endpoint(), endpoint);
    main.update(|_, cx| {
        shell.update(cx, |s, _| {
            s.tabs.push(WorkTabItem {
                id: "search-origin".into(),
                title: "Search".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Disconnected,
            });
            s.set_active_tab_id("search-origin".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
        })
    });
    super::ai_interaction_tests::submit_shortcut(&mut main, &shell, "Look up the native fixture");
    let deadline = Instant::now() + Duration::from_secs(16);
    loop {
        main.run_until_parked();
        let done = main.update(|window, cx| {
            let state = shell.read(cx).side_panel_state.ai.clone();
            let (messages, running) =
                crate::chrome::side_panel::ai_chat::visible_chat_messages(window.window_handle().window_id(), &state, cx);
            !running
                && messages
                    .last()
                    .is_some_and(|s| s == "Found the native lookup.")
        });
        if done {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "search result never reached the chat"
        );
        std::thread::sleep(Duration::from_millis(8));
    }
    model_server.join().unwrap();
    http.join().unwrap();
    ui.update(|w, _| w.remove_window());
    main.run_until_parked();
    let mut ui = VisualTestContext::from_window(open(&mut main), &app);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-ai");
    scroll_click(&mut ui, "settings-ai-subtabs-search");
    assert!(
        ui.debug_bounds("select-art-ai/search/searxng.svg")
            .is_some()
    );
    assert!(ui.debug_bounds("ai-web-search-api-key").is_none());
    scroll_click(&mut ui, "ai-web-search-enable");
    assert!(!available());
}

#[::core::prelude::v1::test]
fn web_search_hides_key_on_tab_change_and_lock_and_routes_hidden_search_result() {
    use crate::chrome::settings::SettingsWindowView;
    let dir = tempfile::tempdir().unwrap();
    let (app,shell,mut main) = super::ui_test_support::offline_window(dir.path());
    let (handle,view) = main.update(|w,cx| {
        shell.update(cx, |s,cx| {
            s.settings_runtime.as_mut().unwrap().set_app_lock_password("test-only").unwrap();
            s.open_settings(w,cx);
        });
        let handle = shell.read(cx).settings_window(cx).unwrap();
        let view = handle.update(cx,|root,_,cx|root.downcast::<gpui_kit::base::Root>()
            .unwrap().read(cx).view().clone().downcast::<SettingsWindowView>().unwrap()).unwrap();
        (handle,view)
    });
    let mut ui = VisualTestContext::from_window(handle,&app);
    ui.update(|w,cx|w.render_frame(cx));
    click(&mut ui,"settings-tab-ai");
    scroll_click(&mut ui,"settings-ai-subtabs-search");
    scroll_click(&mut ui, "ai-web-search-max-results");
    let limit = || crate::runtime::web_search::config(
        SettingsRuntime::open_in_dir(dir.path().into()).unwrap().settings()).max_results;
    ui.simulate_keystrokes("up");
    assert_eq!(limit(),6);
    ui.simulate_keystrokes("down");
    assert_eq!(limit(),5);
    let masked = |ui:&mut VisualTestContext|ui.update(|_,cx| view.read(cx).web_key_masked(cx));
    assert!(masked(&mut ui));
    let revision = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap().revision();
    let before = revision();
    ui.update(|w,cx|view.update(cx,|v,cx|v.capture_search_target("ai-web-search-api-key",w,cx)));
    ui.update(|w,cx|w.render_frame(cx));
    scroll_click(&mut ui,"ai-web-search-api-key");
    ui.simulate_input("temporary-test-value");
    scroll_click(&mut ui,"ai-web-search-key-visibility");
    assert!(!masked(&mut ui));
    ui.simulate_keystrokes("escape");
    ui.run_until_parked();
    assert_eq!(revision(), before);
    assert!(ui.debug_bounds("ai-web-search-api-key").is_none());
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    assert!(masked(&mut ui));
    ui.simulate_input("saved-fixture");
    click(&mut ui, "ai-web-search-api-host");
    ui.simulate_keystrokes(super::ui_test_support::SELECT_ALL);
    ui.simulate_input("https://search.example.test");
    assert_eq!(revision(), before);
    click(&mut ui, "ai-search-save");
    let saved = crate::runtime::web_search::config(SettingsRuntime::open_in_dir(dir.path().into()).unwrap().settings());
    assert_eq!(saved.endpoint(), "https://search.example.test");
    main.update(|_,cx| {
        let vault = shell.read(cx).vault_runtime.as_ref().unwrap();
        assert!(crate::runtime::web_search::key(vault, &saved).unwrap().as_deref() == Some("saved-fixture"));
    });
    let after = revision();
    scroll_click(&mut ui,"ai-search-edit");
    click(&mut ui, "ai-search-save");
    assert_eq!(revision(), after);
    scroll_click(&mut ui,"settings-ai-subtabs-providers");
    scroll_click(&mut ui,"settings-ai-subtabs-search");
    assert!(masked(&mut ui),"returning to search exposed the key");
    scroll_click(&mut ui,"ai-web-search-provider");
    scroll_click(&mut ui,"ai-web-search-provider-popover-option-5");
    scroll_click(&mut ui,"settings-ai-subtabs-providers");
    ui.update(|w,cx|view.update(cx,|v,cx|v.capture_search_target("ai-web-search-api-key",w,cx)));
    ui.update(|w,cx|w.render_frame(cx));
    assert_eq!(ui.update(|_,cx|view.read(cx).highlighted_anchor_id),Some("ai-web-search-provider"));
    scroll_click(&mut ui,"ai-web-search-provider");
    scroll_click(&mut ui,"ai-web-search-provider-popover-option-0");
    scroll_click(&mut ui,"ai-search-edit");
    scroll_click(&mut ui,"ai-web-search-key-visibility");
    assert!(!masked(&mut ui));
    main.update(|_,cx|shell.update(cx,|s,cx|s.lock_profile(AppLockReason::Manual,cx)));
    ui.run_until_parked();
    ui.update(|w,cx| w.render_frame(cx));
    assert!(ui.debug_bounds("app-lock-overlay").is_some());
    assert!(masked(&mut ui),"lock left a revealed key");
}

#[::core::prelude::v1::test]
fn stale_search_form_cannot_move_or_replace_another_windows_key() {
    use crate::runtime::web_search::{config,key,update,Edit};
    let dir = tempfile::tempdir().unwrap();
    let (_app,shell,mut main) = super::ui_test_support::offline_window(dir.path());
    let open = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    main.update(|_,cx| {
        let vault = shell.read(cx).vault_runtime.as_ref().unwrap();
        let mut first = open();
        let initial = config(first.settings());
        let saved = update(&mut first,vault,&initial,Edit::Key("initial".into())).unwrap();
        let mut second = open();
        let replaced = update(&mut second,vault,&saved,Edit::Key("new".into())).unwrap();
        let revision = second.revision();
        for edit in [Edit::Key("stale".into()),Edit::Connection { host: "https://invalid.test".into(), key: Some("draft".into()) },Edit::Provider(Provider::Exa)] {
            assert!(update(&mut first,vault,&saved,edit).is_err());
            assert_eq!(open().revision(),revision);
            assert!(key(vault,&replaced).unwrap().as_deref()==Some("new"));
        }
        let moved = update(&mut second,vault,&replaced,Edit::Connection { host: "https://example.test".into(), key: None }).unwrap();
        assert!(update(&mut first,vault,&replaced,Edit::Key("misdirected".into())).is_err());
        let merged = update(&mut first,vault,&replaced,Edit::Limit(11)).unwrap();
        assert_eq!(moved.endpoint(),merged.endpoint());
        assert_eq!(merged.max_results,11);
        assert!(key(vault,&merged).unwrap().as_deref()==Some("new"));
    });
}
