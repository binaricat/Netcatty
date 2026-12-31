use super::*;

#[::core::prelude::v1::test]
fn catty_prompt_tracks_requested_scope_instead_of_active_tab() {
    use netcatty_transport::ai::system_prompt::{build_system_prompt, TRAILING_SAFETY_REMINDER};
    use netcatty_transport::types::AiPermissionMode as Mode;

    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
    ui.update(|_, cx| {
        let bridge = shell.update(cx, |s, _| {
            for (id, label) in [("requested", "Synthetic label"), ("active", "Unrelated label")] {
                s.tabs.push(WorkTabItem {
                    id: id.into(), title: label.into(), kind: WorkTabKind::Local,
                    distro: None, host_id: None, address: None, status: SessionStatus::Disconnected,
                });
            }
            s.set_active_tab_id("active".into());
            s.side_panel_state.ai.read_tools.clone().unwrap()
        });
        for (mode, name) in [(Mode::Observer, "observer"), (Mode::Confirm, "confirm"), (Mode::Auto, "auto")] {
            let context = bridge.system_prompt_context("requested", mode, cx).unwrap();
            let prompt = build_system_prompt(&context);
            assert!(prompt.contains("single terminal session: **Synthetic label**"));
            assert!(prompt.contains("`sess-requested`"));
            assert!(prompt.contains("status: disconnected"));
            assert!(prompt.contains(&format!("You are in **{name}** mode")));
            assert!(!prompt.contains("Unrelated label") && !prompt.contains("`sess-active`"));
            assert!(prompt.ends_with(TRAILING_SAFETY_REMINDER));
        }
        let global = bridge.system_prompt_context("", Mode::Observer, cx).unwrap();
        let prompt = build_system_prompt(&global);
        assert!(prompt.contains("never infer a target from the active tab"));
        assert!(global.hosts.is_empty());
    });
}

#[::core::prelude::v1::test]
fn ai_permission_selector_syncs_settings_window_and_reopened_chat() {
    use crate::shell::ui_test_support::{click, scroll_click, window};
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(dir.path());
    let settings_handle = main.update(|w, cx| {
        let settings = shell.update(cx, |shell, cx| {
            shell.tabs.push(WorkTabItem {
                id: "mode-local".into(),
                title: "Local".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Disconnected,
            });
            shell.set_active_tab_id("mode-local".into());
            shell.side_panel_state.open_tool(SidePanelTool::AiCatty);
            shell.open_settings(w, cx);
            cx.notify();
            shell.settings_window(cx).unwrap()
        });
        w.render_frame(cx);
        settings
    });
    let mut settings = VisualTestContext::from_window(settings_handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    click(&mut settings, "settings-tab-ai");
    scroll_click(&mut settings, "settings-ai-subtabs-safety");
    assert_eq!(
        settings
            .debug_bounds("ai-permission-mode")
            .unwrap()
            .size
            .width,
        px(256.)
    );
    click(&mut main, "ai-perm");
    assert_eq!(
        main.debug_bounds("ai-permission-menu").unwrap().size.width,
        px(200.)
    );
    click(&mut main, "ai-perm");
    assert!(main.debug_bounds("ai-permission-menu").is_none());
    click(&mut main, "ai-perm");
    click(&mut main, "ai-permission-observer");
    assert!(main.debug_bounds("ai-permission-menu").is_none());
    let persisted = || {
        SettingsRuntime::open_in_dir(dir.path().into())
            .unwrap()
            .settings()
            .ai
            .global_permission_mode
            .clone()
    };
    assert_eq!(persisted(), "observer");
    settings.update(|w, cx| {
        w.render_frame(cx);
        let root = w.root::<gpui_kit::base::Root>().unwrap().unwrap();
        let view = root
            .read(cx)
            .view()
            .clone()
            .downcast::<crate::chrome::settings::SettingsWindowView>()
            .unwrap();
        assert_eq!(
            view.read(cx).state.ai_permission_mode,
            AiPermissionMode::Observer
        );
    });
    scroll_click(&mut settings, "ai-permission-mode");
    scroll_click(&mut settings, "ai-permission-mode-popover-option-1");
    assert_eq!(persisted(), "confirm");
    main.update(|_, cx| {
        assert_eq!(
            shell.read(cx).side_panel_state.ai.permission_mode,
            AiPermissionMode::Confirm
        )
    });
    let (_fresh, reopened, mut second) = window(dir.path());
    second.update(|_, cx| {
        assert_eq!(
            reopened.read(cx).side_panel_state.ai.permission_mode,
            AiPermissionMode::Confirm
        )
    });
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn ai_workspace_initial_view_prefers_its_members_and_leaves_foreign_chats_in_history() {
    use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
    use crate::shell::ui_test_support::{click, window};
    use netcatty_transport::LocalPtyConfig;
    const MAP: &str = "netcatty_ai_active_session_map_v1";
    for (initial, with_members, focus, expected) in [
        (
            json!({"workspace:split":"split-chat","terminal:right":"left-chat","terminal:closed":null}),
            true,
            "right",
            Some("split-chat"),
        ),
        (
            json!({"terminal:right":"right-chat","terminal:left":"left-chat","terminal:closed":null}),
            true,
            "left",
            Some("left-chat"),
        ),
        (
            json!({"terminal:right":"right-chat","terminal:left":"left-chat","terminal:closed":null}),
            true,
            "right",
            Some("right-chat"),
        ),
        (json!({"terminal:closed":null}), true, "right", Some("left-chat")),
        (json!({"terminal:closed":null}), false, "right", None),
    ] {
        let dir = tempfile::tempdir().unwrap();
        SettingsRuntime::open_in_dir(dir.path().into())
            .unwrap()
            .update_local_ui::<Value>(MAP, |stored| *stored = initial.clone())
            .unwrap();
        let store = ChatSessionStore::new(dir.path().into());
        for (id, kind, target, time) in [
            ("foreign", "workspace", "elsewhere", 1000),
            ("split-chat", "workspace", "split", 30),
            ("left-chat", "terminal", "left", 120),
            ("right-chat", "terminal", "right", 15),
        ] {
            if id != "foreign" && !with_members {
                continue;
            }
            store.save(json!({"id":id,"agentId":"catty","title":id,
                "scope":{"type":kind,"targetId":target},"updatedAt":time,
                "messages":[{"id":format!("{id}-message"),"role":"user","timestamp":time,"content":id}]}),None).unwrap();
        }
        let (_, shell, mut ui) = window(dir.path());
        let launch = || {
            TerminalLaunchSpec::Local(LocalPtyConfig {
                program: Some("/bin/cat".into()),
                ..Default::default()
            })
        };
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.tabs.push(WorkTabItem {
                    id: "split".into(),
                    title: "Split".into(),
                    kind: WorkTabKind::Local,
                    distro: None,
                    host_id: None,
                    address: None,
                    status: SessionStatus::Connected,
                });
                s.workspace_controller.open_workspace_session(
                    "split",
                    "left",
                    "Left",
                    "local",
                    launch(),
                    None,
                    TerminalConfig::default(),
                    cx,
                );
                s.workspace_controller
                    .split_focused_pane(
                        "split",
                        "right",
                        "Right",
                        "local",
                        launch(),
                        netcatty_terminal::SplitDirection::Horizontal,
                        None,
                        TerminalConfig::default(),
                        cx,
                    )
                    .unwrap();
                // Splitting preserves the source pane's focus until the user changes it.
                let workspace = s.workspace_controller.get_workspace("split").unwrap();
                assert_eq!(workspace.read(cx).focused_session_id, "left");
                if focus == "right" {
                    workspace.update(cx, |ws, cx| ws.set_focused(focus.into(), cx));
                }
                assert_eq!(workspace.read(cx).focused_session_id, focus);
                s.set_active_tab_id("split".into());
                s.side_panel_state.open_tool(SidePanelTool::AiCatty);
                cx.notify();
            });
            w.render_frame(cx);
        });
        await_window(&mut ui, |ui| ui.debug_bounds("ai-composer-shell"));
        let read = |ui: &mut VisualTestContext| {
            ui.update(|window, cx| {
                let state = shell.read(cx).side_panel_state.ai.clone();
                visible_chat_messages(window.window_handle().window_id(), &state, cx).0
            })
        };
        assert_eq!(
            read(&mut ui),
            expected.into_iter().collect::<Vec<_>>(),
            "{initial}"
        );
        click(&mut ui, "ai-header-history");
        click(&mut ui, "ai-history-row-0");
        assert_eq!(read(&mut ui).len(), 1);
        let saved: Value = SettingsRuntime::open_in_dir(dir.path().into())
            .unwrap()
            .local_ui(MAP)
            .unwrap();
        assert!(saved.as_object().unwrap().contains_key("terminal:closed"));
        assert!(saved["workspace:split"].is_string());
        if initial["terminal:right"].is_string() {
            assert_eq!(saved["terminal:right"], initial["terminal:right"]);
        }
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.workspace_controller.close_workspace("split", cx)
            })
        });
    }
}

