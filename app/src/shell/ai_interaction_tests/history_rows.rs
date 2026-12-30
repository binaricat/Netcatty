use super::*;
use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
use crate::shell::ui_test_support::{click, window};

#[::core::prelude::v1::test]
fn scoped_history_row_keyboard_mouse_and_delete_return_to_the_right_view() {
    let dir = tempfile::tempdir().unwrap();
    let store = ChatSessionStore::new(dir.path().into());
    for (id, tab, date) in [
        ("first", "a", 4),
        ("second", "a", 3),
        ("third", "a", 2),
        ("saved", "a", 1),
        ("other", "b", 1),
    ] {
        store
            .save(
                json!({
                    "id":id, "agentId":"catty", "title":format!("{} {id}", "长标题".repeat(60)),
                    "createdAt":date, "updatedAt":date, "scope":{"type":if tab=="b" {"workspace"} else {"terminal"},"targetId":tab},
                    "messages":[{"id":id,"role":"user","timestamp":date,"content":id}]
                }),
                None,
            )
            .unwrap();
    }
    SettingsRuntime::open_in_dir(dir.path().into())
        .unwrap()
        .update_local_ui::<Value>("netcatty_ai_active_session_map_v1", |v| {
            *v = json!({"terminal:a":"saved"})
        })
        .unwrap();
    let (_, shell, mut ui) = window(dir.path());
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
            s.side_panel_state.panel_width = 320.;
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });
    let messages = |ui: &mut VisualTestContext| {
        ui.update(|window, cx| {
            let state = shell.read(cx).side_panel_state.ai.clone();
            visible_chat_messages(window.window_handle().window_id(), &state, cx).0
        })
    };
    assert!(messages(&mut ui).is_empty());
    click(&mut ui, "ai-header-history");
    let head = ui.debug_bounds("ai-history-head").unwrap();
    let scoped = ui.debug_bounds("ai-history-scoped").unwrap();
    let all = ui.debug_bounds("ai-history-global").unwrap();
    let more = ui.debug_bounds("ai-history-files").unwrap();
    let close = ui.debug_bounds("ai-history-close").unwrap();
    let search = ui.debug_bounds("ai-history-search-frame").unwrap();
    let icon = ui.debug_bounds("ai-history-search-icon").unwrap();
    assert!((head.size.height - px(47.5)).abs() <= px(1.), "{head:?}");
    assert!(
        (scoped.size.height - px(20.5)).abs() <= px(1.),
        "{scoped:?}"
    );
    assert!((all.left() - scoped.right()).abs() <= px(1.));
    assert_eq!(more.size, size(px(14.), px(14.)));
    assert_eq!(close.size, more.size);
    assert_eq!(close.left() - more.right(), px(8.));
    assert_eq!(head.right() - close.right(), px(16.));
    assert_eq!(search.size.height, px(32.));
    assert_eq!(search.top() - head.bottom(), px(8.));
    assert!((icon.left() - search.left() - px(10.)).abs() <= px(1.));
    assert!((icon.center().y - search.center().y).abs() <= px(1.));
    // The search icon sits over the input, so clicking it must allow typing immediately.
    click(&mut ui, "ai-history-search-icon");
    ui.update(|w, cx| {
        let key = format!(
            "{}.history-search",
            composer_input_key(&shell.read(cx).side_panel_state.ai, "a")
        );
        let field = UiInputRegistry::ensure(&key, "", "Search", w, cx);
        assert!(
            field.focus_handle(cx).is_focused(w),
            "clicking the search icon must focus its field"
        );
        w.input("saved", cx);
        assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), &key, cx), "saved");
    });
    await_window(&mut ui, |ui| ui.debug_bounds("ai-history-clear"));
    assert_eq!(
        ui.debug_bounds("ai-history-clear").unwrap().size,
        size(px(12.), px(12.))
    );
    composer_layout::focus_and_press(&mut ui, "ai-history-clear", "enter");
    await_window(&mut ui, |ui| ui.debug_bounds("ai-history-delete-3"));
    click(&mut ui, "ai-history-delete-3");
    await_window(&mut ui, |ui| {
        (ui.debug_bounds("ai-history-row-0").is_none() && messages(ui).is_empty()).then_some(())
    });
    assert!(store.read().unwrap().iter().all(|r| r["id"] != "saved"));
    for (id, key, chat) in [
        ("ai-history-rename-1", "enter", "second"),
        ("ai-history-delete-0", "space", "first"),
    ] {
        click(&mut ui, "ai-header-history");
        let title = await_window(&mut ui, |ui| ui.debug_bounds("ai-history-title-0"));
        let time = ui.debug_bounds("ai-history-time-0").unwrap();
        let pencil = ui.debug_bounds("ai-history-rename-0").unwrap();
        let trash = ui.debug_bounds("ai-history-delete-0").unwrap();
        assert_eq!(pencil.size, size(px(16.), px(16.)));
        assert_eq!(trash.size, pencil.size);
        assert_eq!(time.left() - title.right(), px(12.));
        assert_eq!(pencil.left() - time.right(), px(8.));
        assert_eq!(trash.left() - pencil.right(), px(8.));
        for (trigger, tooltip) in [
            (pencil, "ai-history-rename-tooltip"),
            (trash, "ai-history-delete-tooltip"),
        ] {
            ui.simulate_mouse_move(trigger.center(), None, Modifiers::default());
            ui.run_until_parked();
            ui.cx
                .background_executor
                .advance_clock(Duration::from_millis(310));
            let tip = await_window(&mut ui, |ui| ui.debug_bounds(tooltip));
            assert_eq!(tip.size.height, px(28.));
            let viewport = ui.update(|w, _| w.viewport_size().width);
            let expected_left =
                (trigger.center().x - tip.size.width / 2.).clamp(px(0.), viewport - tip.size.width);
            assert!(
                (tip.left() - expected_left).abs() <= px(1.),
                "tip {tip:?}, trigger {trigger:?}, viewport {viewport:?}"
            );
            assert!(
                (trigger.top() - tip.bottom() - px(4.)).abs() <= px(1.),
                "tip {tip:?}, trigger {trigger:?}"
            );
        }
        if id == "ai-history-rename-1" {
            composer_layout::focus_and_press(&mut ui, "ai-history-row-1", "tab");
            await_window(&mut ui, |ui| ui.debug_bounds("ai-history-rename-tooltip"));
            ui.update(|w, cx| w.press("escape", cx));
            await_window(&mut ui, |ui| {
                (ui.debug_bounds("ai-history-row-1").is_some()
                    && ui.debug_bounds("ai-history-rename-tooltip").is_none())
                .then_some(())
            });
            ui.update(|w, cx| w.press(key, cx));
        } else {
            composer_layout::focus_and_press(&mut ui, id, key);
        }
        await_window(&mut ui, |ui| {
            (ui.debug_bounds("ai-history-row-0").is_none() && messages(ui) == [chat]).then_some(())
        });
        assert_eq!(store.read().unwrap().len(), 4);
    }
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-rename-1");
    ui.update(|w, cx| {
        let key = format!(
            "{}.rename",
            composer_input_key(&shell.read(cx).side_panel_state.ai, "a")
        );
        UiInputRegistry::set_value(&key, "", w, cx);
        w.input("Renamed scoped", cx);
    });
    click(&mut ui, "ai-history-time-1");
    await_window(&mut ui, |ui| {
        (ui.debug_bounds("ai-history-row-0").is_none() && messages(ui) == ["second"]).then_some(())
    });
    assert!(store
        .read()
        .unwrap()
        .iter()
        .any(|r| r["id"] == "second" && r["title"] == "Renamed scoped"));
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-row-0");
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-delete-1");
    await_window(&mut ui, |ui| {
        (ui.debug_bounds("ai-history-row-0").is_some()
            && ui.debug_bounds("ai-history-row-2").is_none())
        .then_some(())
    });
    assert!(store.read().unwrap().iter().all(|r| r["id"] != "second"));
    click(&mut ui, "ai-history-delete-0");
    await_window(&mut ui, |ui| {
        (ui.debug_bounds("ai-history-row-0").is_none() && messages(ui).is_empty()).then_some(())
    });
    assert_eq!(store.read().unwrap().len(), 2);
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-delete-0");
    await_window(&mut ui, |ui| {
        (ui.debug_bounds("ai-history-row-0").is_none() && messages(ui).is_empty()).then_some(())
    });
    let kept = store.read().unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0]["id"], "other");
    click(&mut ui, "ai-header-history");
    composer_layout::focus_and_press(&mut ui, "ai-history-global", "enter");
    await_window(&mut ui, |ui| ui.debug_bounds("ai-manager-search"));
    composer_layout::focus_and_press(&mut ui, "ai-history-scoped", "space");
    await_window(&mut ui, |ui| ui.debug_bounds("ai-history-search-frame"));
    composer_layout::focus_and_press(&mut ui, "ai-history-close", "enter");
    await_window(&mut ui, |ui| {
        ui.debug_bounds("ai-history-search-frame")
            .is_none()
            .then_some(())
    });
}

