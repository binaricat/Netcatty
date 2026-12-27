use super::*;

#[::core::prelude::v1::test]
fn chat_storage_settings_measure_live_records_and_recover_after_an_unreadable_vault() {
    use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
    use crate::shell::ui_test_support::{click, scroll_click, window};
    let dir = tempfile::tempdir().unwrap();
    let store = ChatSessionStore::new(dir.path().into());
    let seed = json!({"id":"a","title":"你好🐈","messages":[]});
    store.save(seed, None).unwrap();
    let (app, shell, mut main) = window(dir.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-ai");
    scroll_click(&mut ui, "settings-ai-subtabs-tools");
    scroll_click(&mut ui, "ai-chat-history-message-cap");
    assert_eq!(
        ui.debug_bounds("ai-chat-history-message-cap").unwrap().size,
        size(px(80.), px(36.))
    );
    let read = || {
        SettingsRuntime::open_in_dir(dir.path().into())
            .unwrap()
            .settings()
            .ai
            .session_message_cap()
    };
    for (text, want) in [("1", 50), ("50", 50), ("9999", 2000), ("100", 100)] {
        ui.update(|w, cx| {
            w.press(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" }, cx);
            w.input(text, cx);
        });
        ui.run_until_parked();
        assert_eq!(read(), want);
    }
    click(&mut ui, "ai-chat-history-message-cap-up");
    assert_eq!(read(), 101);
    click(&mut ui, "ai-chat-history-message-cap-down");
    assert_eq!(read(), 100);
    ui.simulate_keystrokes("up");
    ui.run_until_parked();
    assert_eq!(read(), 101);
    let label = ui.update(|_, cx| netcatty_ui::i18n::Messages::current(cx));
    let status = |s: &str| -> &'static str {
        Box::leak(format!("ai-history-storage-status-{s}").into_boxed_str())
    };
    let expected = || {
        let rows = store.read().unwrap();
        let bytes: usize = rows
            .iter()
            .map(|r| serde_json::to_vec(r).unwrap().len())
            .sum();
        let unit = match label.locale() {
            "en" | "zh-TW" => "byte",
            "ru" => "Б",
            _ => "B",
        };
        label.format(
            "ai.chatHistory.storageUsage.result",
            &[
                ("count", &rows.len().to_string()),
                ("size", &format!("{bytes} {unit}")),
            ],
        )
    };
    assert!(
        ui.debug_bounds(status(
            label.text("ai.chatHistory.storageUsage.description")
        ))
        .is_some()
    );
    scroll_click(&mut ui, "ai-chat-history-storage-usage");
    let result = status(&expected());
    await_window(&mut ui, |u| u.debug_bounds(result));
    store
        .save(json!({"id":"b","title":"另一个","messages":[]}), None)
        .unwrap();
    scroll_click(&mut ui, "ai-chat-history-storage-usage");
    let result = status(&expected());
    await_window(&mut ui, |u| u.debug_bounds(result));
    let vault = netcatty_domain::FileVaultStore::with_dir(dir.path().into()).vault_file_path();
    let previous = std::fs::read(&vault).unwrap();
    std::fs::write(&vault, b"unreadable only in test profile").unwrap();
    scroll_click(&mut ui, "ai-chat-history-storage-usage");
    let error = status(label.text("ai.chatHistory.storageUsage.error"));
    await_window(&mut ui, |u| u.debug_bounds(error));
    std::fs::write(vault, previous).unwrap();
    scroll_click(&mut ui, "ai-chat-history-storage-usage");
    let result = status(&expected());
    await_window(&mut ui, |u| u.debug_bounds(result));
    scroll_click(&mut ui, "settings-ai-subtabs-agents");
    scroll_click(&mut ui, "settings-ai-subtabs-tools");
    scroll_click(&mut ui, "ai-chat-history-message-cap");
    assert!(
        ui.debug_bounds(status(
            label.text("ai.chatHistory.storageUsage.description")
        ))
        .is_some()
    );
}

#[::core::prelude::v1::test]
fn chat_storage_limits_live_and_reopened_history_and_keeps_synced_messages() {
    use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
    use crate::shell::ui_test_support::{click, window};
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        for i in 1..=4 {
            let (mut socket, _) = listener.accept().unwrap();
            let mut r = BufReader::new(socket.try_clone().unwrap());
            let mut len = 0;
            loop {
                let mut line = String::new();
                assert!(r.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(s) = line.to_lowercase().strip_prefix("content-length:") {
                    len = s.trim().parse().unwrap();
                }
            }
            let mut bytes = vec![0; len];
            r.read_exact(&mut bytes).unwrap();
            let sent: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(sent["model"], "fixture");
            let body = format!(
                "data: {}\n\ndata: [DONE]\n\n",
                json!({"choices":[{"delta":{"content":format!("received {i}")}}]})
            );
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",body.len()).unwrap();
        }
    });
    let mut settings = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    settings.update_settings(|s|{
        s.ai.providers=vec![json!({"id":"p","providerId":"openai-compatible","enabled":true,"defaultModel":"fixture","apiKey":"fixture","baseUrl":base})];
        s.ai.active_provider_id=Some("p".into());s.ai.active_model_id=Some("fixture".into());
        s.ai.extras.insert("autoLlmTitle".into(),false.into());
        s.ai.extras.insert("sessionMessageCap".into(),50.into());
        s.extras.insert("syncPrefs".into(),json!({"chatHistory":true}));
    }).unwrap();
    let store = ChatSessionStore::new(dir.path().into());
    let mut rows=(0..510).map(|i|json!({"id":format!("m{i}"),"role":"user","content":format!("entry {i}"),"timestamp":i})).collect::<Vec<_>>();
    rows[0]["role"] = "system".into();
    let record = json!({"id":"retention","scope":{"type":"terminal","targetId":"cap-tab"},"title":"History","agentId":"catty","messages":rows,"updatedAt":1});
    store.save(record, None).unwrap();
    let open = || {
        let (app, shell, mut ui) = window(dir.path());
        let key = ui.update(|w, cx| {
            let key = shell.update(cx, |s, cx| {
                s.tabs.push(WorkTabItem {
                    id: "cap-tab".into(),
                    title: "Local".into(),
                    kind: WorkTabKind::Local,
                    distro: None,
                    host_id: None,
                    address: None,
                    status: SessionStatus::Disconnected,
                });
                s.set_active_tab_id("cap-tab".into());
                s.side_panel_state.open_tool(SidePanelTool::AiCatty);
                cx.notify();
                composer_input_key(&s.side_panel_state.ai, "cap-tab")
            });
            w.render_frame(cx);
            key
        });
        click(&mut ui, "ai-header-history");
        click(&mut ui, "ai-history-row-0");
        (app, shell, ui, key)
    };
    let (_app, shell, mut ui, key) = open();
    let visible = |u: &mut VisualTestContext| {
        u.update(|window, cx| {
            let state = shell.read(cx).side_panel_state.ai.clone();
            visible_chat_messages(window.window_handle().window_id(), &state, cx)
        })
    };
    assert_eq!(visible(&mut ui).0.len(), 509);
    let sync = |s: &mut SettingsRuntime, enabled: bool| {
        s.update_settings(|s| {
            s.extras
                .insert("syncPrefs".into(), json!({"chatHistory":enabled}));
        })
        .unwrap()
    };
    let submit = |u: &mut VisualTestContext, prompt: &str, reply: &str| {
        u.update(|w, cx| {
            UiInputRegistry::focus(&key, w, cx);
            w.input(prompt, cx);
            w.press("enter", cx);
        });
        await_window(u, |u| {
            let (msgs, busy) = visible(u);
            (!busy && msgs.last().is_some_and(|s| s == reply)).then_some(msgs)
        })
    };
    sync(&mut settings, false);
    let local = submit(&mut ui, "local turn", "received 1");
    assert_eq!(
        local.len(),
        499,
        "system message occupies one retained slot"
    );
    let saved = store.read().unwrap().remove(0);
    assert_eq!(saved["messages"].as_array().unwrap().len(), 50);
    assert_eq!(saved["messages"][0]["content"], "entry 462");
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-row-0");
    assert_eq!(visible(&mut ui).0, local);
    {
        let (_app, other, mut cold, _key) = open();
        let restored = cold.update(|window, cx| {
            let state = other.read(cx).side_panel_state.ai.clone();
            visible_chat_messages(window.window_handle().window_id(), &state, cx).0
        });
        assert_eq!(restored.len(), 50);
        assert_eq!(restored.first().unwrap(), "entry 462");
    }
    sync(&mut settings, true);
    let full = submit(&mut ui, "synced turn", "received 2");
    assert_eq!(full.len(), 501);
    let saved = store.read().unwrap().remove(0);
    assert_eq!(saved["messages"].as_array().unwrap().len(), 502);
    assert_eq!(saved["messages"][0]["role"], "system");
    sync(&mut settings, false);
    assert_eq!(submit(&mut ui, "retention again", "received 3").len(), 499);
    ui.update(|w, cx| {
        UiInputRegistry::focus(&key, w, cx);
        w.input("/compact", cx);
        w.press("enter", cx);
    });
    let compacted = await_window(&mut ui, |_| {
        let current = store.read().ok()?.into_iter().next()?;
        (current["contextCompaction"]["summary"] == "received 4").then_some(current)
    });
    let count = compacted["contextCompaction"]["compactedMessageCount"]
        .as_u64()
        .unwrap();
    assert!(count > 0 && count < 50);
    assert_eq!(
        visible(&mut ui).0.len(),
        499,
        "summary must preserve the displayed transcript"
    );
    ui.update(|w, cx| {
        let state = shell.read(cx).side_panel_state.ai.clone();
        crate::chrome::side_panel::ai_chat::attach_terminal_selection(
            w.window_handle().window_id(), &state, "unsent source selection", cx,
        );
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("ai-remove-file-0").is_some());
    click(&mut ui, "ai-header-undo");
    let forked = store.read().unwrap();
    assert_eq!(forked.len(), 2, "undo creates a second conversation");
    assert!(
        forked
            .iter()
            .all(|r| r["messages"].as_array().unwrap().len() == 50)
    );
    assert_eq!(visible(&mut ui).0.len(), 497);
    assert_eq!(
        ui.update(|window, cx| UiInputRegistry::value(window.window_handle().window_id(), &key, cx)),
        "retention again"
    );
    // Electron's undo merges pending attachments into the restored draft.
    // Removing that copy must leave the parked source selection intact.
    assert!(ui.debug_bounds("ai-remove-file-0").is_some());
    assert!(ui.debug_bounds("ai-remove-file-1").is_none());
    click(&mut ui, "ai-remove-file-0");
    assert!(ui.debug_bounds("ai-remove-file-0").is_none());
    // The original has the most recent message, even though the branch was created later.
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-row-0");
    assert_eq!(visible(&mut ui).0.last().unwrap(), "received 3");
    assert_eq!(ui.update(|w, cx| UiInputRegistry::value(w.window_handle().window_id(), &key, cx)), "");
    assert!(ui.debug_bounds("ai-remove-file-0").is_some());
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-row-1");
    assert_eq!(visible(&mut ui).0.last().unwrap(), "received 2");
    assert_eq!(ui.update(|w, cx| UiInputRegistry::value(w.window_handle().window_id(), &key, cx)), "retention again");
    assert!(ui.debug_bounds("ai-remove-file-0").is_none());
    server.join().unwrap();
}

#[::core::prelude::v1::test]
fn chat_mirror_debounces_changes_flushes_on_quit_and_reopens_the_scoped_chat() {
    use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
    use crate::shell::ui_test_support::{click, window};
    use netcatty_domain::FileVaultStore;

    let root = tempfile::tempdir().unwrap();
    let store = ChatSessionStore::new(root.path().into());
    let disk = FileVaultStore::with_dir(root.path().into());
    let record = json!({"id":"restore","scope":{"type":"terminal","targetId":"restored-tab"},"title":"Before","agentId":"catty","updatedAt":10,
        "messages":[{"id":"one","role":"user","content":"恢复这条消息","timestamp":10}]});
    disk.edit_snapshot(|v| {
        v.payload.ai_sessions = Some(vec![record]);
        Ok(())
    })
    .unwrap();
    let open = || {
        let (app, shell, mut ui) = window(root.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.tabs.push(WorkTabItem {
                    id: "restored-tab".into(),
                    title: "Local".into(),
                    kind: WorkTabKind::Local,
                    distro: None,
                    host_id: None,
                    address: None,
                    status: SessionStatus::Disconnected,
                });
                s.set_active_tab_id("restored-tab".into());
                s.side_panel_state.open_tool(SidePanelTool::AiCatty);
                cx.notify();
            });
            w.render_frame(cx);
        });
        click(&mut ui, "ai-header-history");
        (app, shell, ui)
    };
    let generation = || {
        let mut files: Vec<_> = std::fs::read_dir(root.path().join("ai-sessions-backup"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|f| f.path())
            .collect();
        files.sort_unstable();
        let rows = files
            .last()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|b| serde_json::from_slice::<Vec<Value>>(&b).ok())
            .unwrap_or_default();
        (files.len(), rows)
    };
    let (app, _shell, mut ui) = open();
    let rename = |ui: &mut VisualTestContext, name: &str| {
        click(ui, "ai-history-rename-0");
        ui.update(|w, cx| {
            w.press(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" }, cx);
            w.input(name, cx);
            w.press("enter", cx);
        });
        await_window(ui, |_| {
            (store.read().ok()?.first()?["title"] == name).then_some(())
        });
    };
    assert_eq!(generation().0, 0);
    rename(&mut ui, "First edit");
    rename(&mut ui, "After two edits");
    await_window(&mut ui, |_| {
        let (n, rows) = generation();
        (n == 1 && rows.first()?["title"] == "After two edits").then_some(())
    });
    rename(&mut ui, "Before quitting");
    app.quit();
    let (n, rows) = generation();
    assert_eq!(n, 2);
    assert_eq!(rows[0]["title"], "Before quitting");
    disk.edit_snapshot(|vault| {
        vault.payload.ai_sessions = None;
        Ok(())
    })
    .unwrap();
    let (again, shell, mut ui) = open();
    click(&mut ui, "ai-history-row-0");
    let visible = ui.update(|window, cx| {
        let s = shell.read(cx).side_panel_state.ai.clone();
        visible_chat_messages(window.window_handle().window_id(), &s, cx).0
    });
    assert_eq!(visible, ["恢复这条消息"]);
    assert_eq!(store.read().unwrap()[0]["title"], "Before quitting");
    store.delete("restore").unwrap();
    again.quit();
    let (n, rows) = generation();
    assert_eq!(n, 3);
    assert!(rows.is_empty());
    disk.edit_snapshot(|v| {
        v.payload.ai_sessions = None;
        Ok(())
    })
    .unwrap();
    let (empty, _s, mut ui) = open();
    assert!(ui.debug_bounds("ai-history-row-0").is_none());
    empty.quit();
}

