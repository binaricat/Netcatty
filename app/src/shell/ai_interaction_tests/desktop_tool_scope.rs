use super::*;

fn model_request(listener: &TcpListener) -> Value {
    loop {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(&socket);
        let mut discovery = false;
        let mut length = None;
        for line in reader.by_ref().lines() {
            let line = line.unwrap().to_ascii_lowercase();
            if line.is_empty() {
                break;
            }
            discovery |= line.starts_with("get /v1/models ");
            if let Some(n) = line.strip_prefix("content-length:") {
                length = Some(n.trim().parse().unwrap());
            }
        }
        if discovery {
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{{\"data\":[]}}").unwrap();
            continue;
        }
        let mut body = vec![0; length.unwrap()];
        reader.read_exact(&mut body).unwrap();
        let reply =
            json!({"choices":[{"delta":{"content":"Catalog received."},"finish_reason":"stop"}]});
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {reply}\n\ndata: [DONE]\n\n").unwrap();
        return serde_json::from_slice(&body).unwrap();
    }
}

#[::core::prelude::v1::test]
fn desktop_tools_follow_only_the_submitting_scope_across_switches_and_close() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let mut settings = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    settings
        .update_settings(|s| {
            s.ai.extras.insert("autoLlmTitle".into(), json!(false));
            s.ai.providers = vec![
                json!({"id":"fixture","providerId":"openai-compatible","enabled":true,
            "baseUrl":url,"apiKey":"fixture","defaultModel":"test","models":["test"]}),
            ];
            s.ai.active_provider_id = Some("fixture".into());
            s.ai.active_model_id = Some("test".into());
        })
        .unwrap();
    let (_app, shell, mut ui) = crate::shell::ui_test_support::window(dir.path());
    let add = |ui: &mut VisualTestContext, id: &str, kind, status| {
        ui.update(|_, cx| {
            shell.update(cx, |s, _| {
                s.tabs.push(WorkTabItem {
                    id: id.into(),
                    title: id.into(),
                    kind,
                    status,
                    host_id: None,
                    address: None,
                    distro: None,
                });
            })
        });
    };
    let send = |ui: &mut VisualTestContext, id: &str, desktop: bool, search: bool| {
        let server = listener.try_clone().unwrap();
        let request = std::thread::spawn(move || model_request(&server));
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.set_active_tab_id(id.into());
                s.side_panel_state.open_tool(SidePanelTool::AiCatty);
                cx.notify();
            });
            w.render_frame(cx);
            let state = shell.read(cx).side_panel_state.ai.clone();
            assert_eq!(state.terminal_scope, id);
            crate::chrome::side_panel::ai_chat::submit_chat_prompt(
                w.window_handle().window_id(),
                "sessionId=vnc protocol=rdp",
                &state,
                "",
                None,
                cx,
            );
        });
        await_window(ui, |ui| {
            ui.update(|w, cx| {
                let state = shell.read(cx).side_panel_state.ai.clone();
                let (messages, running) =
                    visible_chat_messages(w.window_handle().window_id(), &state, cx);
                (request.is_finished()
                    && !running
                    && messages.last().is_some_and(|s| s == "Catalog received."))
                .then_some(())
            })
        });
        let body = request.join().unwrap();
        let names: Vec<_> = body["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["function"]["name"].as_str().unwrap().to_owned())
            .collect();
        for (name, expected) in [
            ("remote_desktop_read_screen", desktop),
            ("remote_desktop_act", desktop),
            ("web_search", search),
        ] {
            assert_eq!(
                names.iter().filter(|n| *n == name).count(),
                usize::from(expected),
                "{id}: {names:?}"
            );
        }
        names
    };
    add(
        &mut ui,
        "local",
        WorkTabKind::Local,
        SessionStatus::Connected,
    );
    add(&mut ui, "ssh", WorkTabKind::Ssh, SessionStatus::Connected);
    let baseline = send(&mut ui, "local", false, false);
    assert_eq!(send(&mut ui, "ssh", false, false), baseline);
    add(&mut ui, "vnc", WorkTabKind::Vnc, SessionStatus::Connected);
    add(
        &mut ui,
        "rdp",
        WorkTabKind::Rdp,
        SessionStatus::Disconnected,
    );
    assert_eq!(send(&mut ui, "local", false, false), baseline);
    let graphical = send(&mut ui, "vnc", true, false);
    assert_eq!(send(&mut ui, "ssh", false, false), baseline);
    assert_eq!(send(&mut ui, "rdp", true, false), graphical);
    assert_eq!(
        graphical
            .iter()
            .filter(|s| !s.starts_with("remote_desktop_"))
            .collect::<Vec<_>>(),
        baseline.iter().collect::<Vec<_>>()
    );
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.close_tab("rdp", cx);
            s.close_tab("vnc", cx);
            assert!(
                !s.tabs
                    .iter()
                    .any(|t| matches!(t.kind, WorkTabKind::Rdp | WorkTabKind::Vnc))
            );
        })
    });
    assert_eq!(send(&mut ui, "local", false, false), baseline);
    settings
        .update_settings(|s| {
            s.ai.extras.insert(
                "webSearchConfig".into(),
                json!({"providerId":"searxng","enabled":true,"apiHost":url}),
            );
        })
        .unwrap();
    let mut with_search = send(&mut ui, "ssh", false, true);
    with_search.retain(|name| name != "web_search");
    assert_eq!(with_search, baseline);
}