#[::core::prelude::v1::test]
fn ai_input_resize_preserves_pointer_height_keyboard_steps_and_double_click_reset() {
    use crate::shell::ui_test_support::{click, window};
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(dir.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "resize-chat".into(),
                title: "Resize".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Disconnected,
            });
            s.set_active_tab_id("resize-chat".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });
    let measure = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        ui.debug_bounds("ai-input-shell-bounds")
            .unwrap()
            .size
            .height
    };
    let initial = measure(&mut ui);
    assert_eq!(initial, px(130.), "natural input height from the original window");
    assert_eq!(ui.debug_bounds("ai-resize").unwrap().size.height, px(8.));
    click(&mut ui, "ai-resize");
    ui.update(|w, cx| w.press("up", cx));
    assert_eq!(measure(&mut ui), initial + px(16.));
    ui.update(|w, cx| w.press("down", cx));
    assert_eq!(measure(&mut ui), initial);
    let start = ui.debug_bounds("ai-resize").unwrap().center();
    ui.simulate_event(MouseDownEvent {
        position: start,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    for n in [8., 32., 70.] {
        ui.simulate_event(MouseMoveEvent {
            position: start - point(px(0.), px(n)),
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    }
    let end = start - point(px(0.), px(70.));
    ui.simulate_event(MouseUpEvent {
        position: end,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    assert_eq!(measure(&mut ui), initial + px(70.));
    let handle = ui.debug_bounds("ai-resize").unwrap().center();
    ui.simulate_event(MouseDownEvent {
        position: handle,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    ui.simulate_event(MouseUpEvent {
        position: handle,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    assert_eq!(measure(&mut ui), initial);
    let (handle, viewport) = ui.update(|w, _| (w.window_handle(), w.viewport_size()));
    let press_repeatedly = |ui: &mut VisualTestContext, key: &str| {
        for _ in 0..24 {
            ui.update(|w, cx| {
                w.press(key, cx);
                w.render_frame(cx);
            });
        }
    };
    press_repeatedly(&mut ui, "up");
    assert_eq!(measure(&mut ui), px(420.));
    app.simulate_window_resize(handle, size(viewport.width, px(350.)));
    let clamped = measure(&mut ui);
    assert!(
        (px(112.)..px(238.)).contains(&clamped),
        "short window height {clamped:?}"
    );
    app.simulate_window_resize(handle, viewport);
    assert_eq!(measure(&mut ui), px(420.));
    press_repeatedly(&mut ui, "down");
    assert_eq!(measure(&mut ui), px(112.));
    let switch = |ui: &mut VisualTestContext, target: &str| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                if !s.tabs.iter().any(|tab| tab.id == target) {
                    s.tabs.push(WorkTabItem {
                        id:target.into(), title:target.into(), kind:WorkTabKind::Local,
                        distro:None,host_id:None,address:None,status:SessionStatus::Disconnected,
                    });
                }
                s.set_active_tab_id(target.to_string());
                s.side_panel_state.open_tool(SidePanelTool::AiCatty);
                cx.notify();
            });
            w.render_frame(cx);
        });
    };
    click(&mut ui, "ai-attach");
    assert!(ui.debug_bounds("sp-ai-att-files").is_some());
    switch(&mut ui, "resize-second");
    assert!(ui.debug_bounds("sp-ai-att-files").is_none(), "the previous terminal's menu is still open");
    assert_eq!(measure(&mut ui), initial, "a new terminal inherited another input's height");
    click(&mut ui, "ai-resize");
    ui.update(|w, cx| w.press("up",cx));
    assert_eq!(measure(&mut ui), initial + px(16.));
    switch(&mut ui, "resize-chat");
    assert!(ui.debug_bounds("sp-ai-att-files").is_none(), "returning reopened a parked menu");
    assert_eq!(measure(&mut ui), px(112.), "returning to a terminal lost its chosen height");
    switch(&mut ui, "resize-second");
    assert_eq!(measure(&mut ui), initial + px(16.));
    ui.update(|w,cx| {
        shell.update(cx,|s,cx| {s.side_panel_state.toggle_tool_from_external_trigger(SidePanelTool::AiCatty);cx.notify();});
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("ai-input-shell-bounds").is_none());
    switch(&mut ui,"resize-second");
    assert_eq!(measure(&mut ui), initial + px(16.), "parking the visible chat lost its chosen height");
    click(&mut ui,"ai-header-history");
    assert!(ui.debug_bounds("ai-input-shell-bounds").is_none());
    click(&mut ui,"ai-header-history");
    assert_eq!(measure(&mut ui), initial, "closing history remounts the original input");

}

#[::core::prelude::v1::test]
fn ai_two_simultaneous_chats_preserve_background_reply_and_stop_only_selected_chat() {
    use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
    use crate::shell::ui_test_support::{click, window};
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (gate_a, wait_a) = mpsc::channel();
    let (gate_b, wait_b) = mpsc::channel();
    let (gate_c, wait_c) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let mut workers = Vec::new();
        for (name, route, model, gate) in [
            ("Alpha", "a", "alpha-model", wait_a),
            ("Bravo", "b", "beta-model", wait_b),
            ("Follow-up", "b", "beta-model", wait_c),
        ] {
            loop {
                let (mut socket, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(socket.try_clone().unwrap());
                let mut request_line = String::new();
                reader.read_line(&mut request_line).unwrap();
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    assert!(reader.read_line(&mut line).unwrap() > 0);
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                }
                if request_line.starts_with("GET ") {
                    let model = if request_line.contains("/a/") {
                        "alpha-model"
                    } else {
                        "beta-model"
                    };
                    let catalog = json!({"data":[{"id":model}]}).to_string();
                    write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{catalog}",catalog.len()).unwrap();
                    continue;
                }
                assert!(
                    request_line.starts_with(&format!("POST /v1/{route}/chat/completions ")),
                    "{name}: {request_line}"
                );
                let mut bytes = vec![0; length];
                reader.read_exact(&mut bytes).unwrap();
                let request: Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(request["model"], model);
                let messages = request["messages"].as_array().unwrap();
                assert_eq!(messages.last().unwrap()["content"], name);
                if name == "Follow-up" {
                    let history: Vec<_> = messages
                        .iter()
                        .filter(|row| row["role"] != "system")
                        .map(|row| row["content"].as_str().unwrap())
                        .collect();
                    assert_eq!(history, ["Alpha", "Alpha partial", "Follow-up"]);
                }
                workers.push(std::thread::spawn(move||{
                    let delta=|text:&str|format!("data: {}\n\n",json!({"choices":[{"delta":{"content":text}}]}));
                    write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{}",delta(&format!("{name} partial"))).unwrap();
                    socket.flush().unwrap();
                    if gate.recv_timeout(Duration::from_secs(25)).is_ok(){
                        let _=write!(socket,"{}data: [DONE]\n\n",delta(" completed"));
                    }
                }));
                break;
            }
        }
        for worker in workers {
            worker.join().unwrap();
        }
    });
    SettingsRuntime::open_in_dir(dir.path().into()).unwrap().update_settings(|s|{
        s.ai.extras.insert("autoLlmTitle".into(), json!(false));
        s.ai.providers=vec![
            json!({"id":"first","providerId":"custom","name":"First","enabled":true,"apiKey":"fixture","baseUrl":format!("{url}/a"),"defaultModel":"alpha-model","models":["alpha-model"]}),
            json!({"id":"second","providerId":"openrouter","name":"Second","enabled":true,"apiKey":"fixture","baseUrl":format!("{url}/b"),"defaultModel":"beta-model","models":["beta-model"]})];
        s.ai.active_provider_id=Some("first".into());s.ai.active_model_id=Some("alpha-model".into());
    }).unwrap();
    let (_, shell, mut ui) = window(dir.path());
    let key = ui.update(|w, cx| {
        let key = shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "same-terminal".into(),
                title: "Local".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Disconnected,
            });
            s.set_active_tab_id("same-terminal".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
            composer_input_key(&s.side_panel_state.ai, "same-terminal")
        });
        w.render_frame(cx);
        key
    });
    let send = |ui: &mut VisualTestContext, name: &str| {
        ui.update(|w, cx| {
            UiInputRegistry::focus(&key, w, cx);
            w.input(name, cx);
            let enter = match name { "Alpha" => "alt-enter", "Bravo" => "ctrl-enter", _ => "enter" };
            w.press(enter, cx);
        });
    };
    let verify = |ui: &mut VisualTestContext, name: &str, answer: &str, was_running: bool| {
        await_window(ui, |ui| {
            ui.update(|window, cx| {
                let state = shell.read(cx).side_panel_state.ai.clone();
                let (messages, running) = visible_chat_messages(window.window_handle().window_id(), &state, cx);
                (messages == [name, answer] && running == was_running).then_some(())
            })
        });
    };
    let choose = |ui: &mut VisualTestContext, name: &str| {
        click(ui, "ai-header-history");
        click(ui, "ai-history-search");
        ui.update(|w, cx| w.input(name, cx));
        await_window(ui, |ui| {
            (ui.debug_bounds("ai-history-row-0").is_some()
                && ui.debug_bounds("ai-history-row-1").is_none())
            .then_some(())
        });
        click(ui, "ai-history-row-0");
    };
    send(&mut ui, "Alpha");
    verify(&mut ui, "Alpha", "Alpha partial", true);
    click(&mut ui, "ai-header-new-chat");
    click(&mut ui, "ai-model");
    // The asynchronous catalog can change the height of this bottom-anchored menu.
    // Click the provider switch at its final position once the initial list is ready.
    await_window(&mut ui, |u| {
        (u.debug_bounds("ai-model-loading").is_none() && u.debug_bounds("ai-model-all-0").is_some())
            .then(|| u.debug_bounds("ai-model-providers")).flatten()
    });
    click(&mut ui, "ai-model-providers");
    await_window(&mut ui, |u| u.debug_bounds("ai-model-provider-second"));
    click(&mut ui, "ai-model-provider-second");
    await_window(&mut ui, |u| u.debug_bounds("ai-model-scroll-list"));
    ui.update(|w, cx| w.input("beta-model", cx));
    await_window(&mut ui, |u| u.debug_bounds("ai-model-all-0"));
    click(&mut ui, "ai-model-all-0");
    send(&mut ui, "Bravo");
    verify(&mut ui, "Bravo", "Bravo partial", true);
    // Neither provider has finished: the search must include the text already on
    // screen in both the active and background chat before the vault saves it.
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-search");
    ui.update(|w,cx|w.input("partial",cx));
    await_window(&mut ui,|u|u.debug_bounds("ai-history-row-1"));
    assert!(ui.debug_bounds("ai-history-row-2").is_none());
    click(&mut ui,"ai-header-history");
    choose(&mut ui, "Alpha");
    verify(&mut ui, "Alpha", "Alpha partial", true);
    click(&mut ui, "ai-stop");
    verify(&mut ui, "Alpha", "Alpha partial", false);
    gate_a.send(()).unwrap();
    gate_b.send(()).unwrap();
    let store = ChatSessionStore::new(dir.path().into());
    await_window(&mut ui, |_| {
        store
            .read()
            .ok()?
            .into_iter()
            .find(|s| s["messages"][1]["content"] == "Bravo partial completed")
    });
    verify(&mut ui, "Alpha", "Alpha partial", false);
    choose(&mut ui, "Bravo");
    verify(&mut ui, "Bravo", "Bravo partial completed", false);
    choose(&mut ui, "Alpha");
    send(&mut ui, "Follow-up");
    await_window(&mut ui, |u| {
        u.update(|window, cx| {
            let state = shell.read(cx).side_panel_state.ai.clone();
            let (messages, running) = visible_chat_messages(window.window_handle().window_id(), &state, cx);
            (running
                && messages
                    .last()
                    .is_some_and(|text| text == "Follow-up partial"))
            .then_some(())
        })
    });
    ui.update(|w, cx| {
        UiInputRegistry::focus(&key, w, cx);
        w.input("/stop", cx);
    });
    await_window(&mut ui, |u| u.debug_bounds("ai-slash-stop"));
    click(&mut ui, "ai-slash-stop");
    gate_c.send(()).unwrap();
    server.join().unwrap();
    let records = store.read().unwrap();
    assert_eq!(records.len(), 2);
    let alpha = records
        .iter()
        .find(|s| s["messages"][0]["content"] == "Alpha")
        .unwrap();
    let bravo = records
        .iter()
        .find(|s| s["messages"][0]["content"] == "Bravo")
        .unwrap();
    assert_eq!(alpha["messages"][1]["model"], "alpha-model");
    assert_eq!(alpha["messages"][1]["providerId"], "custom");
    assert_eq!(alpha["messages"][1]["content"], "Alpha partial");
    assert_eq!(bravo["messages"][1]["model"], "beta-model");
    assert_eq!(bravo["messages"][1]["providerId"], "openrouter");
    assert_eq!(alpha["messages"][3]["model"], "beta-model");
    assert_eq!(alpha["messages"][3]["providerId"], "openrouter");
    assert_eq!(alpha["messages"][3]["content"], "Follow-up partial");
    let (fresh_app, reopened, mut fresh) = window(dir.path());
    fresh.update(|w, cx| {
        reopened.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "same-terminal".into(),
                title: "Terminal".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Disconnected,
            });
            s.set_active_tab_id("same-terminal".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx)
    });
    choose(&mut fresh, "Alpha");
    fresh.update(|window, cx| {
        let state = reopened.read(cx).side_panel_state.ai.clone();
        let (messages, running) = visible_chat_messages(window.window_handle().window_id(), &state, cx);
        assert!(!running);
        assert_eq!(
            messages,
            ["Alpha", "Alpha partial", "Follow-up", "Follow-up partial"]
        );
    });
    click(&mut fresh, "ai-header-export");
    click(&mut fresh, "ai-export-md");
    let output = dir.path().join("two-models.md");
    assert!(fresh_app.did_prompt_for_new_path());
    fresh_app.simulate_new_path_selection(|_| Some(output.clone()));
    let saved = await_window(&mut fresh, |_| std::fs::read_to_string(&output).ok());
    assert!(saved.contains("(alpha-model)") && saved.contains("(beta-model)"));
    assert!(saved.contains("Follow-up partial") && !saved.contains("Follow-up partial completed"));
}