#[::core::prelude::v1::test]
fn chat_recent_empty_state_keeps_scoped_rows_keyboard_and_current_update_time() {
    use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
    use crate::shell::ui_test_support::{click, window};
    let root = tempfile::tempdir().unwrap();
    let store = ChatSessionStore::new(root.path().into());
    let now = chrono::Utc::now().timestamp_millis();
    let day = 24 * 60 * 60 * 1000;
    for i in 0..5 {
        let date = now - (2 + i) * day;
        let title = if i == 1 {
            String::new()
        } else {
            "会话名称很长".repeat(45)
        };
        let target = if i == 4 { "unrelated" } else { "recent" };
        store.save(json!({"id":format!("chat{i}"),"scope":{"type":if i==4{"workspace"}else{"terminal"},"targetId":target},"title":title,"agentId":"catty","updatedAt":if i==0{now}else{date},
            "messages":[{"id":"m","role":"user","timestamp":date,"content":format!("history {i}")}]}),None).unwrap();
    }
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "recent".into(),
                title: "Local".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Disconnected,
            });
            s.set_active_tab_id("recent".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            s.side_panel_state.panel_width = 300.;
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "ai-agent-selector");
    await_window(&mut ui, |u| u.debug_bounds("sp-ai-agent-manage"));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.side_panel_state.apply(SidePanelAction::ClosePanel);
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("ai-agent-selector").is_none());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("sp-ai-agent-manage").is_none());
    click(&mut ui, "ai-header-new-chat");
    let labels = ui.update(|_, cx| netcatty_ui::i18n::Messages::current(cx));
    let recent_time: &'static str =
        Box::leak(format!("ai-recent-time-0-{}", labels.text("ai.chat.justNow")).into_boxed_str());
    let time = ui.debug_bounds(recent_time).unwrap();
    let title = ui.debug_bounds("ai-recent-title-0-named").unwrap();
    assert!(title.right() + px(15.) <= time.left());
    assert!(ui.debug_bounds("ai-recent-title-1-untitled").is_some());
    assert!(ui.debug_bounds("ai-recent-row-2").is_some());
    assert!(ui.debug_bounds("ai-recent-row-3").is_none());
    let row = ui.debug_bounds("ai-recent-row-0").unwrap();
    assert_eq!(
        row.left() - ui.debug_bounds("ai-chat-header").unwrap().left(),
        px(16.)
    );
    let all = ui.debug_bounds("ai-recent-view-all").unwrap();
    let outside = point(all.left() - px(12.), all.center().y);
    ui.simulate_mouse_down(all.center(), MouseButton::Left, Modifiers::default());
    ui.simulate_mouse_move(outside, Some(MouseButton::Left), Modifiers::default());
    ui.simulate_mouse_up(outside, MouseButton::Left, Modifiers::default());
    ui.update(|w, cx| w.press("enter", cx));
    await_window(&mut ui, |u| u.debug_bounds("ai-history-row-3"));
    assert!(ui.debug_bounds("ai-history-row-4").is_none());
    click(&mut ui, "ai-header-history");
    let second = ui.debug_bounds("ai-recent-row-1").unwrap();
    let left = point(second.left() - px(4.), second.center().y);
    ui.simulate_mouse_down(second.center(), MouseButton::Left, Modifiers::default());
    ui.simulate_mouse_move(left, Some(MouseButton::Left), Modifiers::default());
    ui.simulate_mouse_up(left, MouseButton::Left, Modifiers::default());
    ui.update(|w, cx| w.press("space", cx));
    await_window(&mut ui, |u| {
        u.update(|window, cx| {
            let state = shell.read(cx).side_panel_state.ai.clone();
            (visible_chat_messages(window.window_handle().window_id(), &state, cx).0 == ["history 1"]).then_some(())
        })
    });
}