#[::core::prelude::v1::test]
fn header_exports_a_restored_system_only_chat_and_disables_an_empty_draft() {
    let dir = tempfile::tempdir().unwrap();
    let store = ChatSessionStore::new(dir.path().into());
    let record = json!({
        "id": "metadata-only", "title": "İ Work", "agentId": "catty",
        "createdAt": 1786147200000.5_f64, "updatedAt": 1786147200001.5_f64,
        "scope": {"type": "terminal", "targetId": "a"},
        "messages": [{"id":"metadata","role":"system","content":"仅保存在历史记录中的说明",
                      "timestamp":1786147200000.75_f64}],
        "retainedMetadata": {"unrecognized":true}
    });
    store.save(record.clone(), None).unwrap();
    let (app, shell, mut ui) = window(dir.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "a".into(),
                title: "A".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Connected,
            });
            s.set_active_tab_id("a".into());
            s.side_panel_state.panel_width = 320.;
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "ai-header-export");
    assert!(ui.debug_bounds("ai-export-json").is_none());
    click(&mut ui, "ai-header-history");
    await_window(&mut ui, |ui| ui.debug_bounds("ai-history-row-0"));
    click(&mut ui, "ai-history-row-0");
    assert!(ui.update(|window, cx| {
        let state = shell.read(cx).side_panel_state.ai.clone();
        visible_chat_messages(window.window_handle().window_id(), &state, cx).0.is_empty()
    }));
    for panel_width in [320., 480.] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.side_panel_state.panel_width = panel_width;
                cx.notify();
            });
            w.render_frame(cx);
        });
        click(&mut ui, "ai-header-export");
        let menu = await_window(&mut ui, |u| u.debug_bounds("ai-export-menu"));
        let header = ui.debug_bounds("ai-header-export").unwrap();
        let heading = ui.debug_bounds("ai-export-heading").unwrap();
        assert_eq!(menu.size.width, px(160.));
        assert!((menu.size.height - px(163.)).abs() <= px(1.));
        assert!((menu.top() - header.bottom() - px(6.)).abs() <= px(1.));
        assert!((menu.right() - header.right()).abs() <= px(1.));
        assert_eq!(heading.size.height, px(23.));
        let mut top = heading.bottom();
        for id in ["ai-export-md", "ai-export-json", "ai-export-txt", "ai-handoff"] {
            let row = ui.debug_bounds(id).unwrap();
            assert!((row.top() - top).abs() <= px(1.));
            assert!((row.size.height - px(31.5)).abs() <= px(1.));
            assert!((row.left() - menu.left() - px(7.)).abs() <= px(1.));
            top = row.bottom();
        }
        click(&mut ui, "ai-header-export");
        assert!(ui.debug_bounds("ai-export-menu").is_none());
    }
    let header = ui.debug_bounds("ai-header-export").unwrap();
    let (handle, viewport) = ui.update(|w, _| (w.window_handle(), w.viewport_size()));
    app.simulate_window_resize(handle, size(viewport.width, header.bottom() + px(22.)));
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "ai-header-export");
    let short_menu = await_window(&mut ui, |u| u.debug_bounds("ai-export-menu"));
    let header = ui.debug_bounds("ai-header-export").unwrap();
    assert!(
        (short_menu.bottom() - header.top() + px(6.)).abs() <= px(1.),
        "short menu {short_menu:?}, trigger {header:?}"
    );
    assert!(short_menu.top() >= px(7.) && short_menu.size.height < px(163.));
    click(&mut ui, "ai-header-export");
    assert!(ui.debug_bounds("ai-export-menu").is_none());
    app.simulate_window_resize(handle, viewport);
    ui.update(|w, cx| w.render_frame(cx));
    composer_layout::focus_and_press(&mut ui, "ai-header-export", "enter");
    await_window(&mut ui, |ui| ui.debug_bounds("ai-export-json"));
    composer_layout::focus_and_press(&mut ui, "ai-export-json", "space");
    assert!(app.did_prompt_for_new_path());
    let saved = dir.path().join("netcatty-i-work-2026-08-08.json");
    app.simulate_new_path_selection(|_| Some(saved.clone()));
    let exported: Value = await_window(&mut ui, |_| {
        serde_json::from_slice(&std::fs::read(&saved).ok()?).ok()
    });
    assert_eq!(exported, record);
    assert_eq!(store.read().unwrap(), vec![record]);
    click(&mut ui, "ai-header-new-chat");
    click(&mut ui, "ai-header-export");
    assert!(ui.debug_bounds("ai-export-json").is_none());
}