#[::core::prelude::v1::test]
fn ai_anthropic_reopen_replays_with_original_model_and_recovers_rejected_signature() {
    use crate::shell::ui_test_support::{click, window};
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let (sent, seen) = mpsc::channel();
    let server = std::thread::spawn(move || {
        for turn in 0..4 {
            let (mut socket, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(socket.try_clone().unwrap());
            let mut len = 0;
            loop {
                let mut line = String::new();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                if line.starts_with("POST ") {
                    assert!(line.starts_with("POST /v1/messages "));
                }
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    len = n.trim().parse().unwrap();
                }
            }
            let mut bytes = vec![0; len];
            reader.read_exact(&mut bytes).unwrap();
            sent.send(serde_json::from_slice::<Value>(&bytes).unwrap())
                .unwrap();
            if turn == 1 {
                let body = r#"{"error":{"message":"Invalid signature in thinking block. The block is bound to a different conversation."}}"#;
                write!(socket,"HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
                continue;
            }
            let mut events = Vec::new();
            if turn == 0 {
                events.extend([
                    json!({"type":"content_block_start","index":0,"content_block":{"type":"redacted_thinking","data":"sealed-fiction"}}),
                    json!({"type":"content_block_stop","index":0}),
                    json!({"type":"content_block_start","index":1,"content_block":{"type":"thinking","thinking":"","signature":""}}),
                    json!({"type":"content_block_delta","index":1,"delta":{"type":"thinking_delta","thinking":"public rationale"}}),
                    json!({"type":"content_block_delta","index":1,"delta":{"type":"signature_delta","signature":"test-signature"}}),
                    json!({"type":"content_block_stop","index":1}),
                ]);
            }
            events.extend([
                json!({"type":"content_block_delta","index":2,"delta":{"type":"text_delta","text":format!("answer {turn}")}}),
                json!({"type":"message_stop"}),
            ]);
            let body = events
                .into_iter()
                .map(|v| format!("data: {v}\n\n"))
                .collect::<String>();
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        }
    });
    let settings = |model: &str| {
        SettingsRuntime::open_in_dir(dir.path().into()).unwrap().update_settings(|s|{
        s.ai.extras.insert("autoLlmTitle".into(), json!(false));
        s.ai.providers=vec![json!({"id":"anth-fixture","providerId":"custom","style":"anthropic","name":"Local model","baseURL":base,"apiKey":"fixture","defaultModel":model,"enabled":true})];
        s.ai.active_provider_id=Some("anth-fixture".into());s.ai.active_model_id=Some(model.into());
    }).unwrap()
    };
    let open = || {
        let (app, shell, mut ui) = window(dir.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.tabs.push(WorkTabItem {
                    id: "anth-terminal".into(),
                    title: "Local".into(),
                    kind: WorkTabKind::Local,
                    distro: None,
                    host_id: None,
                    address: None,
                    status: SessionStatus::Disconnected,
                });
                s.set_active_tab_id("anth-terminal".into());
                s.side_panel_state.open_tool(SidePanelTool::AiCatty);
                cx.notify();
            });
            w.render_frame(cx);
        });
        (app, shell, ui)
    };
    let send = |ui: &mut VisualTestContext,
                shell: &Entity<NetcattyShell>,
                question: &str,
                answer: &str| {
        ui.update(|w, cx| {
            let state = shell.read(cx).side_panel_state.ai.clone();
            let key = composer_input_key(&state, &state.terminal_scope);
            UiInputRegistry::focus(&key, w, cx);
            w.input(question, cx);
            w.press("enter", cx);
        });
        await_window(ui, |u| {
            u.update(|window, cx| {
                let state = shell.read(cx).side_panel_state.ai.clone();
                let (messages, running) = visible_chat_messages(window.window_handle().window_id(), &state, cx);
                (!running && messages.last().is_some_and(|m| m == answer)).then_some(())
            })
        });
    };
    settings("claude-local");
    {
        let (_app, shell, mut ui) = open();
        send(&mut ui, &shell, "first", "answer 0");
        let first = seen.recv().unwrap();
        assert_eq!(
            first["messages"][0]["content"],
            json!([{"type":"text","text":"first"}])
        );
    }
    let records =
        crate::runtime::vault_runtime::chat_sessions::ChatSessionStore::new(dir.path().into())
            .read()
            .unwrap();
    let meta = &records[0]["messages"][1]["providerContinuation"];
    assert_eq!(
        meta["source"],
        json!({"providerType":"custom","providerConfigId":"anth-fixture","modelId":"claude-local"})
    );
    assert_eq!(
        meta["reasoningParts"][0]["providerOptions"]["anthropic"]["redactedData"],
        "sealed-fiction"
    );
    // Imported messages can explicitly null the newer field while carrying
    // legacy attachment metadata. The next request must omit old bytes and
    // unavailable local details and keep the original note identity.
    let mut imported = records[0].clone();
    imported["messages"][0]["attachments"] = Value::Null;
    imported["messages"][0]["images"] = json!([
        {"vaultNoteId":"n","mediaType":"text/markdown"},
        {"mediaType":"application/pdf","contentUnavailable":true,"filePath":"/fixture/hidden.pdf"},
        {"terminalSelection":true,"mediaType":"text/plain","lineCount":1,
            "previewText":format!("{}{}", "x".repeat(116),"😀 中文 ".repeat(12)), "base64Data":"dGV4dA=="},
        {"terminalSelection":true,"mediaType":"text/plain","contentUnavailable":true,"previewText":"hidden excerpt","base64Data":""}
    ]);
    crate::runtime::vault_runtime::chat_sessions::ChatSessionStore::new(dir.path().into())
        .save(imported, Some(&records[0])).unwrap();
    {
        let (_app, shell, mut ui) = open();
        click(&mut ui, "ai-header-history");
        click(&mut ui, "ai-history-row-0");
        send(&mut ui, &shell, "next", "answer 2");
        let original = seen.recv().unwrap();
        let retry = seen.recv().unwrap();
        let reference_history = r#"[Vault note references: [{"noteId":"n"}]]
Use vault_notes_get with each exact noteId to read the latest content before summarizing or editing. If unavailable, report that instead of choosing another note.

first

[Historical file attachment omitted from replay: mediaType=application/pdf, content unavailable on this device]

[Historical terminal selection omitted from replay: filename=terminal-selection-2.log, lines=1, preview=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx..., 8 base64 chars]

[Historical terminal selection omitted from replay: filename=terminal-selection-3.log, content unavailable on this device]"#;
        assert_eq!(original["messages"][0]["content"],json!([{"type":"text","text":reference_history}]));
        assert_eq!(retry["messages"][0],original["messages"][0]);
        let blocks = json!([
            {"type":"redacted_thinking","data":"sealed-fiction"},
            {"type":"thinking","thinking":"public rationale","signature":"test-signature"},
            {"type":"text","text":"answer 0"}
        ]);
        assert_eq!(original["messages"][1]["content"], blocks);
        assert_eq!(
            retry["messages"][1]["content"],
            json!([blocks[0], blocks[2]])
        );
        assert_eq!(original["messages"][2], retry["messages"][2]);
    }
    settings("different-model");
    let (_app, shell, mut ui) = open();
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-row-0");
    send(&mut ui, &shell, "again", "answer 3");
    let switched = seen.recv().unwrap();
    assert_eq!(switched["model"], "different-model");
    for private in ["test-signature", "sealed-fiction", "public rationale"] {
        assert!(!switched.to_string().contains(private));
    }
    server.join().unwrap();
}