#[::core::prelude::v1::test]
fn quick_message_settings_validate_edit_use_in_chat_and_confirm_delete() {
    use crate::shell::ui_test_support::{click, offline_window, scroll_click};
    let root = tempfile::tempdir().unwrap();
    let skill = root.path().join("Skills/help");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(
        skill.join("SKILL.md"),
        "---\nname: Help docs\ndescription: Test skill\n---\n",
    )
    .unwrap();
    let read = || {
        SettingsRuntime::open_in_dir(root.path().into())
            .unwrap()
            .settings()
            .ai
            .extras
            .get("quickMessages")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let (app, shell, mut main) = offline_window(root.path());
    let (handle, key) = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "quick".into(),
                title: "Local".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Disconnected,
            });
            s.set_active_tab_id("quick".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            let key = composer_input_key(&s.side_panel_state.ai, "quick");
            s.open_settings(w, cx);
            (s.settings_window(cx).unwrap(), key)
        })
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    click(&mut settings, "settings-tab-ai");
    scroll_click(&mut settings, "settings-ai-subtabs-tools");
    let settings_view = main.update(|_, cx| {
        handle
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<crate::chrome::settings::SettingsWindowView>()
                    .unwrap()
            })
            .unwrap()
    });
    let draft = |u: &mut VisualTestContext| {
        u.update(|_, cx| {
            settings_view
                .read(cx)
                .quick_message_draft_for_test(cx)
                .unwrap()
        })
    };
    let change = |u: &mut VisualTestContext, id, text: &str| {
        scroll_click(u, id);
        u.update(|w, cx| {
            w.press(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" }, cx);
            w.input(text, cx);
        });
        u.run_until_parked();
    };
    let err =
        |u: &mut VisualTestContext| await_window(u, |u| u.debug_bounds("quick-message-error"));
    let labels = settings.update(|_, cx| netcatty_ui::i18n::Messages::current(cx));
    scroll_click(&mut settings, "quick-add");
    scroll_click(&mut settings, "quick-save");
    err(&mut settings);
    assert_eq!(
        draft(&mut settings).3.as_deref(),
        Some(labels.text("ai.quickMessages.error.nameRequired"))
    );
    scroll_click(&mut settings, "quick-content-resize");
    let grip = settings
        .debug_bounds("quick-content-resize")
        .unwrap()
        .center();
    let old = settings.debug_bounds("quick-content").unwrap().size.height;
    settings.simulate_mouse_down(grip, MouseButton::Left, Modifiers::default());
    for dy in [5., 16., 35.] {
        settings.simulate_mouse_move(
            point(grip.x, grip.y + px(dy)),
            Some(MouseButton::Left),
            Modifiers::default(),
        );
    }
    settings.simulate_mouse_up(
        point(grip.x, grip.y + px(35.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    assert!(settings.debug_bounds("quick-content").unwrap().size.height > old + px(15.));
    change(&mut settings, "quick-name", "Help docs");
    change(&mut settings, "quick-content", "Line one.\n第二行。");
    scroll_click(&mut settings, "quick-save");
    err(&mut settings);
    assert_eq!(
        draft(&mut settings).3,
        Some(labels.format(
            "ai.quickMessages.error.slugConflictsWithSkill",
            &[("slug", "help-docs")]
        ))
    );
    assert!(read().is_empty(), "existing skill must reserve its command");
    change(&mut settings, "quick-name", "Archived Notes!");
    let current = draft(&mut settings);
    assert_eq!(
        (&*current.0, &*current.1, &*current.2),
        ("Archived Notes!", "archived-notes", "Line one.\n第二行。"),
        "{current:?}"
    );
    scroll_click(&mut settings, "quick-save");
    await_window(&mut settings, |_| (read().len() == 1).then_some(()));
    let first = read().remove(0);
    assert_eq!(first["slug"], "archived-notes");
    assert_eq!(first["content"], "Line one.\n第二行。");
    scroll_click(&mut settings, "quick-add");
    change(&mut settings, "quick-name", "Archived Notes");
    change(&mut settings, "quick-content", "other");
    scroll_click(&mut settings, "quick-save");
    err(&mut settings);
    assert_eq!(
        draft(&mut settings).3.as_deref(),
        Some(labels.text("ai.quickMessages.error.slugTaken"))
    );
    assert_eq!(read().len(), 1);
    scroll_click(&mut settings, "quick-cancel");
    scroll_click(&mut settings, "quick-edit-0");
    change(&mut settings, "quick-slug", "RECAP!");
    change(&mut settings, "quick-name", "New title");
    change(&mut settings, "quick-description", "Manual command");
    scroll_click(&mut settings, "quick-save");
    await_window(&mut settings, |_| {
        (read()[0]["slug"] == "recap").then_some(())
    });
    assert_eq!(read()[0]["id"], first["id"]);
    assert_eq!(read()[0]["description"], "Manual command");
    main.update(|w, cx| {
        w.refresh();
        w.render_frame(cx);
        UiInputRegistry::focus(&key, w, cx);
        w.input("draft /rec", cx);
    });
    await_window(&mut main, |u| u.debug_bounds("ai-slash-recap"));
    click(&mut main, "ai-slash-recap");
    assert_eq!(
        main.update(|window, cx| UiInputRegistry::value(window.window_handle().window_id(), &key, cx)),
        "draft Line one.\n第二行。"
    );
    let labels = settings.update(|_, cx| netcatty_ui::i18n::Messages::current(cx));
    scroll_click(&mut settings, "quick-delete-0");
    app.simulate_prompt_answer(labels.text("common.cancel"));
    settings.run_until_parked();
    assert_eq!(read().len(), 1);
    scroll_click(&mut settings, "quick-delete-0");
    let replace_content = |text: &str| {
        SettingsRuntime::open_in_dir(root.path().into()).unwrap().update_settings(|s| {
            s.ai.extras.get_mut("quickMessages").unwrap()[0]["content"] = json!(text);
        }).unwrap();
    };
    replace_content("newer");
    app.simulate_prompt_answer(labels.text("common.delete"));
    settings.run_until_parked();
    assert_eq!(read()[0]["content"], "newer");
    let hub = crate::chrome::overlays::ToastHub::global();
    let conflict = hub.snapshot().into_iter()
        .find(|t| t.message == labels.text("ai.toolSettings.conflict")).unwrap();
    assert!(hub.dismiss(&conflict.id));
    settings.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut settings, "quick-edit-0");
    change(&mut settings, "quick-content", "local");
    replace_content("latest");
    scroll_click(&mut settings, "quick-save");
    err(&mut settings);
    assert_eq!(draft(&mut settings).2, "local");
    assert_eq!(read()[0]["content"], "latest");
    scroll_click(&mut settings, "quick-cancel");
    scroll_click(&mut settings, "quick-delete-0");
    app.simulate_prompt_answer(labels.text("common.delete"));
    await_window(&mut settings, |u| u.debug_bounds("quick-empty"));
    assert!(read().is_empty());
}

#[::core::prelude::v1::test]
fn quick_message_list_sorts_titles_enforces_capacity_and_edit_limits() {
    use crate::shell::ui_test_support::{click, scroll_click, window};
    let root = tempfile::tempdir().unwrap();
    let mut setup = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    let rows = (0..200)
        .rev()
        .map(|i| {
            json!({"id":format!("p{i}"),"name":if i==0{"Alpha".into()}else{format!("Name {i}")},
        "slug":format!("s-{i}"),"content":"Saved text"})
        })
        .collect::<Vec<_>>();
    setup
        .update_settings(|s| {
            s.ai.extras.insert("quickMessages".into(), json!(rows));
        })
        .unwrap();
    let (app, shell, mut main) = window(root.path());
    let (handle, view) = main.update(|w, cx| {
        let handle = shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        });
        let view = handle
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<crate::chrome::settings::SettingsWindowView>()
                    .unwrap()
            })
            .unwrap();
        (handle, view)
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-ai");
    scroll_click(&mut ui, "settings-ai-subtabs-tools");
    let draft = |u: &mut VisualTestContext| {
        u.update(|_, cx| view.read(cx).quick_message_draft_for_test(cx).unwrap())
    };
    scroll_click(&mut ui, "quick-edit-0");
    assert_eq!(draft(&mut ui).0, "Alpha");
    scroll_click(&mut ui, "quick-close");
    scroll_click(&mut ui, "quick-add");
    scroll_click(&mut ui, "quick-name");
    ui.update(|w, cx| w.input(&format!("custom{}", "猫".repeat(130)), cx));
    ui.run_until_parked();
    let fields = draft(&mut ui);
    assert_eq!(fields.0.encode_utf16().count(), 120);
    assert_eq!(fields.1, "custom");
    scroll_click(&mut ui, "quick-content");
    ui.update(|w, cx| w.input("Test", cx));
    scroll_click(&mut ui, "quick-save");
    await_window(&mut ui, |u| u.debug_bounds("quick-message-error"));
    let expected = ui.update(|_, cx| {
        netcatty_ui::i18n::Messages::current(cx)
            .format("ai.quickMessages.error.maxItems", &[("max", "200")])
    });
    assert_eq!(draft(&mut ui).3, Some(expected));
    let saved = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    assert_eq!(saved.settings().ai.extras["quickMessages"], json!(rows));
}