pub(super) fn open_chat_history(shell: &Entity<NetcattyShell>, ui: &mut VisualTestContext, id: &str) {
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: id.into(),
                title: id.into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Disconnected,
            });
            s.set_active_tab_id(id.into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(ui, "ai-header-history");
}

#[::core::prelude::v1::test]
fn scoped_and_global_search_keep_the_suffix_and_apply_their_own_limits() {
    let dir = tempfile::tempdir().unwrap();
    let (_, shell, mut ui) = window(dir.path());
    open_chat_history(&shell, &mut ui, "history-search");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.side_panel_state.panel_width = 320.;
            cx.notify();
        });
        w.render_frame(cx);
    });
    for (global, max, search, clear) in [
        (false, 256, "ai-history-search", "ai-history-clear"),
        (true, 200, "ai-manager-search", "ai-manager-clear"),
    ] {
        if global {
            click(&mut ui, "ai-history-global");
        }
        let (key, field) = ui.update(|w, cx| {
            let state = &shell.read(cx).side_panel_state.ai;
            let suffix = if global {
                "manager-search"
            } else {
                "history-search"
            };
            let key = format!(
                "{}.{suffix}",
                composer_input_key(state, &state.terminal_scope)
            );
            let field = UiInputRegistry::ensure(&key, "", "", w, cx);
            (key, field)
        });
        click(&mut ui, search);
        ui.update(|w, cx| {
            w.input("首尾", cx);
            field.update(cx, |f, cx| f.set_selected_range(3..3, cx));
            cx.write_to_clipboard(ClipboardItem::new_string("📚".repeat(300)));
            w.press(
                if cfg!(target_os = "macos") {
                    "cmd-v"
                } else {
                    "ctrl-v"
                },
                cx,
            );
            w.render_frame(cx);
            assert_eq!(
                UiInputRegistry::value(w.window_handle().window_id(), &key, cx),
                format!("首{}尾", "📚".repeat((max - 2) / 2))
            );
        });
        let (frame, icon) = if global { ("ai-manager-search-frame", "ai-manager-search-icon") } else { ("ai-history-search-frame", "ai-history-search-icon") };
        let frame = ui.debug_bounds(frame).unwrap();
        let icon = ui.debug_bounds(icon).unwrap();
        let button = ui.debug_bounds(clear).unwrap();
        assert_eq!(frame.size.height, px(32.));
        assert_eq!(icon.size.width, px(13.));
        assert_eq!(button.size.width, px(12.));
        assert!((icon.left() - frame.left() - px(10.)).abs() <= px(1.));
        assert!((frame.right() - button.right() - px(8.)).abs() <= px(1.));
        ui.update(|_,cx| {
            let value=field.read(cx).value();
            assert_eq!(field.read(cx).cursor(), value.len() - "尾".len());
        });
        click(&mut ui, clear);
        ui.update(|w, cx| {
            assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), &key, cx), "");
            assert_eq!(field.read(cx).focus_handle(cx).is_focused(w), !global);
        });
    }
}