#[::core::prelude::v1::test]
fn ai_midstream_provider_error_preserves_partial_reply_shows_retry_hint_and_reopens() {
    use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
    use crate::shell::ui_test_support::click;
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(socket.try_clone().unwrap());
        let mut size = 0;
        loop {
            let mut line = String::new();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            if line == "\r\n" {
                break;
            }
            if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                size = n.trim().parse().unwrap();
            }
        }
        let mut body = vec![0; size];
        reader.read_exact(&mut body).unwrap();
        let req: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            req["messages"].as_array().unwrap().last().unwrap()["content"],
            "interrupted"
        );
        let diagnostic = format!(
            "HTTP 503: {}\n网关暂时不可用 https://example.invalid/path?token=private-fixture",
            "Unavailable".repeat(20)
        );
        let fault = json!({"error":{"code":503,"message":diagnostic}});
        let events = format!(
            "{}data: {fault}\n\n{}",
            ": keepalive\r\n\r\ndata: {\"choices\":[{\r\ndata: \"delta\":{\"content\":\"partial answer\"}}]}\r\n\r\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"; recovered tail\"}}]}\n\n"
        );
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{events}", events.len()).unwrap();
    });
    SettingsRuntime::open_in_dir(dir.path().into()).unwrap().update_settings(|s| {
        s.ai.extras.insert("autoLlmTitle".into(), json!(false));
        s.ai.providers=vec![json!({"id":"fixture","providerId":"openai-compatible","enabled":true,"baseUrl":base,"apiKey":"fixture","defaultModel":"fixture-model"})];
        s.ai.active_provider_id=Some("fixture".into());
        s.ai.active_model_id=Some("fixture-model".into());
    }).unwrap();
    let open = || {
        #[cfg(target_os = "macos")]
        let (app, shell, mut ui) = crate::shell::ui_test_support::window_with_app(
            dir.path(),
            TestAppContext::build_with_text_system(
                gpui_kit::TestDispatcher::new(0),
                None,
                Arc::new(gpui_apple::AppleTextSystem::new()),
            ),
        );
        #[cfg(not(target_os = "macos"))]
        let (app, shell, mut ui) = crate::shell::ui_test_support::window(dir.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.tabs.push(WorkTabItem {
                    id: "fault-local".into(),
                    title: "Local".into(),
                    kind: WorkTabKind::Local,
                    distro: None,
                    host_id: None,
                    address: None,
                    status: SessionStatus::Disconnected,
                });
                s.set_active_tab_id("fault-local".into());
                s.side_panel_state.open_tool(SidePanelTool::AiCatty);
                cx.notify();
            });
            w.render_frame(cx);
        });
        (app, shell, ui)
    };
    {
        let (_app, shell, mut ui) = open();
        ui.update(|w, cx| {
            let state = shell.read(cx).side_panel_state.ai.clone();
            let key = composer_input_key(&state, &state.terminal_scope);
            UiInputRegistry::focus(&key, w, cx);
            w.input("interrupted", cx);
            w.press("enter", cx);
        });
        await_window(&mut ui, |u| u.debug_bounds("ai-error-retry-hint"));
        let handle = ui.update(|w, _| w.window_handle());
        _app.simulate_window_resize(handle, size(px(970.), px(390.)));
        let mut text_heights = Vec::new();
        for width in [320., 480.] {
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.side_panel_state.panel_width = width;
                    cx.notify();
                });
                w.render_frame(cx);
            });
            let mut b = |id| ui.debug_bounds(id).unwrap();
            let (banner, icon, text, hint) = (
                b("ai-error-banner"),
                b("ai-error-icon"),
                b("ai-error-text"),
                b("ai-error-retry-hint"),
            );
            assert!((text.left() - icon.right() - px(8.)).abs() <= px(1.));
            assert!((text.right() - banner.right() + px(13.)).abs() <= px(1.));
            assert!(
                hint.top() >= text.bottom() + px(3.) && banner.bottom() >= hint.bottom() + px(8.)
            );
            assert_eq!(icon.size.width, px(16.));
            assert!(
                text.size.height >= px(60.),
                "long diagnostic did not wrap at {width}: {text:?}"
            );
            assert!(b("ai-input-footer").bottom() <= px(390.));
            text_heights.push(text.size.height);
        }
        assert!(text_heights[0] > text_heights[1], "{text_heights:?}");
    }
    server.join().unwrap();
    let rows = ChatSessionStore::new(dir.path().into()).read().unwrap();
    let messages = rows[0]["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[1]["content"], "partial answer; recovered tail");
    assert!(messages[1].get("errorInfo").is_none());
    let error = &messages[2]["errorInfo"];
    assert_eq!(error["type"], "network");
    assert_eq!(error["retryable"], true);
    assert!(error["message"]
        .as_str()
        .unwrap()
        .contains("AI gateway error (HTTP 503)"));
    assert!(error["message"]
        .as_str()
        .unwrap()
        .ends_with("<url-redacted>"));
    assert!(!rows[0].to_string().contains("private-fixture"));
    let (_app, shell, mut ui) = open();
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-row-0");
    await_window(&mut ui, |u| u.debug_bounds("ai-error-retry-hint"));
    ui.update(|window, cx| {
        let state = shell.read(cx).side_panel_state.ai.clone();
        assert_eq!(
            visible_chat_messages(window.window_handle().window_id(), &state, cx),
            (
                vec!["interrupted".into(), "partial answer; recovered tail".into(), String::new()],
                false
            )
        );
    });
}

#[::core::prelude::v1::test]
fn ai_tool_history_keeps_failed_results_interrupted_calls_and_original_message_order() {
    use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
    use crate::shell::ui_test_support::{click, window};
    let dir = tempfile::tempdir().unwrap();
    let store = ChatSessionStore::new(dir.path().into());
    let rows = json!([
        {"id":"u","role":"user","content":"inspect reports"},
        {"id":"a","role":"assistant","content":"checking","toolCalls":[
            {"id":"ok","name":"first report","arguments":{"host":"fixture"}},
            {"id":"fail","name":"second report","arguments":{"type":"fixture"}},
            {"id":"unresolved","name":"unfinished report","arguments":{}}
        ]},
        {"id":"t0","role":"tool","content":"","toolResults":[{"toolCallId":"ok","content":"{\"stdout\":\"found\"}"}]},
        {"id":"t1","role":"tool","content":"","toolResults":[{"toolCallId":"fail","isError":true,"content":"fixture failed"}]},
        {"id":"a2","role":"assistant","content":"done"}
    ]);
    store.save(json!({"id":"historical","agentId":"catty","title":"Reports","scope":{"type":"terminal","targetId":"reports"},"messages":rows}),None).unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "reports".into(),
                title: "Reports".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Disconnected,
            });
            s.set_active_tab_id("reports".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-row-0");
    assert!(ui.debug_bounds("sp-ai-tc-1-0-header").is_none());
    click(&mut ui, "sp-ai-tcgrp-1-toggle");
    click(&mut ui, "sp-ai-tc-1-0-header");
    await_window(&mut ui, |u| u.debug_bounds("sp-ai-tc-1-0-interrupted"));
    assert!(ui.debug_bounds("sp-ai-tc-1-1-header").is_none());
    click(&mut ui, "sp-ai-tcgrp-2-toggle");
    click(&mut ui, "sp-ai-tc-2-1-header");
    await_window(&mut ui, |u| u.debug_bounds("sp-ai-tc-2-1-result"));
    assert!(ui.debug_bounds("sp-ai-tc-2-1-args").is_some());
    let saved = store.read().unwrap();
    assert_eq!(saved[0]["messages"], rows);
}

#[::core::prelude::v1::test]
fn ai_iteration_limit_setting_stops_read_only_tool_loop_and_continue_resumes_same_chat() {
    use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
    use crate::shell::ui_test_support::{click, scroll_click, window};
    const SELECT_ALL: &str = if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" };
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let (out, requests) = mpsc::channel();
    let (release,stalled) = mpsc::channel();
    let server = std::thread::spawn(move || {
        for n in 0..3 {
            let (mut socket, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(socket.try_clone().unwrap());
            let mut len = 0;
            loop {
                let mut line = String::new();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
            }
            let mut bytes = vec![0; len];
            reader.read_exact(&mut bytes).unwrap();
            out.send(serde_json::from_slice::<Value>(&bytes).unwrap())
                .unwrap();
            if n == 2 { stalled.recv_timeout(Duration::from_secs(20)).unwrap(); break; }
            let delta = if n == 0 {
                json!({"tool_calls":[{"index":0,"id":"read","type":"function","function":{"name":"list_attachments","arguments":"{}"}}]})
            } else {
                json!({"content":"finished after continue"})
            };
            let data = format!(
                "data: {}\n\ndata: [DONE]\n\n",
                json!({"choices":[{"delta":delta}]})
            );
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}",data.len()).unwrap();
        }
    });
    SettingsRuntime::open_in_dir(dir.path().into()).unwrap().update_settings(|s|{
        s.ai.extras.insert("autoLlmTitle".into(), json!(false));
        s.ai.providers=vec![json!({"id":"loop-limit","providerId":"openai-compatible","enabled":true,"baseUrl":base,"apiKey":"fixture","defaultModel":"fixture"})];
        s.ai.active_provider_id=Some("loop-limit".into());s.ai.active_model_id=Some("fixture".into());
    }).unwrap();
    let open = || {
        let (app, shell, mut ui) = window(dir.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.tabs.push(WorkTabItem {
                    id: "limit-local".into(),
                    title: "Local".into(),
                    kind: WorkTabKind::Local,
                    distro: None,
                    host_id: None,
                    address: None,
                    status: SessionStatus::Disconnected,
                });
                s.set_active_tab_id("limit-local".into());
                s.side_panel_state.open_tool(SidePanelTool::AiCatty);
                cx.notify();
            });
            w.render_frame(cx);
        });
        (app, shell, ui)
    };
    {
        let (app, shell, mut ui) = open();
        let handle = ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_settings(w, cx);
                s.settings_window(cx).unwrap()
            })
        });
        let mut settings = VisualTestContext::from_window(handle, &app);
        settings.update(|w, cx| w.render_frame(cx));
        click(&mut settings, "settings-tab-ai");
        scroll_click(&mut settings, "settings-ai-subtabs-safety");
        scroll_click(&mut settings, "ai-response-idle");
        assert_eq!(settings.debug_bounds("ai-response-idle").unwrap().size.width,px(80.));
        settings.update(|w,cx| { w.press(SELECT_ALL,cx); w.input("1",cx); });
        await_window(&mut settings, |_| (SettingsRuntime::open_in_dir(dir.path().into()).ok()?.settings().ai.response_idle_seconds()==1).then_some(()));
        assert_eq!(
            SettingsRuntime::open_in_dir(dir.path().into()).unwrap().settings().ai.max_iterations,
            crate::chrome::settings::DEFAULT_AI_MAX_ITERATIONS
        );
        scroll_click(&mut settings,"ai-output-cap");
        assert_eq!(settings.debug_bounds("ai-output-cap").unwrap().size.width,px(96.));
        let limit=||SettingsRuntime::open_in_dir(dir.path().into()).unwrap().settings().ai.extras.get("toolOutputMaxChars").and_then(Value::as_u64).unwrap_or(24_000);
        settings.update(|w,cx|{ w.press(SELECT_ALL,cx); w.input("3",cx); });
        assert_eq!(limit(),24_000);
        settings.update(|w,cx|w.input("950",cx));
        await_window(&mut settings,|_|(limit()==3950).then_some(()));
        settings.update(|w,cx|{ w.press(SELECT_ALL,cx); w.input("9",cx); w.press("enter",cx); });
        await_window(&mut settings,|_|(limit()==2000).then_some(()));
        settings.update(|w,cx|w.press("up",cx));
        await_window(&mut settings,|_|(limit()==3000).then_some(()));
        settings.update(|w,cx|w.press("down",cx));
        await_window(&mut settings,|_|(limit()==2000).then_some(()));
        scroll_click(&mut settings,"ai-cmd-timeout");
        settings.update(|w,cx| {w.press(SELECT_ALL,cx);w.input("75",cx);});
        await_window(&mut settings, |_|(SettingsRuntime::open_in_dir(dir.path().into()).ok()?.settings().ai.command_timeout==75).then_some(()));
        scroll_click(&mut settings, "ai-max-iter");
        settings.update(|w, cx| {
            w.press(SELECT_ALL, cx);
            w.input("1", cx);
        });
        await_window(&mut settings, |_| {
            (SettingsRuntime::open_in_dir(dir.path().into())
                .unwrap()
                .settings()
                .ai
                .max_iterations
                == 1)
                .then_some(())
        });
        // A restored protected profile must keep the draft and avoid contacting the model
        // until it can honor the user's policy. Only a complete policy can opt out.
        let mut preferences = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        assert_eq!(preferences.settings().ai.extras["responseIdleTimeout"], 1);
        preferences.update_local_ui("netcatty_ai_privacy_v1", |v:&mut Value|*v=json!({"enabled":false})).unwrap();
        let key=ui.update(|w, cx| {
            let state = shell.read(cx).side_panel_state.ai.clone();
            let key = composer_input_key(&state, &state.terminal_scope);
            UiInputRegistry::focus(&key, w, cx);
            w.input("inspect attached list", cx);
            w.press("enter", cx);
            key
        });
        ui.update(|window,cx|{
            let state=shell.read(cx).side_panel_state.ai.clone();
            assert!(crate::chrome::side_panel::ai_chat::command_note(window.window_handle().window_id(), &state,cx).unwrap().contains("privacy"));
            assert_eq!(UiInputRegistry::value(window.window_handle().window_id(), &key,cx), "inspect attached list");
            assert!(visible_chat_messages(window.window_handle().window_id(), &state,cx).0.is_empty());
        });
        assert!(requests.try_recv().is_err());
        preferences.update_local_ui("netcatty_ai_privacy_v1",|v:&mut Value| *v=json!({"enabled":false,"redactPrivateIps":false,"cidrs":[],"patterns":[]})).unwrap();
        ui.update(|w,cx| w.press("enter",cx));
        await_window(&mut ui, |u| u.debug_bounds("ai-continue-3"));
        let first = requests.recv().unwrap();
        assert_eq!(
            first["messages"].as_array().unwrap().last().unwrap()["content"],
            "inspect attached list"
        );
        assert!(
            first["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["function"]["name"] == "list_attachments")
        );
        assert!(requests.try_recv().is_err());
    }
    let store = ChatSessionStore::new(dir.path().into());
    let records = store.read().unwrap();
    let rows = records[0]["messages"].as_array().unwrap();
    assert_eq!(rows.iter().map(|m|m["role"].as_str().unwrap()).collect::<Vec<_>>(), ["user","assistant","tool","assistant"]);
    assert_eq!(rows[1]["toolCalls"][0]["id"],"read");
    assert_eq!(rows[2]["toolResults"][0]["toolCallId"],"read");
    assert_eq!(rows[1]["executionStatus"],"completed");
    assert_eq!(rows[2]["executionStatus"],"completed");
    assert_eq!(rows[3]["iterationLimit"], 1);
    let origin = records[0]["id"].clone();
    let (_app, shell, mut ui) = open();
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-row-0");
    let key = ui.update(|w, cx| {
        let state = shell.read(cx).side_panel_state.ai.clone();
        let key = composer_input_key(&state, &state.terminal_scope);
        UiInputRegistry::focus(&key, w, cx);
        w.input("unsent", cx);
        key
    });
    click(&mut ui, "ai-continue-3");
    await_window(&mut ui, |u| {
        u.update(|window, cx| {
            let state = shell.read(cx).side_panel_state.ai.clone();
            let (rows, run) = visible_chat_messages(window.window_handle().window_id(), &state, cx);
            (!run && rows.last().is_some_and(|s| s == "finished after continue")).then_some(())
        })
    });
    let second = requests.recv().unwrap();
    let history = second["messages"].as_array().unwrap();
    let call = history
        .iter()
        .position(|m| m["tool_calls"][0]["id"] == "read")
        .expect("complete tools survive reopening the chat");
    assert_eq!(
        history[call]["tool_calls"][0]["function"]["name"],
        "list_attachments"
    );
    assert_eq!(history[call + 1]["tool_call_id"], "read");
    let actual: Value =
        serde_json::from_str(history[call + 1]["content"].as_str().unwrap()).unwrap();
    assert_eq!(actual, json!({"ok":true,"attachments":[]}));
    let expected = ui.update(|window, cx| {
        assert_eq!(UiInputRegistry::value(window.window_handle().window_id(), &key, cx), "unsent");
        netcatty_ui::i18n::Messages::current(cx).text("ai.chat.continue")
    });
    assert_eq!(
        second["messages"].as_array().unwrap().last().unwrap()["content"],
        expected
    );
    let records = store.read().unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["id"], origin);
    assert_eq!(
        records[0]["messages"].as_array().unwrap().last().unwrap()["content"],
        "finished after continue"
    );
    ui.update(|w,cx| {
        UiInputRegistry::focus(&key,w,cx);
        w.press("enter",cx);
    });
    let third=await_window(&mut ui, |_|requests.try_recv().ok());
    assert_eq!(third["messages"].as_array().unwrap().last().unwrap()["content"],"unsent");
    await_window(&mut ui, |_| {
        let records = store.read().ok()?;
        let error = records.first()?["messages"].as_array()?.last()?["errorInfo"]["message"].as_str()?;
        error.contains("timeout").then_some(())
    });
    release.send(()).unwrap();
    server.join().unwrap();
}