#[::core::prelude::v1::test]
fn user_skills_settings_refresh_warn_and_open_only_the_profile_folder() {
    use crate::shell::ui_test_support::{click, scroll_click, window};
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(dir.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-ai");
    scroll_click(&mut ui, "settings-ai-subtabs-tools");
    ui.run_until_parked();
    ui.cx.background_executor.advance_clock(Duration::from_millis(525));
    await_window(&mut ui, |u| u.debug_bounds("skills-empty"));
    assert!(ui.debug_bounds("ai-mcp-add-btn").is_none());
    scroll_click(&mut ui, "ai-mcp-servers-toggle");
    scroll_click(&mut ui, "ai-mcp-add-btn");
    scroll_click(&mut ui, "ai-mcp-servers-toggle");
    assert!(ui.debug_bounds("ai-mcp-save").is_none());
    scroll_click(&mut ui, "ai-mcp-servers-toggle");
    scroll_click(&mut ui, "ai-mcp-cancel");
    scroll_click(&mut ui, "ai-mcp-servers-toggle");
    let path = dir.path().join("Skills");
    let readme = path.join("README.txt");
    assert!(
        std::fs::read_to_string(&readme)
            .unwrap()
            .contains("Minimal SKILL.md:")
    );
    std::fs::write(&readme, "Original notes").unwrap();
    let proper = path.join("Notes");
    std::fs::create_dir(&proper).unwrap();
    let spec = proper.join("SKILL.md");
    std::fs::write(&spec, "---\nname: Notes\ndescription: 我的笔记\n---\n").unwrap();
    let missing = path.join("Needs file");
    std::fs::create_dir(&missing).unwrap();
    scroll_click(&mut ui, "ai-user-skills-reload");
    await_window(&mut ui, |u| u.debug_bounds("skills-row-Notes"));
    assert!(ui.debug_bounds("skills-row-Needs file").is_some());
    let labels = ui.update(|_, cx| netcatty_ui::i18n::Messages::current(cx));
    let summary = |ready, warn| -> &'static str {
        Box::leak(
            format!(
                "skills-summary-{}",
                labels.format(
                    "ai.userSkills.summary",
                    &[("ready", ready), ("warnings", warn)]
                )
            )
            .into_boxed_str(),
        )
    };
    assert!(ui.debug_bounds(summary("1", "1")).is_some());
    std::fs::write(missing.join("SKILL.md"), std::fs::read(&spec).unwrap()).unwrap();
    scroll_click(&mut ui, "ai-user-skills-open");
    let duplicate_summary = summary("0", "2");
    await_window(&mut ui, |u| u.debug_bounds(duplicate_summary));
    assert_eq!(
        app.opened_url(),
        Some(url::Url::from_directory_path(&path).unwrap().to_string())
    );
    assert_eq!(std::fs::read_to_string(&readme).unwrap(), "Original notes");
    let backup = dir.path().join("original-skills");
    std::fs::rename(&path, &backup).unwrap();
    std::fs::write(&path, "not a folder").unwrap();
    scroll_click(&mut ui, "ai-user-skills-reload");
    await_window(&mut ui, |u| {
        u.debug_bounds("skills-row-Notes").is_none().then_some(())
    });
    std::fs::remove_file(&path).unwrap();
    std::fs::rename(backup, &path).unwrap();
    scroll_click(&mut ui, "ai-user-skills-reload");
    await_window(&mut ui, |u| u.debug_bounds("skills-row-Notes"));
}