#[::core::prelude::v1::test]
fn bulk_delete_confirmation_tracks_chats_removed_in_another_window() {
    let dir = tempfile::tempdir().unwrap();
    let store = ChatSessionStore::new(dir.path().into());
    for (id, time) in [("second", 3), ("first", 2), ("untouched", 1)] {
        store
            .save(
                json!({"id":id,"title":id,"agentId":"catty","updatedAt":time,
            "scope":{"type":"terminal","targetId":"offscreen"},
            "messages":[{"id":id,"role":"user","timestamp":time,"content":id}]}),
                None,
            )
            .unwrap();
    }
    let (app, a, mut first) = window(dir.path());
    let (handle, b) = app.update(|cx| {
        let appearance = a.read(cx).appearance.clone();
        let vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        let settings = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
            cx.new(|cx| NetcattyShell::with_storage(appearance, Some(vault), Some(settings), w, cx))
        })
        .unwrap()
    });
    let mut second = VisualTestContext::from_window(handle, &app);
    for (shell, ui, id) in [(&a, &mut first, "left"), (&b, &mut second, "right")] {
        open_chat_history(shell, ui, id);
        click(ui, "ai-history-global");
        await_window(ui, |u| u.debug_bounds("ai-manager-row-2"));
    }
    click(&mut first, "ai-history-files");
    click(&mut first, "ai-history-select");
    click(&mut first, "ai-manager-row-0");
    click(&mut first, "ai-manager-row-1");
    click(&mut first, "ai-manager-bulk-delete");
    await_window(&mut first, |u| {
        u.debug_bounds("ai-manager-delete-dialog-confirm")
    });
    for remaining in [1, 0] {
        first.update(|w, cx| {
            use gpui_kit::test::TestQueryExt;
            let count = (remaining + 1).to_string();
            let labels = netcatty_ui::i18n::Messages::current(cx);
            for key in [
                "ai.chat.managerBulkDeleteTitle",
                "ai.chat.managerBulkDeleteMessage",
            ] {
                let expected = labels.format(key, &[("n", &count)]);
                assert!(
                    w.try_find_by_label(&expected).is_some(),
                    "missing dialog text: {expected}"
                );
            }
        });
        click(&mut second, "ai-manager-menu-0");
        click(&mut second, "ai-manager-delete");
        click(&mut second, "ai-manager-delete-dialog-confirm");
        assert_eq!(store.read().unwrap().len(), remaining + 1);
        first.update(|w, cx| w.render_frame(cx));
    }
    assert!(
        first
            .debug_bounds("ai-manager-delete-dialog-confirm")
            .is_none(),
        "the other window removed every selected chat, leaving nothing to confirm"
    );
    assert!(first.debug_bounds("ai-manager-row-0").is_some());
    assert_eq!(store.read().unwrap()[0]["id"], "untouched");

    click(&mut first, "ai-manager-cancel");
    click(&mut first, "ai-manager-menu-0");
    click(&mut first, "ai-manager-delete");
    click(&mut second, "ai-manager-menu-0");
    click(&mut second, "ai-manager-delete");
    click(&mut second, "ai-manager-delete-dialog-confirm");
    first.update(|w, cx| {
        use gpui_kit::test::TestQueryExt;
        w.render_frame(cx);
        let message = netcatty_ui::i18n::Messages::current(cx)
            .format("ai.chat.managerDeleteMessage", &[("title", "untouched")]);
        assert!(
            w.try_find_by_label(&message).is_some(),
            "single delete lost its chosen title"
        );
    });
    click(&mut first, "ai-manager-delete-dialog-cancel");
    assert!(first
        .debug_bounds("ai-manager-delete-dialog-confirm")
        .is_none());
    assert!(store.read().unwrap().is_empty());
}

