use super::*;
use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
use crate::shell::ui_test_support::{click, window};

#[::core::prelude::v1::test]
fn restored_markdown_uses_the_original_type_sizes_and_reflows_with_the_chat() {
    let dir = tempfile::tempdir().unwrap();
    let _seed = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let content = [
        "# Overview",
        "## Details",
        "### Results",
        "First paragraph.\n\nSecond paragraph.",
        "Inline `catty-info`.",
        "> A quote.",
        "A long line with several CJK words — 请查看当前窗口中的这段文字。 This second sentence wraps when the sidebar is narrow and remains visible when it is widened.",
        "| Name | Description |\n| --- | --- |\n| Local | A longer description wraps over more than one line when the sidebar is narrow. |",
        "[Read guide](https://example.invalid/guide)",
    ];
    let store = ChatSessionStore::new(dir.path().into());
    let messages: Vec<_> = content.into_iter().enumerate()
        .map(|(i, text)| json!({"id":format!("m{i}"),"role":"assistant","content":text,"timestamp":1000+i})).collect();
    store.save(json!({"id":"markup","agentId":"catty","title":"Markdown","createdAt":1000,"updatedAt":2000,
        "scope":{"type":"terminal","targetId":"markup-tab"},"messages":messages}),None).unwrap();
    let (test, shell, mut ui) = window(dir.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "markup-tab".into(),
                title: "Markdown".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Connected,
            });
            s.set_active_tab_id("markup-tab".into());
            s.side_panel_state.panel_width = 320.;
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-row-0");
    let measure = |ui: &mut VisualTestContext| {
        [
            "sp-ai-reply-0",
            "sp-ai-reply-1",
            "sp-ai-reply-2",
            "sp-ai-reply-3",
            "sp-ai-reply-4",
            "sp-ai-reply-5",
            "sp-ai-reply-6",
            "sp-ai-reply-7",
        ]
        .map(|selector| await_window(ui, |ui| ui.debug_bounds(selector)))
    };
    let narrow = measure(&mut ui);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.side_panel_state.panel_width = 480.;
            cx.notify();
        });
        w.render_frame(cx);
    });
    let wide = measure(&mut ui);
    for bounds in [&narrow, &wide] {
        for (idx, expected) in [
            (0, 24.),
            (1, 20.),
            (2, 20.),
            (3, 48.25),
            (4, 21.125),
            (5, 21.125),
        ] {
            assert!(
                (bounds[idx].size.height - px(expected)).abs() <= px(1.),
                "reply {idx} should be {expected}px high, measured {:?}",
                bounds[idx]
            );
        }
        assert_eq!(bounds[7].size.width, bounds[0].size.width);
    }
    assert!(wide[6].size.width > narrow[6].size.width);
    assert!(wide[6].size.height < narrow[6].size.height);
    assert!(wide[7].size.height <= narrow[7].size.height);
    let select_link = |ui: &mut VisualTestContext| {
        let link = await_window(ui, |ui| ui.debug_bounds("sp-ai-reply-8"));
        let point = point(link.left() + px(12.), link.center().y);
        ui.simulate_mouse_down(point, MouseButton::Left, Default::default());
        ui.simulate_mouse_up(point, MouseButton::Left, Default::default());
        await_window(ui, |ui| ui.debug_bounds("ai-markdown-link-confirmation"))
    };
    let sheet = select_link(&mut ui);
    assert_eq!(sheet.size.width, px(448.));
    assert!(test.opened_url().is_none());
    click(&mut ui, "ai-markdown-copy-link");
    assert_eq!(
        ui.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text())),
        Some("https://example.invalid/guide".into())
    );
    assert!(ui.debug_bounds("ai-markdown-link-confirmation").is_some());
    await_window(&mut ui, |ui| ui.debug_bounds("ai-markdown-copied"));
    ui.cx
        .background_executor
        .advance_clock(Duration::from_millis(1999));
    assert!(ui.debug_bounds("ai-markdown-copied").is_some());
    ui.cx
        .background_executor
        .advance_clock(Duration::from_millis(1));
    await_window(&mut ui, |ui| {
        ui.debug_bounds("ai-markdown-copied")
            .is_none()
            .then_some(())
    });
    ui.update(|w, cx| w.press("escape", cx));
    await_window(&mut ui, |ui| {
        ui.debug_bounds("ai-markdown-link-confirmation")
            .is_none()
            .then_some(())
    });
    assert!(test.opened_url().is_none());
    select_link(&mut ui);
    let outside = point(sheet.left() - px(5.), sheet.center().y);
    ui.simulate_mouse_down(outside, MouseButton::Left, Default::default());
    ui.simulate_mouse_up(outside, MouseButton::Left, Default::default());
    await_window(&mut ui, |ui| {
        ui.debug_bounds("ai-markdown-link-confirmation")
            .is_none()
            .then_some(())
    });
    assert!(test.opened_url().is_none());
    select_link(&mut ui);
    click(&mut ui, "ai-markdown-close-link");
    assert!(test.opened_url().is_none());
    select_link(&mut ui);
    click(&mut ui, "ai-markdown-open-link");
    assert_eq!(
        test.opened_url().as_deref(),
        Some("https://example.invalid/guide")
    );
    await_window(&mut ui, |ui| {
        ui.debug_bounds("ai-markdown-link-confirmation")
            .is_none()
            .then_some(())
    });
}

