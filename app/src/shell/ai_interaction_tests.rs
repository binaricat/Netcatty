use super::*;
use crate::chrome::side_panel::ai_chat::{composer_input_key, visible_chat_messages};
use crate::chrome::side_panel::state::AiPermissionMode;
use gpui_kit::test::TestWindowExt;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::{Duration, Instant};

mod summary_restart;
mod transcript_scroll;

pub(super) fn submit_shortcut(ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>, prompt: &str) {
    ui.update(|w, cx| {
        // Prompt construction needs to update the shell through the live tool bridge.
        let s = shell.read(cx);
        let state = s.side_panel_state.ai.clone();
        let host = s.active_work_tab().map(|tab| tab.title.clone()).unwrap_or_default();
        let screen = s.workspace_controller.screen_snapshot_for_workspace(&s.active_tab_id, 80, cx);
        crate::chrome::side_panel::ai_chat::submit_chat_prompt(
            w.window_handle().window_id(), prompt, &state, &host, screen.as_deref(), cx,
        );
        w.refresh();
    });
}

#[track_caller]
fn await_window<T>(
    ui: &mut VisualTestContext,
    mut poll: impl FnMut(&mut VisualTestContext) -> Option<T>,
) -> T {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        ui.run_until_parked();
        ui.update(|window, cx| window.render_frame(cx));
        if let Some(value) = poll(ui) {
            return value;
        }
        assert!(
            Instant::now() < deadline,
            "chat window timed out at {}; history row: {}, composer: {}, file chip: {}, preview: {}",
            std::panic::Location::caller(),
            ui.debug_bounds("ai-history-row-0").is_some(),
            ui.debug_bounds("ai-send").is_some(),
            ui.debug_bounds("ai-remove-file-0").is_some(),
            ui.debug_bounds("ai-image-preview").is_some()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[::core::prelude::v1::test]
fn chat_chip_and_composer_share_configured_http_history_and_stop() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (observed, requests) = mpsc::channel();
    let (resume, wait_for_stop) = mpsc::channel();
    let server = std::thread::spawn(move || {
        for i in 0..3 {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(socket.try_clone().unwrap());
            let mut header = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                header.push_str(&line);
            }
            assert!(header.starts_with("POST /v1/chat/completions"));
            assert!(
                header
                    .to_lowercase()
                    .contains("authorization: bearer override")
            );
            let mut b = vec![0; length];
            reader.read_exact(&mut b).unwrap();
            observed
                .send(serde_json::from_slice::<Value>(&b).unwrap())
                .unwrap();
            let message = format!(
                "data: {}\n\ndata: [DONE]\n\n",
                json!({"choices":[{"delta":{"content":format!("reply {i}")}}], "usage":{"prompt_tokens":801+i,"completion_tokens":22,"completion_tokens_details":{"reasoning_tokens":5}}})
            );
            if i == 2 {
                wait_for_stop.recv_timeout(Duration::from_secs(5)).unwrap();
            }
            let _ = write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{message}",
                message.len()
            );
        }
    });
    let root = std::env::temp_dir().join(format!("netcatty-chat-{}", uuid::Uuid::new_v4()));
    let mut settings = SettingsRuntime::open_in_dir(root.clone()).unwrap();
    settings.update_settings(|s|{
        s.ai.extras.insert("autoLlmTitle".into(), json!(false));
        s.ai.providers=vec![json!({"id":"loopback","providerId":"openai-compatible","enabled":true,
            "contextWindow":34567,"modelContextWindows":{"gpt-5.5":3000},"baseUrl":base_url,"apiKey":"test-token","customHeaders":{"Authorization":"Bearer override"},"defaultModel":"default","models":["gpt-5.5","gpt-4o-mini"]})];
        s.ai.providers.push(json!({"id":"global","providerId":"custom","defaultModel":"global-model","enabled":true}));
        s.ai.active_model_id=Some("global-model".into());
        s.ai.active_provider_id=Some("global".into());
        s.ai.extras.insert("agentProviderMap".into(),json!({"catty":"loopback"}));
        s.ai.extras.insert("agentModelMap".into(),json!({"catty":"gpt-5.5"}));
        s.ai.extras.insert("agentThinkingMap".into(),json!({"external":"max"}));
        s.ai.global_permission_mode="observer".into();
    }).unwrap();
    let test = TestAppContext::single();
    let (handle, shell) = test.update(|cx| {
        gpui_kit::init(cx);
        UiInputRegistry::init(cx);
        ResizeLayoutGlobal::init(cx);
        TokioRuntime::init(cx);
        let appearance = crate::theme::init_appearance(cx);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(1250.), px(900.)),
                ))),
                ..Default::default()
            },
            cx,
            |w, cx| {
                cx.new(|cx| NetcattyShell::with_storage(appearance, None, Some(settings), w, cx))
            },
        )
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &test);
    let switch = |ui: &mut VisualTestContext, id: &str| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                if !s.tabs.iter().any(|t| t.id == id) {
                    s.tabs.push(WorkTabItem {
                        id: id.into(),
                        title: id.into(),
                        kind: WorkTabKind::Local,
                        distro: None,
                        host_id: None,
                        address: None,
                        status: SessionStatus::Disconnected,
                    });
                }
                s.set_active_tab_id(id.into());
                s.side_panel_state.open_tool(SidePanelTool::AiCatty);
                assert_eq!(
                    s.side_panel_state.ai.permission_mode,
                    AiPermissionMode::Observer
                );
                cx.notify();
            });
            w.render_frame(cx);
        })
    };
    switch(&mut ui, "first-terminal");
    assert!(ui.debug_bounds("ai-model").is_some());
    assert!(ui.debug_bounds("ai-context-usage").is_none());
    super::ui_test_support::click(&mut ui,"ai-thinking");
    super::ui_test_support::click(&mut ui,"ai-thinking-option-5");
    let stored=SettingsRuntime::open_in_dir(root.clone()).unwrap();
    assert_eq!(stored.settings().ai.extras["agentThinkingMap"],json!({"catty":"xhigh","external":"max"}));
    submit_shortcut(&mut ui, &shell, "from shortcut");
    let first = await_window(&mut ui, |_| requests.try_recv().ok());
    assert_eq!(first["model"], "gpt-5.5");
    assert_eq!(first["reasoning_effort"],"xhigh");
    assert_eq!(first["messages"][1]["content"], "from shortcut");
    await_window(&mut ui, |ui| {
        ui.update(|window, cx| {
            let (messages, running) =
                visible_chat_messages(window.window_handle().window_id(), &shell.read(cx).side_panel_state.ai.clone(), cx);
            (!running && messages.last().is_some_and(|s| s == "reply 0")).then_some(())
        })
    });
    let key = ui
        .update(|_, cx| composer_input_key(&shell.read(cx).side_panel_state.ai, "first-terminal"));
    ui.update(|w, cx| {
        UiInputRegistry::focus(&key, w, cx);
        w.input("from composer", cx);
        w.press("enter", cx);
    });
    let second = await_window(&mut ui, |_| requests.try_recv().ok());
    assert_eq!(second["model"], "gpt-5.5");
    let texts: Vec<_> = second["messages"]
        .as_array()
        .unwrap()
        .iter()
        .skip(1)
        .map(|m| m["content"].as_str().unwrap())
        .collect();
    assert_eq!(texts, ["from shortcut", "reply 0", "from composer"]);
    await_window(&mut ui, |ui| {
        ui.update(|window, cx| {
            let (messages, running) =
                visible_chat_messages(window.window_handle().window_id(), &shell.read(cx).side_panel_state.ai.clone(), cx);
            (!running && messages.last().is_some_and(|s| s == "reply 1")).then_some(())
        })
    });
    let bounds = await_window(&mut ui, |u| u.debug_bounds("ai-context-usage"));
    assert_eq!(bounds.size,size(px(16.),px(16.)));
    let (used,capacity)=ui.update(|window, cx|{
        let state=shell.read(cx).side_panel_state.ai.clone();
        crate::chrome::side_panel::ai_chat::visible_input_estimate(window.window_handle().window_id(), &state,cx).unwrap()
    });
    assert_eq!(used,819);
    assert_eq!(capacity,34567);
    ui.update(|w, cx| {
        UiInputRegistry::focus(&key, w, cx);
        w.input("unsent draft", cx);
    });
    switch(&mut ui, "second-terminal");
    assert!(ui.debug_bounds("ai-context-usage").is_none());
    ui.update(|window, cx| {
        assert!(
            UiInputRegistry::value(window.window_handle().window_id(),
                &composer_input_key(&shell.read(cx).side_panel_state.ai, "second-terminal"),
                cx
            )
            .is_empty()
        );
        assert!(
            visible_chat_messages(window.window_handle().window_id(), &shell.read(cx).side_panel_state.ai.clone(), cx)
                .0
                .is_empty()
        );
    });
    let mut settings = SettingsRuntime::open_in_dir(root.clone()).unwrap();
    settings
        .update_settings(|s| s.ai.extras.get_mut("agentModelMap").unwrap()["catty"] = json!("gpt-4o-mini"))
        .unwrap();
    submit_shortcut(&mut ui, &shell, "stop this reply");
    let last = await_window(&mut ui, |_| requests.try_recv().ok());
    assert_eq!(last["model"], "gpt-4o-mini");
    assert!(ui.debug_bounds("ai-context-usage").is_none());
    // The mock is still holding the response: no provider billing/usage has arrived.
    assert!(last.get("reasoning_effort").is_none());
    assert!(ui.debug_bounds("ai-thinking").is_none());
    assert_eq!(last["messages"].as_array().unwrap().len(), 2);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_side_panel_action(SidePanelAction::AiStopStreaming, w, cx)
        })
    });
    resume.send(()).unwrap();
    server.join().unwrap();
    ui.run_until_parked();
    ui.update(|window, cx| {
        let (messages, running) =
            visible_chat_messages(window.window_handle().window_id(), &shell.read(cx).side_panel_state.ai.clone(), cx);
        assert!(!running);
        assert_eq!(messages, ["stop this reply", ""]);
    });
    switch(&mut ui, "first-terminal");
    ui.update(|window, cx| {
        assert_eq!(UiInputRegistry::value(window.window_handle().window_id(), &key, cx), "unsent draft");
        assert_eq!(
            visible_chat_messages(window.window_handle().window_id(), &shell.read(cx).side_panel_state.ai.clone(), cx).0,
            ["from shortcut", "reply 0", "from composer", "reply 1"]
        );
    });
    test.quit();
    std::fs::remove_dir_all(root).unwrap();
}