#[::core::prelude::v1::test]
fn assistant_dropdown_preserves_row_positions_and_scrolls_to_settings() {
    for count in [2, 42] {
        let dir = tempfile::tempdir().unwrap();
        let mut settings = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        let agents: Vec<_> = (0..count)
            .map(|i| {
                json!({
                    "id":format!("x{i}"), "name":format!("助手 {i}"), "sdkBackend":"codex",
                    "command":"local read only", "enabled":true
                })
            })
            .collect();
        settings
            .update_settings(|cfg| {
                cfg.ai
                    .extras
                    .insert("externalAgents".into(), Value::Array(agents));
            })
            .unwrap();
        let (app, shell, mut ui) = window(dir.path());
        open_chat_history(&shell, &mut ui, "agent-regression");
        click(&mut ui, "ai-header-history");
        if count > 2 {
            let handle = ui.update(|w, _| w.window_handle());
            app.simulate_window_resize(handle, size(px(960.), px(480.)));
            ui.update(|w, cx| w.render_frame(cx));
        }
        click(&mut ui, "ai-agent-selector");
        let menu = await_window(&mut ui, |u| u.debug_bounds("ai-agent-menu"));
        let trigger = ui.debug_bounds("ai-agent-selector").unwrap();
        let builtin = ui.debug_bounds("sp-ai-agent-opt-catty").unwrap();
        let first = ui.debug_bounds("sp-ai-agent-opt-x0").unwrap();
        assert_eq!(menu.size.width, px(256.));
        assert!((menu.left() - trigger.left()).abs() <= px(1.));
        assert!((menu.top() - trigger.bottom() - px(6.)).abs() <= px(1.));
        assert_eq!(builtin.top() - menu.top(), px(1.));
        assert_eq!(builtin.size.height, px(36.));
        assert_eq!(first.top() - menu.top(), px(73.));
        if count == 2 {
            assert_eq!(menu.size.height, px(191.));
            assert_eq!(
                ui.debug_bounds("sp-ai-agent-manage").unwrap().top() - menu.top(),
                px(154.)
            );
            click(&mut ui, "ai-agent-selector");
            assert!(ui.debug_bounds("ai-agent-menu").is_none());
        } else {
            assert!(ui
                .debug_bounds("sp-ai-agent-manage")
                .is_none_or(|r| r.bottom() > menu.bottom()));
            for _ in 0..18 {
                ui.simulate_event(ScrollEvent {
                    position: menu.center(),
                    delta: ScrollDelta::Pixels(point(px(0.), px(-150.))),
                    ..Default::default()
                });
                ui.update(|w, cx| w.render_frame(cx));
            }
            let last = ui.debug_bounds("sp-ai-agent-manage").unwrap();
            assert!(last.top() > menu.top() && last.bottom() <= menu.bottom(), "after scrolling to settings, item {last:?}, list {menu:?}, refreshed list {:?}",ui.debug_bounds("ai-agent-menu"));
            click(&mut ui, "sp-ai-agent-manage");
            assert!(ui.debug_bounds("ai-agent-menu").is_none());
            assert!(ui.update(|_, cx| shell.read(cx).settings_window(cx).is_some()));
        }
    }
}

