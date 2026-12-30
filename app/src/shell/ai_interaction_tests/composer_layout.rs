use super::*;
use crate::shell::ui_test_support::{click, window};

pub(super) fn focus_and_press(ui: &mut VisualTestContext, id: &'static str, key: &str) {
    let button = ui.debug_bounds(id).unwrap();
    let outside = point(button.left() - px(4.), button.center().y);
    ui.simulate_mouse_move(button.center(), None, Modifiers::default());
    ui.update(|w,cx|w.render_frame(cx));
    ui.simulate_mouse_down(button.center(), MouseButton::Left, Modifiers::default());
    ui.simulate_mouse_move(outside, Some(MouseButton::Left), Modifiers::default());
    ui.simulate_mouse_up(outside, MouseButton::Left, Modifiers::default());
    ui.update(|w, cx| w.press(key, cx));
}

#[::core::prelude::v1::test]
fn approval_preview_tracks_the_container_across_target_and_command_lengths() {
    use gpui_kit::{div, prelude::*};
    use netcatty_chat_ui::ai::{AiToolCallCardProps, AiToolCallStatus, ai_tool_call_card};
    use netcatty_ui::tokens::UiTokens;

    struct Review {
        width: f32,
        tool: &'static str,
        target: &'static str,
        command: String,
        expanded: bool,
    }

    impl Render for Review {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let props = AiToolCallCardProps {
                terminal_approval: Some((self.target.into(), cx.focus_handle())),
                labels: netcatty_ui::i18n::Messages::current(cx),
                command_summary: "echo example".into(),
                frozen_review_command: Some(self.command.clone().into()),
                tool_name: Some(self.tool.into()),
                output: None,
                poll_view: None,
                approval_hint: None,
                status: AiToolCallStatus::PendingApproval,
                expanded: true,
                command_expanded: self.expanded,
                command_copied: false,
                on_toggle: None,
                on_toggle_command_expand: None,
                on_copy_command: None,
                on_reject: None,
                on_approve_once: None,
                on_always_allow: None,
            };
            div().w(px(self.width)).debug_selector(|| "review-container".into())
                .child(ai_tool_call_card("review", props, &UiTokens::dark_midnight()))
        }
    }

    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let (view, ui) = app.add_window_view(|_, _| Review {
        width: 280., tool: "terminal_start", target: "s1", command: String::new(), expanded: false,
    });
    let commands = [
        ("echo a".to_owned(), false, false),
        ("x".repeat(178) + "🌲", false, false),
        ("x".repeat(179) + "🌲", true, false),
        ("echo  row\n".repeat(27), true, false),
        ("echo  row\n".repeat(27), true, true),
    ];
    for tool in ["terminal_start", "terminal_execute", "netcatty/jobStart"] {
        for target in ["s1", "abcd1234-5678-4abc-8765-123456789012", "长目标-🌲.staging.us-east.example.invalid"] {
            for width in [280., 319., 320., 321., 420., 600., 280.] {
                for (command, toggle, expanded) in &commands {
                    ui.update(|w, cx| {
                        view.update(cx, |v, cx| {
                            *v = Review { width, tool, target, command: command.clone(), expanded: *expanded };
                            cx.notify();
                        });
                        w.render_frame(cx);
                    });
                    let container = ui.debug_bounds("review-container").unwrap();
                    let preview = ui.debug_bounds("review-raw-cmd").unwrap();
                    let copy = ui.debug_bounds("review-cmd-copy").unwrap();
                    let expand = ui.debug_bounds("review-cmd-expand");
                    assert_eq!(container.size.width, px(width));
                    // Each side has a one-pixel border and twelve pixels of padding.
                    assert_eq!(preview.left(), container.left() + px(13.), "{tool} {target} {width}");
                    assert_eq!(preview.right(), container.right() - px(13.), "{tool} {target} {width}");
                    assert_eq!(expand.is_some(), *toggle);
                    assert!(copy.right() <= preview.right() && copy.bottom() <= preview.top());
                    if let Some(button) = expand {
                        assert!(button.left() >= preview.left() && button.right() <= copy.left());
                    }
                    if command.contains('\n') {
                        assert_eq!(preview.size.height, px(if *expanded { 384. } else { 144. }));
                    }
                }
            }
        }
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn composer_dense_layout_preserves_all_controls_files_and_menu_anchors() {
    let root = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let endpoint = format!("http://{}/v1", listener.local_addr().unwrap());
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = stop.clone();
    let model = "gpt-5.2-narrow-window-with-a-long-display-name";
    let server = std::thread::spawn(move || {
        while !flag.load(std::sync::atomic::Ordering::Relaxed) {
            let (mut socket, _) = match listener.accept() {
                Ok(pair) => pair,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(3));
                    continue;
                }
                Err(e) => panic!("{e}"),
            };
            // Accepted sockets may inherit the listener's nonblocking flag on macOS.
            // Read a complete request even if the client has just connected.
            socket.set_nonblocking(false).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut request = BufReader::new(socket.try_clone().unwrap());
            let mut first = String::new();
            request.read_line(&mut first).unwrap();
            let mut len = 0;
            loop {
                let mut line = String::new();
                assert!(request.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    len = n.trim().parse().unwrap();
                }
            }
            let mut buf = vec![0; len];
            request.read_exact(&mut buf).unwrap();
            let (mime, body) = if first.starts_with("GET ") {
                (
                    "application/json",
                    json!({"data":[{"id":model}]}).to_string(),
                )
            } else {
                (
                    "text/event-stream",
                    format!(
                        "data: {}\n\ndata: [DONE]\n\n",
                        json!({"choices":[{"delta":{"content":"A long answer ".repeat(65)}}]})
                    ),
                )
            };
            let _ = write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let mut settings = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    settings.update_settings(|s|{
        s.ai.providers=vec![json!({"id":"local-fixture","providerId":"openai-compatible","enabled":true,"contextWindow":64000,"baseUrl":endpoint,"apiKey":"fixture","defaultModel":model,"models":[model]})];
        s.ai.active_provider_id=Some("local-fixture".into());s.ai.active_model_id=Some(model.into());
        s.ai.extras.insert("autoLlmTitle".into(),false.into());
        s.ai.global_permission_mode="observer".into();
    }).unwrap();
    let (app, shell, mut ui) = window(root.path());
    let key = ui.update(|w, cx| {
        let key = shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "layout-fixture".into(),
                title: "Fixture".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Disconnected,
            });
            s.set_active_tab_id("layout-fixture".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
            composer_input_key(&s.side_panel_state.ai, "layout-fixture")
        });
        w.render_frame(cx);
        key
    });
    ui.update(|w, cx| {
        UiInputRegistry::focus(&key, w, cx);
        w.input(&"Long question on a narrow terminal ".repeat(18), cx);
    });
    focus_and_press(&mut ui, "ai-send", "enter");
    await_window(&mut ui, |u| {
        u.update(|window, cx| {
            let state = shell.read(cx).side_panel_state.ai.clone();
            let (msgs, busy) = visible_chat_messages(window.window_handle().window_id(), &state, cx);
            (!busy && msgs.last().is_some_and(|s| s.starts_with("A long answer"))).then_some(())
        })
    });
    await_window(&mut ui, |u| u.debug_bounds("ai-context-usage"));
    let files = (0..4)
        .map(|i| {
            root.path()
                .join(format!("long-attachment-filename-{i:02}.txt"))
        })
        .collect::<Vec<_>>();
    for path in &files {
        std::fs::write(path, "local attachment").unwrap();
    }
    click(&mut ui, "ai-attach");
    click(&mut ui, "sp-ai-att-files");
    assert!(app.did_prompt_for_paths());
    app.simulate_path_prompt_response(|opts| {
        assert!(opts.multiple);
        Some(files)
    });
    await_window(&mut ui, |u| u.debug_bounds("ai-remove-file-3"));
    click(&mut ui, "ai-attach");
    click(&mut ui, "ai-remove-file-1");
    assert!(ui.debug_bounds("sp-ai-att-files").is_none());
    assert!(ui.debug_bounds("ai-remove-file-3").is_some(), "dismissal removed a queued file");
    ui.update(|w, cx| {
        UiInputRegistry::focus(&key, w, cx);
        w.input("draft remains", cx);
    });
    click(&mut ui, "ai-attach");
    click(&mut ui, "ai-send");
    assert!(ui.debug_bounds("sp-ai-att-files").is_none());
    assert_eq!(ui.update(|window, cx| UiInputRegistry::value(window.window_handle().window_id(), &key, cx)), "draft remains");
    ui.update(|w, cx| {
        UiInputRegistry::focus(&key, w, cx);
        w.press(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" }, cx);
        w.press("backspace", cx);
        assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), &key, cx), "");
    });
    let stored =
        crate::runtime::vault_runtime::chat_sessions::ChatSessionStore::new(root.path().into())
            .read()
            .unwrap();
    let bubble: &'static str = Box::leak(
        format!(
            "ai-user-bubble-{}",
            stored[0]["messages"][0]["id"].as_str().unwrap()
        )
        .into_boxed_str(),
    );
    let mut previous_wrap = None;
    for width in [320., 360., 400., 440., 480.] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.side_panel_state.panel_width = width;
                cx.notify();
            });
            w.render_frame(cx);
        });
        let get = |u: &mut VisualTestContext, id: &'static str| {
            u.debug_bounds(id)
                .unwrap_or_else(|| panic!("missing {id} at {width}"))
        };
        let header = get(&mut ui, "ai-chat-header");
        let view = get(&mut ui, "ai-messages-scroll");
        let user = get(&mut ui, bubble);
        let user_row = get(&mut ui, "ai-message-row-0");
        let assistant = get(&mut ui, "ai-assistant-content-1");
        let assistant_row = get(&mut ui, "ai-message-row-1");
        assert!(
            user.size.width <= user_row.size.width * 0.95 + px(1.)
                && (f32::from(user.right() - user_row.right())).abs() <= 1.,
            "right-aligned user bubble at {width}: {user:?}, row {user_row:?}"
        );
        assert!(
            assistant.size.width <= assistant_row.size.width + px(1.)
                && (f32::from(assistant.left() - assistant_row.left())).abs() <= 1.,
            "assistant text at {width}: {assistant:?}, row {assistant_row:?}"
        );
        if let Some(previous) = previous_wrap {
            assert!(
                user.size.height <= previous,
                "long question should wrap to fewer lines as the panel widens"
            );
        }
        previous_wrap = Some(user.size.height);
        let files = get(&mut ui, "ai-draft-attachments");
        let body = get(&mut ui, "ai-input-body");
        let footer = get(&mut ui, "ai-input-footer");
        assert!(
            header.bottom() <= view.top()
                && view.bottom() <= files.top()
                && files.bottom() <= body.top()
                && body.bottom() <= footer.top(),
            "vertical stack at {width}: {header:?} {view:?} {files:?} {body:?} {footer:?}"
        );
        let mut strips = Vec::new();
        for id in [
            "ai-remove-file-0",
            "ai-remove-file-1",
            "ai-remove-file-2",
            "ai-remove-file-3",
        ] {
            let file = get(&mut ui, id);
            assert!(files.contains(&file.center()));
            strips.push(file.center().y);
        }
        assert!(
            strips[3] > strips[0],
            "attachments must wrap at {width}: {strips:?}"
        );
        let mut end = footer.left();
        for id in [
            "ai-attach",
            "ai-model",
            "ai-context-usage",
            "ai-thinking",
            "ai-perm",
            "ai-send",
        ] {
            let control = get(&mut ui, id);
            assert!(
                (id == "ai-send" || control.left() >= end)
                    && control.right() <= footer.right()
                    && control.size.width >= px(if id == "ai-model" { 12. } else { 1. }),
                "{id} collided or was clipped at {width}: {control:?}, prior {end:?}, footer {footer:?}"
            );
            end = control.right();
        }
        for (id, menu_width) in [
            ("ai-attach", 170.),
            ("ai-model", 260.),
            ("ai-thinking", 148.),
            ("ai-perm", 200.),
        ] {
            let button = get(&mut ui, id);
            if id != "ai-attach" {
                click(&mut ui, id);
                assert!(ui.debug_bounds("ai-menu").is_none(), "{id} opened during dismissal");
            }
            click(&mut ui, id);
            let menu = await_window(&mut ui, |u| u.debug_bounds("ai-menu"));
            let window_width = ui.update(|w, _| w.viewport_size().width);
            let clamp_width = if id == "ai-thinking" {
                168.
            } else {
                menu_width
            };
            let expected_left = button
                .left()
                .min(window_width - px(clamp_width + 8.))
                .max(px(8.));
            assert!(
                (f32::from(menu.size.width) - menu_width).abs() <= 1.
                    && (f32::from(menu.left() - expected_left)).abs() <= 1.
                    && (f32::from(menu.bottom() - button.top() + px(6.))).abs() <= 1.,
                "{id} at {width}: button {button:?}, popup {menu:?}, expected left {expected_left:?}"
            );
        }
        click(&mut ui, "ai-perm");
        assert!(
            ui.debug_bounds("ai-menu").is_none(),
            "active permission trigger must dismiss at {width}"
        );
    }
    // The settings with short, meaningful labels keep their full size as the model name
    // yields space, including when two tools share the terminal side panel.
    let set_layout = |ui: &mut VisualTestContext, width, split| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.side_panel_state.panel_width = width;
                if split {
                    s.side_panel_state
                        .apply(SidePanelAction::SplitPaneWithTool {
                            direction: crate::chrome::side_panel::state::SplitDirection::Vertical,
                            tool: SidePanelTool::Notes,
                        });
                    assert_eq!(s.side_panel_state.active_pane_count(), 2);
                }
                cx.notify();
            });
            w.render_frame(cx);
        });
    };
    // The original footer keeps its controls at full height when the editor
    // shrinks around two wrapped rows of attachments.
    for width in [360., 480.] {
        set_layout(&mut ui, width, false);
        click(&mut ui, "ai-resize");
        for _ in 0..12 {
            ui.update(|w, cx| {
                w.press("down", cx);
                w.render_frame(cx);
            });
        }
        let box_bounds = ui.debug_bounds("ai-input-shell-bounds").unwrap();
        let footer = ui.debug_bounds("ai-input-footer").unwrap();
        let send = ui.debug_bounds("ai-send").unwrap();
        let files = ui.debug_bounds("ai-draft-attachments").unwrap();
        assert_eq!(files.size.height, px(64.), "two attachment rows at {width}");
        assert_eq!(box_bounds.size.height, px(112.));
        assert_eq!(footer.size.height, px(40.));
        assert_eq!(footer.top() - box_bounds.top(), px(71.));
        assert_eq!(box_bounds.bottom() - send.bottom(), px(9.));
        // Return to natural height for the independent layout cases below.
        let handle = ui.debug_bounds("ai-resize").unwrap().center();
        ui.simulate_event(MouseDownEvent {
            position: handle, button: MouseButton::Left, click_count: 2, ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            position: handle, button: MouseButton::Left, click_count: 2, ..Default::default()
        });
    }
    set_layout(&mut ui, 740., false);
    let natural = ["ai-thinking", "ai-perm"].map(|id| ui.debug_bounds(id).unwrap().size.width);
    for (width, add_split) in [(364., false), (600., true), (740., false)] {
        set_layout(&mut ui, width, add_split);
        let panel = ui.debug_bounds("ai-composer-shell").unwrap();
        ui.update(|_, cx| {
            let state = &shell.read(cx).side_panel_state;
            if state.panes.len() == 2 {
                let bounds = state.pane_bounds.lock();
                let pane = |tool| {
                    let id = &state.panes.iter().find(|pane| pane.tool == tool).unwrap().id;
                    bounds[id]
                };
                assert!(pane(SidePanelTool::AiCatty).right() < pane(SidePanelTool::Notes).left());
            }
        });
        let model = ui.debug_bounds("ai-model").unwrap();
        let thinking = ui.debug_bounds("ai-thinking").unwrap();
        let permission = ui.debug_bounds("ai-perm").unwrap();
        let send = ui.debug_bounds("ai-send").unwrap();
        assert!(
            panel.size.width > px(290.) && panel.size.width < px(390.),
            "unexpected narrow pane {panel:?}"
        );
        assert!(
            (thinking.size.width - natural[0]).abs() <= px(1.) && (permission.size.width - natural[1]).abs() <= px(1.),
            "panel {panel:?}, thinking {thinking:?}, permission {permission:?}, natural {natural:?}",
        );
        let ring = ui.debug_bounds("ai-context-usage").unwrap();
        // Only the model shrinks. Its two 6px paddings survive even if the tools overflow.
        let available = send.left() - model.left() - px(12.) - px(3. * 4.)
            - ring.size.width - natural[0] - natural[1];
        assert!(model.size.width >= px(12.));
        assert!((model.size.width - available.max(px(12.))).abs() <= px(1.));
        for (left, right) in [(model, ring), (ring, thinking), (thinking, permission)] {
            assert!((right.left() - left.right() - px(4.)).abs() <= px(1.));
        }
        assert!(permission.center().x < send.left());
        let gap = send.left() - permission.right();
        assert!((gap - available.min(px(12.))).abs() <= px(1.));
        assert_eq!(gap < px(0.), available < px(0.));
        let files = ui.debug_bounds("ai-draft-attachments").unwrap();
        let body = ui.debug_bounds("ai-input-body").unwrap();
        let history = ui.debug_bounds("ai-messages-scroll").unwrap();
        assert!(history.bottom() <= files.top() && files.bottom() <= body.top());
        let mut rows = Vec::new();
        for id in ["ai-remove-file-0", "ai-remove-file-1", "ai-remove-file-2", "ai-remove-file-3"] {
            let remove = ui.debug_bounds(id).unwrap();
            assert!(files.contains(&remove.center()));
            if rows.last() != Some(&remove.top()) {
                rows.push(remove.top());
            }
        }
        assert_eq!(rows.len(), if panel.size.width < px(320.) { 4 } else { 2 }, "panel {panel:?}: attachment rows {rows:?}");
        click(&mut ui, "ai-perm");
        await_window(&mut ui, |u| u.debug_bounds("ai-permission-menu"));
        click(&mut ui, "ai-perm");
        assert!(ui.debug_bounds("ai-menu").is_none());
        focus_and_press(&mut ui, "ai-model", "space");
        await_window(&mut ui, |u| u.debug_bounds("ai-menu"));
        ui.update(|w, cx| w.press("escape", cx));
        assert!(ui.debug_bounds("ai-menu").is_none());
    }
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let note = s
                .side_panel_state
                .panes
                .iter()
                .find(|pane| pane.tool == SidePanelTool::Notes)
                .unwrap()
                .id
                .clone();
            s.side_panel_state.apply(SidePanelAction::ClosePane(note));
            s.side_panel_state.panel_width = 480.;
            cx.notify();
        });
        w.render_frame(cx);
    });
    focus_and_press(&mut ui, "ai-model", "space");
    await_window(&mut ui, |u| u.debug_bounds("ai-menu"));
    ui.update(|w, cx| w.press("escape", cx));
    assert!(ui.debug_bounds("ai-menu").is_none());
    focus_and_press(&mut ui, "ai-remove-file-1", "enter");
    assert!(
        ui.debug_bounds("ai-remove-file-2").is_some(),
        "a single key must remove exactly one file"
    );
    assert!(ui.debug_bounds("ai-remove-file-3").is_none());
    for _ in 0..3 {
        click(&mut ui, "ai-remove-file-0");
    }
    let left = root.path().join("left");
    let right = root.path().join("right");
    std::fs::create_dir(&left).unwrap();
    std::fs::create_dir(&right).unwrap();
    let first = left.join("资料.RST");
    let second = right.join("资料.RST");
    std::fs::write(&first, b"first file").unwrap();
    std::fs::write(&second, b"second file").unwrap();
    click(&mut ui, "ai-attach");
    click(&mut ui, "sp-ai-att-files");
    app.simulate_path_prompt_response(|_| Some(vec![first.clone(),left.join("removed-before-read.txt"),second]));
    await_window(&mut ui,|u|u.debug_bounds("ai-remove-file-1"));
    assert!(ui.debug_bounds("ai-remove-file-2").is_none());
    focus_and_press(&mut ui,"ai-remove-file-1","enter");
    assert!(ui.debug_bounds("ai-remove-file-1").is_none());
    let clipboard_text = right.join("clipboard.txt");
    let clipboard_markdown = left.join("clipboard.md");
    std::fs::write(&clipboard_text,"first clipboard file").unwrap();
    std::fs::write(&clipboard_markdown,"third clipboard file").unwrap();
    ui.update(|w,cx|{
        use base64::Engine as _;
        let image=gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png,
            base64::engine::general_purpose::STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aS5QAAAAASUVORK5CYII=").unwrap());
        let mut item=ClipboardItem::new_string("discard text while pasting files".into());
        item.entries.extend([
            ClipboardEntry::ExternalPaths(ExternalPaths(vec![clipboard_text].into())),
            ClipboardEntry::Image(image),
            ClipboardEntry::ExternalPaths(ExternalPaths(vec![clipboard_markdown].into())),
        ]);
        UiInputRegistry::focus(&key,w,cx);
        cx.write_to_clipboard(item);
        w.press(if cfg!(target_os="macos") {"cmd-v"} else {"ctrl-v"},cx);
    });
    await_window(&mut ui,|u|u.debug_bounds("ai-remove-file-3"));
    set_layout(&mut ui, 600., true);
    ui.update(|w, cx| {
        assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), &key, cx), "");
        UiInputRegistry::focus(&key, w, cx);
        w.input("Summarize the remaining attachment", cx);
    });
    click(&mut ui, "ai-send");
    assert!(ui.debug_bounds("ai-permission-menu").is_none() && ui.debug_bounds("ai-menu").is_none(), "Send also activated the control beneath it");

    let vault=crate::runtime::vault_runtime::chat_sessions::ChatSessionStore::new(root.path().into());
    let uploads=await_window(&mut ui,|_|{
        let chats=vault.read().ok()?;
        chats[0]["messages"].as_array()?.iter().find(|m|m["content"]=="Summarize the remaining attachment")?["attachments"].as_array().cloned()
    });
    assert_eq!(uploads.len(),4);
    assert_eq!(uploads[1]["filename"],"clipboard.txt");
    assert_eq!(uploads[2]["mediaType"],"image/png");
    assert_eq!(uploads[3]["filename"],"clipboard.md");
    assert_eq!(uploads[0]["filename"],"资料.RST");
    assert_eq!(uploads[0]["mediaType"],"text/x-rst");
    assert_eq!(uploads[0]["filePath"].as_str(),first.to_str());
    assert_eq!(uploads[0]["base64Data"],"Zmlyc3QgZmlsZQ==");
    await_window(&mut ui, |u|u.update(|window, cx| {
        let chat = shell.read(cx).side_panel_state.ai.clone();
        let (messages, busy) = visible_chat_messages(window.window_handle().window_id(), &chat,cx);
        (!busy && messages.last().is_some_and(|message|message.starts_with("A long answer"))).then_some(())
    }));
    let header_button = ui.debug_bounds("ai-header-history").unwrap();
    let header = ui.debug_bounds("ai-chat-header").unwrap();
    assert!(header.contains(&header_button.center()), "history button {header_button:?} outside {header:?}");
    click(&mut ui, "ai-header-history");
    assert!(ui.update(|_, cx|shell.read(cx).side_panel_state.ai.history_drawer_open), "history did not receive its mouse activation at {header_button:?}, header {header:?}");
    await_window(&mut ui, |u| u.debug_bounds("ai-history-row-0"));
    ui.update(|w,cx|w.press("space",cx));
    assert!(!ui.update(|_, cx|shell.read(cx).side_panel_state.ai.history_drawer_open), "focused history control did not close on Space");
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    server.join().unwrap();
}