/// Two in-process Telnet peers display distinct text; neither accepts commands.
#[::core::prelude::v1::test]
fn chat_context_tools_follow_the_origin_until_tab_close() {
    let model = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let base_url = format!("http://{}/v1", model.local_addr().unwrap());
    let (observed, requests) = mpsc::channel();
    let (resume, hold) = mpsc::channel();
    let model_task = std::thread::spawn(move || {
        for step in 0..6 {
            let (mut socket, mut reader, length) = loop {
            let (mut socket, _) = model.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(socket.try_clone().unwrap());
            let mut length = 0;
            let mut discovery=false;
            loop {
                let mut line = String::new();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line.starts_with("GET /v1/models "){discovery=true;}
                if line == "\r\n" {
                    break;
                }
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
            }
            if discovery {
                let body = r#"{"data":[]}"#;
                write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
                continue;
            }
            break (socket,reader,length);
            };
            let mut bytes = vec![0; length];
            reader.read_exact(&mut bytes).unwrap();
            observed
                .send(serde_json::from_slice::<Value>(&bytes).unwrap())
                .unwrap();
            if step == 0 || step == 5 {
                hold.recv_timeout(Duration::from_secs(5)).unwrap();
            }
            let call = |index, id, name, args: Value| json!({"index":index,"id":id,"type":"function","function":{"name":name,"arguments":args.to_string()}});
            let delta = match step {
                0 | 5 => json!({"tool_calls":[call(0,"list","get_environment",json!({}))]}),
                1 => json!({"tool_calls":[
                    call(0,"allowed","terminal_read_context",json!({"range":"lines","startLine":1,"maxLines":1})),
                    call(1,"outside","terminal_read_context",json!({"sessionId":"session-b"})),
                    call(2,"unknown","unadvertised",json!({})),
                    call(3,"workspace","workspace_get_info",json!({})),
                    call(4,"session","workspace_get_session_info",json!({"sessionId":"session-a"})),
                    call(5,"wrong-session","workspace_get_session_info",json!({"sessionId":"session-b"})),
                    call(6,"saved","vault_hosts_list",json!({"query":"OPS lab","group":"prod"})),
                    call(7,"details","host_get",json!({"hostId":"vault-example"})),
                    call(8,"groups","vault_groups_list",json!({})),
                    call(9,"notes","host_notes_get",json!({"hostId":"vault-example"})),
                    call(10,"bad-group","vault_hosts_list",json!({"group":"Prod"})),
                    call(11,"no-host","host_get",json!({"hostId":"missing"})),
                    call(12,"identities","vault_identities_list",json!({})),
                    call(13,"proxies","vault_proxy_profiles_list",json!({})),
                    call(14,"note-list","vault_notes_list",json!({})),
                    call(15,"note-read","vault_notes_get",json!({"noteId":"fixture","query":"🐈","maxChars":3,"expectedUpdatedAt":10})),
                    call(16,"snippet-list","snippets_list",json!({})),
                    call(17,"snippet-get","snippets_get",json!({"snippetId":"legacy-snippet"})),
                    call(18,"script-list","scripts_list",json!({})),
                    call(19,"script-get","scripts_get",json!({"scriptId":"saved-script"})),
                    call(20,"wrong-script","scripts_get",json!({"scriptId":"legacy-snippet"})),
                    call(21,"file-list","list_attachments",json!({})),
                    call(22,"file-read","read_attachment",json!({"filename":"sample.csv"})),
                    call(23,"rejected-file","read_attachment",json!({"filename":"unattached.md"})),
                    call(24,"file-limit","read_attachment",json!({"filename":"sample.csv","maxBytes":21})),
                    call(25,"observer-denied","terminal_execute",json!({"sessionId":"session-a","command":"pwd"}))
                ]}),
                3 => {
                    json!({"tool_calls":[call(0,"restored-file","read_attachment",json!({"filename":"sample.csv","maxBytes":22}))]})
                }
                _ => json!({"content":"Read completed."}),
            };
            let message = format!(
                "data: {}\n\ndata: [DONE]\n\n",
                json!({"choices":[{"delta":delta}]})
            );
            let _ = write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{message}",
                message.len()
            );
        }
    });
    let root =
        std::env::temp_dir().join(format!("netcatty-readonly-chat-{}", uuid::Uuid::new_v4()));
    SettingsRuntime::open_in_dir(root.clone()).unwrap().update_settings(|s|{
        s.ai.extras.insert("autoLlmTitle".into(), json!(false));
        s.ai.providers=vec![json!({"id":"scoped","providerId":"openai-compatible","enabled":true,"apiKey":"test","baseUrl":base_url,"defaultModel":"deepseek-reasoner"})];
        s.ai.active_provider_id=Some("scoped".into());
        s.ai.active_model_id=Some("deepseek-reasoner".into());
        s.ai.global_permission_mode="observer".into();
    }).unwrap();
    let (test, shell, mut ui) = super::ui_test_support::window(&root);
    ui.update(|_,cx|shell.update(cx,|view,_|{
        let vault=view.vault_runtime.as_mut().unwrap();
        let mut payload=vault.payload().clone();
        payload.hosts=serde_json::from_value(json!([
            {"id":"vault-example","label":"Operations","hostname":"fixture.invalid","username":"ops","group":"prod / web","tags":["LAB"],"distro":"ubuntu","notes":"fixture notes","password":"PRIVATE-VAULT-SENTINEL","telnetPassword":"PRIVATE-VAULT-SENTINEL","privateKey":"PRIVATE-VAULT-SENTINEL","arbitraryLegacySetting":"PRIVATE-VAULT-SENTINEL","proxyConfig":{"type":"socks5","host":"proxy.invalid","port":1080,"password":"PRIVATE-VAULT-SENTINEL"}},
            {"id":"another","label":"Ops Lab","hostname":"elsewhere.invalid","group":"production","proxyProfileId":"shared-proxy"}
        ])).unwrap();
        payload.identities=serde_json::from_value(json!([{"id":"shared","label":"lab user","username":"tester","authMethod":"password","password":"PRIVATE-VAULT-SENTINEL","created":0}])).unwrap();
        payload.proxy_profiles=serde_json::from_value(json!([{"id":"shared-proxy","label":"proxy","createdAt":0,"config":{"type":"socks5","host":"proxy.invalid","port":1080,"username":"proxy-user","password":"PRIVATE-VAULT-SENTINEL"}}])).unwrap();
        payload.notes = serde_json::from_value(json!([{"id":"fixture","title":"Review","content":"select with preselect-body","createdAt":5,"updatedAt":9},{"id":"other-note","title":"Review","content":"unselected-note-private-body","createdAt":6,"updatedAt":8}])).unwrap();
        payload.snippets = serde_json::from_value(json!([
            {"id":"legacy-snippet","label":"Stored text","command":"example text","obsolete":"PRIVATE-VAULT-SENTINEL"},
            {"id":"saved-script","kind":"script","label":"Stored script","command":"1 + 2","targetGroups":[],"language":"javascript","trigger":"manual"}
        ])).unwrap();
        payload.custom_groups=vec!["prod".into(),"empty".into()];
        payload.group_configs=serde_json::from_value(json!([{"path":"prod","port":2222,"password":"PRIVATE-VAULT-SENTINEL","startupCommand":"printf group-init","notes":"PRIVATE-VAULT-SENTINEL","proxyConfig":{"type":"socks5","host":"proxy.invalid","port":1080,"password":"PRIVATE-VAULT-SENTINEL"}}])).unwrap();
        vault.replace_payload(payload).unwrap();
    }));
    let mut peers = Vec::new();
    for (scope, sid, marker) in [
        ("a", "session-a", "VISIBLE-A"),
        ("b", "session-b", "PRIVATE-B"),
    ] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (stop, wait) = mpsc::channel();
        peers.push((
            stop,
            std::thread::spawn(move || {
                let (mut peer, _) = listener.accept().unwrap();
                write!(peer, "title\r\n{marker}\r\n").unwrap();
                let _ = wait.recv_timeout(Duration::from_secs(15));
            }),
        ));
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.tabs.push(WorkTabItem {
                    id: scope.into(),
                    title: scope.into(),
                    kind: WorkTabKind::Ssh,
                    host_id: None,
                    address: None,
                    distro: None,
                    status: SessionStatus::Connected,
                });
                let spec = TerminalLaunchSpec::Telnet(netcatty_transport::TelnetConfig {
                    port,
                    hostname: "127.0.0.1".into(),
                    ..Default::default()
                });
                s.workspace_controller.open_workspace_session(
                    scope,
                    sid,
                    scope,
                    "127.0.0.1",
                    spec,
                    None,
                    TerminalConfig::default(),
                    cx,
                );
            })
        });
    }
    await_window(&mut ui, |ui| {
        ui.update(|_, cx| {
            let s = shell.read(cx);
            let a = s.read_chat_tool(
                "a",
                "terminal_read_context",
                &json!({"range":"head","maxLines":2}),
                cx,
            );
            let b = s.read_chat_tool(
                "b",
                "terminal_read_context",
                &json!({"range":"head","maxLines":2}),
                cx,
            );
            (a["content"] == "title\nVISIBLE-A" && b["content"] == "title\nPRIVATE-B").then_some(())
        })
    });
    let submit = |ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>, text: &str| {
        ui.update(|w, cx| {
            let state = shell.read(cx).side_panel_state.ai.clone();
            assert_eq!(state.terminal_scope, "a");
            // The normal composer sends no automatic snapshot. The model must ask for the buffer.
            crate::chrome::side_panel::ai_chat::submit_chat_prompt(
                w.window_handle().window_id(), text, &state, "", None, cx,
            );
            w.refresh();
        })
    };
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id("a".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });
    let csv = root.join("sample.csv");
    let image_file = root.join("remote-screen-rdp-snip-24x24.png");
    let removed = root.join("remove.txt");
    std::fs::write(&csv, "name,value\nfixture,42\n").unwrap();
    std::fs::write(&removed, "SHOULD-NOT-LEAVE-DRAFT").unwrap();
    image::RgbaImage::new(24, 24).save(&image_file).unwrap();
    let choose = |ui: &mut VisualTestContext, button, paths: Vec<std::path::PathBuf>| {
        super::ui_test_support::click(ui, "ai-attach");
        super::ui_test_support::click(ui, button);
        assert!(test.did_prompt_for_paths());
        test.simulate_path_prompt_response(|opts| {
            assert!(opts.files && opts.multiple && !opts.directories);
            Some(paths)
        });
    };
    choose(&mut ui, "sp-ai-att-files", vec![removed]);
    await_window(&mut ui, |ui| ui.debug_bounds("ai-remove-file-0"));
    super::ui_test_support::click(&mut ui, "ai-remove-file-0");
    assert!(ui.debug_bounds("ai-remove-file-0").is_none());
    ui.update(|w, cx| {
        let state = shell.read(cx).side_panel_state.ai.clone();
        let key = composer_input_key(&state, "a");
        UiInputRegistry::focus(&key, w, cx);
        let img = gpui_kit::Image::from_bytes(
            gpui_kit::ImageFormat::Png,
            std::fs::read(&image_file).unwrap(),
        );
        cx.write_to_clipboard(ClipboardItem::new_image(&img));
        w.press(
            if cfg!(target_os = "macos") {
                "cmd-v"
            } else {
                "ctrl-v"
            },
            cx,
        );
    });
    await_window(&mut ui, |ui| ui.debug_bounds("ai-remove-file-0"));
    assert!(ui.debug_bounds("ai-remote-quick-prompts").is_none());
    super::ui_test_support::click(&mut ui, "ai-remove-file-0");
    let drop_csv = |ui:&mut VisualTestContext,id| {
        let at=ui.debug_bounds(id).unwrap().center();
    ui.simulate_event(FileDropEvent::Entered {
        position: at,
        paths: ExternalPaths(vec![csv.clone()].into()),
    });
    ui.simulate_event(FileDropEvent::Pending { position: at });
    ui.simulate_event(FileDropEvent::Submit { position: at });
    ui.simulate_event(FileDropEvent::Ended);
    };
    drop_csv(&mut ui,"ai-attach");
    ui.run_until_parked();
    assert!(ui.debug_bounds("ai-remove-file-0").is_none(),"dropping on the toolbar must leave the draft alone");
    drop_csv(&mut ui,"ai-input-body");
    await_window(&mut ui, |ui| ui.debug_bounds("ai-remove-file-0"));
    choose(&mut ui, "sp-ai-att-images", vec![image_file, csv.clone()]);
    await_window(&mut ui, |ui| ui.debug_bounds("ai-remove-file-1"));
    assert!(ui.debug_bounds("ai-remove-file-2").is_none());
    assert!(ui.debug_bounds("ai-vision-warning").is_some());
    assert_eq!(ui.debug_bounds("ai-remote-explain").unwrap().size.height,px(24.));
    assert!(ui.debug_bounds("ai-remote-diagnose").is_some());
    super::ui_test_support::click(&mut ui,"ai-vision-switch-model");
    await_window(&mut ui,|u|u.debug_bounds("ai-model-providers"));
    let model_trigger=ui.debug_bounds("ai-model").unwrap();
    let model_menu=ui.debug_bounds("ai-model-providers").unwrap();
    assert!(model_menu.bottom() < model_trigger.top());
    ui.update(|w,cx|w.press("escape",cx));
    super::ui_test_support::click(&mut ui, "ai-attach");
    super::ui_test_support::click(&mut ui, "ai-attach-note");
    assert!(ui.debug_bounds("ai-note-choice-1").is_some());
    ui.simulate_input("preselect-body");
    await_window(&mut ui, |ui| {
        (ui.debug_bounds("ai-note-choice-0").is_some()
            && ui.debug_bounds("ai-note-choice-1").is_none())
        .then_some(())
    });
    ui.simulate_keystrokes("enter");
    await_window(&mut ui, |ui| ui.debug_bounds("ai-remove-file-2"));
    assert!(ui.debug_bounds("ai-note-menu").is_none());
    let key = ui.update(|w, cx| {
        let key = composer_input_key(&shell.read(cx).side_panel_state.ai, "a");
        UiInputRegistry::set_value(&key, "kept draft", w, cx);
        key
    });
    let grid = await_window(&mut ui, |ui| ui.debug_bounds("terminal-grid-session-a"));
    let point = grid.origin + point(px(12.), px(9.));
    ui.simulate_event(MouseDownEvent {
        position: point,
        button: MouseButton::Left,
        click_count: 3,
        ..Default::default()
    });
    ui.simulate_event(MouseUpEvent {
        position: point,
        button: MouseButton::Left,
        click_count: 3,
        ..Default::default()
    });
    await_window(&mut ui, |ui| ui.debug_bounds("terminal-selection-ai"));
    ui.update(|w, cx| {
        cx.set_global(netcatty_terminal::SelectionAiAction(false));
        w.refresh();
    });
    await_window(&mut ui, |ui| {
        ui.debug_bounds("terminal-selection-ai")
            .is_none()
            .then_some(())
    });
    ui.update(|w, cx| {
        cx.set_global(netcatty_terminal::SelectionAiAction(true));
        w.refresh();
    });
    await_window(&mut ui, |ui| ui.debug_bounds("terminal-selection-ai"));
    super::ui_test_support::click(&mut ui, "terminal-selection-ai");
    await_window(&mut ui, |ui| ui.debug_bounds("ai-remove-file-3"));
    ui.update(|window, cx| assert_eq!(UiInputRegistry::value(window.window_handle().window_id(), &key, cx), "kept draft"));
    let selected_label=ui.debug_bounds("ai-draft-file-label-3").unwrap();
    let file_label=ui.debug_bounds("ai-draft-file-label-0").unwrap();
    // A localized selection title can be as short as the CSV filename.
    let strip = ui.debug_bounds("ai-draft-attachments").unwrap();
    for (chip_id, remove_id, label, limit) in [
        ("ai-draft-file-0", "ai-remove-file-0", file_label, 80.),
        ("ai-draft-file-3", "ai-remove-file-3", selected_label, 210.),
    ] {
        let chip = ui.debug_bounds(chip_id).unwrap();
        let remove = ui.debug_bounds(remove_id).unwrap();
        assert!(label.size.width > px(0.) && label.size.width <= px(limit));
        assert!(strip.contains(&chip.origin) && strip.contains(&chip.bottom_right()));
        assert!(chip.contains(&label.origin) && chip.contains(&label.bottom_right()));
        assert!(label.right() + px(4.) <= remove.left() && chip.contains(&remove.bottom_right()));
    }
    assert_eq!(ui.debug_bounds("ai-draft-file-3").unwrap().size.height,px(24.));
    let pdf = root.join("猫.pdf");
    std::fs::write(&pdf, b"%PDF").unwrap();
    choose(&mut ui, "sp-ai-att-files", vec![pdf]);
    await_window(&mut ui, |ui| ui.debug_bounds("ai-remove-file-4"));
    let quick_label=ui.update(|_,cx|netcatty_ui::i18n::Messages::current(cx).text("ai.vision.quickPrompt.summarizeScreen"));
    super::ui_test_support::click(&mut ui, "ai-remote-summarize");
    let first = await_window(&mut ui, |_| requests.try_recv().ok());
    let names: Vec<_> = first["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["function"]["name"].as_str().unwrap())
        .collect();
    assert!(names.len() >= 74, "catalog tools offered: {}", names.len());
    assert!(names.iter().any(|name| *name == "vault_hosts_create"));
    assert!(names.iter().any(|name| *name == "host_connect_scripts_list"));
    assert!(!names.contains(&"remote_desktop_read_screen"));
    assert!(!names.contains(&"remote_desktop_act"));
    assert!(
        names.starts_with(&[
            "get_environment",
            "terminal_read_context",
            "terminal_execute",
            "workspace_get_info",
            "workspace_get_session_info",
            "host_get",
            "vault_hosts_list",
            "host_open",
            "vault_groups_list",
            "host_notes_get",
            "vault_identities_list",
            "vault_proxy_profiles_list",
            "vault_notes_list",
            "vault_notes_get",
            "snippets_list",
            "snippets_get",
            "scripts_list",
            "scripts_get",
            "list_attachments",
            "read_attachment",
        ]),
        "unexpected tool order: {names:?}"
    );
    let first_parts = first["messages"].as_array().unwrap().last().unwrap()["content"]
        .as_array()
        .unwrap();
    assert!(first_parts.iter().any(|p| {
        p["image_url"]["url"]
            .as_str()
            .is_some_and(|s| s.starts_with("data:image/png;base64,"))
    }));
    assert!(
        first_parts
            .iter()
            .any(|p| p == &json!({"type":"text","text":"[file attachment omitted to keep the AI request small: filename=sample.csv, mediaType=text/csv, 32 chars]"}))
    );
    assert_eq!(first_parts.last().unwrap(), &json!({"type":"text","text":"[file attachment omitted to keep the AI request small: filename=猫.pdf, mediaType=application/pdf, 8 chars]"}));
    assert!(!first.to_string().contains("JVBERg=="), "the initial model request contained the PDF body");
    for marker in ["fixture,42", "bmFtZSx2YWx1ZQpmaXh0dXJlLDQyCg=="] {
        assert!(!first.to_string().contains(marker), "CSV body sent before tool read");
    }
    assert!(
        first_parts
            .iter()
            .filter_map(|p| p["text"].as_str())
            .any(|s| s.contains(r#""noteId":"fixture""#) && s.contains("vault_notes_get"))
    );
    assert!(
        !first.to_string().contains("preselect-body")
            && !first.to_string().contains("unselected-note-private-body")
    );
    ui.update(|_, cx| {
        shell.update(cx, |v, _| {
            let vault = v.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.notes[0].content = "abc🐈12".into();
            payload.notes[0].updated_at = 10;
            vault.replace_payload(payload).unwrap();
        })
    });
    assert!(first_parts.iter().filter_map(|p| p["text"].as_str()).any(
        |s| s.contains(quick_label) && !s.contains("kept draft")
            && s.contains("[Terminal selection: terminal-selection-")
            && s.contains("]\ntitle")
    ));
    assert!(!first.to_string().contains("SHOULD-NOT-LEAVE-DRAFT"));
    assert!(ui.debug_bounds("ai-remove-file-0").is_none());
    assert!(ui.debug_bounds("ai-message-file-1").is_some());
    assert!(!first.to_string().contains("VISIBLE-A"));
    ui.update(|_, cx| shell.update(cx, |s, _| s.set_active_tab_id("b".into())));
    resume.send(()).unwrap();
    let second = await_window(&mut ui, |_| requests.try_recv().ok());
    let messages = second["messages"].as_array().unwrap();
    assert_eq!(messages[messages.len() - 2]["tool_calls"][0]["id"], "list");
    let environment = &messages[messages.len() - 1];
    assert_eq!(environment["tool_call_id"], "list");
    let env: Value = serde_json::from_str(environment["content"].as_str().unwrap()).unwrap();
    assert_eq!(env["hostCount"], 1);
    assert_eq!(env["hosts"][0]["sessionId"], "session-a");
    let third = await_window(&mut ui, |_| requests.try_recv().ok());
    let messages = third["messages"].as_array().unwrap();
    assert_eq!(
        messages.iter().rev().find_map(|message| message["tool_calls"].as_array()).unwrap().len(),
        26
    );
    let output = |id| {
        messages
            .iter()
            .find(|m| m["role"] == "tool" && m["tool_call_id"].as_str() == Some(id))
            .unwrap()["content"]
            .as_str()
            .unwrap()
    };
    let files = serde_json::from_str::<Value>(output("file-list")).unwrap();
    assert_eq!(files["attachments"].as_array().unwrap().len(), 3);
    assert_eq!(files["attachments"][0]["filename"], "sample.csv");
    assert_eq!(
        files["attachments"][0]["filePath"],
        csv.to_string_lossy().as_ref()
    );
    assert!(files["attachments"][0].get("base64Data").is_none());
    let read_file = serde_json::from_str::<Value>(output("file-read")).unwrap();
    assert_eq!(read_file["text"], "name,value\nfixture,42\n");
    assert_eq!(read_file["sizeBytes"], 22);
    assert_eq!(
        serde_json::from_str::<Value>(output("rejected-file")).unwrap()["ok"],
        false
    );
    let refused = serde_json::from_str::<Value>(output("file-limit")).unwrap();
    assert_eq!(refused["ok"], false);
    assert!(refused.get("text").is_none() && refused.get("base64Data").is_none());
    let saved: Value = serde_json::from_str(output("saved")).unwrap();
    assert_eq!(saved["hosts"].as_array().unwrap().len(), 1);
    assert_eq!(saved["hosts"][0]["id"], "vault-example");
    assert_eq!(saved["hosts"][0]["os"], "linux");
    let detail: Value = serde_json::from_str(output("details")).unwrap();
    assert_eq!(detail["host"]["notes"], "fixture notes");
    let groups: Value = serde_json::from_str(output("groups")).unwrap();
    assert_eq!(groups["groups"][0]["defaults"]["port"], 2222);
    assert_eq!(groups["groups"][1], json!({"path":"empty"}));
    assert!(
        groups["groups"][0]["defaults"]
            .get("startupCommand")
            .is_none()
    );
    assert!(output("observer-denied").to_ascii_lowercase().contains("observer"), "{}", output("observer-denied"));
    assert!(output("bad-group").contains("case-sensitive"));
    assert!(output("no-host").contains("was not found"));
    assert_eq!(
        serde_json::from_str::<Value>(output("notes")).unwrap()["notes"],
        "fixture notes"
    );
    assert_eq!(
        serde_json::from_str::<Value>(output("identities")).unwrap()["identities"][0],
        json!({"id":"shared","label":"lab user","username":"tester","authMethod":"password"})
    );
    assert_eq!(
        serde_json::from_str::<Value>(output("proxies")).unwrap()["proxyProfiles"][0],
        json!({"id":"shared-proxy","label":"proxy","type":"socks5","host":"proxy.invalid","port":1080})
    );
    assert_eq!(
        serde_json::from_str::<Value>(output("note-list")).unwrap()["notes"][0],
        json!({"id":"fixture","title":"Review","updatedAt":10,"contentLength":7})
    );
    let note = serde_json::from_str::<Value>(output("note-read")).unwrap();
    assert_eq!(note["matchOffset"], 3);
    assert_eq!(note["note"]["content"], "🐈1");
    assert_eq!(note["nextOffset"], 5);
    let snippets = serde_json::from_str::<Value>(output("snippet-list")).unwrap();
    assert_eq!(snippets["snippets"].as_array().unwrap().len(), 2);
    assert_eq!(
        snippets["snippets"][0],
        json!({"id":"legacy-snippet","label":"Stored text","kind":"snippet","targetsAllHosts":false,"targets":[],"tags":[]})
    );
    assert_eq!(
        serde_json::from_str::<Value>(output("snippet-get")).unwrap()["snippet"]["command"],
        "example text"
    );
    let scripts = serde_json::from_str::<Value>(output("script-list")).unwrap();
    assert_eq!(scripts["scripts"].as_array().unwrap().len(), 1);
    assert_eq!(scripts["scripts"][0]["targetGroups"], json!([]));
    assert!(scripts["scripts"][0].get("command").is_none());
    assert_eq!(
        serde_json::from_str::<Value>(output("script-get")).unwrap()["script"]["command"],
        "1 + 2"
    );
    assert_eq!(
        serde_json::from_str::<Value>(output("wrong-script")).unwrap()["ok"],
        false
    );
    assert!(!third.to_string().contains("PRIVATE-VAULT-SENTINEL"));
    let workspace: Value = serde_json::from_str(output("workspace")).unwrap();
    assert!(workspace["workspaceId"].is_null());
    assert_eq!(workspace["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(workspace["sessions"][0]["sessionId"], "session-a");
    assert_eq!(
        serde_json::from_str::<Value>(output("session")).unwrap()["sessionId"],
        "session-a"
    );
    assert_eq!(
        serde_json::from_str::<Value>(output("wrong-session")).unwrap()["ok"],
        false
    );
    let slice: Value = serde_json::from_str(output("allowed")).unwrap();
    assert_eq!(slice["content"], "VISIBLE-A");
    assert_eq!(slice["range"], "lines");
    assert_eq!(slice["returnedLines"], 1);
    assert_eq!(slice["startLine"], 1);
    assert_eq!(slice["source"], "live");
    assert_eq!(
        serde_json::from_str::<Value>(output("outside")).unwrap()["ok"],
        false
    );
    assert!(output("unknown").contains("not available"));
    assert!(!third.to_string().contains("PRIVATE-B"));
    await_window(&mut ui, |ui| {
        ui.update(|window, cx| {
            let mut state = shell.read(cx).side_panel_state.ai.clone();
            state.terminal_scope = "a".into();
            let (messages, streaming) = visible_chat_messages(window.window_handle().window_id(), &state, cx);
            (!streaming && messages.last().is_some_and(|s| s == "Read completed.")).then_some(())
        })
    });
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id("a".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify()
        })
    });
    await_window(&mut ui, |ui| ui.debug_bounds("ai-header-new-chat"));
    ui.update(|w,cx|{UiInputRegistry::focus(&key,w,cx);w.input("discard this unsent draft",cx)});
    super::ui_test_support::click(&mut ui, "ai-header-new-chat");
    assert!(ui.update(|window, cx|UiInputRegistry::value(window.window_handle().window_id(), &key,cx)).is_empty());
    assert!(ui.debug_bounds("ai-message-file-0").is_none());
    super::ui_test_support::click(&mut ui, "ai-header-history");
    super::ui_test_support::click(&mut ui, "ai-history-row-0");
    await_window(&mut ui, |ui| ui.debug_bounds("ai-message-file-1"));
    // A fresh app opens the same vault after the source file changes. Only the captured bytes are available.
    std::fs::write(&csv, "changed after attachment").unwrap();
    let saved = VaultRuntime::open_in_dir(root.clone(), true).unwrap();
    let records = saved.payload().ai_sessions.as_ref().unwrap();
    assert_eq!(records.len(), 1);
    let saved_files = records[0]["messages"][0]["attachments"].as_array().unwrap();
    assert_eq!(saved_files.len(), 5);
    assert_eq!(saved_files[4]["base64Data"], "JVBERg==");
    assert_eq!(saved_files[3]["terminalSelection"], true);
    assert_eq!(saved_files[3]["previewText"], "title");
    assert_eq!(saved_files[3]["lineCount"], 1);
    assert_eq!(saved_files[2]["vaultNoteId"], "fixture");
    assert_eq!(saved_files[2]["vaultNoteTitle"], "Review");
    assert_eq!(saved_files[2]["base64Data"], "");
    assert!(!records[0].to_string().contains("SHOULD-NOT-LEAVE-DRAFT"));
    assert!(!records[0].to_string().contains("PRIVATE-VAULT-SENTINEL"));
    {
        let (_test_again, reopened, mut later) = super::ui_test_support::window(&root);
        let tab = ui.update(|_, cx| {
            shell
                .read(cx)
                .tabs
                .iter()
                .find(|t| t.id == "a")
                .unwrap()
                .clone()
        });
        let restored_peer = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        later.update(|w, cx| {
            reopened.update(cx, |s, cx| {
                s.tabs.push(tab);
                // Restore the terminal identity as well as its tab. An independent
                // terminal must not list a conversation selected by session-a.
                s.workspace_controller.open_workspace_session(
                    "a", "session-a", "Restored A", "telnet",
                    TerminalLaunchSpec::Telnet(netcatty_transport::TelnetConfig {
                        hostname: "127.0.0.1".into(), port: restored_peer.local_addr().unwrap().port(),
                        ..Default::default()
                    }), None, TerminalConfig::default(), cx,
                );
                s.set_active_tab_id("a".into());
                s.side_panel_state.open_tool(SidePanelTool::AiCatty);
                cx.notify();
            });
            w.render_frame(cx);
        });
        super::ui_test_support::click(&mut later, "ai-header-history");
        super::ui_test_support::click(&mut later, "ai-history-row-0");
        await_window(&mut later, |ui| ui.debug_bounds("ai-message-file-1"));
        super::ui_test_support::click(&mut later, "ai-message-file-1");
        await_window(&mut later, |ui| ui.debug_bounds("ai-image-preview"));
        super::ui_test_support::click(&mut later, "ai-image-in");
        assert!(later.debug_bounds("ai-image-zoom-125").is_some());
        super::ui_test_support::click(&mut later, "ai-image-out");
        assert!(later.debug_bounds("ai-image-zoom-100").is_some());
        super::ui_test_support::click(&mut later, "ai-image-in");
        super::ui_test_support::click(&mut later, "ai-image-reset");
        assert!(later.debug_bounds("ai-image-zoom-100").is_some());
        super::ui_test_support::click(&mut later, "ai-image-close");
        assert!(later.debug_bounds("ai-image-preview").is_none());
        submit(&mut later, &reopened, "read the saved attachment");
        let restored = await_window(&mut later, |_| requests.try_recv().ok());
        assert!(
            restored
                .to_string()
                .contains("Historical image attachment omitted from replay")
        );
        assert!(!restored.to_string().contains("data:image/png;"));
        let result = await_window(&mut later, |_| requests.try_recv().ok());
        let body = result["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["tool_call_id"] == "restored-file")
            .unwrap()["content"]
            .as_str()
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(body).unwrap()["text"],
            "name,value\nfixture,42\n"
        );
        await_window(&mut later, |ui| {
            ui.update(|window, cx| {
                let state = reopened.read(cx).side_panel_state.ai.clone();
                let (msgs, active) = visible_chat_messages(window.window_handle().window_id(), &state, cx);
                (!active && msgs.last().is_some_and(|s| s == "Read completed.")).then_some(())
            })
        });
    }
    let split_peer = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let split_port = split_peer.local_addr().unwrap().port();
    let (stop, wait) = mpsc::channel();
    peers.push((
        stop,
        std::thread::spawn(move || {
            let (mut peer, _) = split_peer.accept().unwrap();
            let _ = write!(peer, "split peer\r\n");
            let _ = wait.recv_timeout(Duration::from_secs(10));
        }),
    ));
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let spec = TerminalLaunchSpec::Telnet(netcatty_transport::TelnetConfig {
                port: split_port,
                hostname: "127.0.0.1".into(),
                ..Default::default()
            });
            assert!(
                s.workspace_controller
                    .split_focused_pane(
                        "a",
                        "session-split",
                        "split",
                        "127.0.0.1",
                        spec,
                        TermSplitDirection::Horizontal,
                        None,
                        TerminalConfig::default(),
                        cx
                    )
                    .is_some()
            );
            let env = s.read_chat_tool("a", "get_environment", &json!({}), cx);
            let split = s.read_chat_tool("a", "workspace_get_info", &json!({}), cx);
            assert_eq!(split["workspaceId"], "a");
            assert_eq!(split["sessions"].as_array().unwrap().len(), 2);
            assert_eq!(env["hostCount"], 2);
            assert_eq!(
                s.read_chat_tool("a", "terminal_read_context", &json!({}), cx)["ok"],
                false
            );
            assert_eq!(
                s.read_chat_tool(
                    "a",
                    "terminal_read_context",
                    &json!({"sessionId":"session-a","range":"head","maxLines":1}),
                    cx
                )["content"],
                "title"
            );
        })
    });
    await_window(&mut ui, |ui| {
        ui.update(|_, cx| {
            let slice = shell.read(cx).read_chat_tool(
                "a",
                "terminal_read_context",
                &json!({"sessionId":"session-split","range":"head","maxLines":1}),
                cx,
            );
            (slice["content"] == "split peer").then_some(())
        })
    });
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.workspace_controller.close_pane("a", "session-split", cx);
            assert_eq!(
                s.read_chat_tool("a", "get_environment", &json!({}), cx)["hostCount"],
                1
            );
            assert_eq!(
                s.read_chat_tool(
                    "a",
                    "terminal_read_context",
                    &json!({"sessionId":"session-split"}),
                    cx
                )["ok"],
                false
            );
        })
    });
    submit(&mut ui, &shell, "closing");
    let closing = await_window(&mut ui, |_| requests.try_recv().ok());
    assert!(!closing.to_string().contains("data:image/png;"));
    ui.update(|window, cx| {
        shell.update(cx, |s, cx| {
            let key = composer_input_key(&s.side_panel_state.ai, "a");
            let profile = s.read_chat_tool("a", "host_get", &json!({"hostId":"another"}), cx);
            assert_eq!(profile["host"]["proxyProfileId"], "shared-proxy");
            assert_eq!(profile["host"]["proxyConfig"]["host"], "proxy.invalid");
            assert!(profile["host"]["proxyConfig"].get("password").is_none());
            s.app_locked = true;
            let locked = s.read_chat_tool("a", "vault_hosts_list", &json!({}), cx);
            assert_eq!(locked["ok"], false);
            assert!(locked.get("hosts").is_none());
            s.app_locked = false;
            assert_eq!(
                s.read_chat_tool("a", "vault_hosts_list", &json!({}), cx)["ok"],
                true
            );
            s.close_tab("a", cx);
            let closed = s.read_chat_tool("a", "vault_hosts_list", &json!({}), cx);
            assert_eq!(closed["ok"], false);
            assert!(closed.get("hosts").is_none());
            assert_eq!(
                s.read_chat_tool("b", "vault_hosts_list", &json!({}), cx)["ok"],
                true
            );
            assert!(UiInputRegistry::value(window.window_handle().window_id(), &key, cx).is_empty());
            assert_eq!(
                s.read_chat_tool("a", "get_environment", &json!({}), cx)["hostCount"],
                0
            );
            assert_eq!(
                s.read_chat_tool(
                    "a",
                    "terminal_read_context",
                    &json!({"sessionId":"session-b"}),
                    cx
                )["ok"],
                false
            );
            let mut state = s.side_panel_state.ai.clone();
            state.terminal_scope = "a".into();
            let (messages, streaming) = visible_chat_messages(window.window_handle().window_id(), &state, cx);
            assert!(messages.is_empty() && !streaming);
        })
    });
    resume.send(()).unwrap();
    model_task.join().unwrap();
    for (stop, peer) in peers {
        let _ = stop.send(());
        peer.join().unwrap();
    }
    let _ = std::fs::remove_dir_all(root);
}