#[::core::prelude::v1::test]
fn history_file_menu_matches_each_scope_and_stays_reachable_in_a_short_window() {
    let directory = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(directory.path());
    open_chat_history(&shell, &mut ui, "file-menu");
    for global in [false, true] {
        if global {
            click(&mut ui, "ai-history-global");
        }
        click(&mut ui, "ai-history-files");
        let menu = await_window(&mut ui, |u| u.debug_bounds("ai-history-file-menu"));
        let trigger = ui.debug_bounds("ai-history-files").unwrap();
        let import = ui.debug_bounds("ai-history-import").unwrap();
        let replace = ui.debug_bounds("ai-history-replace").unwrap();
        let export = ui.debug_bounds("ai-history-export").unwrap();
        assert_eq!(menu.size, size(px(152.), px(if global { 139. } else { 100. })));
        assert!((menu.right() - trigger.right()).abs() <= px(1.));
        assert!((menu.top() - trigger.bottom() - px(4.)).abs() <= px(1.));
        assert_eq!(import.top() - menu.top(), px(if global { 44. } else { 5. }));
        assert_eq!(replace.top() - import.top(), px(30.));
        assert_eq!(export.top() - replace.top(), px(30.));
        assert_eq!(replace.size.height, px(30.));
        assert_eq!(export.size.height, px(30.));
        if global {
            let select = ui.debug_bounds("ai-history-select").unwrap();
            assert_eq!(select.top() - menu.top(), px(5.));
            ui.simulate_keystrokes("end up enter");
        } else {
            ui.simulate_keystrokes("home down enter");
        }
        await_window(&mut ui, |u| u.debug_bounds("ai-history-replace-dialog-cancel"));
        assert!(!app.did_prompt_for_paths());
        assert!(!app.did_prompt_for_new_path());
        click(&mut ui, "ai-history-replace-dialog-cancel");
        await_window(&mut ui, |u| u.debug_bounds("ai-history-file-menu").is_none().then_some(()));
    }
    let (handle, viewport) = ui.update(|w, _| (w.window_handle(), w.viewport_size()));
    let trigger = ui.debug_bounds("ai-history-files").unwrap();
    app.simulate_window_resize(handle, size(viewport.width, trigger.bottom() + px(20.)));
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "ai-history-files");
    let menu = await_window(&mut ui, |u| u.debug_bounds("ai-history-file-menu"));
    let trigger = ui.debug_bounds("ai-history-files").unwrap();
    assert!((menu.bottom() - trigger.top() + px(4.)).abs() <= px(1.));
    assert!(menu.top() >= px(7.));
    for _ in 0..3 {
        ui.simulate_event(ScrollEvent {
            position: menu.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-110.))),
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    }
    let export = ui.debug_bounds("ai-history-export").unwrap();
    assert!(menu.contains(&export.center()));
    click(&mut ui, "ai-history-export");
    assert!(app.did_prompt_for_new_path());
    app.simulate_new_path_selection(|_| None);
}