#[::core::prelude::v1::test]
fn chat_storage_import_reports_omissions_and_recovers_only_live_scope_pointers_once() {
    use crate::shell::ui_test_support::{click, scroll_click, window};
    use netcatty_domain::{FileVaultStore,models::DesktopHistoryImport};
    const MAP:&str="netcatty_ai_active_session_map_v1";
    let dir=tempfile::tempdir().unwrap();
    let store=FileVaultStore::with_dir(dir.path().into());
    let one=json!({"id":"kept","scope":{"type":"global"},"title":"History","agentId":"catty","updatedAt":10,"messages":[]});
    let bytes=serde_json::to_vec(&one).unwrap().len();
    store.edit_snapshot(|snapshot| {
        snapshot.payload.ai_sessions=Some(vec![one]);
        snapshot.desktop_history_import=Some(DesktopHistoryImport{
            skipped_chats:3,
            skipped_replays:1,
            selections: [
                ("global:".into(),Some("kept".into())),
                ("workspace:old".into(),Some("deleted".into())),
                ("terminal:open".into(),None)
            ].into_iter().collect(),
        });
        Ok(())
    }).unwrap();
    let open=|| SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    let mut stale=open();
    let (app,shell,mut main)=window(dir.path());
    assert_eq!(open().local_ui::<Value>(MAP),Some(json!({"global:":"kept","terminal:open":null})));
    let handle=main.update(|w,cx|shell.update(cx,|s,cx|{
        s.open_settings(w,cx);
        s.settings_window(cx).unwrap()
    }));
    let mut ui=VisualTestContext::from_window(handle,&app);
    ui.update(|w,cx|w.render_frame(cx));
    click(&mut ui,"settings-tab-ai");
    scroll_click(&mut ui,"settings-ai-subtabs-tools");
    scroll_click(&mut ui,"ai-chat-history-message-cap");
    let m=ui.update(|_,cx|netcatty_ui::i18n::Messages::current(cx));
    let status=|description:&str|->&'static str {
        let notice=m.format("ai.chatHistory.storageUsage.importSkipped",&[
            ("chats",&m.with_numbers(|n|n.integer(3))),
            ("replays",&m.with_numbers(|n|n.integer(1))),
        ]);
        Box::leak(format!("ai-history-storage-status-{description} {notice}").into_boxed_str())
    };
    assert!(ui.debug_bounds(status(m.text("ai.chatHistory.storageUsage.description"))).is_some());
    scroll_click(&mut ui,"ai-chat-history-storage-usage");
    let unit=match m.locale(){"en"|"zh-TW"=>"byte","ru"=>"Б",_=>"B"};
    let result=status(&m.format("ai.chatHistory.storageUsage.result",&[
        ("count","1"),("size",&format!("{bytes} {unit}")),
    ]));
    await_window(&mut ui,|u|u.debug_bounds(result));
    open().update_local_ui::<Value>(MAP,|v|*v=json!({})).unwrap();
    let snapshot=main.read(|cx|shell.read(cx).vault_runtime.as_ref().unwrap().snapshot().clone());
    stale.adopt_history_selections(&snapshot).unwrap();
    assert_eq!(open().local_ui::<Value>(MAP),Some(json!({})));
    app.quit();
    let (_app,_shell,_main)=window(dir.path());
    assert_eq!(open().local_ui::<Value>(MAP),Some(json!({})));
}