#[::core::prelude::v1::test]
fn conversation_jump_on_a_short_chat_releases_the_last_question() {
    use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
    use crate::shell::ui_test_support::click;
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    VaultRuntime::open_in_dir(dir.to_owned(), true).unwrap();
    let messages = (0..3).map(|i| json!({
        "id": format!("q{i}"), "role": "user", "timestamp": 1_700_000_000_000_i64 + i,
        "content": format!("Short question {i}")
    })).collect::<Vec<_>>();
    ChatSessionStore::new(dir.to_owned()).save(json!({
        "id":"short-jump", "agentId":"catty", "title":"Short chat", "updatedAt":1_700_000_000_003_i64,
        "scope":{"type":"terminal", "targetId":"a"}, "messages":messages
    }), None).unwrap();
    let (_app, shell, mut ui) = super::ui_test_support::window(dir);
    ui.update(|w, cx| {
        cx.set_reduce_motion(true);
        shell.update(cx, |s,cx| {
            s.tabs.push(WorkTabItem { id:"a".into(), title:"A".into(), kind:WorkTabKind::Ssh,
                distro:None, host_id:None, address:None, status:SessionStatus::Connected });
            s.set_active_tab_id("a".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("ai-jump-toggle").is_none());
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-row-0");
    click(&mut ui, "ai-jump-toggle");
    click(&mut ui, "ai-jump-option-2");
    let pin = |ui: &mut VisualTestContext| ui.update(|window, cx| {
        let state = shell.read(cx).side_panel_state.ai.clone();
        crate::chrome::side_panel::ai_chat::transcript_position(window.window_handle().window_id(), &state, cx).1
    });
    for _ in 0..3 { ui.update(|w,cx| w.render_frame(cx)); }
    assert!(ui.debug_bounds("ai-scroll-bottom").is_none());
    assert_eq!(pin(&mut ui).as_deref(), Some("q2"));
    ui.cx.background_executor.advance_clock(Duration::from_millis(99));
    ui.update(|w,cx| w.render_frame(cx));
    assert_eq!(pin(&mut ui).as_deref(), Some("q2"));
    ui.cx.background_executor.advance_clock(Duration::from_millis(1));
    await_window(&mut ui, |ui| pin(ui).is_none().then_some(()));
}

#[::core::prelude::v1::test]
fn conversation_layout_paging_and_exports_use_the_visible_chat() {
    exercise_chat_layout_and_exports(false);
}

#[::core::prelude::v1::test]
fn offline_jump_drag_and_cross_chat_exports() {
    exercise_chat_layout_and_exports(true);
}

fn exercise_chat_layout_and_exports(offline: bool) {
    use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
    let profile = tempfile::tempdir().unwrap();
    let dir = profile.path().to_owned();
    let _seed = VaultRuntime::open_in_dir(dir.clone(), true).unwrap();
    let mut rows=(0..108).map(|i|json!({"id":format!("m{i}"),"role":if i%2==0{"user"}else{"assistant"},"timestamp":1700000000000i64+i,
        "content":if i==106 {"连续输入的中文和英文换行 ".repeat(60)}else {format!("Example message {i}")}})).collect::<Vec<_>>();
    rows[106]["attachments"] = json!([
        {"filename":"fork-local.txt","mediaType":"text/plain","base64Data":"c2F2ZWQ="},
        {"filename":"cloud-only.txt","mediaType":"text/plain","contentUnavailable":true}
    ]);
    ChatSessionStore::new(dir.clone()).save(json!({"id":"layout","agentId":"catty","title":"Layout audit","createdAt":1700000000000i64,"updatedAt":1700000000000i64,
        "scope":{"type":"terminal","targetId":"a"},"messages":rows}),None).unwrap();
    let (app, shell, mut ui) = if offline {
        super::ui_test_support::offline_window(&dir)
    } else {
        super::ui_test_support::window(&dir)
    };
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "a".into(),
                title: "A".into(),
                kind: WorkTabKind::Ssh,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Connected,
            });
            s.set_active_tab_id("a".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });
    super::ui_test_support::click(&mut ui, "ai-header-history");
    super::ui_test_support::click(&mut ui, "ai-history-row-0");
    let key = ui.update(|_, cx| composer_input_key(&shell.read(cx).side_panel_state.ai, "a"));
    let position = |ui: &mut VisualTestContext| ui.update(|window, cx| {
        let state = shell.read(cx).side_panel_state.ai.clone();
        crate::chrome::side_panel::ai_chat::transcript_position(window.window_handle().window_id(), &state, cx)
    });
    let settle = |ui: &mut VisualTestContext| await_window(ui, |ui| {
        ui.cx.background_executor.advance_clock(Duration::from_millis(48));
        let (offset,_,limit) = position(ui);
        (limit > px(0.) && (limit + offset).abs() < px(2.)).then_some(())
    });
    let mut measured_width = px(0.);
    for width in [280.0, 420.0, 600.0] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.side_panel_state.panel_width = width;
                cx.notify();
            });
            w.render_frame(cx);
        });
        let header = ui.debug_bounds("ai-chat-header").unwrap();
        assert!(
            header.size.width > measured_width,
            "panel width did not change: {width}, {header:?}"
        );
        measured_width = header.size.width;
        let footer = ui.debug_bounds("ai-input-footer").unwrap();
        let body = ui.debug_bounds("ai-input-body").unwrap();
        let transcript = ui.debug_bounds("ai-messages-scroll").unwrap();
        assert_eq!(header.size.height, px(32.));
        assert_eq!(body.size.height, px(88.));
        assert!(
            header.bottom() <= transcript.top()
                && transcript.bottom() <= body.top()
                && body.bottom() <= footer.top(),
            "stack overlap at {width}px"
        );
        let agent = ui.debug_bounds("ai-agent-selector").unwrap();
        let undo = ui.debug_bounds("ai-header-undo").unwrap();
        assert!(
            agent.right() <= undo.left(),
            "header controls overlap at {width}px"
        );
        let attach = ui.debug_bounds("ai-attach").unwrap();
        let model = ui.debug_bounds("ai-model").unwrap();
        let send = ui.debug_bounds("ai-send").unwrap();
        assert!(
            footer.left() <= attach.left()
                && attach.right() <= model.left()
                && model.right() <= send.left()
                && send.right() <= footer.right(),
            "composer overflow at {width}px"
        );
        ui.update(|w, cx| {
            UiInputRegistry::focus(&key, w, cx);
            w.input("文本", cx);
            w.press("shift-enter", cx);
            w.input("more", cx);
        });
        ui.update(|w, cx| {
            assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), &key, cx), "文本\nmore");
            UiInputRegistry::set_value(&key, "", w, cx);
        });
    }
    settle(&mut ui);
    assert!(ui.debug_bounds("ai-scroll-bottom").is_none());
    let bubble_bounds = |ui: &mut VisualTestContext| {
        let row = ui.debug_bounds("ai-message-row-107").unwrap();
        let reply = ui.debug_bounds("ai-assistant-content-107").unwrap();
        let question = ui.debug_bounds("ai-user-bubble-m106").unwrap();
        let limit = row.size.width * 0.95;
        assert!((reply.size.width-row.size.width).abs() <= px(1.) && (reply.left()-row.left()).abs()<=px(1.));
        assert!(question.size.width<=limit+px(1.) && (question.right()-row.right()).abs()<=px(1.));
    };
    bubble_bounds(&mut ui);
    let resize = |ui: &mut VisualTestContext, width: f32| ui.update(|w, cx| {
        shell.update(cx, |s, cx| {s.side_panel_state.panel_width = width; cx.notify();});
        w.render_frame(cx);
    });
    let wheel = |ui: &mut VisualTestContext, dy| {
        let position = ui.debug_bounds("ai-messages-scroll").unwrap().center();
        ui.simulate_event(ScrollEvent {
            position, delta: ScrollDelta::Pixels(point(px(0.), px(dy))), modifiers: Default::default(),
            touch_phase: Default::default(), source: ScrollSource::Pointer,
        });
    };
    let (wide_offset, _, wide_limit) = position(&mut ui);
    let user_text = ui.debug_bounds("ai-user-text-m106").unwrap();
    let viewport = ui.debug_bounds("ai-messages-scroll").unwrap();
    let from = point(user_text.left()+px(2.),user_text.top().max(viewport.top())+px(9.));
    let to = from + point(px(100.),px(0.));
    ui.simulate_mouse_down(from, MouseButton::Left, Default::default());
    ui.simulate_mouse_move(to,Some(MouseButton::Left), Default::default());
    let selected = ui.update(|w,cx|gpui_kit::base::TextSelection::selected_text(w,cx));
    assert!(!selected.is_empty(), "the user question should support text selection");
    resize(&mut ui,320.);
    await_window(&mut ui, |ui| (position(ui).2 > wide_limit + px(20.)).then_some(()));
    ui.cx.background_executor.advance_clock(Duration::from_millis(64));
    ui.update(|w,cx|w.render_frame(cx));
    assert!((position(&mut ui).0-wide_offset).abs()<px(2.), "scroll moved during selection");
    ui.simulate_mouse_up(to,MouseButton::Left,Default::default());
    let released = ui.update(|w,cx|gpui_kit::base::TextSelection::selected_text(w,cx));
    assert_eq!(released, selected, "reflow keeps the user's selected text");
    ui.update(|w,cx|w.press(if cfg!(target_os="macos"){"cmd-c"}else{"ctrl-c"},cx));
    assert_eq!(ui.update(|_,cx|cx.read_from_clipboard().and_then(|item|item.text())),Some(selected));
    let mut crossed = false;
    await_window(&mut ui, |ui| {
        ui.cx.background_executor.advance_clock(Duration::from_millis(48));
        let (offset,_,limit) = position(ui);
        crossed |= offset < wide_offset-px(2.) && offset > -limit+px(2.);
        (limit+offset < px(2.)).then_some(())
    });
    assert!(crossed,"resizing a wrapped message should take intermediate scroll positions");
    bubble_bounds(&mut ui);
    wheel(&mut ui,400.);
    let button = await_window(&mut ui, |ui| ui.debug_bounds("ai-scroll-bottom"));
    let row = ui.debug_bounds("ai-message-row-106").unwrap();
    let viewport = ui.debug_bounds("ai-messages-scroll").unwrap();
    for control in [button, ui.debug_bounds("ai-jump-toggle").unwrap()] {
        assert!(control.left() >= row.right() && control.right() <= viewport.right(),
            "transcript navigation overlaps the reading column: {control:?} vs {row:?}");
    }
    let center = button.center();
    let drag = |ui: &mut VisualTestContext, start| {
        let end = center + point(px(70.), px(0.));
        ui.simulate_mouse_move(start, None, Default::default());
        ui.update(|w, cx| w.render_frame(cx));
        ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
        ui.simulate_mouse_move(end, Some(MouseButton::Left), Default::default());
        ui.simulate_mouse_up(end, MouseButton::Left, Default::default());
        ui.update(|w, cx| gpui_kit::base::TextSelection::selected_text(w, cx))
    };
    assert!(drag(&mut ui, center).is_empty(), "the jump button started a text selection");
    assert!(!drag(&mut ui, center - point(px(70.), px(0.))).is_empty(), "dragging across the button should select text");
    let (reading,_,previous) = position(&mut ui);
    resize(&mut ui,280.);
    await_window(&mut ui,|ui|(position(ui).2>previous).then_some(()));
    ui.cx.background_executor.advance_clock(Duration::from_secs(1));
    ui.update(|w,cx|w.render_frame(cx));
    assert!((position(&mut ui).0-reading).abs()<px(2.),"reflow interrupted the reader");
    super::ui_test_support::click(&mut ui, "ai-scroll-bottom");
    settle(&mut ui);
    resize(&mut ui,600.);
    settle(&mut ui);
    wheel(&mut ui, 10000.);
    await_window(&mut ui, |ui| ui.debug_bounds("ai-scroll-bottom"));
    super::ui_test_support::click(&mut ui, "ai-load-earlier");
    assert!(
        ui.debug_bounds("ai-message-row-8").is_some()
            || ui.debug_bounds("ai-load-earlier").is_some()
    );
    wheel(&mut ui, 10000.);
    super::ui_test_support::click(&mut ui, "ai-load-earlier");
    await_window(&mut ui, |ui| {
        ui.debug_bounds("ai-load-earlier").is_none().then_some(())
    });
    super::ui_test_support::click(&mut ui, "ai-scroll-bottom");
    settle(&mut ui);
    assert!(ui.debug_bounds("ai-scroll-bottom").is_none());
    composer_layout::focus_and_press(&mut ui, "ai-jump-toggle", "space");
    let list = await_window(&mut ui, |ui| ui.debug_bounds("ai-jump-list"));
    let trigger = ui.debug_bounds("ai-jump-toggle").unwrap();
    assert_eq!(trigger.size, size(px(28.), px(28.)));
    assert_eq!(list.size.width, px(220.));
    assert!(list.size.height <= px(320.) && list.right() == trigger.right());
    assert_eq!(list.top() - trigger.bottom(), px(6.));
    super::ui_test_support::click(&mut ui, "ai-jump-toggle");
    assert!(ui.debug_bounds("ai-jump-list").is_none());
    super::ui_test_support::click(&mut ui, "ai-jump-toggle");
    let area = ui.debug_bounds("ai-messages-scroll").unwrap();
    let threshold = area.top();
    let (start, _, _) = position(&mut ui);
    composer_layout::focus_and_press(&mut ui, "ai-jump-option-1", "enter");
    assert!(ui.debug_bounds("ai-jump-list").is_none(), "selecting a question closes its menu");
    let reduced = ui.update(|_,cx|cx.reduce_motion());
    let mut intermediate = false;
    await_window(&mut ui, |ui| {
        ui.cx.background_executor.advance_clock(Duration::from_millis(20));
        let (offset, _, _) = position(ui);
        let top = ui.debug_bounds("ai-message-row-2").map(|row| row.top());
        intermediate |= offset > start + px(2.) && top.is_none_or(|y| y < threshold - px(2.));
        let y = top?;
        (y >= threshold - px(2.) && y <= threshold + px(12.)).then_some(())
    });
    assert!(reduced || intermediate, "the viewport skipped its transition");
    assert_eq!(position(&mut ui).1.as_deref(), Some("m2"));
    composer_layout::focus_and_press(&mut ui, "ai-scroll-bottom", "enter");
    await_window(&mut ui, |ui| ui.debug_bounds("ai-scroll-bottom").is_none().then_some(()));
    assert_eq!(position(&mut ui).1, None);
    settle(&mut ui);
    // Open only in the focused chat. Navigating through dialogue must not
    // type the query into the composer or submit a turn on Enter.
    ui.update(|w, cx| {
        crate::shell::bind_global_keybindings(cx);
        UiInputRegistry::focus(&key, w, cx);
        w.press(if cfg!(target_os = "macos") { "cmd-f" } else { "ctrl-f" }, cx);
    });
    await_window(&mut ui, |ui| ui.debug_bounds("ai-dialogue-find"));
    ui.simulate_input("Example message 1");
    await_window(&mut ui, |ui| (position(ui).1.as_deref() == Some("m1")).then_some(()));
    let bar = ui.debug_bounds("ai-dialogue-find").unwrap();
    let mut previous = bar.left();
    for id in ["ai-find-case", "ai-find-prev", "ai-find-next", "ai-find-close"] {
        let button = ui.debug_bounds(id).unwrap();
        assert!(button.size.width > px(0.) && button.left() >= previous && button.right() <= bar.right(),
            "{id} overlaps its neighbour or overflows the find bar: {button:?} in {bar:?}");
        previous = button.right();
    }
    ui.simulate_keystrokes("enter");
    await_window(&mut ui, |ui| (position(ui).1.as_deref() == Some("m10")).then_some(()));
    ui.simulate_keystrokes("shift-enter");
    await_window(&mut ui, |ui| (position(ui).1.as_deref() == Some("m1")).then_some(()));
    ui.simulate_keystrokes("f3");
    await_window(&mut ui, |ui| (position(ui).1.as_deref() == Some("m10")).then_some(()));
    ui.simulate_keystrokes("shift-f3");
    await_window(&mut ui, |ui| (position(ui).1.as_deref() == Some("m1")).then_some(()));
    ui.simulate_keystrokes("escape");
    await_window(&mut ui, |ui| ui.debug_bounds("ai-dialogue-find").is_none().then_some(()));
    ui.update(|w,cx| assert!(UiInputRegistry::value(w.window_handle().window_id(), &key, cx).is_empty()));
    await_window(&mut ui, |ui| {
        ui.cx.background_executor.advance_clock(Duration::from_millis(20));
        ui.debug_bounds("ai-scroll-bottom")
    });
    super::ui_test_support::click(&mut ui, "ai-scroll-bottom");
    settle(&mut ui);
    super::ui_test_support::click(&mut ui, "ai-header-export");
    assert!(ui.debug_bounds("ai-export-md").is_some());
    super::ui_test_support::click(&mut ui, "ai-header-export");
    assert!(ui.debug_bounds("ai-export-md").is_none());
    let formats = [
        ("md", "ai-export-md"),
        ("json", "ai-export-json"),
        ("txt", "ai-export-txt"),
    ];
    let export = |ui: &mut VisualTestContext, btn, filename: String| {
        super::ui_test_support::click(ui, "ai-header-export");
        super::ui_test_support::click(ui, btn);
        assert!(app.did_prompt_for_new_path());
        let output = dir.join(filename);
        app.simulate_new_path_selection(|_| Some(output.clone()));
        await_window(ui, |_| std::fs::read_to_string(&output).ok())
    };
    for (ext, btn) in formats {
        let content = export(&mut ui, btn, format!("export.{ext}"));
        assert!(content.contains("Example message 107") && content.contains("Example message 0"));
        match ext {
            "json" => assert_eq!(
                serde_json::from_str::<Value>(&content).unwrap()["messages"]
                    .as_array()
                    .unwrap()
                    .len(),
                108
            ),
            "md" => assert!(
                content.starts_with("# Layout audit\n") && content.contains("## Assistant [")
            ),
            _ => assert!(content.starts_with("Chat: Layout audit\n") && content.contains("] You:")),
        }
    }
    if offline {
        ChatSessionStore::new(dir.clone()).save(json!({
            "id":"second", "agentId":"catty", "title":"Second audit",
            "scope":{"type":"terminal","targetId":"a"},
            "createdAt":1700000001000i64, "updatedAt":1700000001000i64,
            "messages":[{"id":"second-msg", "role":"user", "timestamp":1700000001000i64,
                         "content":"隔离 second-only-42"}]
        }), None).unwrap();
        super::ui_test_support::click(&mut ui, "ai-header-history");
        await_window(&mut ui, |ui| ui.debug_bounds("ai-history-row-1"));
        ui.update(|w, cx| {
            UiInputRegistry::focus(&format!("{key}.history-search"), w, cx);
            w.input("second-only-42", cx);
        });
        await_window(&mut ui, |ui| {
            (ui.debug_bounds("ai-history-row-1").is_none()).then(|| ui.debug_bounds("ai-history-row-0")).flatten()
        });
        super::ui_test_support::click(&mut ui, "ai-history-row-0");
        await_window(&mut ui, |ui| ui.debug_bounds("ai-message-row-0"));
        for (ext, btn) in formats {
            let content = export(&mut ui, btn, format!("second.{ext}"));
            assert!(content.contains("隔离 second-only-42"), "{ext}");
            for marker in ["Layout audit", "Example message", "连续输入", "fork-local.txt"] {
                assert!(!content.contains(marker), "{ext} leaked {marker}");
            }
            if ext == "json" {
                let chat: Value = serde_json::from_str(&content).unwrap();
                assert_eq!(chat["id"], "second");
                assert_eq!(chat["messages"].as_array().unwrap().len(), 1);
                assert_eq!(chat["messages"][0]["id"], "second-msg");
            }
        }
        return;
    }
    let original = ChatSessionStore::new(dir.clone())
        .read()
        .unwrap()
        .into_iter()
        .find(|r| r["id"] == "layout")
        .unwrap();
    ui.update(|window, cx| UiInputRegistry::set_value(&key, "unsent text", window, cx));
    super::ui_test_support::click(&mut ui, "ai-header-undo");
    ui.update(|window, cx| {
        assert_eq!(
            UiInputRegistry::value(window.window_handle().window_id(), &key, cx),
            format!(
                "{}\n\nunsent text",
                original["messages"][106]["content"].as_str().unwrap()
            )
        )
    });
    assert!(
        ui.debug_bounds("ai-remove-file-0").is_some(),
        "saved file restored to the draft"
    );
    assert!(
        ui.debug_bounds("ai-remove-file-1").is_none(),
        "metadata-only cloud file cannot be resent"
    );
    let saved = ChatSessionStore::new(dir.clone()).read().unwrap();
    assert_eq!(saved.len(), 2);
    assert_eq!(
        saved.iter().find(|r| r["id"] == "layout").unwrap()["messages"],
        original["messages"]
    );
    let branch = saved.iter().find(|r| r["id"] != "layout").unwrap();
    assert_eq!(
        branch["messages"],
        json!(&original["messages"].as_array().unwrap()[..106])
    );
    assert_eq!(branch["scope"], original["scope"]);
    await_window(&mut ui, |ui| ui.debug_bounds("ai-fork-105"));
    super::ui_test_support::click(&mut ui, "ai-fork-105");
    let after_fork = ChatSessionStore::new(dir.clone()).read().unwrap();
    let forked = after_fork
        .iter()
        .find(|r| r["title"] == "Layout audit (fork)")
        .expect("fork saved");
    assert_eq!(after_fork.len(), 3);
    assert_eq!(forked["messages"], branch["messages"]);
    assert_eq!(forked["scope"], branch["scope"]);
    assert_ne!(forked["id"], branch["id"]);
    // Start on the previous focus target, tab onto the message button, and
    // activate it without clicking. Key-up should create just one new branch.
    await_window(&mut ui, |u|u.debug_bounds("ai-fork-105"));
    composer_layout::focus_and_press(&mut ui,"ai-fork-105","shift-tab");
    ui.update(|w,cx|{w.press("tab",cx);w.render_frame(cx);w.press("space",cx);});
    let from_keyboard=await_window(&mut ui,|_|{
        let rows=ChatSessionStore::new(dir.clone()).read().ok()?;
        if rows.len()!=4 {return None}
        rows.into_iter().find(|r|!after_fork.iter().any(|existing|existing["id"]==r["id"]))
    });
    assert_eq!(from_keyboard["messages"],branch["messages"]);
    assert_eq!(from_keyboard["scope"],branch["scope"]);

    for _ in 0..2 {
        super::ui_test_support::click(&mut ui, "ai-agent-selector");
        super::ui_test_support::click(&mut ui, "sp-ai-agent-manage");
        ui.update(|_, cx| {
            let handle = shell
                .read(cx)
                .settings_window(cx)
                .expect("settings window opened");
            let selected = handle
                .update(cx, |root, _, cx| {
                    let outer = root.downcast::<gpui_kit::base::Root>().unwrap();
                    let settings = outer
                        .read(cx)
                        .view()
                        .clone()
                        .downcast::<crate::chrome::settings::SettingsWindowView>()
                        .unwrap();
                    settings.read(cx).active_tab
                })
                .unwrap();
            assert_eq!(selected, crate::chrome::settings::SettingsTab::Ai);
        });
    }
    super::ui_test_support::click(&mut ui, "ai-header-history");
    super::ui_test_support::click(&mut ui, "ai-history-rename-0");
    assert!(ui.debug_bounds("ai-history-edit").is_some());
    let rename_key = format!("{key}.rename");
    let row_title = ui.update(|window, cx| UiInputRegistry::value(window.window_handle().window_id(), &rename_key, cx));
    let store = ChatSessionStore::new(dir.clone());
    let before = store.read().unwrap();
    ui.update(|w, cx| {
        UiInputRegistry::set_value(&rename_key, "", w, cx);
        w.input("  Renamed audit  ", cx);
        w.press("enter", cx);
    });
    await_window(&mut ui, |ui| {
        ui.debug_bounds("ai-history-edit").is_none().then_some(())
    });
    let saved = store
        .read()
        .unwrap()
        .into_iter()
        .find(|row| row["title"] == "Renamed audit")
        .unwrap();
    let before = before
        .into_iter()
        .find(|row| row["id"] == saved["id"])
        .unwrap();
    assert_eq!(before["title"], row_title);
    assert_eq!(saved["title"], "Renamed audit");
    assert_eq!(saved["messages"], before["messages"]);
    ui.update(|_, cx| crate::shell::bind_global_keybindings(cx));
    super::ui_test_support::click(&mut ui, "ai-history-rename-0");
    ui.update(|w, cx| {
        w.input("discard", cx);
        w.press("escape", cx);
    });
    await_window(&mut ui, |ui| {
        ui.debug_bounds("ai-history-edit").is_none().then_some(())
    });
    assert!(ui.debug_bounds("ai-history-row-0").is_some());
    assert_eq!(
        store
            .read()
            .unwrap()
            .into_iter()
            .find(|row| row["id"] == before["id"])
            .unwrap()["title"],
        "Renamed audit"
    );
    let search_key = format!("{key}.history-search");
    ui.update(|w, cx| {
        let search = UiInputRegistry::ensure(&search_key, "", "Search", w, cx);
        assert!(search.focus_handle(cx).is_focused(w));
    });
    let search = |ui: &mut VisualTestContext, text: &str| {
        ui.update(|w, cx| {
            UiInputRegistry::set_value(&search_key, "", w, cx);
            UiInputRegistry::focus(&search_key, w, cx);
            w.input(text, cx);
        });
    };
    search(&mut ui, "cloud-only.txt");
    await_window(&mut ui, |ui| ui.debug_bounds("ai-history-row-0"));
    assert!(ui.debug_bounds("ai-history-row-1").is_none());
    search(&mut ui, "c2F2ZWQ=");
    await_window(&mut ui, |ui| {
        (ui.debug_bounds("ai-history-empty").is_some()
            && ui.debug_bounds("ai-history-clear").is_some())
        .then_some(())
    });
    super::ui_test_support::click(&mut ui, "ai-history-clear");
    await_window(&mut ui, |ui| ui.debug_bounds("ai-history-row-2"));
    assert!(ui.debug_bounds("ai-history-clear").is_none());
    super::ui_test_support::click(&mut ui, "ai-history-rename-0");
    ui.update(|w, cx| {
        UiInputRegistry::set_value(&rename_key, "", w, cx);
        w.input("已改名", cx);
    });
    super::ui_test_support::click(&mut ui, "ai-history-search");
    await_window(&mut ui, |ui| {
        ui.debug_bounds("ai-history-edit").is_none().then_some(())
    });
    assert!(store.read().unwrap().iter().any(|r| r["title"] == "已改名"));
    super::ui_test_support::click(&mut ui, "ai-header-history");
    netcatty_domain::FileVaultStore::with_dir(dir.clone()).edit_snapshot(|vault|{
        let records=vault.payload.ai_sessions.get_or_insert_with(Vec::new);
        for i in 0..82{
            records.push(json!({"id":format!("page-{i}"),"agentId":"catty","scope":{"type":"terminal","targetId":"a"},
                "title":if i==42{"重启服务器".to_owned()}else{format!("Paged chat {i}")},
                "createdAt":100+i,"updatedAt":100+i,"messages":[{"id":format!("page-m{i}"),"role":"user",
                "timestamp":100+i,"content":if i==42{"nginx"}else{"plain"}}]}));
        }
        Ok(())
    }).unwrap();
    super::ui_test_support::click(&mut ui, "ai-header-history");
    super::ui_test_support::click(&mut ui, "ai-history-more");
    await_window(&mut ui, |ui| {
        ui.debug_bounds("ai-history-more").is_none().then_some(())
    });
    search(&mut ui, "cqfwq nginx");
    await_window(&mut ui, |ui| ui.debug_bounds("ai-history-row-0"));
    assert!(ui.debug_bounds("ai-history-row-1").is_none());
    super::ui_test_support::click(&mut ui, "ai-history-row-0");
    assert!(ui.debug_bounds("ai-message-row-0").is_some());
    for (ext, btn) in formats {
        let content = export(&mut ui, btn, format!("switched.{ext}"));
        assert!(content.contains("nginx") && !content.contains("Example message"));
        if ext == "json" {
            let chat: Value = serde_json::from_str(&content).unwrap();
            assert_eq!(chat["id"], "page-42");
            assert_eq!(chat["messages"].as_array().unwrap().len(), 1);
        }
    }
    super::ui_test_support::click(&mut ui, "ai-header-history");
    super::ui_test_support::click(&mut ui, "ai-history-files");
    assert!(ui.debug_bounds("ai-history-import").is_some());
    super::ui_test_support::click(&mut ui, "ai-history-files");
    assert!(ui.debug_bounds("ai-history-import").is_none());
    super::ui_test_support::click(&mut ui, "ai-history-files");
    ui.simulate_keystrokes("end enter");
    let file = dir.join("manual-chat-backup.json");
    assert!(app.did_prompt_for_new_path());
    app.simulate_new_path_selection(|_| Some(file.clone()));
    let exported: Vec<serde_json::Value> = await_window(&mut ui, |_| {
        serde_json::from_slice(&std::fs::read(&file).ok()?).ok()
    });
    assert_eq!(exported.len(), after_fork.len() + 1 + 82);
    let layout = exported.iter().find(|r| r["id"] == "layout").unwrap();
    assert_eq!(layout["messages"], original["messages"]);
    let imported = json!({"id":"file-import", "title":"Recovered JSON","agentId":"catty","scope":{"type":"terminal","targetId":"old-terminal"},"updatedAt":1000,
        "messages":[{"id":"restored","role":"user","content":"Archived text","timestamp":999,"attachments":[{"filename":"archived.txt","base64Data":"Zm9v"}]}]});
    let mut stale = layout.clone();
    stale["title"] = json!("Stale title");
    // Title revisions are independent of the last message's timestamp.
    assert!(layout["titleUpdatedAt"].as_u64().unwrap() > 1);
    stale["titleUpdatedAt"] = json!(1);
    stale["userTitleUpdatedAt"] = json!(1);
    stale["updatedAt"] = json!(1);
    let json_file = dir.join("import.json");
    std::fs::write(
        &json_file,
        serde_json::to_vec(&json!([stale,{"id":"bad"},imported])).unwrap(),
    )
    .unwrap();
    let choose = |ui: &mut VisualTestContext| {
        super::ui_test_support::click(ui, "ai-history-files");
        super::ui_test_support::click(ui, "ai-history-import");
        app.simulate_path_prompt_response(|opts| {
            assert!(opts.files && !opts.multiple && !opts.directories);
            Some(vec![json_file.clone()])
        });
    };
    choose(&mut ui);
    await_window(&mut ui, |_| {
        let rows = store.read().ok()?;
        let imported = rows.iter().find(|r| r["id"] == "file-import")?;
        assert_eq!(rows.len(), exported.len() + 1);
        assert_eq!(imported["scopeDangling"], true);
        assert_eq!(
            imported["messages"][0]["attachments"][0]["base64Data"],
            "Zm9v"
        );
        assert_eq!(
            rows.iter().find(|r| r["id"] == "layout").unwrap()["title"],
            layout["title"]
        );
        Some(())
    });
    let mut newer = imported.clone();
    newer["title"] = json!("Updated import");
    newer["updatedAt"] = json!(1200);
    std::fs::write(
        &json_file,
        serde_json::to_vec(&json!([imported, newer])).unwrap(),
    )
    .unwrap();
    choose(&mut ui);
    await_window(&mut ui, |_| {
        let rows = store.read().ok()?;
        assert_eq!(rows.len(), exported.len() + 1);
        rows.iter()
            .any(|r| r["title"] == "Updated import")
            .then_some(())
    });
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn scoped_history_tracks_real_terminals_same_hosts_and_split_members() {
    use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
    use netcatty_transport::LocalPtyConfig;
    let dir = tempfile::tempdir().unwrap();
    SettingsRuntime::open_in_dir(dir.path().into())
        .unwrap()
        .update_local_ui::<Value>("netcatty_ai_active_session_map_v1", |map| {
            *map = json!({"terminal:term-a2": "held-elsewhere"})
        })
        .unwrap();
    let (app, shell, mut ui) = super::ui_test_support::window(dir.path());
    let store = ChatSessionStore::new(dir.path().to_owned());
    for (name, kind, target, hosts, time) in [
        ("exact-a", "terminal", "term-a", vec!["shared"], 100),
        ("exact-b", "terminal", "term-b", vec!["shared"], 120),
        ("historical", "terminal", "retired", vec!["shared"], 300),
        ("held-elsewhere", "terminal", "former-target", vec!["shared"], 250),
        ("unrelated", "terminal", "absent", vec!["other"], 500),
        ("member-a2", "terminal", "term-a2", vec!["other"], 400),
        ("unbound", "terminal", "retired", vec![], 600),
        ("old-workspace", "workspace", "absent", vec![], 700),
    ] {
        store.save(json!({"id":name,"agentId":"catty","title":name,
            "scope":{"type":kind,"targetId":target,"hostIds":hosts},"updatedAt":time,
            "messages":[{"id":format!("{name}-msg"),"role":"user","timestamp":time,"content":name}]}),None).unwrap();
    }
    let local = || {
        TerminalLaunchSpec::Local(LocalPtyConfig {
            program: Some("/bin/cat".into()),
            ..Default::default()
        })
    };
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            for (tab, id) in [("a", "term-a"), ("b", "term-b")] {
                s.tabs.push(WorkTabItem {
                    id: tab.into(),
                    title: tab.into(),
                    kind: WorkTabKind::Local,
                    distro: None,
                    host_id: Some("shared".into()),
                    address: None,
                    status: SessionStatus::Connected,
                });
                s.workspace_controller.open_workspace_session(
                    tab,
                    id,
                    id,
                    "local",
                    local(),
                    None,
                    TerminalConfig::default(),
                    cx,
                );
            }
        })
    });
    let open = |ui: &mut VisualTestContext, tab: &str| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.set_active_tab_id(tab.to_owned());
                s.side_panel_state.open_tool(SidePanelTool::AiCatty);
                cx.notify();
            });
            w.render_frame(cx);
        });
        let already = ui.update(|_, cx| shell.read(cx).side_panel_state.ai.history_drawer_open);
        if !already {
            super::ui_test_support::click(ui, "ai-header-history");
        }
    };
    let select = |ui: &mut VisualTestContext, row: &'static str, expected: &str| {
        super::ui_test_support::click(ui, row);
        ui.update(|window, cx| {
            let state = shell.read(cx).side_panel_state.ai.clone();
            assert_eq!(
                visible_chat_messages(window.window_handle().window_id(), &state, cx).0,
                vec![expected.to_owned()]
            );
        });
    };
    let draft=|u:&mut VisualTestContext|u.update(|window,cx|{
        let state=&shell.read(cx).side_panel_state.ai;
        UiInputRegistry::value(window.window_handle().window_id(), &composer_input_key(state,&state.terminal_scope),cx)
    });
    let type_draft=|u:&mut VisualTestContext,text:&str|u.update(|w,cx|{
        let state=shell.read(cx).side_panel_state.ai.clone();
        UiInputRegistry::focus(&composer_input_key(&state,&state.terminal_scope),w,cx);
        w.input(text,cx);w.render_frame(cx);
    });
    open(&mut ui, "b");
    select(&mut ui, "ai-history-row-0", "exact-b");
    type_draft(&mut ui, "B 的独立草稿");
    open(&mut ui, "a");
    // exact-b is in use in B; the two different-host records and workspaces do not belong here.
    assert!(ui.debug_bounds("ai-history-row-2").is_some());
    assert!(ui.debug_bounds("ai-history-row-3").is_none());
    select(&mut ui, "ai-history-row-0", "exact-a");
    assert_eq!(draft(&mut ui), "", "B's draft appeared in terminal A");
    type_draft(&mut ui,"Terminal 草稿");
    open(&mut ui, "a");
    select(&mut ui, "ai-history-row-1", "historical");
    assert_eq!(draft(&mut ui), "", "another chat inherited the terminal draft");
    type_draft(&mut ui, "历史草稿");
    ui.update(|w,cx|{
        let state=shell.read(cx).side_panel_state.ai.clone();
        crate::chrome::side_panel::ai_chat::attach_terminal_selection(w.window_handle().window_id(), &state,"Terminal selection",cx);
        w.render_frame(cx);
    });
    open(&mut ui, "a");
    select(&mut ui, "ai-history-row-0", "exact-a");
    assert_eq!(draft(&mut ui), "Terminal 草稿");
    assert!(ui.debug_bounds("ai-remove-file-0").is_none());
    open(&mut ui, "b");
    select(&mut ui, "ai-history-row-0", "exact-b");
    assert_eq!(draft(&mut ui), "B 的独立草稿");
    assert!(ui.debug_bounds("ai-remove-file-0").is_none(), "A's selection appeared in B");
    open(&mut ui, "a");
    select(&mut ui, "ai-history-row-1", "historical");
    assert_eq!(draft(&mut ui), "历史草稿");
    assert!(ui.debug_bounds("ai-remove-file-0").is_some(), "A's selection was lost");
    let attachment=dir.path().join("pending attachment.txt");
    std::fs::write(&attachment,"Attached only to the terminal draft.").unwrap();
    super::ui_test_support::click(&mut ui,"ai-attach");
    super::ui_test_support::click(&mut ui,"sp-ai-att-files");
    assert!(app.did_prompt_for_paths());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.workspace_controller
                .split_focused_pane(
                    "a",
                    "term-a2",
                    "split",
                    "local",
                    local(),
                    netcatty_terminal::SplitDirection::Horizontal,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
                .unwrap();
            cx.notify();
        })
    });
    open(&mut ui, "a");
    assert!(ui.debug_bounds("ai-history-row-4").is_some());
    assert!(ui.debug_bounds("ai-history-row-5").is_none());
    // A member's old selection also belongs to the workspace when the member's
    // own sidebar has never been mounted during this run.
    select(&mut ui, "ai-history-row-2", "held-elsewhere");
    open(&mut ui, "a");
    select(&mut ui, "ai-history-row-0", "member-a2");
    app.simulate_path_prompt_response(|_|Some(vec![attachment]));
    ui.run_until_parked();
    assert_eq!(draft(&mut ui),"","a newly split workspace must use its own draft");
    assert!(ui.debug_bounds("ai-remove-file-0").is_none(),"terminal attachment appeared in workspace");
    type_draft(&mut ui,"Workspace 草稿");
    ui.update(|w,cx|{
        shell.update(cx,|s,cx|{
            s.workspace_controller.split_focused_pane("a","term-a3","Third","local",local(),netcatty_terminal::SplitDirection::Vertical,None,TerminalConfig::default(),cx).unwrap();cx.notify();
        });
        w.render_frame(cx);
    });
    ui.update(|w,cx|{
        shell.update(cx,|s,cx|{s.workspace_controller.close_pane("a","term-a2",cx);cx.notify();});
        w.render_frame(cx);
    });
    assert_eq!(draft(&mut ui),"Workspace 草稿");
    let survivor=ui.update(|_,cx|shell.read(cx).workspace_controller.focused_session_id("a",cx).unwrap());
    let moved=store.read().unwrap().into_iter().find(|r|r["id"]=="member-a2").unwrap();
    assert_eq!(moved["scope"]["targetId"],survivor,"closing the owner of the active chat must follow the focused remaining pane");
    super::ui_test_support::click(&mut ui,"ai-attach");
    super::ui_test_support::click(&mut ui,"sp-ai-att-files");
    assert!(app.did_prompt_for_paths());
    ui.update(|w,cx|{
        shell.update(cx,|s,cx|{s.workspace_controller.close_pane("a","term-a3",cx);cx.notify();});
        w.render_frame(cx);
    });
    assert_eq!(draft(&mut ui), "", "member-a2 inherited another chat's terminal draft");
    assert!(ui.debug_bounds("ai-remove-file-0").is_none());
    let moved=store.read().unwrap().into_iter().find(|r|r["id"]=="member-a2").unwrap();
    assert_eq!(moved["scope"]["targetId"],"term-a","selected chat must follow surviving pane");
    assert_eq!(moved["scope"]["hostIds"],json!(["other"]));
    ui.update(|window, cx|{
        let state=shell.read(cx).side_panel_state.ai.clone();
        assert_eq!(visible_chat_messages(window.window_handle().window_id(), &state,cx).0,vec!["member-a2"]);
    });
    open(&mut ui, "a");
    select(&mut ui, "ai-history-row-2", "historical");
    assert_eq!(draft(&mut ui), "历史草稿");
    await_window(&mut ui, |u| u.debug_bounds("ai-remove-file-1"));
    assert!(ui.debug_bounds("ai-remove-file-0").is_some());
    let old=dir.path().join("obsolete.txt");
    std::fs::write(&old,"From a closed workspace").unwrap();
    ui.update(|w,cx|{
        shell.update(cx,|s,cx|{
            s.workspace_controller.split_focused_pane("a","term-a4","Fourth","local",local(),netcatty_terminal::SplitDirection::Horizontal,None,TerminalConfig::default(),cx).unwrap();
            cx.notify();
        }); w.render_frame(cx);
    });
    app.simulate_path_prompt_response(|_|Some(vec![old]));
    ui.run_until_parked();
    ui.update(|w,cx|w.render_frame(cx));
    assert_eq!(draft(&mut ui),"");
    assert!(ui.debug_bounds("ai-remove-file-0").is_none(),"old file chooser filled a new workspace");
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.workspace_controller.close_workspace("a", cx);
            s.workspace_controller.close_workspace("b", cx);
        })
    });
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn global_manager_filters_moves_exports_and_deletes_selected_chats() {
    use super::ui_test_support::click;
    use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
    use netcatty_transport::LocalPtyConfig;
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (send, req) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut reader = BufReader::new(s.try_clone().unwrap());
        let mut len = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line == "\r\n" {
                break;
            }
            if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                len = v.trim().parse::<usize>().unwrap();
            }
        }
        let mut bytes = vec![0; len];
        reader.read_exact(&mut bytes).unwrap();
        send.send(serde_json::from_slice::<Value>(&bytes).unwrap())
            .unwrap();
        let data = "data: {\"choices\":[{\"delta\":{\"content\":\"Title: Restored backups\"}}]}\n\ndata: [DONE]\n\n";
        write!(s,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}",data.len()).unwrap();
    });
    let mut settings = SettingsRuntime::open_in_dir(dir.path().to_owned()).unwrap();
    settings.update_settings(|s|{
        // Simulate an unavailable runtime even on systems with Codex on PATH.
        s.ai.extras.insert("externalAgents".into(), json!([{
            "id":"codex", "name":"Codex", "enabled":true, "sdkBackend":"codex",
            "command":dir.path().join("missing-codex")
        }]));
        s.ai.extras.insert("autoLlmTitle".into(), json!(false));
        s.ai.providers=vec![json!({"id":"test-manager","providerId":"openai-compatible","enabled":true,"baseUrl":url,"apiKey":"fixture-key","defaultModel":"proof","models":["proof"]})];
        s.ai.active_provider_id=Some("test-manager".into());s.ai.active_model_id=Some("proof".into());
    }).unwrap();
    let (app, shell, mut ui) = super::ui_test_support::window(dir.path());
    let store = ChatSessionStore::new(dir.path().to_owned());
    for (id, title, agent, time) in [
        ("saved", "Backup audit", "catty", 30),
        ("second", "Remote archive", "codex", 20),
        ("third", "Other work", "catty", 10),
    ] {
        store.save(json!({"id":id,"title":title,"agentId":agent,"updatedAt":time,"scope":{"type":"terminal","targetId":"old"},"scopeDangling":true,
            "messages":[{"id":format!("{id}-u"),"role":"user","timestamp":time,"content":"Restore yesterday's backup. password=secret-value\n```netcatty-file\nprivate-body\n```","attachments":[{"filename":"hidden.bin","base64Data":"c2VjcmV0"}]},
            {"id":format!("{id}-t"),"role":"tool","timestamp":time,"content":"tool-only-private"}]}),None).unwrap();
    }
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            for (tab, id) in [("manager-a", "manager-ta"), ("manager-b", "manager-tb")] {
                s.tabs.push(WorkTabItem {
                    id: tab.into(),
                    title: tab.into(),
                    kind: WorkTabKind::Local,
                    distro: None,
                    host_id: None,
                    address: None,
                    status: SessionStatus::Connected,
                });
                s.workspace_controller.open_workspace_session(
                    tab,
                    id,
                    id,
                    "local",
                    TerminalLaunchSpec::Local(LocalPtyConfig {
                        program: Some("/bin/cat".into()),
                        ..Default::default()
                    }),
                    None,
                    TerminalConfig::default(),
                    cx,
                );
            }
            s.select_tab("manager-a".into(), w, cx);
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        })
    });
    await_window(&mut ui, |ui| ui.debug_bounds("ai-header-history"));
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-global");
    await_window(&mut ui, |ui| ui.debug_bounds("ai-manager-row-2"));
    for width in [280., 420., 600.] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.side_panel_state.panel_width = width;
                cx.notify();
            });
            w.render_frame(cx);
        });
        let row = ui.debug_bounds("ai-manager-row-0").unwrap();
        let time = ui.debug_bounds("ai-manager-time-0").unwrap();
        let menu = ui.debug_bounds("ai-manager-menu-0").unwrap();
        assert!(
            (time.right() + px(8.) - menu.left()).abs() < px(1.),
            "time/menu spacing {width}: {time:?} {menu:?}"
        );
        assert!(menu.right() <= row.right() + px(1.) && time.left() > row.left());
    }
    click(&mut ui, "ai-manager-agents");
    ui.run_until_parked();
    ui.simulate_keystrokes("end enter");
    await_window(&mut ui, |u| {
        (u.debug_bounds("ai-manager-row-1").is_none()
            && u.debug_bounds("ai-manager-agents").is_some())
        .then_some(())
    });
    click(&mut ui, "ai-manager-agents");
    click(&mut ui, "ai-manager-agent-0");
    let search = |ui: &mut VisualTestContext, query: &str| {
        ui.update(|w, cx| {
            let s = &shell.read(cx).side_panel_state.ai;
            let search_key = format!(
                "{}.manager-search",
                composer_input_key(s, &s.terminal_scope)
            );
            UiInputRegistry::set_value(&search_key, query, w, cx);
            w.render_frame(cx);
        })
    };
    search(&mut ui, "tool-only-private");
    await_window(&mut ui, |ui| ui.debug_bounds("ai-manager-empty"));
    click(&mut ui, "ai-manager-clear");
    click(&mut ui, "ai-manager-menu-0");
    assert!(ui.debug_bounds("ai-manager-export").is_some());
    click(&mut ui, "ai-manager-menu-0");
    assert!(ui.debug_bounds("ai-manager-export").is_none());
    click(&mut ui, "ai-manager-menu-0");
    ui.simulate_keystrokes("escape");
    await_window(&mut ui, |u| {
        u.debug_bounds("ai-manager-export").is_none().then_some(())
    });
    click(&mut ui, "ai-manager-menu-0");
    click(&mut ui, "ai-manager-export");
    assert!(app.did_prompt_for_new_path());
    let path = dir.path().join("one.json");
    app.simulate_new_path_selection(|_| Some(path.clone()));
    let exported: Vec<Value> = await_window(&mut ui, |_| {
        serde_json::from_slice(&std::fs::read(&path).ok()?).ok()
    });
    assert_eq!(exported.len(), 1);
    assert_eq!(exported[0]["id"], "saved");
    assert_eq!(
        exported[0]["messages"][0]["attachments"][0]["base64Data"],
        "c2VjcmV0"
    );
    click(&mut ui, "ai-manager-menu-0");
    click(&mut ui, "ai-manager-title");
    let request = await_window(&mut ui, |_| req.try_recv().ok());
    assert_eq!(request["model"], "proof");
    assert!(
        request
            .get("tools")
            .is_none_or(|v| v.as_array().is_some_and(Vec::is_empty))
    );
    let body = request["messages"].to_string();
    assert!(body.contains("Restore yesterday"));
    for hidden in [
        "secret-value",
        "private-body",
        "tool-only-private",
        "hidden.bin",
        "c2VjcmV0",
    ] {
        assert!(!body.contains(hidden), "{hidden}");
    }
    await_window(&mut ui, |_| {
        store
            .read()
            .unwrap()
            .into_iter()
            .find(|r| r["title"] == "Restored backups")
    });
    server.join().unwrap();
    click(&mut ui, "ai-manager-menu-0");
    click(&mut ui, "ai-manager-move");
    click(&mut ui, "ai-manager-move-target");
    click(&mut ui, "ai-manager-target-2");
    let moved = store
        .read()
        .unwrap()
        .into_iter()
        .find(|r| r["id"] == "saved")
        .unwrap();
    assert_eq!(moved["scope"]["targetId"], "manager-tb");
    assert!(moved.get("scopeDangling").is_none());
    ui.update(|_, cx| shell.update(cx, |s, _| {
        let panel = &mut s.side_panel_state;
        panel.switch_active_tab("manager-b");
        panel.open_tool(SidePanelTool::AiCatty);
        panel.apply(SidePanelAction::SplitPaneWithTool {
            direction: crate::chrome::side_panel::SplitDirection::Horizontal,
            tool: SidePanelTool::Notes,
        });
        let notes = panel.panes.iter().find(|p| p.tool == SidePanelTool::Notes).unwrap();
        panel.apply(SidePanelAction::MagnifyPane(notes.id.clone()));
        panel.switch_active_tab("manager-a");
    }));
    click(&mut ui, "ai-manager-row-0");
    ui.read(|cx| {
        let panel = &shell.read(cx).side_panel_state;
        assert!(panel.magnified_pane_for_active_tab().is_none());
        assert_eq!(panel.focused_tool(), Some(SidePanelTool::AiCatty));
        assert_eq!(panel.panes.len(), 2);
    });
    assert_eq!(
        ui.update(|_, cx| shell.read(cx).active_tab_id.clone()),
        "manager-b"
    );
    // New terminal windows start in draft even with a saved destination pointer.
    // The moved chat remains available from the terminal history.
    let (_, reopened, mut other) = super::ui_test_support::window(dir.path());
    other.update(|_, cx| {
        reopened.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "manager-b".into(),
                title: "manager-b".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Connected,
            });
            s.workspace_controller.open_workspace_session(
                "manager-b",
                "manager-tb",
                "manager-tb",
                "local",
                TerminalLaunchSpec::Local(LocalPtyConfig {
                    program: Some("/bin/cat".into()),
                    ..Default::default()
                }),
                None,
                TerminalConfig::default(),
                cx,
            );
            s.set_active_tab_id("manager-b".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        })
    });
    await_window(&mut other, |ui| ui.debug_bounds("ai-composer-shell"));
    assert!(other.debug_bounds("ai-message-row-0").is_none());
    click(&mut other, "ai-header-history");
    click(&mut other, "ai-history-row-0");
    await_window(&mut other, |ui| ui.debug_bounds("ai-message-row-0"));
    other.update(|_, cx| {
        reopened.update(cx, |s, cx| {
            s.workspace_controller.close_workspace("manager-b", cx);
        })
    });
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-global");
    search(&mut ui, "archive");
    click(&mut ui, "ai-manager-row-0");
    let composer = ui.update(|_, cx| {
        let state = &shell.read(cx).side_panel_state.ai;
        composer_input_key(state, &state.terminal_scope)
    });
    let before = store
        .read()
        .unwrap()
        .into_iter()
        .find(|r| r["id"] == "second")
        .unwrap();
    ui.update(|w, cx| {
        UiInputRegistry::focus(&composer, w, cx);
        w.input("Only send to Codex", cx);
        w.press("enter", cx);
    });
    ui.update(|w, cx| {
        assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), &composer, cx), "Only send to Codex");
        shell.update(cx, |s, cx| {
            s.handle_side_panel_action(
                SidePanelAction::AiSendPromptChip("Another Codex-only prompt".into()),
                w,
                cx,
            )
        });
    });
    let after = store
        .read()
        .unwrap()
        .into_iter()
        .find(|r| r["id"] == "second")
        .unwrap();
    assert_eq!(after["messages"], before["messages"]);
    assert_eq!(after["agentId"], "codex");
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-global");
    search(&mut ui, "archive");
    click(&mut ui, "ai-history-files");
    ui.simulate_keystrokes("home enter");
    click(&mut ui, "ai-manager-all");
    let before_delete = store.read().unwrap();
    for width in [800., 600.] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.side_panel_state.panel_width = width;
                cx.notify();
            });
            w.render_frame(cx);
        });
        click(&mut ui, "ai-manager-bulk-delete");
        click(&mut ui, "ai-manager-delete-dialog-cancel");
        assert!(ui.debug_bounds("ai-manager-delete-dialog-confirm").is_none());
        assert_eq!(store.read().unwrap(), before_delete);
    }
    click(&mut ui, "ai-manager-bulk-delete");
    click(&mut ui, "ai-manager-delete-dialog-confirm");
    let rows = ChatSessionStore::new(dir.path().to_owned()).read().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(!rows.iter().any(|r| r["id"] == "second"));
    search(&mut ui, "Other work");
    click(&mut ui, "ai-manager-menu-0");
    click(&mut ui, "ai-manager-rename");
    let edit = ui.debug_bounds("ai-history-edit").unwrap();
    let time = ui.debug_bounds("ai-manager-time-0").unwrap();
    assert!((time.left() - edit.right() - px(12.)).abs() < px(1.), "{edit:?} {time:?}");
    ui.update(|w, cx| {
        let state = &shell.read(cx).side_panel_state.ai;
        let key = format!(
            "{}.rename",
            composer_input_key(state, &state.terminal_scope)
        );
        UiInputRegistry::set_value(&key, "", w, cx);
        w.input("Renamed group", cx);
        w.press("enter", cx);
    });
    await_window(&mut ui, |_| {
        store
            .read()
            .unwrap()
            .into_iter()
            .find(|r| r["id"] == "third" && r["title"] == "Renamed group")
    });
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.workspace_controller
                .split_focused_pane(
                    "manager-a",
                    "manager-ta2",
                    "member two",
                    "local",
                    TerminalLaunchSpec::Local(LocalPtyConfig {
                        program: Some("/bin/cat".into()),
                        ..Default::default()
                    }),
                    netcatty_terminal::SplitDirection::Horizontal,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
                .unwrap();
            cx.notify();
        });
        w.render_frame(cx);
    });
    search(&mut ui, "Restored");
    let move_chat = |ui: &mut VisualTestContext, target: &'static str| {
        click(ui, "ai-manager-menu-0");
        click(ui, "ai-manager-move");
        click(ui, "ai-manager-move-target");
        click(ui, target);
    };
    let saved = || {
        store
            .read()
            .unwrap()
            .into_iter()
            .find(|r| r["id"] == "saved")
            .unwrap()
    };
    move_chat(&mut ui, "ai-manager-target-0");
    assert_eq!(saved()["scope"]["type"], "workspace");
    assert_eq!(saved()["scope"]["targetId"], "manager-a");
    assert_eq!(saved()["workspaceNameSnapshot"], "manager-a");
    click(&mut ui, "ai-manager-row-0");
    assert_eq!(
        ui.update(|_, cx| shell.read(cx).active_tab_id.clone()),
        "manager-a"
    );
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-global");
    search(&mut ui, "Restored");
    move_chat(&mut ui, "ai-manager-target-1");
    assert_eq!(saved()["scope"]["targetId"], "manager-ta2");
    assert!(saved().get("workspaceNameSnapshot").is_none());
    click(&mut ui, "ai-manager-row-0");
    assert_eq!(saved()["scope"]["type"], "workspace");
    assert_eq!(saved()["scope"]["targetId"], "manager-a");
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-global");
    search(&mut ui, "Renamed group");
    let before_single = store.read().unwrap();
    click(&mut ui, "ai-manager-menu-0");
    click(&mut ui, "ai-manager-delete");
    click(&mut ui, "ai-manager-delete-dialog-cancel");
    assert!(ui.debug_bounds("ai-manager-delete-dialog-confirm").is_none());
    assert_eq!(store.read().unwrap(), before_single);
    click(&mut ui, "ai-manager-menu-0");
    click(&mut ui, "ai-manager-delete");
    click(&mut ui, "ai-manager-delete-dialog-confirm");
    let remaining = ChatSessionStore::new(dir.path().to_owned()).read().unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0]["id"], "saved");
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.workspace_controller.close_workspace("manager-a", cx);
            s.workspace_controller.close_workspace("manager-b", cx);
        })
    });
}