#[::core::prelude::v1::test]
fn ai_external_preset_selection_is_scoped_to_its_assistant_across_reopening() {
    use crate::shell::ui_test_support::{click,window};
    const SELECT_ALL: &str = if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" };
    let root=tempfile::tempdir().unwrap();
    let mut config=SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    config.update_local_ui::<Value>("netcatty_ai_external_agents_v1",|v|*v=json!([
        {"id":"draft-codex","name":"Codex fixture","command":"C:\\tools\\codex.cmd","sdkBackend":"codex","cliVersion":"codex-cli 0.144.0","enabled":true},
        {"id":"draft-buddy","name":"Buddy fixture","command":"codebuddy","sdkBackend":"codebuddy","enabled":true}
    ])).unwrap();
    config.update_settings(|s|{
        s.ai.extras.insert("autoLlmTitle".into(), json!(false));
        s.ai.providers=vec![json!({"id":"private-provider","providerId":"custom","defaultModel":"private-model","enabled":true})];
        s.ai.active_provider_id=Some("private-provider".into());
        s.ai.active_model_id=Some("private-model".into());
    }).unwrap();
    let open=|| {
        let (app,shell,mut ui)=window(root.path());
        ui.update(|w,cx|{
            shell.update(cx,|s,cx|{
                s.tabs.push(WorkTabItem{id:"offline".into(),title:"Local".into(),kind:WorkTabKind::Local,distro:None,host_id:None,address:None,status:SessionStatus::Disconnected});
                s.set_active_tab_id("offline".into());s.side_panel_state.open_tool(SidePanelTool::AiCatty);cx.notify();
            });w.render_frame(cx);
        });
        (app,shell,ui)
    };
    let read=||SettingsRuntime::open_in_dir(root.path().into()).unwrap().settings().ai.clone();
    let choose=|u:&mut VisualTestContext,id|{click(u,"ai-agent-selector");click(u,id);};
    {
        let (_app,_shell,mut ui)=open();
        choose(&mut ui,"sp-ai-agent-opt-draft-codex");
        click(&mut ui,"ai-model");
        assert!(ui.debug_bounds("ai-model-providers").is_none());
        assert!(ui.debug_bounds("ai-model-source-presets").is_some());
        ui.update(|w,cx|w.input("6.3 Astra",cx));
        assert!(ui.debug_bounds("ai-model-all-0").is_none(),"old CLI should hide gated models");
        ui.update(|w,cx|{w.press(SELECT_ALL,cx);w.input("5.6 Luna",cx);});
        await_window(&mut ui,|u|u.debug_bounds("ai-model-all-0"));
        click(&mut ui,"ai-model-all-0");
        assert_eq!(read().extras["agentModelMap"]["draft-codex"],"gpt-5.6-luna/medium");
        click(&mut ui,"ai-thinking");click(&mut ui,"ai-thinking-option-0");
        assert_eq!(read().extras["agentModelMap"]["draft-codex"],"gpt-5.6-luna/low");
        choose(&mut ui,"sp-ai-agent-opt-draft-buddy");
        click(&mut ui,"ai-model");
        ui.update(|w,cx|w.input("fixture-dedicated-model",cx));
        click(&mut ui,"ai-model-custom");
        assert_eq!(read().extras["agentModelMap"]["draft-buddy"],"fixture-dedicated-model");
        assert_eq!(read().extras["agentModelMap"]["draft-codex"],"gpt-5.6-luna/low");
        assert!(read().extras.get("agentProviderMap").is_none());
    }
    let (_app,_shell,mut ui)=open();
    choose(&mut ui,"sp-ai-agent-opt-draft-buddy");click(&mut ui,"ai-model");
    await_window(&mut ui,|u|u.debug_bounds("ai-model-rec-0"));
    ui.update(|w,cx|w.input("fixture-dedicated-model",cx));
    assert!(ui.debug_bounds("ai-model-custom").is_none(),"a saved manual model already exists");
    click(&mut ui,"ai-model-rec-0");
    let prefs=SettingsRuntime::open_in_dir(root.path().into()).unwrap().local_ui::<Value>("netcatty_ai_composer_model_prefs_v1").unwrap();
    assert_eq!(prefs["draft-buddy"]["recent"][0]["custom"],true);
    assert!(prefs["draft-codex"]["recent"][0].get("custom").is_none());
    assert_eq!(prefs["draft-codex"]["recent"][0]["modelId"],"gpt-5.6-luna");
    // The config probe reads only the model projection. A custom provider can
    // lock the picker even when no account is logged in or assistant is running.
    let home=root.path().join("isolated-codex-config");
    std::fs::create_dir_all(&home).unwrap();
    let path=home.join("config.toml");
    std::fs::write(&path,"\u{feff}model = 'local#locked'  # literal hash stays in the id\nmodel_provider = 'fixture'\n[model_providers.fixture]\n").unwrap();
    choose(&mut ui,"sp-ai-agent-opt-draft-codex");
    click(&mut ui,"ai-model");
    ui.update(|w,cx|w.input("local#locked",cx));
    await_window(&mut ui,|u|(u.debug_bounds("ai-model-all-0").is_some() && u.debug_bounds("ai-model-custom").is_none()).then_some(()));
    ui.update(|w,cx|{w.press(SELECT_ALL,cx);w.input("other-model",cx);});
    assert!(ui.debug_bounds("ai-model-custom").is_none());
    ui.update(|w,cx|w.press("enter",cx));
    assert_eq!(read().extras["agentModelMap"]["draft-codex"],"gpt-5.6-luna/low");
    click(&mut ui,"ai-model");
    std::fs::write(&path,"model = 'local#ignored'\nmodel_provider = 'openai'\n[model_providers.openai]\n").unwrap();
    click(&mut ui,"ai-model");
    ui.update(|w,cx|w.input("other-model",cx));
    await_window(&mut ui,|u|u.debug_bounds("ai-model-custom"));
    click(&mut ui,"ai-model");
    choose(&mut ui,"sp-ai-agent-opt-catty");click(&mut ui,"ai-model");
    assert!(ui.debug_bounds("ai-model-providers").is_some());
    assert!(ui.debug_bounds("ai-model-source-presets").is_none());
    assert_eq!(read().active_model_id.as_deref(),Some("private-model"));
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn installed_agent_requires_local_discovery_and_stays_writable_after_reloading_settings() {
    use crate::shell::ui_test_support::{click, window};
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("fixture-only"), "Netcatty").unwrap();
    let bin = root.join("isolated-agent-bin");
    std::fs::create_dir(&bin).unwrap();
    let cli = bin.join("claude");
    std::fs::write(&cli, "#!/bin/sh\n[ \"$*\" = --version ] || exit 1\necho 'Claude Code 2.1.354'\n").unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mount = || netcatty_domain::FileVaultStore::desktop_fixture(root, root.into(), true).unwrap();
    let settings = || SettingsRuntime::open_in_dir(root.into()).unwrap();
    {
        let _store = mount();
        settings().update_settings(|s| {
            s.ai.extras.insert("externalAgents".into(), json!([
                {"id":"discovered_claude","sdkBackend":"claude","commandSource":"auto","enabled":true,"available":true,"command":"/untrusted/claude"},
                {"id":"discovered_codex","sdkBackend":"codex","commandSource":"auto","enabled":true,"available":true,"command":"/missing/codex"}
            ]));
        }).unwrap();
    }
    for _ in 0..2 {
        let _store = mount();
        assert_eq!(settings().settings().ai.extras["externalAgents"][0]["available"], false);
        let (_app, shell, mut ui) = window(root);
        let key = ui.update(|w, cx| {
            let key = shell.update(cx, |s, cx| {
                s.tabs.push(WorkTabItem{id:"local".into(),title:"Local".into(),kind:WorkTabKind::Local,distro:None,host_id:None,address:None,status:SessionStatus::Disconnected});
                s.set_active_tab_id("local".into());
                s.side_panel_state.open_tool(SidePanelTool::AiCatty);
                cx.notify();
                composer_input_key(&s.side_panel_state.ai, "local")
            });
            w.render_frame(cx);
            key
        });
        click(&mut ui, "ai-agent-selector");
        await_window(&mut ui, |u| u.debug_bounds("sp-ai-agent-opt-discovered_claude"));
        assert!(ui.debug_bounds("sp-ai-agent-opt-discovered_codex").is_none());
        click(&mut ui, "sp-ai-agent-opt-discovered_claude");
        let loaded = settings();
        let agent = &loaded.settings().ai.extras["externalAgents"][0];
        assert_eq!(agent["command"], json!(cli));
        assert_eq!(agent["cliVersion"], "Claude Code 2.1.354");
        click(&mut ui, "ai-input-body");
        ui.update(|w, cx| {
            w.input("local draft", cx);
            assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), &key, cx), "local draft");
        });
    }
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn detected_assistant_rescans_enables_and_preserves_settings_across_windows() {
    use crate::shell::ui_test_support::{click,scroll_click,window};
    use std::os::unix::fs::PermissionsExt;
    let root=tempfile::tempdir().unwrap();
    let bin=root.path().join("isolated-agent-bin");
    std::fs::create_dir(&bin).unwrap();
    let put=|name:&str,output:&str,status:u8|{
        let path=bin.join(name);
        std::fs::write(&path,format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$0.calls\"\n[ \"$#\" = 1 ] && [ \"$1\" = --version ] || exit 98\nprintf '%s\\n' '{output}'\nexit {status}\n")).unwrap();
        std::fs::set_permissions(path,std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    let shell=root.path().join("isolated-login-shell");
    let login_bin=root.path().join("login path");
    std::fs::create_dir(&login_bin).unwrap();
    std::fs::write(&shell,format!("#!/bin/sh\nprintf 'startup message\\nNETCATTY_AGENT_PATH=%s\\n' '{}'\n",login_bin.display())).unwrap();
    std::fs::set_permissions(&shell,std::fs::Permissions::from_mode(0o755)).unwrap();
    put("agy","Antigravity CLI 0.3.6",0);
    std::fs::rename(bin.join("agy"),login_bin.join("agy")).unwrap();
    put("claude","Claude Code 2.0.27",0);
    put("codex","codex-cli 0.160.0",0);
    put("mimo","TypeError: 2.3.4 is unavailable",0);
    put("opencode","OpenCode 1.2.3",1);
    put("grok","Grok 1.2.3",0);
    put("cursor","Cursor 1.2.3",0);
    let cursor=bin.join("cursor-agent");
    let cursor_status=|data:&str|{
        std::fs::write(&cursor,format!("#!/bin/sh\n[ \"$*\" = \"status --format json\" ] || exit 98\n[ -z \"$CURSOR_API_KEY\" ] || exit 99\nprintf '%s\\n' '{data}'\nexit 1\n")).unwrap();
        std::fs::set_permissions(&cursor,std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    cursor_status(r#"{"status":"logged_out"}"#);
    let manual=json!({"id":"hand-picked","name":"Manual","sdkBackend":"grok","command":"custom-grok","enabled":false,"args":["a b"],"env":{"KEEP":"some value"},"futureProperty":42});
    let mut settings=SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    settings.update_local_ui::<Value>("netcatty_ai_external_agents_v1",|v|*v=json!([manual.clone()])).unwrap();
    let read=||SettingsRuntime::open_in_dir(root.path().into()).unwrap().settings().ai.extras["externalAgents"].clone();
    let open=|| {
        let (app,shell,mut ui)=window(root.path());
        ui.update(|w,cx|{
            shell.update(cx,|s,cx|{
                s.tabs.push(WorkTabItem{id:"local".into(),title:"Local".into(),kind:WorkTabKind::Local,distro:None,host_id:None,address:None,status:SessionStatus::Disconnected});
                s.set_active_tab_id("local".into());s.side_panel_state.open_tool(SidePanelTool::AiCatty);cx.notify();
            });w.render_frame(cx);
        });
        (app,shell,ui)
    };
    {
        let (app,shell,mut ui)=open();
        click(&mut ui,"ai-agent-selector");
        // Probes finish independently. Rescan becomes actionable after the last one.
        await_window(&mut ui,|u|u.debug_bounds("ai-agent-rescan"));
        assert!(ui.debug_bounds("ai-agent-enable-claude").is_some());
        assert!(ui.debug_bounds("ai-agent-enable-agy").is_some(),"agent in login-shell PATH");
        assert!(ui.debug_bounds("sp-ai-agent-opt-hand-picked").is_none());
        assert_eq!(read(), json!([manual.clone()]));
        for id in ["ai-agent-enable-grok","ai-agent-enable-mimo","ai-agent-enable-cursor","ai-agent-enable-opencode"] {assert!(ui.debug_bounds(id).is_none(),"{id}");}
        click(&mut ui,"ai-agent-selector");
        click(&mut ui,"ai-agent-selector");
        assert_eq!(std::fs::read_to_string(bin.join("claude.calls")).unwrap(),"--version\n");
        put("mimo","MiMo 1.2.4",0);
        cursor_status(r#"synthetic log {"status":"authenticated","userInfo":{"email":"fixture@example.test"}}"#);
        super::composer_layout::focus_and_press(&mut ui,"ai-agent-rescan","space");
        await_window(&mut ui,|u|u.debug_bounds("ai-agent-rescan"));
        assert!(ui.debug_bounds("ai-agent-enable-mimo").is_some());
        assert!(ui.debug_bounds("ai-agent-enable-cursor").is_some());
        assert_eq!(std::fs::read_to_string(bin.join("claude.calls")).unwrap(),"--version\n--version\n");
        super::composer_layout::focus_and_press(&mut ui,"ai-agent-enable-claude","enter");
        assert!(ui.debug_bounds("sp-ai-agent-popover").is_none());
        let saved=read();let rows=saved.as_array().unwrap();assert_eq!(rows.len(),2);
        assert_eq!(rows[0],manual);
        let claude=&rows[1];
        assert_eq!(claude["cliVersion"],"Claude Code 2.0.27");
        assert_eq!(claude["env"]["CLAUDE_CODE_EXECUTABLE"],bin.join("claude").to_str().unwrap());
        assert_eq!(claude["enabled"],true);
        click(&mut ui,"ai-agent-selector");
        assert!(ui.debug_bounds("sp-ai-agent-opt-discovered_claude").is_some());
        assert!(ui.debug_bounds("ai-agent-enable-claude").is_none());
        click(&mut ui,"ai-agent-selector");
        let handle=ui.update(|w,cx|shell.update(cx,|s,cx|{s.open_settings(w,cx);s.settings_window(cx).unwrap()}));
        let mut settings=VisualTestContext::from_window(handle,&app);
        settings.update(|w,cx|w.render_frame(cx)); click(&mut settings,"settings-tab-ai");
        scroll_click(&mut settings,"settings-ai-subtabs-safety");
        scroll_click(&mut settings,"ai-permission-mode");
        scroll_click(&mut settings,"ai-permission-mode-popover-option-0");
        assert_eq!(read(),saved,"unrelated settings save must preserve every imported field");
    }
    let mut prefs=SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    prefs.update_settings(|s|{
        let row=&mut s.ai.extras.get_mut("externalAgents").unwrap()[1];
        row["acpCommand"]=json!("legacy");row["acpArgs"]=json!(["legacy"]);row["env"]["CUSTOM_OPTION"]=json!("keep");
    }).unwrap();
    put("claude","Claude Code 2.0.28",0);
    let (_app,_shell,mut reopened)=open();
    click(&mut reopened,"ai-agent-selector");
    await_window(&mut reopened,|u|(u.debug_bounds("ai-agent-enable-mimo").is_some() && read()[1]["cliVersion"]=="Claude Code 2.0.28").then_some(()));
    super::composer_layout::focus_and_press(&mut reopened,"sp-ai-agent-opt-discovered_claude","space");
    click(&mut reopened,"ai-model");
    await_window(&mut reopened,|u|u.debug_bounds("ai-model-all-0"));
    let saved=read();assert_eq!(saved[0],manual);assert_eq!(saved[1]["env"]["CUSTOM_OPTION"],"keep");
    assert!(saved[1].get("acpCommand").is_none() && saved[1].get("acpArgs").is_none());
    assert!(!bin.join("cursor.calls").exists());
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn grok_discovery_requires_explicit_enable_and_respects_a_late_manual_disable() {
    use crate::shell::ui_test_support::{click, window};
    use std::os::unix::fs::PermissionsExt;
    for late_disable in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("isolated-agent-bin");
        std::fs::create_dir(&bin).unwrap();
        let grok = bin.join("grok");
        std::fs::write(&grok, "#!/bin/sh\n[ \"$*\" = --version ] || exit 1\necho 'Grok 1.2.3'\n").unwrap();
        std::fs::set_permissions(&grok, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (_app, shell, mut ui) = window(root.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.tabs.push(WorkTabItem { id: "local".into(), title: "Local".into(), kind: WorkTabKind::Local, distro: None, host_id: None, address: None, status: SessionStatus::Disconnected });
                s.set_active_tab_id("local".into());
                s.side_panel_state.open_tool(SidePanelTool::AiCatty);
                cx.notify();
            });
            w.render_frame(cx);
        });
        click(&mut ui, "ai-agent-selector");
        await_window(&mut ui, |u| u.debug_bounds("ai-agent-rescan"));
        assert!(ui.debug_bounds("ai-agent-enable-grok").is_some());
        let open = || SettingsRuntime::open_in_dir(root.path().into()).unwrap();
        assert!(open().settings().ai.extras.get("externalAgents").is_none_or(|v| v == &json!([])));
        let manual = json!([{"id":"manual","command":"custom-grok","sdkBackend":"grok","enabled":false}]);
        if late_disable {
            open().update_settings(|s| { s.ai.extras.insert("externalAgents".into(), manual.clone()); }).unwrap();
        }
        click(&mut ui, "ai-agent-enable-grok");
        let saved = open().settings().ai.extras["externalAgents"].clone();
        if late_disable {
            assert_eq!(saved, manual);
        } else {
            assert_eq!(saved.as_array().unwrap().len(), 1);
            assert_eq!(saved[0]["id"], "discovered_grok");
            assert_eq!(saved[0]["enabled"], true);
            click(&mut ui, "ai-agent-selector");
            assert!(ui.debug_bounds("sp-ai-agent-opt-discovered_grok").is_some());
            assert!(ui.debug_bounds("ai-agent-enable-grok").is_none());
            assert!(ui.debug_bounds("ai-agent-rescan").is_none());
        }
    }
}

#[::core::prelude::v1::test]
fn first_turn_titles_use_the_configured_model_and_keep_manual_or_deleted_chats() {
    use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
    use crate::shell::ui_test_support::{click,window};
    let dir=tempfile::tempdir().unwrap();
    let listener=TcpListener::bind(("127.0.0.1",0)).unwrap();
    let base=format!("http://{}/v1",listener.local_addr().unwrap());
    let (record,traffic)=mpsc::channel();
    let server=std::thread::spawn(move|| {
        for _ in 0..9 {
            let (mut socket,_)=listener.accept().unwrap();
            let mut reader=BufReader::new(socket.try_clone().unwrap());let mut length=0;
            loop {
                let mut line=String::new();assert!(reader.read_line(&mut line).unwrap()>0);
                if line=="\r\n"{break;}
                if let Some(v)=line.to_lowercase().strip_prefix("content-length:"){length=v.trim().parse().unwrap();}
            }
            let mut bytes=vec![0;length];reader.read_exact(&mut bytes).unwrap();
            let (answer,wait)=mpsc::channel::<String>();
            record.send((serde_json::from_slice::<Value>(&bytes).unwrap(),answer)).unwrap();
            let answer=wait.recv_timeout(Duration::from_secs(15)).unwrap();
            let body=format!("data: {}\n\ndata: [DONE]\n\n",json!({"choices":[{"delta":{"content":answer}}]}));
            let _=write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",body.len());
        }
        listener.set_nonblocking(true).unwrap();
        std::thread::sleep(Duration::from_millis(150));
        assert!(matches!(listener.accept(),Err(e) if e.kind()==std::io::ErrorKind::WouldBlock),"disabled or stopped chat generated another request");
    });
    let mut settings=SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    settings.update_settings(|s|{
        s.ai.providers=vec![json!({"id":"proof","providerId":"openai-compatible","enabled":true,"apiKey":"fixture","baseUrl":base,"defaultModel":"conversation"})];
        s.ai.active_provider_id=Some("proof".into());s.ai.active_model_id=Some("conversation".into());
        s.ai.extras.insert("titleModel".into(),json!({"providerId":"proof","modelId":"naming"}));
    }).unwrap();
    let store=ChatSessionStore::new(dir.path().into());
    let (_app,shell,mut ui)=window(dir.path());
    let key=ui.update(|w,cx| {
        let key=shell.update(cx,|s,cx|{
            s.tabs.push(WorkTabItem{id:"title-tab".into(),title:"Local".into(),kind:WorkTabKind::Local,distro:None,host_id:None,address:None,status:SessionStatus::Disconnected});
            s.set_active_tab_id("title-tab".into());s.side_panel_state.open_tool(SidePanelTool::AiCatty);cx.notify();
            composer_input_key(&s.side_panel_state.ai,"title-tab")
        });w.render_frame(cx);key
    });
    let submit=|u:&mut VisualTestContext,text:&str|{
        u.update(|w,cx|{UiInputRegistry::focus(&key,w,cx);w.input(text,cx);w.press("enter",cx);});
    };
    let request=|u:&mut VisualTestContext,model:&str|{
        let (body,answer)=await_window(u,|_|traffic.try_recv().ok());
        assert_eq!(body["model"],model);
        (body,answer)
    };
    let chat=|u:&mut VisualTestContext,text:&str|{
        submit(u,text);
        let (_,answer)=request(u,"conversation");
        answer.send("Assistant answer belongs only to this conversation".into()).unwrap();
    };
    let title=|u:&mut VisualTestContext|{
        let (body,answer)=request(u,"naming");
        assert!(!body.to_string().contains("Assistant answer belongs"));
        assert!(body.get("tools").is_none_or(|tools|tools.as_array().is_some_and(|arr|arr.is_empty())));
        assert!(body["messages"][0]["content"].as_str().unwrap().contains("concrete goal"));
        (body,answer)
    };
    chat(&mut ui,"Organize notes token=synthetic-private-value");
    let (body,done)=title(&mut ui);
    let excerpt=body["messages"][1]["content"].as_str().unwrap();
    assert!(excerpt.contains("Organize notes") && !excerpt.contains("synthetic-private-value"));
    done.send("Title: Organized notes".into()).unwrap();
    await_window(&mut ui,|_|store.read().ok()?.into_iter().find(|r|r["title"]=="Organized notes"));
    chat(&mut ui,"second message");
    await_window(&mut ui,|u|u.update(|window, cx|{
        let s=shell.read(cx).side_panel_state.ai.clone();let (_,busy)=visible_chat_messages(window.window_handle().window_id(), &s,cx);(!busy).then_some(())
    }));
    click(&mut ui,"ai-header-new-chat"); chat(&mut ui,"Manual title case");
    let (_,late)=title(&mut ui);
    submit(&mut ui,"/rename Name chosen by me");
    late.send("Late title".into()).unwrap();
    let manual=await_window(&mut ui,|_|store.read().ok()?.into_iter().find(|r|r["title"]=="Name chosen by me" && r["titleSource"]=="manual"));
    click(&mut ui,"ai-header-new-chat");chat(&mut ui,"Deleted title case");
    let (_,late)=title(&mut ui);
    let id=store.read().unwrap().into_iter().find(|r|r["title"]=="Deleted title case").unwrap()["id"].as_str().unwrap().to_owned();
    store.delete(&id).unwrap();
    late.send("Deleted chat cannot return".into()).unwrap();
    settings.update_local_ui::<Value>("netcatty_ai_auto_llm_title_v1",|v|*v=json!(false)).unwrap();
    click(&mut ui,"ai-header-new-chat");chat(&mut ui,"Fallback only");
    await_window(&mut ui,|u|u.update(|window, cx|{
        let s=shell.read(cx).side_panel_state.ai.clone();let (_,busy)=visible_chat_messages(window.window_handle().window_id(), &s,cx);(!busy).then_some(())
    }));
    settings.update_local_ui::<Value>("netcatty_ai_auto_llm_title_v1",|v|*v=json!(true)).unwrap();
    click(&mut ui,"ai-header-new-chat");
    submit(&mut ui,"Stop before title");
    let (_,stalled)=request(&mut ui,"conversation");
    click(&mut ui,"ai-stop");
    stalled.send("Late stopped answer".into()).unwrap();
    server.join().unwrap();
    let rows=store.read().unwrap();
    assert_eq!(rows.len(),4);
    assert!(rows.iter().any(|r|r["title"]=="Fallback only"));
    assert!(rows.iter().any(|r|r["id"]==manual["id"] && r["title"]=="Name chosen by me"));
    assert!(rows.iter().all(|r|r["id"]!=id));
}

#[::core::prelude::v1::test]
fn title_settings_select_a_fetched_model_restore_and_inherit_the_current_chat() {
    use crate::shell::ui_test_support::{click,scroll_click,window};
    const SELECT_ALL: &str = if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" };
    let dir=tempfile::tempdir().unwrap();
    let listener=TcpListener::bind(("127.0.0.1",0)).unwrap();
    let base=format!("http://{}/v1",listener.local_addr().unwrap());
    let (received,request)=mpsc::channel();let (release,gate)=mpsc::channel();
    let server=std::thread::spawn(move||{
        let (mut socket,_)=listener.accept().unwrap();
        let mut reader=BufReader::new(socket.try_clone().unwrap());
        let mut headers=String::new();
        loop {let mut line=String::new();assert!(reader.read_line(&mut line).unwrap()>0);if line=="\r\n"{break;}headers.push_str(&line);}
        received.send(headers).unwrap();gate.recv_timeout(Duration::from_secs(12)).unwrap();
        let body=r#"{"data":[{"id":"fetched-model","name":"Specific title model"}]}"#;
        write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",body.len()).unwrap();
    });
    let mut store=SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    store.update_settings(|s|{
        s.ai.providers=vec![
            json!({"id":"talk","name":"Chat","providerId":"custom","enabled":true,"defaultModel":"ordinary"}),
            json!({"id":"names","name":"Titles","providerId":"custom","enabled":true,"apiKey":"fixture","baseURL":base,"style":"openai"}),
        ];
        s.ai.active_provider_id=Some("talk".into());s.ai.active_model_id=Some("ordinary".into());
    }).unwrap();
    let open=||{
        let (app,shell,mut main)=window(dir.path());
        let handle=main.update(|w,cx|shell.update(cx,|s,cx|{s.open_settings(w,cx);s.settings_window(cx).unwrap()}));
        let mut settings=VisualTestContext::from_window(handle,&app);
        settings.update(|w,cx|w.render_frame(cx));click(&mut settings,"settings-tab-ai");scroll_click(&mut settings,"settings-ai-subtabs-tools");
        (app,shell,main,settings)
    };
    let read=||SettingsRuntime::open_in_dir(dir.path().into()).unwrap().settings().ai.extras.get("titleModel").cloned().unwrap_or_default();
    {
        let (_app,_shell,_main,mut ui)=open();
        scroll_click(&mut ui,"ai-title-provider");
        assert_eq!(ui.debug_bounds("ai-title-provider").unwrap().size.width,px(192.));
        assert!(ui.debug_bounds("ai-title-inherited").is_some());
        click(&mut ui,"ai-title-provider-popover-option-2");
        let headers=await_window(&mut ui,|_|request.try_recv().ok());assert!(headers.starts_with("GET /v1/models"));
        assert!(read().is_null(),"keep inherited until an actual model is selected");
        scroll_click(&mut ui,"ai-title-model");
        assert!(ui.debug_bounds("ai-title-model-popover-option-0").is_none());
        release.send(()).unwrap();
        await_window(&mut ui,|u|{
            if u.debug_bounds("ai-title-model-popover-option-0").is_none(){click(u,"ai-title-model");}
            u.debug_bounds("ai-title-model-popover-option-0")
        });
        click(&mut ui,"ai-title-model-popover-option-0");
        assert_eq!(read(),json!({"providerId":"names","modelId":"fetched-model"}));
        scroll_click(&mut ui,"ai-naming-input");
        ui.update(|w,cx|{w.press(SELECT_ALL,cx);w.input("用模块命名",cx);w.press("shift-enter",cx);w.input("保留产品名",cx);});
        scroll_click(&mut ui,"ai-naming-save");
        let local=SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        assert_eq!(local.local_ui::<String>("netcatty_ai_title_naming_preference_v1").unwrap(),"用模块命名\n保留产品名");
        assert!(!local.settings().ai.extras.contains_key("netcatty_ai_title_naming_preference_v1"));
        assert!(ui.debug_bounds("ai-naming-status").is_some());
    }
    server.join().unwrap();
    store.update_settings(|s|s.ai.providers[1]["enabled"]=json!(false)).unwrap();
    store.update_local_ui::<bool>("cattyTitleReselect", |flag| *flag = true).unwrap();
    {
        let (_app, _shell, _main, mut pending) = open();
        scroll_click(&mut pending, "ai-title-provider");
        click(&mut pending, "ai-title-provider-popover-option-1");
        assert_eq!(read(), json!({"providerId":"names","modelId":"fetched-model"}));
    }
    assert_eq!(SettingsRuntime::open_in_dir(dir.path().into()).unwrap().local_ui::<bool>("cattyTitleReselect"), Some(true));
    let (_app,_shell,_main,mut reopened)=open();
    scroll_click(&mut reopened,"ai-title-provider");
    assert!(reopened.debug_bounds("ai-title-inherited").is_none());
    click(&mut reopened,"ai-title-provider-popover-option-2");
    assert_eq!(read(),json!({"providerId":"names","modelId":"fetched-model"}));
    click(&mut reopened,"ai-title-provider-popover-option-0");
    assert!(read().is_null());
    assert!(reopened.debug_bounds("ai-title-inherited").is_some());
    scroll_click(&mut reopened,"ai-naming-input");
    reopened.update(|w,cx|{w.press(SELECT_ALL,cx);w.input(&"成".repeat(700),cx);});
    scroll_click(&mut reopened,"ai-naming-save");
    let value=||SettingsRuntime::open_in_dir(dir.path().into()).unwrap().local_ui::<String>("netcatty_ai_title_naming_preference_v1").unwrap();
    assert_eq!(value(),"成".repeat(480));
    scroll_click(&mut reopened,"ai-naming-reset");
    assert_eq!(value(),"");
}

#[::core::prelude::v1::test]
fn transient_provider_failures_retry_before_output_and_undo_resends_only_the_edited_turn() {
    use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
    use crate::shell::ui_test_support::{click, window};
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (received, observe) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        let mut requests = Vec::new();
        for (code, delay) in [
            (503, 1),
            (429, 1),
            (503, 1),
            (503, 1),
            (200, 0),
            (429, 30_000),
            (200, 0),
        ] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut input = BufReader::new(stream.try_clone().unwrap());
            let mut len = 0;
            loop {
                let mut line = String::new();
                assert!(input.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    len = n.trim().parse().unwrap();
                }
            }
            let mut data = vec![0; len];
            input.read_exact(&mut data).unwrap();
            let request: Value = serde_json::from_slice(&data).unwrap();
            requests.push(request["messages"].clone());
            if code == 200 {
                let chunk = json!({"choices":[{"delta":{"content":"修订已收到"}}]});
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {chunk}\n\ndata: [DONE]\n\n").unwrap();
            } else {
                let error = r#"{"error":{"message":"temporary gateway"}}"#;
                write!(stream,"HTTP/1.1 {code} Busy\r\nContent-Type: application/json\r\nRetry-After-Ms: {delay}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{error}",error.len()).unwrap();
            }
            stream.flush().unwrap();
            if delay == 30_000 {
                received.send(()).unwrap();
            }
        }
        requests
    });
    SettingsRuntime::open_in_dir(dir.path().into())
        .unwrap()
        .update_settings(|s| {
            s.ai.extras.insert("autoLlmTitle".into(), json!(false));
            s.ai.providers = vec![
                json!({"id":"retry-server","providerId":"openai-compatible","enabled":true,
            "apiKey":"fixture","baseUrl":base_url,"defaultModel":"local","models":["local"]}),
            ];
            s.ai.active_provider_id = Some("retry-server".into());
            s.ai.active_model_id = Some("local".into());
        })
        .unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "retry-local".into(),
                title: "Chat".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Disconnected,
            });
            s.set_active_tab_id("retry-local".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });
    let key = ui.update(|_, cx| {
        let state = &shell.read(cx).side_panel_state.ai;
        composer_input_key(state, &state.terminal_scope)
    });
    let type_and_send = |ui: &mut VisualTestContext, text: &str| {
        ui.update(|w, cx| {
            UiInputRegistry::focus(&key, w, cx);
            w.input(text, cx);
            w.press("enter", cx);
        });
    };
    type_and_send(&mut ui, "原提问");
    await_window(&mut ui, |u| u.debug_bounds("ai-error-retry-hint"));
    let store = ChatSessionStore::new(dir.path().into());
    let original = store.read().unwrap().into_iter().next().unwrap();
    assert_eq!(
        original["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["role"] == "user")
            .count(),
        1
    );
    click(&mut ui, "ai-header-undo");
    assert_eq!(
        ui.update(|window, cx| UiInputRegistry::value(window.window_handle().window_id(), &key, cx)),
        "原提问"
    );
    ui.update(|w, cx| {
        w.press("end", cx);
    });
    type_and_send(&mut ui, "，已修订");
    let visible = |u: &mut VisualTestContext| {
        u.update(|window, cx| {
            let state = shell.read(cx).side_panel_state.ai.clone();
            visible_chat_messages(window.window_handle().window_id(), &state, cx)
        })
    };
    await_window(&mut ui, |u| {
        let (rows, busy) = visible(u);
        (!busy && rows == ["原提问，已修订", "修订已收到"]).then_some(())
    });
    assert_eq!(
        store
            .read()
            .unwrap()
            .iter()
            .find(|r| r["id"] == original["id"])
            .unwrap()["messages"],
        original["messages"]
    );
    // The original undo notice sits above the bottom-right composer. Dismiss
    // it by pointer before attempting to click the covered Stop control.
    if ui.debug_bounds("toast-close-toast-1").is_some() {
        click(&mut ui, "toast-close-toast-1");
        await_window(&mut ui, |u| u.debug_bounds("toast-close-toast-1").is_none().then_some(()));
    }
    type_and_send(&mut ui, "停止等待");
    await_window(&mut ui, |_| observe.try_recv().ok());
    await_window(&mut ui, |u| u.debug_bounds("ai-stop"));
    click(&mut ui, "ai-stop");
    assert!(!visible(&mut ui).1, "Stop must cancel a provider still waiting to retry");
    type_and_send(&mut ui, "继续对话");
    await_window(&mut ui, |u| {
        let (rows, busy) = visible(u);
        (!busy && rows.last().is_some_and(|s| s == "修订已收到")).then_some(())
    });
    let requests = worker.join().unwrap();
    assert_eq!(requests[0], requests[1]);
    assert_eq!(requests[1], requests[2]);
    assert_eq!(requests[3], requests[4]);
    let prompts: Vec<_> = requests
        .iter()
        .map(|rows| {
            rows.as_array().unwrap().last().unwrap()["content"]
                .as_str()
                .unwrap()
        })
        .collect();
    assert_eq!(
        prompts,
        [
            "原提问",
            "原提问",
            "原提问",
            "原提问，已修订",
            "原提问，已修订",
            "停止等待",
            "继续对话"
        ]
    );
}