#[::core::prelude::v1::test]
fn number_hold_repeats_after_delay_and_stops_on_outside_release_or_blur() {
    use crate::shell::ui_test_support::{click, scroll_click, window};
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(dir.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w,cx| { w.activate_window(); w.render_frame(cx); });
    click(&mut ui, "settings-tab-ai");
    scroll_click(&mut ui, "settings-ai-subtabs-tools");
    scroll_click(&mut ui, "ai-chat-history-message-cap");
    let read = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap().settings().ai.session_message_cap();
    let press = |ui: &mut VisualTestContext, id: &'static str| {
        let position = ui.debug_bounds(id).unwrap().center();
        ui.simulate_event(MouseMoveEvent { position, ..Default::default() });
        ui.simulate_event(MouseDownEvent { position, button: MouseButton::Left, click_count: 1, ..Default::default() });
        ui.run_until_parked();
    };
    let advance = |ui: &mut VisualTestContext, ms| {
        ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(ms));
        ui.run_until_parked();
        ui.update(|w,cx|w.render_frame(cx));
    };
    press(&mut ui, "ai-chat-history-message-cap-up");
    assert_eq!(read(),201);
    advance(&mut ui,499);
    assert_eq!(read(),201);
    advance(&mut ui,1);
    assert_eq!(read(),202);
    advance(&mut ui,50);
    assert_eq!(read(),203);
    let down = ui.debug_bounds("ai-chat-history-message-cap-down").unwrap().center();
    ui.simulate_mouse_move(down, Some(MouseButton::Left), Default::default());
    advance(&mut ui,50);
    assert_eq!(read(),202);
    ui.simulate_mouse_move(point(px(2.),px(2.)), Some(MouseButton::Left), Default::default());
    advance(&mut ui,50);
    assert_eq!(read(),203);
    ui.simulate_event(MouseUpEvent {
        position: point(px(2.),px(2.)), button: MouseButton::Left, click_count: 1, ..Default::default()
    });
    advance(&mut ui,200);
    assert_eq!(read(),203);
    press(&mut ui, "ai-chat-history-message-cap-down");
    advance(&mut ui,500);
    assert_eq!(read(),201);
    ui.update(|w,cx|w.blur(cx));
    advance(&mut ui,100);
    assert_eq!(read(),201);
}