#[::core::prelude::v1::test]
fn assistant_file_offer_appears_after_stream_and_only_saves_the_selected_new_file() {
    use super::ui_test_support::click;
    use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (resume, after_heading) = mpsc::channel();
    let (sent, observed) = mpsc::channel();
    let (finish, hold) = mpsc::channel();
    let body = "line of preview text\n".repeat(1800) + "Final line from the complete reply.\n";
    let file_reply = format!(
        "# Weekly\n\n## Summary\n\nHere is the report.\n\n~~~netcatty-file\n{}\n~~~\n\n| 文件 | 状态 |\n| --- | --- |\n| weekly.md | 完成 |",
        json!({"name":"weekly.md","content":body})
    );
    let reply = file_reply.clone();
    let server = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(s.try_clone().unwrap());
        let mut len = 0;
        loop {
            let mut line = String::new();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            if line == "\r\n" {
                break;
            }
            if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                len = v.trim().parse().unwrap();
            }
        }
        let mut bytes = vec![0; len];
        reader.read_exact(&mut bytes).unwrap();
        let req: Value = serde_json::from_slice(&bytes).unwrap();
        assert!(
            req["messages"][0]["content"]
                .as_str()
                .unwrap()
                .contains("netcatty-file")
        );
        write!(s,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {}\n\n",json!({"choices":[{"delta":{"content":"# Weekly"}}]})).unwrap();
        s.flush().unwrap();
        if after_heading.recv().is_err() { return; }
        writeln!(s,"data: {}\n",json!({"choices":[{"delta":{"content":reply.strip_prefix("# Weekly").unwrap()}}]})).unwrap();
        s.flush().unwrap();
        sent.send(()).unwrap();
        if hold.recv().is_ok() {
            write!(s, "data: [DONE]\n\n").unwrap();
        }
    });
    let mut settings = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    settings.update_settings(|s|{
        s.ai.extras.insert("autoLlmTitle".into(), json!(false));
        s.ai.providers=vec![json!({"id":"local-proof","providerId":"openai-compatible","enabled":true,"baseUrl":url,"apiKey":"fixture","defaultModel":"example","models":["example"]})];
        s.ai.active_provider_id=Some("local-proof".into());s.ai.active_model_id=Some("example".into());
    }).unwrap();
    let (app, shell, mut ui) = super::ui_test_support::window(dir.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "offer".into(),
                title: "Local".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Connected,
            });
            s.set_active_tab_id("offer".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
            w.refresh();
        })
    });
    await_window(&mut ui, |u| u.debug_bounds("ai-send"));
    submit_shortcut(&mut ui, &shell, "Make the weekly report");
    let first_heading=await_window(&mut ui,|u|u.debug_bounds("ai-markdown-heading-0"));
    assert!((first_heading.size.height-px(24.)).abs()<=px(1.));
    resume.send(()).unwrap();
    await_window(&mut ui, |_| observed.try_recv().ok());
    await_window(&mut ui, |u| {
        u.update(|w, cx| {
            let state = shell.read(cx).side_panel_state.ai.clone();
            let (messages, running) = visible_chat_messages(w.window_handle().window_id(), &state, cx);
            (running && messages.last() == Some(&file_reply)).then_some(())
        })
    });
    let second=await_window(&mut ui,|u|u.debug_bounds("ai-markdown-heading-10"));
    let first=ui.debug_bounds("ai-markdown-heading-0").unwrap();
    assert!((second.top()-first.bottom()-px(12.)).abs()<=px(1.));
    assert!(ui.debug_bounds("ai-delivered-file-1-0").is_none());
    let controls=await_window(&mut ui,|u|u.debug_bounds("ai-table-controls-streaming"));
    for right_inset in [11.,37.,63.] {
        let at=point(controls.right()-px(right_inset),controls.center().y);
        ui.simulate_mouse_down(at,MouseButton::Left,Default::default());
        ui.simulate_mouse_up(at,MouseButton::Left,Default::default());
        assert!(ui.debug_bounds("ai-table-format-menu").is_none());
        assert!(ui.debug_bounds("ai-table-fullscreen").is_none());
        assert!(!app.did_prompt_for_new_path());
    }
    finish.send(()).unwrap();
    server.join().unwrap();
    await_window(&mut ui, |u| u.debug_bounds("ai-delivered-file-1-0"));
    click(&mut ui, "ai-delivered-preview-1-0");
    assert!(ui.debug_bounds("ai-delivered-partial").is_some());
    assert!(
        ui.debug_bounds("ai-delivered-content-1-0")
            .unwrap()
            .size
            .height
            <= px(256.)
    );
    click(&mut ui, "ai-delivered-preview-1-0");
    assert!(ui.debug_bounds("ai-delivered-content-1-0").is_none());
    let save = |u: &mut VisualTestContext, path: Option<std::path::PathBuf>| {
        click(u, "ai-delivered-save-1-0");
        assert!(app.did_prompt_for_new_path());
        app.simulate_new_path_selection(|_| path.clone());
        u.run_until_parked();
    };
    save(&mut ui, None);
    let existing = dir.path().join("existing.md");
    std::fs::write(&existing, "keep me").unwrap();
    save(&mut ui, Some(existing.clone()));
    await_window(&mut ui, |u| {
        u.debug_bounds("ai-delivered-status-1-0-exists")
    });
    assert_eq!(std::fs::read_to_string(existing).unwrap(), "keep me");
    let invalid = dir.path().join("bad.sh");
    save(&mut ui, Some(invalid.clone()));
    await_window(&mut ui, |u| {
        u.debug_bounds("ai-delivered-status-1-0-failed")
    });
    assert!(!invalid.exists());
    let output = dir.path().join("renamed.MD");
    save(&mut ui, Some(output.clone()));
    await_window(&mut ui, |u| u.debug_bounds("ai-delivered-status-1-0-saved"));
    assert_eq!(std::fs::read_to_string(output).unwrap(), body);
    let store = ChatSessionStore::new(dir.path().into());
    assert_eq!(
        store.read().unwrap()[0]["messages"][1]["content"],
        file_reply
    );
}