#[::core::prelude::v1::test]
fn reopened_chat_preserves_its_draft_when_the_saved_assistant_goes_offline() {
    use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
    use gpui_kit::test::TestWindowExt;
    let root = tempfile::tempdir().unwrap();
    let store = ChatSessionStore::new(root.path().into());
    let row = json!({"id":"saved-chat","scope":{"type":"terminal","targetId":"saved"},
        "agentId":"personal","title":"Earlier chat","updatedAt":1,
        "messages":[{"role":"user","id":"old","timestamp":1,"content":"earlier question"}]});
    store.save(row, None).unwrap();
    let mut settings = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    let mut set_agent = |available: bool| {
        settings
            .update_settings(|s| {
                s.ai.extras.insert(
                    "externalAgents".into(),
                    json!([{"id":"personal","name":"Personal assistant",
            "sdkBackend":"codex","enabled":true,"available":available}]),
                );
            })
            .unwrap()
    };
    set_agent(true);
    let (app, shell, mut ui) = window(root.path());
    let key = ui.update(|w, cx| {
        let key = shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "saved".into(),
                title: "Local".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Disconnected,
            });
            s.set_active_tab_id("saved".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
            composer_input_key(&s.side_panel_state.ai, "saved")
        });
        w.render_frame(cx);
        key
    });
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-row-0");
    await_window(&mut ui, |u| u.debug_bounds("ai-message-row-0"));
    ui.update(|w, cx| {
        UiInputRegistry::focus(&key, w, cx);
        w.input("unfinished text", cx);
    });
    click(&mut ui, "ai-attach");
    assert!(ui.debug_bounds("sp-ai-att-files").is_some());
    click(&mut ui, "ai-attach");
    set_agent(false);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "ai-attach");
    assert!(ui.debug_bounds("sp-ai-att-files").is_none());
    click(&mut ui, "ai-input-body");
    ui.update(|w, cx| w.input("ignored", cx));
    let file = root.path().join("offline.txt");
    std::fs::write(&file, "draft file").unwrap();
    let at = ui.debug_bounds("ai-input-body").unwrap().center();
    ui.simulate_event(FileDropEvent::Entered {
        position: at,
        paths: ExternalPaths(vec![file].into()),
    });
    ui.simulate_event(FileDropEvent::Pending { position: at });
    ui.simulate_event(FileDropEvent::Submit { position: at });
    ui.simulate_event(FileDropEvent::Ended);
    assert!(ui.debug_bounds("ai-remove-file-0").is_none());
    click(&mut ui, "ai-send");
    assert_eq!(
        ui.update(|window, cx| UiInputRegistry::value(window.window_handle().window_id(), &key, cx)),
        "unfinished text"
    );
    assert_eq!(
        store.read().unwrap()[0]["messages"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(!app.did_prompt_for_paths());
    set_agent(true);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "ai-attach");
    await_window(&mut ui, |u| u.debug_bounds("sp-ai-att-files"));
    assert_eq!(
        ui.update(|window, cx| UiInputRegistry::value(window.window_handle().window_id(), &key, cx)),
        "unfinished text"
    );
}