#[::core::prelude::v1::test]
fn table_actions_copy_three_formats_save_two_files_and_reopen_fullscreen() {
    use crate::chrome::side_panel::ai_chat::table_files::IsolatedClipboard;
    let dir = tempfile::tempdir().unwrap();
    let _seed = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let source =
        "| 名称 | 内容 |\n| --- | --- |\n| **中文** | A,\"B\" |\n| 空 | |\n| 符号 | X\\|Y |";
    let tsv = "名称\t内容\n中文\tA,\"B\"\n空\t\n符号\tX|Y";
    let csv = "名称,内容\n中文,\"A,\"\"B\"\"\"\n空,\n符号,X|Y";
    let md = "| 名称 | 内容 |\n| --- | --- |\n| 中文 | A,\"B\" |\n| 空 |  |\n| 符号 | X\\|Y |";
    let store = ChatSessionStore::new(dir.path().into());
    store.save(json!({"id":"table","agentId":"catty","title":"表格","createdAt":1,"updatedAt":2,"scope":{"type":"terminal","targetId":"tables"},"messages":[{"id":"question","role":"user","content":"表格","timestamp":1},{"id":"answer","role":"assistant","content":source,"timestamp":2}]}),None).unwrap();
    let long_table = format!(
        "| 序号 | 内容 |\n| --- | --- |\n{}",
        (1..=60)
            .map(|i| format!("| {i} | 第 {i} 行中文记录 |"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    store.save(json!({"id":"long-table","agentId":"catty","title":"长表格","createdAt":0,"updatedAt":0,
        "scope":{"type":"terminal","targetId":"tables"},"messages":[{"id":"large","role":"assistant","content":long_table,"timestamp":0}]}),None).unwrap();
    let (app, shell, mut ui) = window(dir.path());
    ui.update(|w, cx| {
        cx.set_global(IsolatedClipboard::default());
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "tables".into(),
                title: "表格".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Connected,
            });
            s.set_active_tab_id("tables".into());
            s.side_panel_state.panel_width = 320.;
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-row-0");
    let copy = await_window(&mut ui, |u| u.debug_bounds("ai-table-inline-0-copy"));
    let download = ui.debug_bounds("ai-table-inline-0-download").unwrap();
    assert_eq!(copy.size, size(px(22.), px(22.)));
    assert_eq!(download.left() - copy.right(), px(4.));
    click(&mut ui, "ai-table-inline-0-copy");
    let popup = await_window(&mut ui, |u| u.debug_bounds("ai-table-format-menu"));
    assert_eq!(popup.size.width, px(120.));
    assert_eq!(popup.top() - copy.bottom(), px(4.));
    click(&mut ui, "ai-table-inline-0-copy");
    await_window(&mut ui, |u| {
        u.debug_bounds("ai-table-format-menu")
            .is_none()
            .then_some(())
    });
    for (item, text) in [
        ("ai-table-format-Markdown", md),
        ("ai-table-format-CSV", csv),
        ("ai-table-format-TSV", tsv),
    ] {
        click(&mut ui, "ai-table-inline-0-copy");
        click(&mut ui, item);
        ui.update(|_, cx| {
            assert_eq!(
                cx.read_from_clipboard().and_then(|i| i.text()).as_deref(),
                Some(text)
            );
            let html = cx.global::<IsolatedClipboard>().0.as_ref().unwrap();
            assert!(
                html.contains("<table>") && html.contains("<strong>中文</strong>"),
                "{html}"
            );
        });
    }
    click(&mut ui, "ai-table-inline-0-download");
    click(&mut ui, "ai-table-format-CSV");
    await_window(&mut ui, |_| app.did_prompt_for_new_path().then_some(()));
    app.simulate_new_path_selection(|_| None);
    for (item, text, filename) in [
        ("ai-table-format-CSV", csv, "table.csv"),
        ("ai-table-format-Markdown", md, "table.md"),
    ] {
        click(&mut ui, "ai-table-inline-0-download");
        click(&mut ui, item);
        await_window(&mut ui, |_| app.did_prompt_for_new_path().then_some(()));
        let path = dir.path().join(filename);
        app.simulate_new_path_selection(|_| Some(path.clone()));
        await_window(&mut ui, |_| {
            (std::fs::read_to_string(&path).ok().as_deref() == Some(text)).then_some(())
        });
    }
    click(&mut ui, "ai-table-inline-0-fullscreen");
    let rect = await_window(&mut ui, |u| u.debug_bounds("ai-table-fullscreen"));
    assert_eq!(rect.size, ui.update(|w, _| w.viewport_size()));
    click(&mut ui, "ai-table-full-0-copy");
    click(&mut ui, "ai-table-format-TSV");
    ui.update(|w, cx| w.press("escape", cx));
    await_window(&mut ui, |u| {
        u.debug_bounds("ai-table-fullscreen")
            .is_none()
            .then_some(())
    });
    click(&mut ui, "ai-table-inline-0-fullscreen");
    click(&mut ui, "ai-table-full-0-exit");
    await_window(&mut ui, |u| {
        u.debug_bounds("ai-table-fullscreen")
            .is_none()
            .then_some(())
    });
    assert_eq!(
        store
            .read()
            .unwrap()
            .iter()
            .find(|r| r["id"] == "table")
            .unwrap()["messages"][1]["content"],
        source
    );
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-row-1");
    let scroll = |ui: &mut VisualTestContext, position: Point<Pixels>, dy: f32| {
        ui.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
            modifiers: Default::default(),
            touch_phase: Default::default(),
            source: ScrollSource::Pointer,
        });
        ui.update(|w, cx| w.render_frame(cx));
    };
    let transcript = await_window(&mut ui, |u| u.debug_bounds("ai-messages-scroll"));
    await_window(&mut ui, |u| {
        scroll(u, transcript.center(), 3000.);
        u.debug_bounds("ai-table-inline-0-fullscreen")
            .filter(|b| transcript.contains(&b.center()))
    });
    click(&mut ui, "ai-table-inline-0-fullscreen");
    let heading = await_window(&mut ui, |u| u.debug_bounds("ai-full-table-row-0"));
    let first = ui.debug_bounds("ai-full-table-row-1").unwrap();
    let viewport = ui.debug_bounds("ai-table-fullscreen-scroll").unwrap();
    scroll(&mut ui, viewport.center(), -420.);
    await_window(&mut ui, |u| {
        u.debug_bounds("ai-full-table-row-1")
            .filter(|b| b.top() < first.top() - px(100.))
    });
    let scrolled_head = ui.debug_bounds("ai-full-table-row-0").unwrap();
    let scrolled_first = ui.debug_bounds("ai-full-table-row-1").unwrap();
    assert!(
        (heading.top() - scrolled_head.top() - (first.top() - scrolled_first.top())).abs()
            <= px(1.)
    );
    assert!((heading.size.height - px(36.5)).abs() <= px(1.));
    click(&mut ui, "ai-table-full-0-exit");
}

#[::core::prelude::v1::test]
fn adjacent_headings_paragraphs_and_lists_keep_the_original_collapsed_margins() {
    measure_flow("# 一级\n\n## 二级\n\n### 三级\n\n第一段。\n\n第二段。\n\n> 引用。\n\n- 甲\n- 乙\n\n---\n\n4. 春\n5. 秋\n\n最后一段。", &[
            ("ai-markdown-heading-0", 0., 0., 24.),
            ("ai-markdown-heading-10", 0., 36., 20.),
            ("ai-markdown-heading-21", 0., 64., 20.),
            ("ai-markdown-quote-61", 0., 154.25, 21.125),
            ("ai-markdown-item-74-0", 16., 191.375, 29.125),
            ("ai-markdown-item-74-1", 16., 222.5, 29.125),
            ("ai-markdown-rule-87", 0., 263.625, 1.),
            ("ai-markdown-item-92-0", 16., 276.625, 29.125),
            ("ai-markdown-item-92-1", 16., 307.75, 29.125),
        ],364.);
    let nested="# 第一\n\n#### 第四\n\n##### 第五\n\n###### 第六\n\n开头文字。\n\n- 示例。\n- 末行。\n\n1. 第一\n   - 第二层\n   - 第二层另一个\n2. 结束\n\n正文。";
    measure_flow(
        nested,
        &[
            ("ai-markdown-heading-10", 0., 48., 28.),
            ("ai-markdown-heading-23", 0., 100., 24.),
            ("ai-markdown-heading-37", 0., 148., 20.),
            ("ai-markdown-item-69-0", 16., 203.125, 29.125),
            ("ai-markdown-item-94-0", 16., 269.375, 101.375),
            ("ai-markdown-item-107-0", 32., 300.5, 29.125),
            ("ai-markdown-item-text-107-0", 32., 304.5, 21.125),
            ("ai-markdown-item-107-1", 32., 331.625, 29.125),
            ("ai-markdown-item-94-1", 16., 372.75, 29.125),
        ],
        429.,
    );
    let tasks =
        "正文\n\n- 第一段。\n\n  第二段。\n\n- 另外一项。\n\n- [x] 已完成\n- [ ] 没有完成\n\n尾。";
    measure_flow(
        tasks,
        &[
            ("ai-markdown-item-8-0", 16., 27.125, 68.25),
            ("ai-markdown-item-text-8-0", 16., 37.125, 21.125),
            ("ai-markdown-item-text-8-0-1", 16., 64.25, 21.125),
            ("ai-markdown-item-8-1", 16., 97.375, 41.125),
            ("ai-markdown-task-8-2-true", 16., 152.5, 13.),
            ("ai-markdown-task-8-3-false", 16., 195.625, 13.),
        ],
        251.875,
    );
}

fn measure_flow(src: &str, probes: &[(&'static str, f32, f32, f32)], total: f32) {
    visit_flow(src, |width, reply, ui| {
        let mut measured = Vec::new();
        for &(name, x, y, h) in probes {
            let bounds = await_window(ui, |u| u.debug_bounds(name));
            if name.starts_with("ai-markdown-task-") {
                let pt = bounds.center();
                ui.simulate_mouse_down(pt, MouseButton::Left, Default::default());
                ui.simulate_mouse_up(pt, MouseButton::Left, Default::default());
                assert!(
                    ui.debug_bounds(name).is_some(),
                    "read-only task changed on click"
                );
            }
            measured.push((
                name,
                bounds.left() - reply.left(),
                bounds.top() - reply.top(),
                bounds.size.height,
                x,
                y,
                h,
            ));
        }
        for &(name, x, y, h, expected_x, expected_y, expected_h) in &measured {
            assert!(
                (x - px(expected_x)).abs() <= px(1.)
                    && (y - px(expected_y)).abs() <= px(1.)
                    && (h - px(expected_h)).abs() <= px(1.),
                "{name} at width {width}, reply {reply:?}, blocks {measured:?}"
            );
        }
        assert!((reply.size.height - px(total)).abs() <= px(1.), "{reply:?}");
    });
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn long_chinese_list_item_wraps_at_both_sidebar_widths() {
    let src = format!(
        "- 长行有一些文字让文字换行，保留中文标点。{}\n- 末行。",
        "这里用于测试目录里的长段落。".repeat(12)
    );
    visit_flow(&src, |width, reply, ui| {
        let row = await_window(ui, |u| u.debug_bounds("ai-markdown-item-0-0"));
        let text = await_window(ui, |u| u.debug_bounds("ai-markdown-item-text-0-0"));
        // The native text backend rounds the 21.125 CSS pixels to 21 per line.
        // Compare line breaks and the accumulated rounding separately.
        let expected_lines = if width == 320. { 11.0_f32 } else { 7.0_f32 };
        let body_height = (row.size.height - px(8.)).as_f32();
        assert_eq!(
            (body_height / 21.125).round(),
            expected_lines,
            "at {width}: {reply:?}, {row:?}"
        );
        assert!(
            (body_height - 21.125 * expected_lines).abs() <= 0.125 * expected_lines + 0.5,
            "at {width}: {row:?}"
        );
        assert_eq!(text.left(), row.left());
        assert!((row.left() - reply.left() - px(16.)).abs() <= px(1.));
    });
}

fn visit_flow(src: &str, mut inspect: impl FnMut(f32, Bounds<Pixels>, &mut VisualTestContext)) {
    let dir = tempfile::tempdir().unwrap();
    let _seed = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    ChatSessionStore::new(dir.path().into()).save(json!({"id":"flow","agentId":"catty","title":"Typography","createdAt":1000,"updatedAt":1001,"scope":{"type":"terminal","targetId":"flow-tab"},"messages":[{"id":"mixed","role":"assistant","content":src,"timestamp":1000}]}),None).unwrap();
    #[cfg(target_os = "macos")]
    let (_test, shell, mut ui) = super::super::ui_test_support::window_with_app(
        dir.path(),
        TestAppContext::build_with_text_system(
            gpui_kit::TestDispatcher::new(0),
            None,
            Arc::new(gpui_apple::AppleTextSystem::new()),
        ),
    );
    #[cfg(not(target_os = "macos"))]
    let (_test, shell, mut ui) = window(dir.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "flow-tab".into(),
                title: "Flow".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Connected,
            });
            s.set_active_tab_id("flow-tab".into());
            s.side_panel_state.panel_width = 320.;
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-row-0");
    for width in [320., 480.] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.side_panel_state.panel_width = width;
                cx.notify();
            });
            w.render_frame(cx)
        });
        let reply = await_window(&mut ui, |u| u.debug_bounds("sp-ai-reply-0"));
        inspect(width, reply, &mut ui);
    }
}