#[::core::prelude::v1::test]
fn ai_composer_caps_native_paste_without_erasing_suffix_or_submitting_preedit() {
    use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
    let dir = tempfile::tempdir().unwrap();
    let (_, shell, mut ui) = super::ui_test_support::window(dir.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "typing".into(),
                title: "Typing".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Connected,
            });
            s.set_active_tab_id("typing".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
            w.refresh();
        })
    });
    let bounds = await_window(&mut ui, |u| u.debug_bounds("ai-input-body"));
    let (key, field) = ui.update(|w, cx| {
        let key = composer_input_key(&shell.read(cx).side_panel_state.ai, "typing");
        let field = UiInputRegistry::ensure_textarea(&key, "", "", w, cx);
        UiInputRegistry::focus(&key, w, cx);
        (key, field)
    });
    ui.update(|w, cx| {
        let mut ime =
            gpui_kit::test::TestInput::new(ElementInputHandler::new(bounds, field.clone()), w);
        ime.compose_text(None, "zhongwen", Some(8..8), cx);
        assert!(ime.marked_text_range(cx).is_some());
    });
    ui.simulate_keystrokes("enter");
    assert!(
        ChatSessionStore::new(dir.path().into())
            .read()
            .unwrap()
            .is_empty()
    );
    ui.update(|w, cx| {
        let mut ime =
            gpui_kit::test::TestInput::new(ElementInputHandler::new(bounds, field.clone()), w);
        ime.commit_text("中文", cx);
    });
    assert_eq!(ui.update(|window, cx| UiInputRegistry::value(window.window_handle().window_id(), &key, cx)), "中文");
    let prefix = "x".repeat(95) + "\n";
    let prefix = prefix.repeat(1041) + "xyz";
    assert_eq!(prefix.len(), 99939);
    let tail = " TAIL";
    let available = 100_000 - prefix.len() - tail.len();
    ui.update(|w, cx| {
        field.update(cx, |f, cx| {
            f.set_value(format!("{prefix}{tail}"), w, cx);
            f.set_selected_range(prefix.len()..prefix.len(), cx);
        });
        UiInputRegistry::focus(&key, w, cx);
        gpui_kit::test::TestInput::new(ElementInputHandler::new(bounds, field.clone()), w)
            .commit_text(&"中".repeat(available + 20), cx);
    });
    let expected = format!("{prefix}{}{tail}", "中".repeat(available));
    await_window(&mut ui, |u| {
        u.update(|window, cx| (UiInputRegistry::value(window.window_handle().window_id(), &key, cx) == expected).then_some(()))
    });
    assert_eq!(
        field.read_with(&ui.cx, |f, _| f.cursor()),
        prefix.len() + 3 * available
    );
    ui.update(|w, cx| {
        field.update(cx, |f, cx| {
            let end = prefix.len() + 3 * available;
            f.set_selected_range(end - 3..end, cx);
        });
        w.input("🙂", cx);
    });
    let actual = ui.update(|window, cx| UiInputRegistry::value(window.window_handle().window_id(), &key, cx));
    assert_eq!(
        actual,
        format!("{prefix}{}{tail}", "中".repeat(available - 1))
    );
}