#[::core::prelude::v1::test]
fn model_picker_long_names_keep_rows_clickable_while_scrolling() {
    let root = tempfile::tempdir().unwrap();
    let read = || SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    let models: Vec<_> = (0..30)
        .map(|i| format!("local-{i:02}-with-an-extra-long-model-name-to-fit-inside-the-menu"))
        .collect();
    read().update_settings(|s|{
        s.ai.providers=vec![json!({"id":"fixture","providerId":"custom","enabled":true,"name":"Long catalog","baseUrl":"http://127.0.0.1:1/v1","defaultModel":models[0],"models":models})];
        s.ai.active_provider_id=Some("fixture".into()); s.ai.active_model_id=Some(models[0].clone());
    }).unwrap();
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "catalog".into(),
                title: "Local".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Disconnected,
            });
            s.set_active_tab_id("catalog".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            s.side_panel_state.panel_width = 320.;
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "ai-model");
    let list = await_window(&mut ui, |u| u.debug_bounds("ai-model-scroll-list"));
    let first = ui.debug_bounds("ai-model-all-0").unwrap();
    let menu=ui.debug_bounds("ai-model-listbox").unwrap();
    let provider=ui.debug_bounds("ai-model-providers").unwrap();
    let search=ui.debug_bounds("ai-model-search-field").unwrap();
    assert_eq!(menu.size.width,px(260.));
    assert_eq!(provider.top()-menu.top(),px(5.)); // border + inset
    assert_eq!(search.top(),provider.bottom());
    assert_eq!(list.top()-search.bottom(),px(4.));
    assert_eq!(menu.bottom()-list.bottom(),px(5.));
    assert_eq!(list.size.height, px(280.));
    assert_eq!(first.size.height, px(32.));
    for _ in 0..8 {
        ui.simulate_event(ScrollEvent {
            position: list.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-128.))),
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    }
    let last = ui.debug_bounds("ai-model-all-29").unwrap();
    assert!(
        list.contains(&last.center()),
        "last {last:?} vs viewport {list:?}"
    );
    assert_eq!(last.size.height, px(32.));
    let star = ui.debug_bounds("ai-model-pin-all-29").unwrap();
    assert_eq!(last.right() - star.right(), px(6.));
    click(&mut ui, "ai-model-all-29");
    await_window(&mut ui, |_| {
        (read()
            .settings()
            .ai
            .extras
            .get("agentModelMap")
            .is_some_and(|v| v["catty"] == models[29]))
        .then_some(())
    });
}