#[::core::prelude::v1::test]
fn title_settings_keyboard_restores_focus_and_skips_disabled_provider() {
    use crate::shell::ui_test_support::{click,scroll_click,offline_window};
    let dir=tempfile::tempdir().unwrap();
    let open=||SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    open().update_settings(|s| {
        s.ai.providers=vec![
            json!({"id":"local","name":"Current","providerId":"custom","enabled":true,"defaultModel":"demo"}),
            json!({"id":"gone","name":"Old","providerId":"custom","enabled":false,"defaultModel":"disabled"}),
        ];
        s.ai.active_provider_id=Some("local".into());
        s.ai.active_model_id=Some("demo".into());
        s.ai.extras.insert("titleModel".into(),json!({"providerId":"gone","modelId":"disabled"}));
    }).unwrap();
    let read=||open().settings().ai.extras["titleModel"].clone();
    let (app,shell,mut main)=offline_window(dir.path());
    let handle=main.update(|w,cx|shell.update(cx,|s,cx|{s.open_settings(w,cx);s.settings_window(cx).unwrap()}));
    let mut ui=VisualTestContext::from_window(handle,&app);
    ui.update(|w,cx|w.render_frame(cx));
    click(&mut ui,"settings-tab-ai");
    scroll_click(&mut ui,"settings-ai-subtabs-tools");
    scroll_click(&mut ui,"ai-title-provider");
    assert_eq!(ui.debug_bounds("ai-title-provider").unwrap().size.height,px(36.));
    let keys=|ui:&mut VisualTestContext, keys:&str|{
        ui.simulate_keystrokes(keys);
        ui.run_until_parked();
        ui.update(|w,cx|w.render_frame(cx));
    };
    keys(&mut ui,"escape");
    assert!(ui.debug_bounds("ai-title-provider-popover-option-0").is_none());
    assert_eq!(read()["providerId"],"gone");
    keys(&mut ui,"enter");
    assert!(ui.debug_bounds("ai-title-provider-popover-option-2").is_some());
    keys(&mut ui,"end");
    keys(&mut ui,"enter");
    assert_eq!(read(),json!({"providerId":"local","modelId":"demo"}));
    keys(&mut ui,"space");
    keys(&mut ui,"home");
    keys(&mut ui,"enter");
    assert!(read().is_null());
    assert!(ui.debug_bounds("ai-title-inherited").is_some());
    // The menu is already open when the last enabled provider is removed.
    scroll_click(&mut ui,"ai-title-provider");
    let revision = open().remove_ai_provider("local").unwrap();
    click(&mut ui,"ai-title-provider-popover-option-1");
    assert!(read().is_null());
    assert_eq!(open().revision(),revision);
    assert!(ui.debug_bounds("ai-title-provider").is_none());
}

#[::core::prelude::v1::test]
fn closing_settings_releases_provider_store_and_late_updates_cannot_restore_it() {
    use crate::chrome::settings::{SettingsTab, SettingsWindowView, show_settings_tab, tab_ai};
    use crate::shell::ui_test_support::offline_window;
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = offline_window(dir.path());
    for _ in 0..3 {
        let settings = main.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.open_settings(window, cx);
                shell.settings_window(cx).unwrap()
            })
        });
        let id = main.update(|_, cx| {
            show_settings_tab(settings, SettingsTab::Ai, cx);
            settings.update(cx, |root, window, cx| {
                window.render_frame(cx);
                let id = root.downcast::<gpui_kit::base::Root>().unwrap()
                    .read(cx).view().clone().downcast::<SettingsWindowView>().unwrap().entity_id();
                assert!(tab_ai::provider_store_exists(id));
                window.remove_window();
                id
            }).unwrap()
        });
        app.run_until_parked();
        assert!(!tab_ai::provider_store_exists(id));
        tab_ai::simulate_late_input(id);
        assert!(!tab_ai::provider_store_exists(id));
    }
    app.quit();
}