#[::core::prelude::v1::test]
fn thinking_follows_the_stream_and_preserves_manual_expansion_after_the_answer() {
    use super::ui_test_support::click;
    use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (advance, wait) = mpsc::channel::<()>();
    let (stage, observed) = mpsc::channel::<usize>();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(socket.try_clone().unwrap());
        let mut length = 0;
        loop {
            let mut line = String::new();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            if line == "\r\n" {
                break;
            }
            if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        for (n, delta) in [
            json!({"reasoning_content":"first line\n".repeat(24)}),
            json!({"reasoning_content":"last thought\n".repeat(48)}),
            json!({"content":"The answer."}),
        ]
        .into_iter()
        .enumerate()
        {
            write!(socket, "data: {}\n\n", json!({"choices":[{"delta":delta}]})).unwrap();
            socket.flush().unwrap();
            stage.send(n).unwrap();
            if wait.recv().is_err() {
                return;
            }
        }
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap()["stream_options"]["include_usage"],
            true
        );
        write!(socket, "data: {}\n\ndata: [DONE]\n\n",json!({"choices":[],"usage":{"prompt_tokens":100,"completion_tokens":50,"prompt_tokens_details":{"cached_tokens":10},"completion_tokens_details":{"reasoning_tokens":25}}})).unwrap();
    });
    let mut settings = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    settings.update_settings(|s|{
        s.ai.extras.insert("autoLlmTitle".into(), json!(false));
        s.ai.providers=vec![json!({"id":"local-proof","providerId":"openai-compatible","enabled":true,"baseUrl":url,"apiKey":"fixture","defaultModel":"example","models":["example"]})];
        s.ai.active_provider_id=Some("local-proof".into());s.ai.active_model_id=Some("example".into());
    }).unwrap();
    let seed_messages = ["First", "One", "Second", "Two"].into_iter().enumerate().map(|(i,text)|json!({
        "id":format!("earlier-{i}"), "role":if i % 2 == 0 {"user"} else {"assistant"},
        "timestamp":1_700_000_000_000_i64+i as i64, "content":text
    })).collect::<Vec<_>>();
    ChatSessionStore::new(dir.path().into()).save(json!({
        "id":"thought-chat", "agentId":"catty", "title":"Prior discussion",
        "updatedAt":1_700_000_000_010_i64, "scope":{"type":"terminal","targetId":"thought"}, "messages":seed_messages
    }), None).unwrap();
    let (_, shell, mut ui) = super::ui_test_support::window(dir.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "thought".into(),
                title: "Local".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Connected,
            });
            s.set_active_tab_id("thought".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
            w.refresh();
        })
    });
    await_window(&mut ui, |u| u.debug_bounds("ai-send"));
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-row-0");
    submit_shortcut(&mut ui, &shell, "Think about a sample");

    let toggle = "sp-ai-think-5-toggle";
    let body = "sp-ai-think-5-body";
    let stage_is = |u: &mut VisualTestContext, index: usize| {
        assert_eq!(await_window(u, |_| observed.try_recv().ok()), index)
    };
    stage_is(&mut ui, 0);
    let pin = |ui: &mut VisualTestContext| ui.update(|window, cx| {
        let state = shell.read(cx).side_panel_state.ai.clone();
        crate::chrome::side_panel::ai_chat::transcript_position(window.window_handle().window_id(), &state, cx).1
    });
    click(&mut ui,"ai-jump-toggle");
    click(&mut ui,"ai-jump-option-1");
    ui.cx.background_executor.advance_clock(Duration::from_millis(500));
    ui.update(|w,cx|w.render_frame(cx));
    assert_eq!(pin(&mut ui).as_deref(), Some("earlier-2"));
    let assert_at_bottom = |u: &mut VisualTestContext| {
        let bounds = await_window(u, |u| {
            let content = u.debug_bounds("ai-thinking-text")?;
            let viewport = u.debug_bounds(body)?;
            (content.size.height > viewport.size.height
                && (content.bottom() - viewport.bottom()).abs() < px(2.))
            .then_some(viewport)
        });
        assert_eq!(bounds.size.height, px(144.));
    };
    assert_at_bottom(&mut ui);
    // Leave the provider idle. The elapsed label must appear without another token.
    await_window(&mut ui, |u| u.debug_bounds("ai-thinking-elapsed"));
    click(&mut ui, toggle);
    assert!(ui.debug_bounds(body).is_none());
    advance.send(()).unwrap();
    stage_is(&mut ui, 1);
    assert_eq!(pin(&mut ui).as_deref(), Some("earlier-2"));
    assert!(ui.debug_bounds(body).is_none());
    click(&mut ui, toggle);
    assert_at_bottom(&mut ui);
    advance.send(()).unwrap();
    stage_is(&mut ui, 2);
    assert_eq!(pin(&mut ui).as_deref(), Some("earlier-2"));
    await_window(&mut ui, |u| u.debug_bounds("ai-thinking-preview"));
    assert!(ui.debug_bounds(body).is_none());
    click(&mut ui, toggle);
    assert!(ui.debug_bounds(body).is_some());
    advance.send(()).unwrap();
    server.join().unwrap();
    let store = ChatSessionStore::new(dir.path().into());
    let row = await_window(&mut ui, |_| {
        store
            .read()
            .ok()?
            .first()?
            .get("messages")?
            .get(5)
            .filter(|r| r["content"] == "The answer.")
            .cloned()
    });
    await_window(&mut ui, |u| u.debug_bounds("ai-usage-reasoning"));
    let usage = store.read().unwrap()[0]["messages"][5]["usage"].clone();
    assert_eq!(
        usage,
        json!({"totalTokens":150,"inputTokens":100,"outputTokens":50,"cachedInputTokens":10,"reasoningTokens":25,"estimated":false})
    );
    assert!(row["thinkingDurationMs"].as_u64().unwrap() >= 1000);
    assert!(row["thinking"].as_str().unwrap().contains("last thought"));
    assert!(ui.debug_bounds(body).is_some());
    click(&mut ui, toggle);
    assert!(ui.debug_bounds("ai-thinking-preview").is_some());
    if ui.debug_bounds("ai-scroll-bottom").is_some() {
        click(&mut ui,"ai-scroll-bottom");
    }
    await_window(&mut ui, |ui| {
        ui.cx.background_executor.advance_clock(Duration::from_millis(100));
        pin(ui).is_none().then_some(())
    });
}

#[::core::prelude::v1::test]
fn archived_activity_opens_with_original_plan_files_search_warning_and_usage() {
    use super::ui_test_support::click;
    use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
    let dir = tempfile::tempdir().unwrap();
    let _seed = VaultRuntime::open_in_dir(dir.path().to_owned(), true).unwrap();
    let activities = json!([
        {"type":"plan_update","id":"plan","status":"completed","items":[{"text":"first","completed":true},{"text":"second","completed":false}]},
        {"type":"file_change","id":"files","status":"failed","changes":[{"path":"report/summary.md","kind":"add"},{"path":"report/old.txt","kind":"delete"},{"path":"report/todo.txt","kind":"update"}]},
        {"type":"web_search","id":"ignored","status":"running","query":""},
        {"type":"web_search","id":"search","status":"completed","query":"widgets"},
        {"type":"warning","id":"warning","status":"completed","message":"History from another provider"}
    ]);
    let usage = json!({"totalTokens":1500011,"estimated":true,"inputTokens":12000,"outputTokens":360,"cachedInputTokens":800,"reasoningTokens":42});
    let store = ChatSessionStore::new(dir.path().to_owned());
    store.save(json!({"id":"timeline","agentId":"catty","title":"Activity","createdAt":1700000000000i64,"updatedAt":1700000000000i64,"scope":{"type":"terminal","targetId":"a"},
        "messages":[{"id":"user","role":"user","content":"Hello","timestamp":1},{"id":"assistant","role":"assistant","content":"Finished.","agentActivities":activities,"usage":usage,"timestamp":2}]}),None).unwrap();
    let (_, shell, mut ui) = super::ui_test_support::window(dir.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "a".into(),
                title: "A".into(),
                kind: WorkTabKind::Ssh,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Connected,
            });
            s.set_active_tab_id("a".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });
    super::ui_test_support::click(&mut ui, "ai-header-history");
    super::ui_test_support::click(&mut ui, "ai-history-row-0");

    await_window(&mut ui, |u| u.debug_bounds("ai-activity-count-4"));
    assert!(ui.debug_bounds("ai-activity-warning").is_none());
    for field in [
        "ai-usage-usage",
        "ai-usage-input",
        "ai-usage-output",
        "ai-usage-cached",
        "ai-usage-reasoning",
    ] {
        assert!(ui.debug_bounds(field).is_some(), "{field}");
    }
    click(&mut ui, "ai-activity-toggle");
    for item in [
        "ai-activity-plan",
        "ai-activity-step-0",
        "ai-activity-step-1",
        "ai-activity-files",
        "ai-activity-file-0",
        "ai-activity-file-1",
        "ai-activity-file-2",
        "ai-activity-search",
        "ai-activity-warning",
    ] {
        await_window(&mut ui, |u| u.debug_bounds(item));
    }
    click(&mut ui, "ai-activity-toggle");
    await_window(&mut ui, |u| {
        u.debug_bounds("ai-activity-warning")
            .is_none()
            .then_some(())
    });
    assert!(ui.debug_bounds("ai-activity-usage").is_some());
    let record = store.read().unwrap().pop().unwrap();
    assert_eq!(record["messages"][1]["agentActivities"], activities);
    assert_eq!(record["messages"][1]["usage"], usage);
}

#[::core::prelude::v1::test]
fn compact_preserves_transcript_handles_cancel_and_reuses_saved_summary() {
    use super::ui_test_support::click;
    use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
    let dir = tempfile::tempdir().unwrap();
    let _seed = VaultRuntime::open_in_dir(dir.path().to_owned(), true).unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (seen, observed) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let mut first_request = None;
        // generateText retries a transient gateway failure twice before the
        // manual compaction ends. Its subsequent turns are independent.
        for request_no in 0_usize..6 {
            let step = request_no.saturating_sub(2);
            let (mut socket, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(socket.try_clone().unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let request = serde_json::from_slice::<Value>(&body).unwrap();
            if request_no == 0 {
                first_request = Some(request.clone());
            }
            if request_no == 1 || request_no == 2 {
                assert_eq!(Some(&request), first_request.as_ref());
            } else {
                seen.send(request).unwrap();
                if wait.recv().is_err() {
                    return;
                }
            }
            if step == 0 {
                let _ = write!(
                    socket,
                    "HTTP/1.1 503 Unavailable\r\nRetry-After-Ms: 1\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
                );
                continue;
            }
            let delta = if step < 3 {
                "Summary contains original history"
            } else {
                "Final answer"
            };
            let data = format!(
                "data: {}\n\ndata: [DONE]\n\n",
                json!({"choices":[{"delta":{"content":delta}}]})
            );
            let _ = write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{data}",
                data.len()
            );
        }
    });
    let mut settings = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    settings.update_settings(|s|{
        s.ai.extras.insert("autoLlmTitle".into(), json!(false));
        s.ai.providers=vec![json!({"id":"local-proof","providerId":"openai-compatible","enabled":true,"baseUrl":url,"apiKey":"fixture","defaultModel":"example","models":["example"]})];
        s.ai.active_provider_id=Some("local-proof".into());s.ai.active_model_id=Some("example".into());
    }).unwrap();

    let mut messages=(0..16).map(|n|json!({"id":format!("m{n}"),"role":if n%2==0{"user"}else{"assistant"},"content":format!("Transcript message #{n}."),"timestamp":1000+n})).collect::<Vec<_>>();
    messages[1]["content"] = json!("Transcript message #1. password=local-proof-only");
    messages[0]["attachments"] =
        json!([{"filename":"sample.png","mediaType":"image/png","base64Data":"c2Vuc2l0aXZl"}]);
    messages[5]["toolCalls"] = json!([{"id":"call","name":"get_environment","arguments":{}}]);
    messages[6]["role"] = json!("tool");
    messages[6]["toolCallId"] = json!("call");
    let store = ChatSessionStore::new(dir.path().to_owned());
    store.save(json!({"id":"manual","agentId":"catty","title":"Before","createdAt":1700000000000i64,"updatedAt":1700000000000i64,"scope":{"type":"terminal","targetId":"a"},"messages":messages}),None).unwrap();
    let (_, shell, mut ui) = super::ui_test_support::window(dir.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "a".into(),
                title: "A".into(),
                kind: WorkTabKind::Ssh,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Connected,
            });
            s.set_active_tab_id("a".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });
    super::ui_test_support::click(&mut ui, "ai-header-history");
    super::ui_test_support::click(&mut ui, "ai-history-row-0");

    let send = |u: &mut VisualTestContext, text: &str| {
        u.update(|w, cx| {
            let composer = composer_input_key(&shell.read(cx).side_panel_state.ai, "a");
            UiInputRegistry::focus(&composer, w, cx);
            w.input(text, cx);
            w.press("enter", cx);
        })
    };
    let chat = || store.read().unwrap().pop().unwrap();
    for step in 0..3 {
        send(&mut ui, "/compact");
        let request = await_window(&mut ui, |_| observed.try_recv().ok());
        assert_eq!(request["model"], "example");
        assert!(request.get("tools").is_none());
        let head = request["messages"][1]["content"].as_str().unwrap();
        await_window(&mut ui, |u| u.debug_bounds("ai-compaction-status"));
        assert!(head.contains("Transcript message #4."));
        assert!(!head.contains("Transcript message #5."));
        assert!(!head.contains("local-proof-only"));
        assert!(!head.contains("c2Vuc2l0aXZl"));
        assert_eq!(chat()["messages"], json!(messages));
        if step == 1 {
            click(&mut ui, "ai-stop");
        }
        if step == 2 {
            store.rename("manual", "Other window").unwrap();
        }
        release.send(()).unwrap();
        await_window(&mut ui, |u| u.debug_bounds("ai-send"));
        assert!(ui.debug_bounds("ai-compaction-status").is_none());
        if step < 2 {
            assert!(chat().get("contextCompaction").is_none());
        }
    }
    let estimate = ui.update(|w, cx| {
        let state = shell.read(cx).side_panel_state.ai.clone();
        crate::chrome::side_panel::ai_chat::visible_input_estimate(w.window_handle().window_id(), &state, cx)
    });
    assert!(estimate.is_some_and(|(used, capacity)| used > 0 && used < capacity));
    let persisted = chat();
    assert_eq!(persisted["messages"], json!(messages));
    assert_eq!(persisted["title"], "Other window");
    assert_eq!(
        persisted["contextCompaction"],
        json!({"summary":"Summary contains original history","compactedMessageCount":5})
    );
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-row-0");
    send(&mut ui, "Continue");
    let followup = await_window(&mut ui, |_| observed.try_recv().ok());
    let sent = followup["messages"].as_array().unwrap();
    assert!(
        sent[1]["content"]
            .as_str()
            .unwrap()
            .contains("[Previous conversation summary]")
    );
    assert_eq!(sent[3]["content"], "Transcript message #5.");
    assert!(!sent.iter().any(|m| {
        m["content"]
            .as_str()
            .is_some_and(|s| s.contains("Transcript message #4."))
    }));
    assert_eq!(sent.last().unwrap()["content"], "Continue");
    release.send(()).unwrap();
    server.join().unwrap();
    await_window(&mut ui, |u| u.debug_bounds("ai-send"));
    let updated = chat();
    assert_eq!(updated["messages"].as_array().unwrap().len(), 18);
    assert_eq!(updated["messages"][0], messages[0]);
    assert_eq!(updated["title"], "Other window");
}

#[::core::prelude::v1::test]
fn slash_picker_uses_the_caret_keyboard_and_saved_quick_message_catalog() {
    use super::ui_test_support::click;
    let dir = tempfile::tempdir().unwrap();
    let mut settings = SettingsRuntime::open_in_dir(dir.path().to_owned()).unwrap();
    settings.update_local_ui::<Value>("netcatty_ai_quick_messages_v1",|v|*v=json!([
        {"id":"custom","slug":"deploy-info","name":"Deployment status","description":"Incident notes","content":"Please summarize current deployment."},
        {"id":"collision","slug":"stop","name":"Duplicate command","content":"should never be sent"}
    ])).unwrap();
    let (_, shell, mut ui) = super::ui_test_support::window(dir.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "typing".into(),
                title: "Typing".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Connected,
            });
            s.set_active_tab_id("typing".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
            w.refresh();
        })
    });

    let (key, field) = ui.update(|w, cx| {
        let key = composer_input_key(&shell.read(cx).side_panel_state.ai, "typing");
        let field = UiInputRegistry::ensure_textarea(&key, "", "", w, cx);
        UiInputRegistry::focus(&key, w, cx);
        (key, field)
    });
    let fill = |u: &mut VisualTestContext, text: &str| {
        u.update(|w, cx| {
            UiInputRegistry::set_value(&key, "", w, cx);
            UiInputRegistry::focus(&key, w, cx);
            w.input(text, cx);
        });
    };
    let text = |u: &mut VisualTestContext| u.update(|window, cx| UiInputRegistry::value(window.window_handle().window_id(), &key, cx));
    fill(&mut ui, "Draft");
    click(&mut ui, "ai-attach");
    click(&mut ui, "sp-ai-att-slash");
    let toolbar_list = await_window(&mut ui, |u| u.debug_bounds("ai-slash-list"));
    let input = ui.debug_bounds("ai-input-shell-bounds").unwrap();
    assert!((toolbar_list.bottom()-input.top()+px(8.)).abs() <= px(2.));
    click(&mut ui, "ai-slash-deploy-info");
    assert_eq!(text(&mut ui), "Draft Please summarize current deployment.");
    fill(&mut ui, "Before /ren after");
    ui.update(|_, cx| field.update(cx, |f, cx| f.set_selected_range(11..11,cx)));
    click(&mut ui,"ai-attach");
    click(&mut ui,"sp-ai-att-slash");
    await_window(&mut ui, |u| u.debug_bounds("ai-slash-rename"));
    assert!(ui.debug_bounds("ai-slash-stop").is_none());
    ui.simulate_keystrokes("enter");
    assert_eq!(text(&mut ui), "Before /rename  after");
    fill(&mut ui, "a/path");
    assert!(ui.debug_bounds("ai-slash-list").is_none());
    fill(&mut ui, "/");
    let list = await_window(&mut ui, |u| u.debug_bounds("ai-slash-list"));
    let composer = ui.debug_bounds("ai-composer-shell").unwrap();
    assert!(list.bottom() <= composer.top());
    assert!(list.size.height <= px(280.));
    assert!(ui.debug_bounds("ai-slash-compact").is_none());
    assert!(ui.debug_bounds("ai-slash-stop").is_some());
    assert!(ui.debug_bounds("ai-slash-deploy-info").is_some());
    ui.simulate_keystrokes("up");
    ui.simulate_keystrokes("enter");
    assert_eq!(text(&mut ui), "Please summarize current deployment.");
    fill(&mut ui, "Before  after");
    ui.update(|w, cx| {
        field.update(cx, |f, cx| f.set_selected_range(7..7, cx));
        w.input("/dep", cx);
    });
    await_window(&mut ui, |u| u.debug_bounds("ai-slash-deploy-info"));
    click(&mut ui, "ai-slash-deploy-info");
    assert_eq!(
        text(&mut ui),
        "Before Please summarize current deployment. after"
    );
    fill(&mut ui, "/re");
    await_window(&mut ui, |u| u.debug_bounds("ai-slash-rebind"));
    ui.simulate_keystrokes("down");
    ui.simulate_keystrokes("enter");
    assert_eq!(text(&mut ui), "/rebind ");
    fill(&mut ui, "/r");
    await_window(&mut ui, |u| u.debug_bounds("ai-slash-rebind"));
    ui.simulate_keystrokes("down");
    ui.update(|w, cx| w.input("e", cx));
    ui.simulate_keystrokes("enter");
    assert_eq!(text(&mut ui), "/rebind ");
    fill(&mut ui, "/unlisted");
    await_window(&mut ui, |u| u.debug_bounds("ai-slash-empty"));
    ui.simulate_keystrokes("enter");
    assert_eq!(text(&mut ui), "/unlisted");
    ui.simulate_keystrokes("escape");
    assert!(ui.debug_bounds("ai-slash-list").is_none());
    assert!(
        crate::runtime::vault_runtime::chat_sessions::ChatSessionStore::new(dir.path().to_owned())
            .read()
            .unwrap()
            .is_empty()
    );
}