#[::core::prelude::v1::test]
fn all_ai_popovers_dismiss_via_escape_and_outside_click_with_dynamic_anchors() {
    let root = tempfile::tempdir().unwrap();
    SettingsRuntime::open_in_dir(root.path().into())
        .unwrap()
        .update_settings(|s| {
            s.ai.providers = vec![json!({
                "id": "fixture",
                "providerId": "openai",
                "enabled": true,
                "name": "OpenAI",
                "baseUrl": "http://127.0.0.1:1/v1",
                "defaultModel": "o3-mini",
                "models": ["o3-mini"]
            })];
            s.ai.active_provider_id = Some("fixture".into());
            s.ai.active_model_id = Some("o3-mini".into());
        })
        .unwrap();
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "esc-tab".into(),
                title: "Local".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Disconnected,
            });
            s.set_active_tab_id("esc-tab".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            s.side_panel_state.panel_width = 400.;
            cx.notify();
        });
        w.render_frame(cx);
    });

    // Every composer popover opens anchored to its trigger and dismisses via Escape AND outside click
    for trigger_id in ["ai-attach", "ai-model", "ai-thinking", "ai-perm"] {
        click(&mut ui, trigger_id);
        await_window(&mut ui, |u| u.debug_bounds("ai-menu"));
        click(&mut ui, trigger_id);
        assert!(ui.debug_bounds("ai-menu").is_none(), "{trigger_id} should close on second click");
        // 1. Open via mouse click -> dismiss via Escape
        click(&mut ui, trigger_id);
        let menu = await_window(&mut ui, |u| u.debug_bounds("ai-menu"));
        let btn = ui.debug_bounds(trigger_id).unwrap();
        assert!(
            (f32::from(menu.bottom() - btn.top() + px(6.))).abs() <= 1.5,
            "{trigger_id} popover must anchor 6px above trigger: menu={menu:?} btn={btn:?}"
        );
        ui.update(|w, cx| w.press("escape", cx));
        assert!(
            ui.debug_bounds("ai-menu").is_none(),
            "{trigger_id} popover must dismiss on Escape"
        );

        // 2. Open via mouse click -> dismiss via outside click
        click(&mut ui, trigger_id);
        await_window(&mut ui, |u| u.debug_bounds("ai-menu"));
        ui.simulate_click(point(px(10.), px(10.)), Modifiers::default());
        ui.update(|w, cx| w.render_frame(cx));
        assert!(
            ui.debug_bounds("ai-menu").is_none(),
            "{trigger_id} popover must dismiss on outside click"
        );
    }

    // Agent selector header popover opens anchored below trigger and dismisses via Escape & outside click
    click(&mut ui, "ai-agent-selector");
    let agent_menu = await_window(&mut ui, |u| u.debug_bounds("ai-menu"));
    let agent_btn = ui.debug_bounds("ai-agent-selector").unwrap();
    assert!(
        agent_menu.top() >= agent_btn.bottom(),
        "agent popover should anchor below trigger: menu={agent_menu:?} btn={agent_btn:?}"
    );
    ui.update(|w, cx| w.press("escape", cx));
    assert!(
        ui.debug_bounds("ai-menu").is_none(),
        "agent popover must dismiss on Escape"
    );
}