#[::core::prelude::v1::test]
fn chats_and_rebind_only_offer_disconnected_chats_from_the_latest_listing() {
    use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
    let dir = tempfile::tempdir().unwrap();
    let _seed = VaultRuntime::open_in_dir(dir.path().to_owned(), true).unwrap();
    let store = ChatSessionStore::new(dir.path().to_owned());
    let custom_name = "我的写作助手";
    SettingsRuntime::open_in_dir(dir.path().to_owned()).unwrap()
        .update_local_ui::<Value>("netcatty_ai_external_agents_v1", |value| {
            *value = json!([{"id":"custom","name":custom_name},{"id":"custom","name":"Duplicate"}]);
        }).unwrap();
    let long_title = format!("  mine{}🚀end  ", "问".repeat(36));
    for (id, target, dangling) in [
        ("mine", "a", false),
        ("other", "b", false),
        ("lost1", "gone1", true),
        ("lost2", "gone2", true),
    ] {
        let title = if id == "mine" { long_title.as_str() } else { id };
        let agent = match id { "mine" => "custom", "lost1" => "unavailable-agent", _ => "catty" };
        store.save(json!({"id":id,"title":title,"agentId":agent,"createdAt":1,"updatedAt":if id=="lost1"{3}else{2},"scope":{"type":"terminal","targetId":target},"scopeDangling":dangling,"messages":[{"id":"u","role":"user","timestamp":1,"content":"Original"}]}),None).unwrap();
    }
    let (_, shell, mut ui) = super::ui_test_support::window(dir.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "a".into(),
                title: "A".into(),
                kind: WorkTabKind::Ssh,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Connected,
            });
            s.tabs.push(WorkTabItem {
                id: "b".into(),
                title: "B".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Connected,
            });
            s.set_active_tab_id("a".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });

    let send = |u: &mut VisualTestContext, text: &str| {
        u.update(|w, cx| {
            let key = composer_input_key(&shell.read(cx).side_panel_state.ai, "a");
            UiInputRegistry::focus(&key, w, cx);
            w.input(text, cx);
            w.press("enter", cx);
        })
    };
    let note = |u: &mut VisualTestContext| {
        u.update(|w, cx| {
            let state = shell.read(cx).side_panel_state.ai.clone();
            crate::chrome::side_panel::ai_chat::command_note(w.window_handle().window_id(), &state, cx)
        })
    };
    send(&mut ui, "/chats");
    let first = await_window(&mut ui, |u| note(u));
    assert!(first.contains(&format!("mine{}�… — {custom_name}", "问".repeat(36))), "{first}");
    assert!(first.contains("lost1 — unavailable-agent") && first.contains("lost2 — Catty Agent"), "{first}");
    assert!(
        !first
            .lines()
            .any(|line| line.contains("other") && line.contains("/rebind "))
    );
    assert!(first.contains("lost1"));
    assert!(first.contains("lost2"));
    let old = if first
        .lines()
        .any(|l| l.contains("lost1") && l.contains("/rebind 1"))
    {
        "lost1"
    } else {
        "lost2"
    };
    let next = if old == "lost1" { "lost2" } else { "lost1" };
    // This chat became live in another window after /chats. Its cached number must be refused.
    store
        .rebind_chat(old, json!({"type":"terminal","targetId":"b"}), None)
        .unwrap();
    send(&mut ui, "/rebind 1");
    let current = |id: &str| {
        store
            .read()
            .unwrap()
            .into_iter()
            .find(|r| r["id"] == id)
            .unwrap()
    };
    assert_eq!(current(old)["scope"]["targetId"], "b");
    send(&mut ui, "/chats");
    await_window(&mut ui, |u| {
        note(u).filter(|s| {
            !s.lines()
                .any(|line| line.contains(old) && line.contains("/rebind "))
                && s.contains(next)
        })
    });
    send(&mut ui, "/rebind 1");
    await_window(&mut ui, |_| {
        (current(next)["scope"]["targetId"] == "a").then_some(())
    });
    assert_ne!(current(next)["scopeDangling"], true);
    assert_eq!(current(next)["messages"][0]["content"], "Original");
    assert_eq!(store.read().unwrap().len(), 4);
}

#[::core::prelude::v1::test]
fn agent_picker_uses_the_original_masks_in_both_themes() {
    use super::ui_test_support::click;
    use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
    use crate::theme::ThemeModePreference;
    let dir = tempfile::tempdir().unwrap();
    VaultRuntime::open_in_dir(dir.path().to_owned(), true).unwrap();
    SettingsRuntime::open_in_dir(dir.path().to_owned()).unwrap()
        .update_local_ui::<Value>("netcatty_ai_external_agents_v1", |v| *v=json!([{"id":"night","name":"Private assistant","command":r"C:\Tools\qoderclicn.exe --mode chat","enabled":true,"sdkBackend":"private"},{"id":"codex","name":"Codex","command":"codex","enabled":true,"sdkBackend":"codex"},{"id":"claude","name":"Claude","acpCommand":"claude","enabled":true},{"id":"disabled","name":"Disabled","enabled":false,"sdkBackend":"codex"},{"id":"no-backend","name":"No backend","enabled":true}])).unwrap();
    ChatSessionStore::new(dir.path().to_owned()).save(json!({"id":"night-chat","title":"Private discussion","agentId":"night","createdAt":1,"updatedAt":2,"scope":{"type":"terminal","targetId":"a"},"messages":[{"id":"u","role":"user","timestamp":1,"content":"Saved discussion"}]}),None).unwrap();
    let (_, shell, mut ui) = super::ui_test_support::window(dir.path());
    let appearance = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "a".into(),
                title: "A".into(),
                kind: WorkTabKind::Ssh,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Connected,
            });
            s.set_active_tab_id("a".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
        shell.read(cx).appearance.clone()
    });
    let mut previous = None;
    for mode in [ThemeModePreference::Light, ThemeModePreference::Dark] {
        let tint = ui.update(|w, cx| {
            appearance.update(cx, |s, cx| s.set_theme_mode(mode, cx));
            w.render_frame(cx);
            // TerminalLayerSidePanelSection sets the tool palette from the
            // active terminal independently of the rest of the window.
            let terminal=netcatty_terminal::themes::GlobalTerminalAppearance::current(cx);
            crate::theme::terminal_appearance::TerminalSidePanelHslaTokens::from_domain_theme(
                &crate::theme::renderer_to_domain_theme(&terminal.global.theme)
            ).foreground.alpha(0.78)
        });
        assert_ne!(previous, Some(tint));
        previous = Some(tint);
        let expected: &'static str =
            Box::leak(format!("ai-agent-ink-ai/agents/catty.svg-{tint:?}").into_boxed_str());
        let icon = await_window(&mut ui, |u| u.debug_bounds(expected));
        assert_eq!(icon.size, size(px(12.), px(12.)));
        click(&mut ui, "ai-agent-selector");
        let codex = await_window(&mut ui, |u| {
            u.debug_bounds("ai-agent-asset-ai/agents/codex.svg")
        });
        assert_eq!(codex.size, size(px(14.), px(14.)));
        assert_eq!(
            ui.debug_bounds("ai-agent-asset-ai/agents/claude.svg")
                .unwrap()
                .size,
            codex.size
        );
        assert!(ui.debug_bounds("sp-ai-agent-opt-disabled").is_none());
        assert!(ui.debug_bounds("sp-ai-agent-opt-no-backend").is_none());
        click(&mut ui, "ai-agent-selector");
        await_window(&mut ui, |u| {
            u.debug_bounds("ai-agent-asset-ai/agents/codex.svg")
                .is_none()
                .then_some(())
        });
    }
    click(&mut ui, "ai-agent-selector");
    click(&mut ui, "sp-ai-agent-opt-night");
    let custom = await_window(&mut ui, |u| {
        u.debug_bounds("ai-agent-asset-ai/agents/qoder.svg")
    });
    assert_eq!(custom.size, size(px(12.), px(12.)));
    let placeholder = await_window(&mut ui, |u| u.debug_bounds("ai-composer-placeholder"));
    assert!(placeholder.size.height >= px(20.));
    click(&mut ui, "ai-agent-selector");
    click(&mut ui, "sp-ai-agent-opt-catty");
    await_window(&mut ui, |u| {
        u.debug_bounds("ai-agent-asset-ai/agents/catty.svg")
    });
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-row-0");
    let custom = await_window(&mut ui, |u| {
        u.debug_bounds("ai-agent-asset-ai/agents/qoder.svg")
    });
    ui.update(|w, cx| {
        let key = composer_input_key(&shell.read(cx).side_panel_state.ai, "a");
        UiInputRegistry::focus(&key, w, cx);
        w.input("/ReNaMe\tSaved nickname", cx);
        w.press("enter", cx);
    });
    let store = ChatSessionStore::new(dir.path().to_owned());
    await_window(&mut ui, |_| {
        store.read().ok()?.into_iter().find(|v| {
            v["title"] == "Saved nickname"
                && v["titleSource"] == "manual"
                && v["messages"][0]["content"] == "Saved discussion"
        })
    });
    assert_eq!(custom.size, size(px(12.), px(12.)));
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn host_mentions_track_the_active_split_and_only_edit_the_draft() {
    use crate::shell::ui_test_support::click;
    use netcatty_terminal::SplitDirection;
    use netcatty_transport::LocalPtyConfig;
    let dir = tempfile::tempdir().unwrap();
    let (_, shell, mut ui) = super::ui_test_support::window(dir.path());
    let local = || {
        TerminalLaunchSpec::Local(LocalPtyConfig {
            program: Some("/bin/cat".into()),
            ..Default::default()
        })
    };
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            for (tab, id, title) in [("a", "first", "Alpha"), ("b", "elsewhere", "Elsewhere")] {
                s.tabs.push(WorkTabItem {
                    id: tab.into(),
                    title: title.into(),
                    kind: WorkTabKind::Local,
                    distro: None,
                    host_id: None,
                    address: None,
                    status: SessionStatus::Connected,
                });
                s.workspace_controller.open_workspace_session(
                    tab,
                    id,
                    title,
                    "local",
                    local(),
                    None,
                    TerminalConfig::default(),
                    cx,
                );
            }
            s.workspace_controller
                .split_focused_pane(
                    "a",
                    "second",
                    "Beta",
                    "local",
                    local(),
                    SplitDirection::Horizontal,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
                .unwrap();
            for (id, address) in [("first", "Alpha"), ("second", "second-host")] {
                s.workspace_controller
                    .sessions
                    .get_session(id)
                    .unwrap()
                    .update(cx, |session, cx| {
                        session.address = address.into();
                        cx.notify();
                    });
            }
            s.set_active_tab_id("a".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });
    let edit = |ui: &mut VisualTestContext, tab: &str, text: &str| {
        ui.update(|w, cx| {
            let key = composer_input_key(&shell.read(cx).side_panel_state.ai, tab);
            UiInputRegistry::focus(&key, w, cx);
            w.input(text, cx);
        });
    };
    edit(&mut ui, "a", "Look @");
    let menu=await_window(&mut ui, |u|u.debug_bounds("ai-mention-list"));
    assert_eq!(menu.size,size(px(200.),px(96.)));
    let first = await_window(&mut ui, |u| u.debug_bounds("ai-mention-host-first"));
    assert_eq!(first.size.height, px(36.));
    assert_eq!(
        ui.debug_bounds("ai-mention-host-second")
            .unwrap()
            .size
            .height,
        px(52.)
    );
    assert!(ui.debug_bounds("ai-mention-host-elsewhere").is_none());
    ui.update(|w, cx| {
        w.press("up", cx);
        w.press("enter", cx);
    });
    let value = |ui: &mut VisualTestContext, tab: &str| {
        ui.update(|window, cx| {
            UiInputRegistry::value(window.window_handle().window_id(),
                &composer_input_key(&shell.read(cx).side_panel_state.ai, tab),
                cx,
            )
        })
    };
    assert_eq!(value(&mut ui, "a"), "Look @Beta ");
    ui.update(|_, cx| assert!(shell.read(cx).side_panel_state.ai.attachments.is_empty()));
    click(&mut ui, "ai-attach");
    click(&mut ui, "sp-ai-att-mention");
    click(&mut ui, "ai-mention-host-first");
    assert_eq!(value(&mut ui, "a"), "Look @Alpha ");
    edit(&mut ui, "a", "@");
    assert_eq!(value(&mut ui,"a"),"Look @Alpha @");
    await_window(&mut ui, |u| u.debug_bounds("ai-mention-list"));
    ui.update(|w, cx| w.press("escape", cx));
    await_window(&mut ui, |u| {
        u.debug_bounds("ai-mention-list").is_none().then_some(())
    });
    edit(&mut ui, "a", " @");
    await_window(&mut ui, |u|u.debug_bounds("ai-mention-list"));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id("b".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });
    edit(&mut ui, "b", "@");
    await_window(&mut ui, |u| u.debug_bounds("ai-mention-host-elsewhere"));
    assert!(ui.debug_bounds("ai-mention-host-first").is_none());
    assert!(ui.debug_bounds("ai-mention-host-second").is_none());
    click(&mut ui, "ai-mention-host-elsewhere");
    assert_eq!(value(&mut ui, "b"), "@Elsewhere ");
    ui.update(|w,cx|{
        shell.update(cx,|s,cx|{s.set_active_tab_id("a".into());s.side_panel_state.open_tool(SidePanelTool::AiCatty);cx.notify();});
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("ai-mention-list").is_none());
    assert!(value(&mut ui,"a").contains("@"));
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.close_tab("a", cx);
            s.close_tab("b", cx);
        })
    });
}

#[::core::prelude::v1::test]
fn provider_model_preview_search_and_saved_favourites_follow_the_selected_provider() {
    use super::ui_test_support::click;
    const PREF:&str="netcatty_ai_composer_model_prefs_v1";
    let root=tempfile::tempdir().unwrap();
    let mut settings=SettingsRuntime::open_in_dir(root.path().to_owned()).unwrap();
    settings.update_settings(|s|{
        s.ai.extras.insert("autoLlmTitle".into(), json!(false));
        s.ai.providers=vec![
            json!({"id":"first","providerId":"openai","name":"First provider","enabled":true,"defaultModel":"alpha","models":["alpha","shared"]}),
            json!({"id":"second","providerId":"anthropic","name":"Second provider","enabled":true,"defaultModel":"beta","models":["beta","shared"]}),
        ];
        s.ai.active_provider_id=Some("first".into());s.ai.active_model_id=Some("alpha".into());
        s.ai.extras.insert("agentModelMap".into(),json!({"external":"saved-external"}));
    }).unwrap();
    settings.update_local_ui::<Value>(PREF,|v|*v=json!({"catty":{"pinned":[{"providerId":"first","modelId":"shared"},{"providerId":"second","modelId":"beta"},{"providerId":"second","modelId":"beta"},{"modelId":"  "}],"recent":[]},"external":{"recent":[{"modelId":"elsewhere","custom":true}]}})).unwrap();
    let open=||{
        let (_app,shell,mut ui)=super::ui_test_support::window(root.path());
        ui.update(|w,cx|{shell.update(cx,|s,cx|{
            s.tabs.push(WorkTabItem{id:"a".into(),title:"A".into(),kind:WorkTabKind::Local,distro:None,host_id:None,address:None,status:SessionStatus::Connected});
            s.set_active_tab_id("a".into());s.side_panel_state.open_tool(SidePanelTool::AiCatty);cx.notify();
        });w.render_frame(cx);});
        (_app,shell,ui)
    };
    let read=||SettingsRuntime::open_in_dir(root.path().to_owned()).unwrap();
    let (_app,_shell,mut ui)=open();
    click(&mut ui,"ai-model");
    await_window(&mut ui,|u|u.debug_bounds("ai-model-pin-0"));
    assert!(ui.debug_bounds("ai-model-pin-1").is_none());
    let first=ui.debug_bounds("ai-provider-icon-ai/providers/openai.svg").unwrap();
    assert_eq!(first.size,size(px(16.),px(16.)));
    ui.update(|w,cx|w.input("mixed-needle",cx));
    await_window(&mut ui,|u|u.debug_bounds("ai-model-custom"));
    assert!(ui.debug_bounds("ai-model-pin-0").is_none());
    composer_layout::focus_and_press(&mut ui,"ai-model-providers","space");
    await_window(&mut ui,|u|u.debug_bounds("ai-model-providers-back"));
    composer_layout::focus_and_press(&mut ui,"ai-model-providers-back","enter");
    await_window(&mut ui,|u|u.debug_bounds("ai-model-custom"));
    assert!(ui.debug_bounds("ai-model-pin-0").is_none(),"going back must keep the previous filter");
    composer_layout::focus_and_press(&mut ui,"ai-model-providers","enter");
    await_window(&mut ui,|u|u.debug_bounds("ai-model-provider-second"));
    composer_layout::focus_and_press(&mut ui,"ai-model-provider-second","space");
    await_window(&mut ui,|u|u.debug_bounds("ai-provider-icon-ai/providers/anthropic.svg"));
    assert!(ui.debug_bounds("ai-model-custom").is_none(),"choosing another provider resets its search");
    assert_eq!(read().settings().ai.active_provider_id.as_deref(),Some("first"));
    // The real search input receives typing immediately, including after drilling into a provider.
    ui.update(|w,cx|w.input("brand-new",cx));
    await_window(&mut ui,|u|u.debug_bounds("ai-model-custom"));
    ui.update(|w,cx|w.press("enter",cx));
    await_window(&mut ui,|_|(read().settings().ai.extras.get("agentModelMap").is_some_and(|v|v["catty"]=="brand-new")).then_some(()));
    assert_eq!(read().settings().ai.extras["agentProviderMap"]["catty"],"second");
    assert_eq!(read().settings().ai.extras["agentModelMap"]["external"],"saved-external");
    assert_eq!(read().settings().ai.active_provider_id.as_deref(),Some("first"));
    assert_eq!(read().settings().ai.active_model_id.as_deref(),Some("alpha"));
    let saved=read().local_ui::<Value>(PREF).unwrap();
    assert_eq!(saved["catty"]["recent"][0],json!({"providerId":"second","modelId":"brand-new"}));
    assert_eq!(saved["external"]["recent"][0]["custom"],true);
    let (_next,_new_shell,mut reopened)=open();
    click(&mut reopened,"ai-model");
    await_window(&mut reopened,|u|u.debug_bounds("ai-model-pin-rec-0"));
    let option=reopened.debug_bounds("ai-model-rec-0").unwrap();
    let star=reopened.debug_bounds("ai-model-pin-rec-0").unwrap();
    assert_eq!(reopened.debug_bounds("ai-model-star-outline-rec-0").unwrap().size,size(px(11.),px(11.)));
    assert_eq!(option.size.height,px(32.));
    assert_eq!(option.right()-star.right(),px(6.));
    assert_eq!(star.size,size(px(15.),px(15.)));
    composer_layout::focus_and_press(&mut reopened,"ai-model-rec-0","tab");
    reopened.update(|w,cx|w.press("enter",cx));
    reopened.update(|w,cx|w.render_frame(cx));
    assert!(reopened.debug_bounds("ai-model-providers").is_some(),"pinning must leave the model picker open");
    assert!(read().local_ui::<Value>(PREF).unwrap()["catty"]["pinned"].as_array().unwrap().iter().any(|e|e["modelId"]=="brand-new"),"Tab from a model must focus its star");
    await_window(&mut reopened,|u|u.debug_bounds("ai-model-pin-0"));
    assert!(reopened.debug_bounds("ai-model-providers").is_some());
    assert_eq!(reopened.debug_bounds("ai-model-star-filled-pin-0").unwrap().size,size(px(11.),px(11.)));
    let pinned=read().local_ui::<Value>(PREF).unwrap();
    assert_eq!(pinned["catty"]["pinned"][0]["modelId"],"brand-new");
    assert!(pinned["catty"]["pinned"].as_array().unwrap().iter().any(|e|e["providerId"]=="first" && e["modelId"]=="shared"));
    click(&mut reopened,"ai-model-providers");
    click(&mut reopened,"ai-model-provider-first");
    assert!(reopened.debug_bounds("ai-model-rec-0").is_none());
    composer_layout::focus_and_press(&mut reopened,"ai-model-pin-0","space");
    await_window(&mut reopened,|u|u.debug_bounds("ai-model-providers").is_none().then_some(()));
    assert_eq!(read().settings().ai.active_provider_id.as_deref(),Some("first"));
    assert_eq!(read().settings().ai.extras["agentProviderMap"]["catty"],"first");
    assert_eq!(read().settings().ai.extras["agentModelMap"]["catty"],"shared");
    assert_eq!(read().settings().ai.active_model_id.as_deref(),Some("alpha"));
}

#[::core::prelude::v1::test]
fn model_catalog_uses_the_configured_http_provider_cache_and_model_capabilities() {
    use super::ui_test_support::click;
    let listener=TcpListener::bind("127.0.0.1:0").unwrap();
    let base=format!("http://{}/v1",listener.local_addr().unwrap());
    let (request_tx,request_rx)=mpsc::channel();let (release,wait)=mpsc::channel();
    let server=std::thread::spawn(move||{
        for _ in 0..2 {
            let (mut denied, _) = listener.accept().unwrap();
            denied.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut http = BufReader::new(denied.try_clone().unwrap());
            loop {
                let mut line = String::new();
                if http.read_line(&mut line).unwrap() == 0 || line == "\r\n" { break; }
            }
            let body = "directory temporarily unavailable";
            write!(denied, "HTTP/1.1 503 Service Unavailable\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        }
        let (mut stream,_)=listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut input=BufReader::new(stream.try_clone().unwrap());
        let mut headers=String::new();
        loop{let mut line=String::new();if input.read_line(&mut line).unwrap()==0||line=="\r\n"{break;}headers.push_str(&line);}
        request_tx.send(headers).unwrap();
        wait.recv_timeout(Duration::from_secs(12)).unwrap();
        let data=json!({"data":[{"id":"gpt-4o-catalog","name":"Nebula photos","context_length":32768},{"id":"o3-mini","name":"Nebula text"},{"id":" gpt-4o-catalog ","name":"ZZ duplicate name","context_length":4096}]}).to_string();
        write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",data.len(),data).unwrap();
    });
    let root=tempfile::tempdir().unwrap();
    let mut settings=SettingsRuntime::open_in_dir(root.path().to_owned()).unwrap();
    settings.update_settings(|s|{
        s.ai.extras.insert("autoLlmTitle".into(), json!(false));
        s.ai.providers=vec![
            json!({"id":"live","providerId":"custom","style":"openai","name":"HTTP catalog","baseURL":base,"defaultModel":"local-seed","apiKey":"mock-catalog-key","customHeaders":{"X-Catalog-Probe":"test"},"enabled":true}),
            json!({"id":"other","providerId":"custom","name":"Other","defaultModel":"other-seed","enabled":true})];
        s.ai.active_provider_id=Some("other".into());s.ai.active_model_id=Some("other-seed".into());
    }).unwrap();
    let (_app,shell,mut ui)=super::ui_test_support::window(root.path());
    ui.update(|w,cx|{shell.update(cx,|s,cx|{
        s.tabs.push(WorkTabItem{id:"a".into(),title:"A".into(),kind:WorkTabKind::Local,distro:None,host_id:None,address:None,status:SessionStatus::Connected});
        s.set_active_tab_id("a".into());s.side_panel_state.open_tool(SidePanelTool::AiCatty);cx.notify();
    });w.render_frame(cx);});
    click(&mut ui,"ai-model");
    for attempt in 0..2 {
        click(&mut ui,"ai-model-providers");click(&mut ui,"ai-model-provider-live");
        await_window(&mut ui, |u| u.debug_bounds("ai-model-catalog-retry"));
        if attempt == 0 {
            click(&mut ui,"ai-model");
            click(&mut ui,"ai-model");
        }
    }
    // Retrying the preview must not probe the bound provider or change the binding.
    ui.simulate_keystrokes("escape");
    click(&mut ui,"ai-model-catalog-retry");

    let headers=await_window(&mut ui,|_|request_rx.try_recv().ok());
    assert!(headers.starts_with("GET /v1/models HTTP/1.1"));
    assert!(headers.to_ascii_lowercase().contains("authorization: bearer mock-catalog-key"));
    assert!(headers.to_ascii_lowercase().contains("x-catalog-probe: test"));
    click(&mut ui,"ai-model");
    click(&mut ui,"ai-model-providers");click(&mut ui,"ai-model-provider-live");
    assert!(ui.debug_bounds("ai-model-loading").is_some());
    click(&mut ui,"ai-model-providers");click(&mut ui,"ai-model-provider-other");
    release.send(()).unwrap();server.join().unwrap();
    // The server finishing its write does not mean GPUI has cached the reply.
    await_window(&mut ui, |u| {
        (!u.read(crate::chrome::side_panel::ai_chat::model_catalog::discovery_pending)).then_some(())
    });
    await_window(&mut ui,|u|u.debug_bounds("ai-model-all-0"));
    assert!(ui.debug_bounds("ai-model-vision-all-0").is_none());
    click(&mut ui,"ai-model-providers");click(&mut ui,"ai-model-provider-live");
    ui.update(|w,cx|w.input("local-seed",cx));
    await_window(&mut ui, |u| u.debug_bounds("ai-model-custom"));
    assert!(ui.debug_bounds("ai-model-all-0").is_none(), "cached remote catalog retained a seed the provider did not offer");
    click(&mut ui,"ai-model");
    assert!(ui.debug_bounds("ai-model-listbox").is_none());
    click(&mut ui,"ai-model");
    click(&mut ui,"ai-model-providers");click(&mut ui,"ai-model-provider-live");
    ui.update(|w,cx|w.input("Nebula",cx));
    await_window(&mut ui,|u|u.debug_bounds("ai-model-vision-all-0"));
    assert!(ui.debug_bounds("ai-model-all-1").is_some());
    assert!(ui.debug_bounds("ai-model-vision-all-1").is_none());
    click(&mut ui,"ai-model-all-0");
    let read=SettingsRuntime::open_in_dir(root.path().to_owned()).unwrap();
    assert_eq!(read.settings().ai.extras["agentModelMap"]["catty"],"gpt-4o-catalog");
    assert_eq!(read.settings().ai.active_model_id.as_deref(),Some("other-seed"));
    assert_eq!(read.settings().ai.providers[0]["modelContextWindows"]["gpt-4o-catalog"],32768);
}

#[::core::prelude::v1::test]
fn connected_remote_desktop_attaches_only_user_chosen_frames_to_its_own_chat() {
    use super::ui_test_support::click;
    use crate::chrome::side_panel::ai_chat::desktop_frame::draft_images;
    use netcatty_domain::models::{BuiltInHostProtocol, Host,HostProtocol as SavedProtocol};
    use base64::{Engine as _,engine::general_purpose::STANDARD};
    use image::GenericImageView as _;
    let root=tempfile::tempdir().unwrap();
    let (port,stop)=super::desktop_playback::tests::vnc();
    let mut vault=VaultRuntime::open_in_dir(root.path().into(),true).unwrap();
    let mut data=vault.payload().clone();
    data.hosts=vec![Host{id:"desktop-frame".into(),label:"Screen fixture".into(),hostname:"127.0.0.1".into(),port:Some(port),protocol:Some(SavedProtocol::BuiltIn(BuiltInHostProtocol::Vnc)),..Default::default()}];
    vault.replace_payload(data).unwrap();
    let mut settings=SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    settings.update_settings(|s|{
        s.ai.extras.insert("autoLlmTitle".into(), json!(false));
        s.ai.providers=vec![json!({"id":"text","providerId":"custom","defaultModel":"o3-mini","enabled":true})];
        s.ai.active_provider_id=Some("text".into());
    }).unwrap();
    let (_app,shell,mut ui)=super::ui_test_support::offline_window(root.path());
    click(&mut ui, "vault-host-card-desktop-frame");
    let scope=await_window(&mut ui,|ui|ui.update(|_,cx|{
        let s=shell.read(cx);s.rdp_vnc_controller.snapshot(&s.active_tab_id)
            .filter(|p|p.status==SessionStatus::Connected&&p.render_image.is_some()).map(|_|s.active_tab_id.clone())
    }));
    click(&mut ui,"remote-desktop-ask-ai-menu");
    assert!(!crate::chrome::remote_desktop_pane::is_ai_read_blocked(&scope));
    let toggle_privacy = |ui: &mut VisualTestContext| {
        let panel = ui.debug_bounds("rd-toolbar-scroll").unwrap();
        let switch = ui.debug_bounds("rd-ai-privacy-sw").unwrap();
        assert!(switch.left() >= panel.left() && switch.right() <= panel.right(), "{switch:?} outside {panel:?}");
        click(ui, "rd-ai-privacy-sw");
    };
    toggle_privacy(&mut ui);
    assert!(crate::chrome::remote_desktop_pane::is_ai_read_blocked(&scope));
    toggle_privacy(&mut ui);
    assert!(!crate::chrome::remote_desktop_pane::is_ai_read_blocked(&scope));
    click(&mut ui,"rd-ai-open-chat");
    await_window(&mut ui,|u|u.debug_bounds("ai-vision-warning"));
    assert!(ui.debug_bounds("ai-remote-quick-prompts").is_none());
    // User actions can deliberately attach an image with the agent's automatic screen reads locked.
    crate::chrome::remote_desktop_pane::set_ai_read_blocked(&scope,true);
    click(&mut ui,"remote-desktop-ask-ai-btn");
    await_window(&mut ui,|u|u.debug_bounds("ai-remote-summarize"));
    let files=|ui:&mut VisualTestContext|ui.update(|window, cx|{
        let state=shell.read(cx).side_panel_state.ai.clone();
        draft_images(window.window_handle().window_id(), &state,cx)
    });
    let attached=files(&mut ui);assert_eq!(attached.len(),1);
    let image=&attached[0];assert_eq!(image.filename,"remote-screen-vnc-full-32x16.jpg");
    let decoded=image::load_from_memory(&STANDARD.decode(&image.base64_data).unwrap()).unwrap();
    assert_eq!(decoded.dimensions(),(32,16));
    let center=decoded.to_rgb8().get_pixel(10,8).0;assert!(center.iter().max().unwrap()-center.iter().min().unwrap()>120);
    click(&mut ui,"remote-desktop-ask-ai-menu");click(&mut ui,"rd-ai-snip-region");
    let overlay=await_window(&mut ui,|u|u.debug_bounds("remote-desktop-snip-overlay"));
    let middle=overlay.center();let small=(overlay.size.width/32.).min(overlay.size.height/16.);
    ui.update(|w,cx|w.drag(middle,point(middle.x+small*8.,middle.y+small*4.),cx));
    await_window(&mut ui,|u|u.debug_bounds("ai-remove-file-1"));
    let captured=files(&mut ui);assert_eq!(captured.len(),2);
    assert_eq!(captured[1].media_type,"image/png");
    let cropped=image::load_from_memory(&STANDARD.decode(&captured[1].base64_data).unwrap()).unwrap();
    assert_eq!(cropped.dimensions(),(8,4));
    assert_eq!(captured[1].filename,"remote-screen-vnc-snip-8x4.png");
    ui.update(|_,cx|shell.update(cx,|s,cx|{
        s.tabs.push(WorkTabItem{id:"unrelated".into(),title:"Other".into(),kind:WorkTabKind::Local,distro:None,host_id:None,address:None,status:SessionStatus::Connected});
        s.set_active_tab_id("unrelated".into());s.side_panel_state.open_tool(SidePanelTool::AiCatty);
        s.handle_remote_desktop_action(RemoteDesktopAction::AttachScreenToAi{session_id:scope.clone(),crop:None},cx);
    }));
    assert!(files(&mut ui).is_empty());
    ui.update(|_,cx|shell.update(cx,|s,_|s.set_active_tab_id(scope.clone())));
    assert_eq!(files(&mut ui).len(),2);
    assert!(crate::chrome::remote_desktop_pane::is_ai_read_blocked(&scope));
    let _=stop.send(());
}

#[::core::prelude::v1::test]
fn responses_reopen_replays_only_the_original_provider_and_model() {
    use super::ui_test_support::{click, window};

    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let (sent, received) = mpsc::channel();
    let (release, hold) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let mut step = 0;
        while step < 4 {
            let (mut socket, _) = listener.accept().unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(8))).unwrap();
            let mut reader = BufReader::new(socket.try_clone().unwrap());
            let mut route = String::new();
            reader.read_line(&mut route).unwrap();

            let mut len = 0;
            loop {
                let mut line = String::new();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" { break; }
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = n.trim().parse().unwrap();
                }
            }
            if route.starts_with("GET /v1/models ") {
                let body = r#"{"data":[{"id":"gpt-5.5"},{"id":"gpt-4o"}]}"#;
                write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
                continue;
            }
            assert!(route.starts_with("POST /v1/responses "));
            let mut bytes = vec![0;len];
            reader.read_exact(&mut bytes).unwrap();
            sent.send(serde_json::from_slice::<Value>(&bytes).unwrap()).unwrap();
            if step == 3 { hold.recv_timeout(Duration::from_secs(10)).unwrap(); break; }
            let output = if step == 0 {
                json!([
                    {"type":"reasoning","id":"rs_example","encrypted_content":"sealed-fixture","status":"completed","summary":[{"type":"summary_text","text":"checking attachments"}]},
                    {"type":"function_call","id":"fc_example","call_id":"call_example","name":"list_attachments","arguments":"{}"}
                ])
            } else {
                json!([{"type":"message","role":"assistant","content":[{"type":"output_text","text":format!("answer {step}")}]}])
            };
            let event = json!({"type":"response.completed","response":{"output":output,"usage":{"input_tokens":23,"output_tokens":7,"total_tokens":30}}});
            let mut body = String::new();
            if step != 0 {
                let delta = json!({"type":"response.output_text.delta","output_index":0,"delta":format!("answer {step}")});
                body.push_str(&format!("data: {delta}\n\n"));
            }
            body.push_str(&format!("data: {event}\n\n"));
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
            step += 1;
        }
    });
    let root = tempfile::tempdir().unwrap();
    let mut settings = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    settings.update_settings(|s| {
        s.ai.extras.insert("autoLlmTitle".into(), json!(false));
        s.ai.providers=vec![json!({"id":"fixture","providerId":"custom","name":"Test provider","openaiApi":"responses","style":"openai","baseURL":base,"apiKey":"fixture","defaultModel":"gpt-5.5","enabled":true})];
        s.ai.active_provider_id=Some("fixture".into());
        s.ai.active_model_id=Some("gpt-5.5".into());
        s.ai.extras.insert("agentThinkingMap".into(),json!({"catty":"high"}));
    }).unwrap();
    let open = || {
        let (app,shell,mut ui) = window(root.path());
        ui.update(|w,cx| {
            shell.update(cx,|s,cx|{
                s.tabs.push(WorkTabItem{id:"terminal".into(),title:"Test terminal".into(),kind:WorkTabKind::Local,distro:None,host_id:None,address:None,status:SessionStatus::Disconnected});
                s.set_active_tab_id("terminal".into());
                s.side_panel_state.open_tool(SidePanelTool::AiCatty);
                cx.notify();
            });
            w.render_frame(cx);
        });
        (app,shell,ui)
    };
    let submit = |shell:&Entity<NetcattyShell>,ui:&mut VisualTestContext,text:&str| {
        ui.update(|w,cx| {
            let key=composer_input_key(&shell.read(cx).side_panel_state.ai,"terminal");
            UiInputRegistry::focus(&key,w,cx);
            w.input(text,cx);
            w.press("enter",cx);
        });
    };
    let done = |shell:&Entity<NetcattyShell>,ui:&mut VisualTestContext,expected:&str| {
        await_window(ui,|u|u.update(|w,cx|{
            let state=shell.read(cx).side_panel_state.ai.clone();
            let (msgs,busy)=visible_chat_messages(w.window_handle().window_id(), &state,cx);
            (!busy && msgs.last().is_some_and(|s|s==expected)).then_some(())
        }));
    };
    {
        let (_app,shell,mut ui)=open();
        submit(&shell,&mut ui,"check the attachments");
        let first=await_window(&mut ui,|_|received.try_recv().ok());
        assert_eq!(first["store"],false);
        assert_eq!(first["reasoning"],json!({"effort":"high","summary":"detailed"}));
        assert_eq!(first["input"][0]["role"],"developer");
        assert_eq!(first["include"],json!(["reasoning.encrypted_content"]));
        assert!(first["tools"].as_array().unwrap().iter().any(|t|t["name"]=="list_attachments" && t["type"]=="function" && t["parameters"].is_object()));
        assert_eq!(first["input"][1]["content"][0],json!({"type":"input_text","text":"check the attachments"}));
        let next=await_window(&mut ui,|_|received.try_recv().ok());
        let items=next["input"].as_array().unwrap();
        assert!(items.iter().any(|i|i["type"]=="reasoning" && i["encrypted_content"]=="sealed-fixture" && i.get("status").is_none()));
        assert!(items.iter().any(|i|i["type"]=="function_call_output" && i["call_id"]=="call_example" && i["output"].as_str().is_some_and(|v|v.contains("attachments"))));
        done(&shell,&mut ui,"answer 1");
    }
    let vault=VaultRuntime::open_in_dir(root.path().into(),true).unwrap();
    let rows=vault.payload().ai_sessions.as_ref().unwrap()[0]["messages"].as_array().unwrap();
    assert_eq!(rows.iter().map(|m|m["role"].as_str().unwrap()).collect::<Vec<_>>(), ["user","assistant","tool","assistant"]);
    let saved=&rows[1];
    assert_eq!(saved["providerContinuation"]["source"],json!({"providerConfigId":"fixture","providerType":"custom","modelId":"gpt-5.5"}));
    assert_eq!(saved["providerContinuation"]["reasoningParts"][0]["providerOptions"]["openai"]["reasoningEncryptedContent"],"sealed-fixture");
    assert!(saved.get("usage").is_none());
    assert_eq!(rows[2]["toolResults"][0]["toolCallId"],"call_example");
    assert_eq!(rows[3]["content"], "answer 1");
    assert_eq!(rows[3]["usage"]["totalTokens"],60);
    let (_app,shell,mut ui)=open();
    click(&mut ui,"ai-header-history");
    click(&mut ui,"ai-history-row-0");
    done(&shell,&mut ui,"answer 1");
    submit(&shell,&mut ui,"continue");
    let next=await_window(&mut ui,|_|received.try_recv().ok());
    assert!(!next.to_string().contains("item_reference"));
    assert!(next["input"].as_array().unwrap().iter().any(|i|i["type"]=="reasoning" && i["encrypted_content"]=="sealed-fixture"));
    done(&shell,&mut ui,"answer 2");
    click(&mut ui, "ai-model");
    ui.update(|w,cx| w.input("gpt-4o",cx));
    ui.update(|w,cx| w.press("enter",cx));
    await_window(&mut ui,|_|{
        let stored=SettingsRuntime::open_in_dir(root.path().into()).unwrap();
        (stored.settings().ai.extras["agentModelMap"]["catty"]=="gpt-4o").then_some(())
    });
    submit(&shell,&mut ui,"change model");
    let other=await_window(&mut ui,|_|received.try_recv().ok());
    assert_eq!(other["model"],"gpt-4o");
    assert!(!other.to_string().contains("sealed-fixture"));
    click(&mut ui,"ai-stop");
    release.send(()).unwrap();
    server.join().unwrap();
    done(&shell,&mut ui,"");
}

#[::core::prelude::v1::test]
fn mention_note_picker_anchors_to_input_and_navigates_long_note_lists() {
    use super::ui_test_support::{window,click};
    let dir=tempfile::tempdir().unwrap();
    let mut vault=VaultRuntime::open_in_dir(dir.path().into(),true).unwrap();
    let mut payload=vault.payload().clone();
    payload.notes=(0..120).map(|i|serde_json::from_value(json!({
        "id":format!("note-{i}"), "title": format!("Note {i}"),
        "content":format!("Body {i}"), "group":if i%2==1 {"Research"} else {""},
        "tags":[format!("tag-{i}")],"createdAt":1,"updatedAt":1
    })).unwrap()).collect();
    payload.ai_sessions=Some(vec![json!({"id":"saved-draft-target","title":"Saved",
        "agentId":"catty","scope":{"type":"terminal","targetId":"a"},"updatedAt":100,
        "messages":[{"id":"u","role":"user","timestamp":100,"content":"previous saved text"}]})]);
    vault.replace_payload(payload).unwrap();
    let (_app,shell,mut ui)=window(dir.path());
    ui.update(|w,cx|{
        shell.update(cx,|s,cx|{
            s.tabs.push(WorkTabItem{id:"a".into(),title:"A".into(),kind:WorkTabKind::Local,distro:None,host_id:None,address:None,status:SessionStatus::Disconnected});
            s.set_active_tab_id("a".into());s.side_panel_state.open_tool(SidePanelTool::AiCatty);cx.notify();
        });
        w.render_frame(cx);
    });
    let open=|ui:&mut VisualTestContext|{
        click(ui,"ai-attach");
        let note=ui.debug_bounds("ai-attach-note").unwrap();
        let host=ui.debug_bounds("sp-ai-att-mention").unwrap();
        assert!(note.top()<host.top());
        click(ui,"ai-attach-note");
        await_window(ui,|u|u.debug_bounds("ai-note-choice-0"));
    };
    open(&mut ui);
    let menu=ui.debug_bounds("ai-note-menu").unwrap();
    let composer=ui.debug_bounds("ai-composer-shell").unwrap();
    assert!((composer.top()-menu.bottom()-px(8.)).abs() <= px(1.));
    assert!(menu.size.width>=px(240.) && menu.size.width<=composer.size.width);
    assert_eq!(ui.debug_bounds("ai-note-choice-0").unwrap().size.height,px(36.));
    assert_eq!(ui.debug_bounds("ai-note-choice-1").unwrap().size.height,px(52.));
    assert!(ui.debug_bounds("ai-note-choice-119").is_none());
    ui.update(|w,cx|w.press("up",cx));
    ui.run_until_parked();
    ui.update(|w,cx|{
        w.render_frame(cx);
        let state=shell.read(cx).side_panel_state.ai.clone();
        let nav=crate::chrome::side_panel::ai_chat::note_picker::navigation(w.window_handle().window_id(), &state,cx);
        assert_eq!(nav.0,120);
        assert_eq!(nav.1,119,"list selection/scroll position {nav:?}");
        assert!(nav.2>100,"last note should be scrolled into view: {nav:?}");
    });
    await_window(&mut ui,|u|u.debug_bounds("ai-note-choice-119"));
    ui.update(|w,cx|w.press("enter",cx));
    await_window(&mut ui,|u|u.debug_bounds("ai-remove-file-0"));
    open(&mut ui);
    ui.update(|w,cx|w.input("TAG-41",cx));
    await_window(&mut ui,|u| { (u.debug_bounds("ai-note-choice-0").is_some() && u.debug_bounds("ai-note-choice-1").is_none()).then_some(()) });
    ui.update(|w,cx|w.press("escape",cx));
    assert!(ui.debug_bounds("ai-note-menu").is_none());
    assert!(ui.debug_bounds("ai-remove-file-1").is_none());
    open(&mut ui);
    let second=ui.debug_bounds("ai-note-choice-1").unwrap().center();
    ui.simulate_event(MouseMoveEvent{position:second,..Default::default()});
    ui.update(|w,cx|{w.render_frame(cx);w.press("enter",cx);});
    await_window(&mut ui,|u|u.debug_bounds("ai-remove-file-1"));
    let key=ui.update(|_,cx| {
        let state=&shell.read(cx).side_panel_state.ai;
        composer_input_key(state,&state.terminal_scope)
    });
    ui.update(|w,cx| {
        UiInputRegistry::focus(&key,w,cx);
        w.input("unsent follow-up",cx);
    });
    click(&mut ui,"ai-header-history");
    click(&mut ui,"ai-history-row-0");
    await_window(&mut ui,|u|u.debug_bounds("ai-message-row-0"));
    assert!(ui.debug_bounds("ai-remove-file-0").is_none());
    assert!(ui.debug_bounds("ai-remove-file-1").is_none());
    ui.update(|window,cx|assert!(UiInputRegistry::value(window.window_handle().window_id(), &key,cx).is_empty()));
    click(&mut ui,"ai-header-new-chat");
    assert!(ui.debug_bounds("ai-message-row-0").is_none());
    assert!(ui.debug_bounds("ai-remove-file-0").is_some());
    assert!(ui.debug_bounds("ai-remove-file-1").is_some());
    ui.update(|window,cx|assert_eq!(UiInputRegistry::value(window.window_handle().window_id(), &key,cx),"unsent follow-up"));
}

mod composer_sessions;
mod provider_errors;
mod chat_storage;
mod composer_layout;
mod image_preview;
mod history_rows;
mod history_import;
mod manager_titles;
mod markdown_reply;
mod empty_state_wrap;
mod tool_output_lifetime;
mod desktop_tool_scope;
