mod geometry;
use super::ui_test_support::click;
use gpui_kit::test::TestWindowExt;
use gpui_kit::*;
use netcatty_terminal::{
    BroadcastBus, BroadcastScope, RecordingByteSink, SessionStatus, TerminalConfig,
    TerminalSessionEntity, TerminalView,
};
use std::sync::{atomic::AtomicBool, Arc};

#[::core::prelude::v1::test]
fn compose_window_sends_the_visible_draft_and_keeps_passwords_out_of_history() {
    let mut test = TestAppContext::single();
    let origin = RecordingByteSink::new();
    let peer = RecordingByteSink::new();
    let guard = Arc::new(AtomicBool::new(false));
    let bus = BroadcastBus::new();
    bus.register_guarded("peer".to_owned(), peer.clone(), guard.clone());
    let (handle, session, view) = test.update(|cx| {
        gpui_kit::init(cx);
        let session = cx.new(|cx| {
            TerminalSessionEntity::new(
                "source",
                "Local",
                "Local",
                "local",
                origin.clone(),
                None,
                None,
                TerminalConfig::default(),
                cx,
            )
        });
        session.update(cx, |s, _| {
            s.status = SessionStatus::Connected;
            s.compose.open = true;
            s.engine.feed_bytes(b"\x1b[?2004h");
            s.attach_broadcast(bus.clone());
        });
        let (handle, view) = gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|cx| TerminalView::new(session.clone(), Default::default(), cx))
        })
        .unwrap();
        (handle, session, view)
    });
    let mut ui = VisualTestContext::from_window(handle, &test);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "compose-command-input");
    let bounds = ui.debug_bounds("compose-command-input").unwrap();
    let field = ui.read(|cx| view.read(cx).compose_editor_field().unwrap());
    for key in ["up", "down", "enter", "escape"] {
        ui.update(|w, cx| {
            field.update(cx, |f,cx| f.set_value("", w,cx));
            w.focus(&field.read(cx).focus_handle(cx), cx);
            let mut input = gpui_kit::test::TestInput::new(ElementInputHandler::new(bounds, field.clone()), w);
            input.compose_text(None, "中", Some(1..1), cx);
            assert!(input.marked_text_range(cx).is_some());
        });
        ui.simulate_keystrokes(key);
        ui.read(|cx| {
            assert!(origin.written_utf8().is_empty(), "{key} sent uncommitted text");
            assert!(peer.written_utf8().is_empty());
            assert!(session.read(cx).compose.open, "{key} dismissed the editor during composition");
            assert!(session.read(cx).compose.history.is_empty());
        });
    }
    ui.update(|w,cx| {
        let mut input = gpui_kit::test::TestInput::new(ElementInputHandler::new(bounds, field.clone()), w);
        input.commit_text("", cx);
        field.update(cx, |f,cx| f.set_value("", w,cx));
    });
    ui.simulate_input("first");
    ui.simulate_keystrokes("shift-enter");
    ui.simulate_input("second");
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    assert_eq!(origin.written_utf8(), "\x1b[200~first\nsecond\x1b[201~\r");
    assert!(peer.written_utf8().is_empty());
    ui.update(|_, cx| assert_eq!(session.read(cx).compose.history, ["first\nsecond"]));

    click(&mut ui, "compose-send-target");
    assert_eq!(bus.scope(), BroadcastScope::Off);
    click(&mut ui, "compose-command-input");
    ui.simulate_input("both");
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    assert_eq!(peer.written_utf8(), "both\r");
    guard.store(true, std::sync::atomic::Ordering::Release);
    ui.update(|_, cx| session.update(cx, |s, _| s.compose.allow_broadcast_during_password = true));
    ui.simulate_input("private test input");
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    assert!(peer.written_utf8().ends_with("private test input\r"));
    ui.update(|_, cx| assert_eq!(session.read(cx).compose.history, ["first\nsecond", "both"]));
    let close = ui.debug_bounds("compose-close").unwrap().center();
    ui.simulate_event(MouseDownEvent{position:close,button:MouseButton::Left,click_count:1,..Default::default()});
    ui.update(|_,cx|assert!(session.read(cx).compose.open));
    let outside=point(close.x-px(72.),close.y);
    ui.simulate_event(MouseMoveEvent{position:outside,pressed_button:Some(MouseButton::Left),..Default::default()});
    ui.simulate_event(MouseUpEvent{position:outside,button:MouseButton::Left,click_count:1,..Default::default()});
    ui.update(|_,cx|assert!(session.read(cx).compose.open));
    click(&mut ui,"compose-close");
    ui.update(|_,cx|assert!(!session.read(cx).compose.open));
    test.quit();
}

#[::core::prelude::v1::test]
fn connecting_card_respects_the_viewport_and_log_button_toggles_on_click() {
    struct Pane(Entity<TerminalView>, f32);
    impl Render for Pane {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().flex().justify_end().child(
                div().relative().w(px(self.1)).h_full().child(self.0.clone()),
            )
        }
    }
    for (width, pane_width, locale, show, hide, failed) in [
        (440., 440., "en", "connection-action-Show logs", "connection-action-Hide logs", false),
        (1000., 1000., "zh-CN", "connection-action-显示日志", "connection-action-隐藏日志", true),
        (1000., 380., "en", "connection-action-Show logs", "connection-action-Hide logs", false),
    ] {
        let mut app = TestAppContext::single();
        let handle = app.update(|cx| {
            gpui_kit::init(cx);
            cx.set_global(netcatty_ui::i18n::Messages::for_locale(locale));
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    "network",
                    "Office",
                    "example.invalid",
                    "ssh",
                    RecordingByteSink::new(),
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
            });
            session.update(cx, |s, _| {
                s.status = SessionStatus::Connecting;
                s.push_connection_log("Connecting to Office");
                for index in 1..=18 {
                    s.push_connection_log(format!("Connection event {index}"));
                }
                if failed {
                    s.status=SessionStatus::Error;
                    s.last_error=Some("Connection refused".into());
                    s.push_connection_log("Error: Connection refused");
                }
            });
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(width), px(700.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |_, cx| {
                    let view = cx.new(|cx| TerminalView::new(session, Default::default(), cx));
                    cx.new(|_| Pane(view, pane_width))
                },
            )
            .unwrap()
            .0
        });
        let mut ui = VisualTestContext::from_window(handle, &app);
        ui.update(|w, cx| w.render_frame(cx));
        let card = ui.debug_bounds("terminal-connection-dialog").unwrap();
        let vp = ui.update(|w, _| w.viewport_size().width);
        let desired = px(540.0).min(vp * 0.88).min(px(pane_width));
        assert!(card.left() >= vp - px(pane_width) && card.right() <= vp, "{card:?}");
        assert!(
            (card.size.width - desired).abs() < px(1.0),
            "{card:?} {desired:?}"
        );
        assert!(ui.debug_bounds("terminal-connection-log-list").is_none());
        click(&mut ui,show);
        assert!(ui.debug_bounds("terminal-connection-log-list").is_some());
        assert!(ui.debug_bounds("connection-log-row-0").is_some());
        assert_eq!(ui.debug_bounds("connection-log-error").is_some(),failed);
        if failed {
            let row=ui.debug_bounds("connection-log-row-1").unwrap();
            let alert=ui.debug_bounds("connection-log-error").unwrap();
            assert!(alert.top()>=row.bottom());
        }
        let list = ui.debug_bounds("terminal-connection-log-list").unwrap();
        let frame = ui.debug_bounds("connection-log-frame").unwrap();
        assert_eq!(list.size.height, px(176.));
        assert_eq!(frame.size.height, list.size.height + px(2.));
        ui.update(|window, _| {
            assert!(window.painted_quads().iter().any(|q|
                q.background.as_solid().is_some_and(|color| {
                    let c = Rgba::from(color);
                    c.a > 0. && c.r < 0.001 && (c.g - 188./255.).abs() < 0.001 && (c.b - 125./255.).abs() < 0.001
                }) && (q.bounds.size.width.0 / window.scale_factor() - 6.).abs() < 0.5
            ));
        });
        let row_top = ui.debug_bounds("connection-log-row-0").unwrap().top();
        ui.simulate_event(ScrollEvent {
            position: list.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-1000.))),
            ..Default::default()
        });
        ui.update(|window, cx| window.render_frame(cx));
        let last = ui.debug_bounds(if failed { "connection-log-error" } else { "connection-log-row-18" }).unwrap();
        assert!(last.top() >= list.top() && last.bottom() <= list.bottom(), "{last:?} in {list:?}");
        if let Some(first) = ui.debug_bounds("connection-log-row-0") {
            assert!(first.top() < row_top);
        }
        click(&mut ui,hide);
        assert!(ui.debug_bounds("terminal-connection-log-list").is_none());
        app.quit();
    }
}

#[::core::prelude::v1::test]
fn dragging_composer_resizes_other_open_terminals_on_release_and_survives_restart() {
    use super::compose_snippets::install_compose_height;
    use crate::runtime::settings_runtime::SettingsRuntime;
    const KEY: &str = "netcatty_compose_bar_height_v1";
    let dir = std::env::temp_dir().join(format!("nct-compose-height-{}", uuid::Uuid::new_v4()));
    let mut test = TestAppContext::single();
    let (handle, first, second) = test.update(|cx| {
        gpui_kit::init(cx);
        install_compose_height(&SettingsRuntime::open_in_dir(dir.clone()).unwrap(), cx);
        let mut open = |id: &'static str| {
            let term = cx.new(|cx| {
                TerminalSessionEntity::new(
                    id,
                    "Local",
                    "Local",
                    "local",
                    RecordingByteSink::new(),
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
            });
            term.update(cx, |s, _| {
                s.compose.open = true;
                s.status = SessionStatus::Connected;
            });
            let (handle, _) = gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|cx| TerminalView::new(term.clone(), Default::default(), cx))
            })
            .unwrap();
            (handle, term)
        };
        let (handle, first) = open("first");
        let (_, second) = open("second");
        (handle, first, second)
    });
    let mut ui = VisualTestContext::from_window(handle, &test);
    ui.update(|w, cx| w.render_frame(cx));
    let start = ui.debug_bounds("compose-resize-handle").unwrap().center();
    let target = point(start.x, start.y - px(54.0));
    ui.simulate_event(MouseMoveEvent {
        position: start,
        ..Default::default()
    });
    ui.simulate_event(MouseDownEvent {
        position: start,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    ui.update(|w, cx| w.render_frame(cx));
    ui.simulate_event(MouseMoveEvent {
        position: target,
        pressed_button: Some(MouseButton::Left),
        ..Default::default()
    });
    ui.update(|_, cx| {
        assert_eq!(first.read(cx).compose.height_px, 174.);
        assert_eq!(second.read(cx).compose.height_px, 120.);
    });
    assert!(!SettingsRuntime::open_in_dir(dir.clone())
        .unwrap()
        .settings()
        .extras
        .contains_key(KEY));
    ui.simulate_event(MouseUpEvent {
        position: target,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    ui.run_until_parked();
    ui.update(|_, cx| assert_eq!(second.read(cx).compose.height_px, 174.));
    test.quit();
    let settings = SettingsRuntime::open_in_dir(dir.clone()).unwrap();
    assert_eq!(settings.settings().extras[KEY].as_f64(), Some(174.));
    let mut fresh = TestAppContext::single();
    fresh.update(|cx| {
        gpui_kit::init(cx);
        install_compose_height(&settings, cx);
        assert_eq!(
            cx.global::<netcatty_terminal::compose_height::ComposeHeight>()
                .pixels,
            174.
        );
    });
    // Electron persisted these values as strings and read them as decimal integers.
    let mut imported = SettingsRuntime::open_in_dir(dir.clone()).unwrap();
    for (stored, expected) in [
        (serde_json::json!("249"), 249.),
        (serde_json::json!("  +248.9px"), 248.),
        (serde_json::json!("\u{feff}401"), 360.),
        (serde_json::json!("-8"), 72.),
        (serde_json::json!("auto"), 120.),
        (serde_json::json!(238.9), 238.),
    ] {
        imported
            .update_settings(|settings| {
                settings.extras.insert(KEY.into(), stored);
            })
            .unwrap();
        let reopened = SettingsRuntime::open_in_dir(dir.clone()).unwrap();
        fresh.update(|cx| {
            install_compose_height(&reopened, cx);
            let terminal = cx.new(|cx| {
                TerminalSessionEntity::new(
                    "restored", "Local", "Local", "local", RecordingByteSink::new(),
                    None, None, TerminalConfig::default(), cx,
                )
            });
            let _view = cx.new(|cx| TerminalView::new(terminal.clone(), Default::default(), cx));
            assert_eq!(terminal.read(cx).compose.height_px, expected);
        });
    }
    fresh.quit();
    std::fs::remove_dir_all(dir).unwrap();
}

#[::core::prelude::v1::test]
fn composer_right_click_edits_only_the_draft_and_places_the_menu_inside_the_window() {
    let mut test = TestAppContext::single();
    let sink = RecordingByteSink::new();
    let (handle, session) = test.update(|cx| {
        gpui_kit::init(cx);
        let term = cx.new(|cx| {
            TerminalSessionEntity::new(
                "solo",
                "Local",
                "Local",
                "local",
                sink.clone(),
                None,
                None,
                TerminalConfig::default(),
                cx,
            )
        });
        term.update(cx, |s, _| {
            s.status = SessionStatus::Connected;
            s.compose.open = true;
        });
        let (handle, _) = gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|cx| TerminalView::new(term.clone(), Default::default(), cx))
        })
        .unwrap();
        (handle, term)
    });
    let mut ui = VisualTestContext::from_window(handle, &test);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "compose-command-input");
    ui.simulate_input("中文 🌙");
    let menu = |ui: &mut VisualTestContext, element: &'static str| {
        let bounds = ui.debug_bounds(element).unwrap();
        let location = point(bounds.right() - px(2.), bounds.bottom() - px(2.));
        ui.simulate_event(MouseMoveEvent {
            position: location,
            ..Default::default()
        });
        ui.simulate_event(MouseDownEvent {
            position: location,
            button: MouseButton::Right,
            click_count: 1,
            ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            position: location,
            button: MouseButton::Right,
            click_count: 1,
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    };
    menu(&mut ui, "compose-command-input");
    let bounds = ui.debug_bounds("compose-context-menu").unwrap();
    ui.update(|w, _| {
        assert_eq!(bounds.size.width, px(240.));
        assert!(
            bounds.right() <= w.viewport_size().width - px(4.)
                && bounds.bottom() <= w.viewport_size().height - px(4.)
        );
    });
    assert!(ui.debug_bounds("compose-broadcast-passwords").is_none());
    click(&mut ui, "compose-edit-all");
    menu(&mut ui, "compose-command-input");
    click(&mut ui, "compose-edit-copy");
    ui.update(|_, cx| {
        assert_eq!(
            cx.read_from_clipboard().and_then(|i| i.text()).as_deref(),
            Some("中文 🌙")
        )
    });
    menu(&mut ui, "compose-command-input");
    click(&mut ui, "compose-edit-cut");
    ui.update(|_, cx| assert!(session.read(cx).compose.draft.is_empty()));
    menu(&mut ui, "compose-command-input");
    click(&mut ui, "compose-edit-paste");
    ui.update(|_, cx| assert_eq!(session.read(cx).compose.draft, "中文 🌙"));
    assert!(sink.written_utf8().is_empty());
    assert!(ui.debug_bounds("compose-send-target").is_none());
    ui.update(|w, cx| {
        let group = BroadcastBus::new();
        group.register("second", RecordingByteSink::new());
        session.update(cx, |s, cx| {
            s.attach_broadcast(group);
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "compose-send-target");
    menu(&mut ui, "compose-send-target");
    assert!(ui.debug_bounds("compose-edit-all").is_none());
    click(&mut ui, "compose-broadcast-passwords");
    ui.update(|_, cx| assert!(session.read(cx).compose.allow_broadcast_during_password));
    assert!(ui.debug_bounds("compose-context-menu").is_none());
    test.quit();
}

#[::core::prelude::v1::test]
fn staged_branch_command_in_the_window_preserves_the_original_draft() {
    use bytes::Bytes;
    use netcatty_terminal::engine::BranchDraftStatus;
    use netcatty_terminal::TerminalByteSink;
    use std::sync::Mutex;
    struct Sink {
        writes: Mutex<Vec<String>>,
        results: Mutex<Vec<async_channel::Sender<bool>>>,
    }
    impl TerminalByteSink for Sink {
        fn request_git_branches(&self, cwd: String, root: String) -> Option<async_channel::Receiver<Option<Vec<String>>>> {
            assert_eq!((cwd.as_str(), root.as_str()), ("/test", "/test"));
            let (tx, rx) = async_channel::bounded(1);
            tx.try_send(Some(vec!["main".into(), "topic".into()])).unwrap();
            Some(rx)
        }
        fn send_bytes(&self, bytes: Bytes) {
            self.writes
                .lock()
                .unwrap()
                .push(String::from_utf8_lossy(&bytes).into());
        }
        fn write_compose(&self, bytes: Bytes, _: bool) -> async_channel::Receiver<bool> {
            self.send_bytes(bytes);
            let (tx, rx) = async_channel::bounded(1);
            tx.try_send(true).unwrap();
            rx
        }
        fn shell_foreground(&self) -> bool {
            true
        }
        fn send_context_command(
            &self,
            _: String,
            bytes: Bytes,
        ) -> Option<async_channel::Receiver<bool>> {
            self.send_bytes(bytes);
            let (tx, rx) = async_channel::bounded(1);
            self.results.lock().unwrap().push(tx);
            Some(rx)
        }
        fn send_interrupt(&self) {}
        fn resize(&self, _: u16, _: u16) {}
        fn close(&self) {}
    }
    let sink = Arc::new(Sink {
        writes: Mutex::new(vec![]),
        results: Mutex::new(vec![]),
    });
    let mut test = TestAppContext::single();
    let (handle, session) = test.update(|cx| {
        gpui_kit::init(cx);
        let term = cx.new(|cx| {
            TerminalSessionEntity::new(
                "source",
                "Local",
                "Local",
                "local",
                sink.clone(),
                None,
                None,
                TerminalConfig::default(),
                cx,
            )
        });
        term.update(cx, |s, _| {
            s.status = SessionStatus::Connected;
            s.compose.open = true;
            s.cwd = Some("/test".into());
            s.compose.context_chips_enabled = true;
            s.compose.context_worktree = Some("/test".into());
            s.compose.git_branch = Some("main".into());
            s.engine.feed_bytes(b"test$ ");
        });
        let (handle, _) = gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|cx| TerminalView::new(term.clone(), Default::default(), cx))
        })
        .unwrap();
        (handle, term)
    });
    let mut ui = VisualTestContext::from_window(handle, &test);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "compose-command-input");
    ui.simulate_input("unfinished text");
    let stage = |ui: &mut VisualTestContext| {
        click(ui, "compose-git-branch");
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        click(ui, "compose-branch-delete-topic");
        let notice=ui.debug_bounds("compose-draft-status").unwrap();
        let handle=ui.debug_bounds("compose-resize-handle").unwrap();
        let input=ui.debug_bounds("compose-command-input").unwrap();
        assert_eq!(notice.origin.x-handle.origin.x,px(12.));
        assert_eq!(handle.size.width-notice.size.width,px(24.));
        assert!(notice.origin.y>=input.bottom()-px(1.));
    };
    stage(&mut ui);
    ui.simulate_keystrokes("shift-enter");
    ui.simulate_input("second line");
    ui.simulate_keystrokes("enter");
    ui.update(|_, cx| {
        assert_eq!(
            session.read(cx).compose.branch_draft_status,
            Some(BranchDraftStatus::SingleLine)
        )
    });
    assert!(sink.writes.lock().unwrap().is_empty());
    ui.simulate_keystrokes("escape");
    ui.update(|w, cx| {
        w.render_frame(cx);
        assert_eq!(session.read(cx).compose.draft, "unfinished text");
    });
    stage(&mut ui);
    ui.simulate_keystrokes("enter");
    ui.update(|_, cx| {
        assert_eq!(
            session.read(cx).compose.branch_draft_status,
            Some(BranchDraftStatus::Sending)
        )
    });
    assert_eq!(sink.writes.lock().unwrap().len(), 1);
    sink.results
        .lock()
        .unwrap()
        .pop()
        .unwrap()
        .try_send(false)
        .unwrap();
    ui.run_until_parked();
    ui.update(|w, cx| {
        w.render_frame(cx);
        assert_eq!(
            session.read(cx).compose.branch_draft_status,
            Some(BranchDraftStatus::Unavailable)
        );
    });
    click(&mut ui, "compose-command-input");
    ui.simulate_keystrokes("enter");
    sink.results
        .lock()
        .unwrap()
        .pop()
        .unwrap()
        .try_send(true)
        .unwrap();
    ui.run_until_parked();
    ui.update(|w, cx| {
        w.render_frame(cx);
        assert!(session.read(cx).compose.staged_branch.is_none());
        assert_eq!(session.read(cx).compose.draft, "unfinished text");
    });
    assert_eq!(sink.writes.lock().unwrap().len(), 2);
    test.quit();
}

#[::core::prelude::v1::test]
fn worktree_change_reads_coalesce_and_keep_the_visible_counts_until_the_reply() {
    use bytes::Bytes;
    use netcatty_terminal::TerminalByteSink;
    use std::{sync::Mutex, time::Duration};
    type Counts = Option<(usize, usize, usize)>;
    #[derive(Default)]
    struct Sink(Mutex<Vec<async_channel::Sender<Counts>>>);
    impl TerminalByteSink for Sink {
        fn request_git_changes(&self, cwd: String, root: String) -> Option<async_channel::Receiver<Counts>> {
            assert_eq!((&*cwd,&*root),("/repo","/repo"));
            let (tx,rx) = async_channel::bounded(1);
            self.0.lock().unwrap().push(tx);
            Some(rx)
        }
        fn send_bytes(&self,_:Bytes){}
        fn write_compose(&self,_:Bytes,_:bool)->async_channel::Receiver<bool>{unreachable!()}
        fn send_interrupt(&self){}
        fn resize(&self,_:u16,_:u16){}
        fn close(&self){}
    }
    let mut app = TestAppContext::single();
    let sink = Arc::new(Sink::default());
    let (handle, session) = app.update(|cx| {
        gpui_kit::init(cx);
        let session = cx.new(|cx| TerminalSessionEntity::new("status","Local","Local","local",sink.clone(),None,None,TerminalConfig::default(),cx));
        session.update(cx, |s, _| {
            s.status=SessionStatus::Connected;
            s.cwd=Some("/repo".into());
            s.compose.open=true;
            s.compose.context_worktree=Some("/repo".into());
            s.compose.git_changes_loading=true;
        });
        let (handle, _)=gpui_kit::open_window(WindowOptions::default(),cx, |_,cx|cx.new(|cx|TerminalView::new(session.clone(),Default::default(),cx))).unwrap();
        (handle,session)
    });
    let mut ui=VisualTestContext::from_window(handle,&app);
    let step=|ui:&mut VisualTestContext,ms| {
        ui.update(|w,cx| w.render_frame(cx));
        ui.cx.background_executor.advance_clock(Duration::from_millis(ms));
        ui.run_until_parked();
        ui.update(|w,cx| w.render_frame(cx));
    };
    step(&mut ui,0);
    assert_eq!(sink.0.lock().unwrap().len(),1);
    for _ in 0..3 {
        ui.update(|_,cx|session.update(cx, |s,cx| { s.compose.context_revision+=1;cx.notify(); }));
        step(&mut ui,50);
    }
    assert_eq!(sink.0.lock().unwrap().len(),1);
    sink.0.lock().unwrap()[0].try_send(Some((3,8,1))).unwrap();
    step(&mut ui,0);
    assert_eq!(ui.read(|cx|session.read(cx).compose.git_dirty_count),3);
    step(&mut ui,999);
    assert_eq!(sink.0.lock().unwrap().len(),1);
    step(&mut ui,1);
    assert_eq!(sink.0.lock().unwrap().len(),2);
    assert_eq!(ui.read(|cx|session.read(cx).compose.git_dirty_count),3);
    sink.0.lock().unwrap()[1].try_send(Some((4,9,1))).unwrap();
    step(&mut ui,0);
    assert_eq!(ui.read(|cx|session.read(cx).compose.git_dirty_count),4);
    app.quit();
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn empty_compose_enter_restarts_only_the_disconnected_local_process() {
    use super::ui_test_support::window;
    use super::VaultRuntime;
    use std::{fs,time::{Duration,Instant}};
    let dir=tempfile::tempdir().unwrap();
    let marker=dir.path().join("starts");
    let mut vault=VaultRuntime::open_in_dir(dir.path().into(),true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({
        "id":"compose-reconnect","label":"Reconnect fixture","hostname":"localhost","protocol":"local",
        "localStartDir":dir.path(),"localShell":"/bin/sh",
        "localShellArgs":["-c","echo started >> starts; while IFS= read -r line; do [ \"$line\" = stop ] && exit 0; done"]
    })).unwrap()).unwrap();
    let (app, shell,mut ui)=window(dir.path());
    let term=ui.update(|w,cx| shell.update(cx,|s,cx|{
        s.activate_vault_host("compose-reconnect".into(),w,cx);
        let ws=s.workspace_controller.get_workspace(&s.active_tab_id).unwrap();
        let ws=ws.read(cx);
        ws.panes[&ws.focused_session_id].read(cx).session.clone()
    }));
    let count=|| fs::read_to_string(&marker).unwrap_or_default().lines().count();
    let wait=|ui:&mut VisualTestContext, state:SessionStatus,starts| {
        let deadline=Instant::now()+Duration::from_secs(12);
        loop {
            ui.cx.background_executor.advance_clock(Duration::from_millis(25));
            ui.run_until_parked();
            if ui.update(|w,cx|{w.render_frame(cx);term.read(cx).status==state}) && count()==starts {break}
            assert!(Instant::now()<deadline,"expected {state:?} with {starts} process starts, observed {count}",count=count());
            std::thread::sleep(Duration::from_millis(8));
        }
    };
    wait(&mut ui,SessionStatus::Connected,1);
    ui.update(|_,cx|term.update(cx,|s,cx|{s.compose.open=true;cx.notify();}));
    ui.update(|w,cx|w.render_frame(cx));
    click(&mut ui,"compose-command-input");
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    assert_eq!(count(),1);
    ui.simulate_input("stop");
    ui.simulate_keystrokes("enter");
    wait(&mut ui,SessionStatus::Disconnected,1);
    click(&mut ui,"compose-command-input");
    for modified in ["alt-enter","ctrl-enter","cmd-enter"] {
        ui.simulate_keystrokes(modified);
        ui.run_until_parked();
        assert_eq!(ui.read(|cx|term.read(cx).status),SessionStatus::Disconnected,"{modified} requested reconnect");
    }
    // Both requests reach the app before its asynchronous transport starts.
    ui.update(|_,cx| {
        let ws=shell.read(cx).workspace_controller.get_workspace(&shell.read(cx).active_tab_id).unwrap();
        let ws=ws.read(cx);
        let view=ws.panes[&ws.focused_session_id].read(cx);
        let request=view.callbacks.on_enter_reconnect.as_ref().unwrap();
        let id=term.read(cx).session_id.clone();
        request(id.clone());request(id);
    });
    ui.simulate_keystrokes("enter");
    wait(&mut ui,SessionStatus::Connected,2);
    assert!(ui.read(|cx|term.read(cx).compose.draft.is_empty()));
    app.quit();
}

#[::core::prelude::v1::test]
fn compose_target_follows_standalone_tabs_and_stays_inside_a_split() {
    use super::{VaultRuntime, ui_test_support};
    use std::time::{Duration, Instant};
    let profile = tempfile::tempdir().unwrap();
    let reader = profile.path().join("record-input");
    std::fs::write(&reader, "printf 'fixture$ '\nexec cat > \"$1\"\n").unwrap();
    let mut vault = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
    for id in ["one", "two", "three"] {
        vault.upsert_host(serde_json::from_value(serde_json::json!({
            "id":id,"label":id,"hostname":"localhost","protocol":"local",
            "localShell":"/bin/sh","localShellArgs":["-i"],"environmentVariables":[{"name":"PS1","value":"fixture$ "},{"name":"ENV","value":"/dev/null"}]
        })).unwrap()).unwrap();
    }
    let (app, shell, mut ui) = ui_test_support::window(profile.path());
    let open = |ui: &mut VisualTestContext, host: &str| {
        ui.update(|w, cx| shell.update(cx, |s, cx| {
            s.activate_vault_host(host.into(), w, cx);
            let tab = s.active_tab_id.clone();
            let id = s.workspace_controller.focused_session_id(&tab, cx).unwrap();
            let term = s.workspace_controller.sessions.get_session(&id).unwrap();
            term.update(cx, |t, cx| { t.compose.open = true; cx.notify(); });
            (tab, term)
        }))
    };
    let (one_tab, one) = open(&mut ui, "one");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("compose-send-target").is_none());
    let (two_tab, two) = open(&mut ui, "two");
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "compose-send-target");
    ui.read(|cx| {
        assert!(one.read(cx).compose_group().unwrap().compose_target());
        assert!(two.read(cx).compose_group().unwrap().compose_target());
        assert_eq!(one.read(cx).broadcast.as_ref().unwrap().scope(), BroadcastScope::Off);
    });
    let split = ui_test_support::split_right(&mut ui, &shell, &two);
    assert_ne!(split.entity_id(), two.entity_id());
    ui.read(|cx| {
        assert!(!one.read(cx).compose_group().unwrap().has_multiple_members());
        assert!(!one.read(cx).compose_group().unwrap().compose_target());
        assert!(!two.read(cx).compose_group().unwrap().compose_target());
    });
    let (_, three) = open(&mut ui, "three");
    let members = [one.clone(), two.clone(), split.clone(), three.clone()];
    let deadline = Instant::now() + Duration::from_secs(20);
    while !ui.read(|cx| members.iter().all(|s| s.read(cx).status == SessionStatus::Connected)) {
        assert!(Instant::now() < deadline, "local terminals did not connect");
        ui.cx.background_executor.advance_clock(Duration::from_millis(20));
        ui.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    // Each shell records its input separately so the assertions identify every recipient.
    for (index, term) in members.iter().enumerate() {
        let script = format!("exec sh '{}' '{}'\r", reader.display(), profile.path().join(format!("received-{index}")).display());
        ui.update(|_, cx| term.update(cx, |t,cx| t.send_input_local_only(bytes::Bytes::from(script), cx)));
    }
    let wait = |ui: &mut VisualTestContext, stage: &str, predicate: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(15);
        while !predicate() {
            if Instant::now() >= deadline {
                let files: Vec<_> = (0..4).map(|i| std::fs::read_to_string(profile.path().join(format!("received-{i}"))).ok()).collect();
                let screens: Vec<_> = ui.read(|cx| members.iter().map(|s| {
                    let t=s.read(cx);
                    (t.compose_group().map(|g| g.compose_target()),t.compose.draft.clone(), t.screen_snapshot_text(5))
                }).collect());
                panic!("{stage}: received={files:?} terminals={screens:?}");
            }
            ui.cx.background_executor.advance_clock(Duration::from_millis(25));
            ui.run_until_parked();
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let received = |n| std::fs::read_to_string(profile.path().join(format!("received-{n}"))).unwrap_or_default();
    wait(&mut ui, "four readers", &|| (0..4).all(|n| profile.path().join(format!("received-{n}")).exists()));
    let send = |ui: &mut VisualTestContext, text: &str, intended: &Entity<TerminalSessionEntity>| {
        click(ui, "compose-send-target");
        click(ui, "compose-command-input");
        ui.simulate_input(text);
        ui.run_until_parked();
        ui.read(|cx| assert_eq!(intended.read(cx).compose.draft, text, "typing bypassed the focused composer"));
        ui.simulate_keystrokes("enter");
        ui.run_until_parked();
    };
    let select = |ui: &mut VisualTestContext, tab: &str, term: &Entity<TerminalSessionEntity>| {
        ui.update(|w,cx| {
            shell.update(cx, |s,cx| s.select_tab(tab.to_owned(),w,cx));
            term.update(cx, |s,cx| {s.compose.open = true; cx.notify();});
            w.render_frame(cx);
        });
        ui.run_until_parked();
        ui.update(|w,cx| w.render_frame(cx));
    };
    select(&mut ui, &one_tab, &one);
    send(&mut ui, "standalone", &one);
    wait(&mut ui, "standalone delivery", &|| received(0).contains("standalone") && received(3).contains("standalone"));
    select(&mut ui, &two_tab, &split);
    let pane = ui.read(|cx| format!("workspace-terminal-pane-{}", split.read(cx).session_id));
    click(&mut ui, Box::leak(pane.into_boxed_str()));
    let assert_shared_bar = |ui: &mut VisualTestContext| {
        let workspace = ui.debug_bounds("workspace-with-composer").unwrap();
        let panes = ui.debug_bounds("workspace-panes-region").unwrap();
        let panel = ui.debug_bounds("workspace-compose-panel").unwrap();
        let bar = ui.debug_bounds("terminal-compose-bar").unwrap();
        assert_eq!(workspace.left(), bar.left());
        assert_eq!(workspace.right(), bar.right());
        assert_eq!(workspace.bottom(), bar.bottom());
        assert_eq!(panes.bottom(), bar.top());
        assert_eq!(panel, bar);
        assert!(bar.size.height > gpui_kit::px(24.0));
    };
    assert_shared_bar(&mut ui);
    for step in 0..4 {
        ui.update(|w,cx| {
            shell.update(cx, |s,cx| {
                if step < 2 {
                    s.workspace_controller.toggle_magnify(&two_tab,cx);
                } else {
                    s.workspace_controller.toggle_view_mode(&two_tab,cx);
                }
            });
            w.render_frame(cx);
        });
        assert_shared_bar(&mut ui);
    }
    ui.update(|_, cx| split.update(cx, |s, _| s.compose.push_history("previous command".into())));
    click(&mut ui, "compose-command-input");
    ui.simulate_input("work");
    ui.simulate_keystrokes("home up");
    ui.run_until_parked();
    assert_eq!(ui.read(|cx| split.read(cx).compose.draft.clone()), "previous command");
    click(&mut ui, "workspace-terminal-pane-sess-tab-two");
    ui.read(|cx| {
        assert_eq!(two.read(cx).compose.draft, "work");
        assert!(two.read(cx).compose.history_cursor.is_none());
        assert!(split.read(cx).compose.history_cursor.is_none());
        assert_eq!(split.read(cx).compose.history, ["previous command"]);
    });
    click(&mut ui, "compose-send-target");
    click(&mut ui, "compose-command-input");
    ui.simulate_keystrokes("end");
    ui.simulate_input("space");
    ui.run_until_parked();
    assert_eq!(ui.read(|cx| two.read(cx).compose.draft.clone()), "workspace");
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    wait(&mut ui, "workspace delivery", &|| received(1).contains("workspace") && received(2).contains("workspace"));
    assert_eq!([received(0),received(1),received(2),received(3)], ["standalone\n","workspace\n","workspace\n","standalone\n"]);
    app.quit();
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn restored_compose_receives_typing_before_the_local_process() {
    use super::{ui_test_support, SettingsRuntime, VaultRuntime};
    use std::{fs, time::{Duration, Instant}};

    let dir = tempfile::tempdir().unwrap();
    let bytes = dir.path().join("received");
    let ready = dir.path().join("ready");
    SettingsRuntime::open_in_dir(dir.path().into()).unwrap()
        .update_local_ui("netcatty_terminal_compose_bar_open_v1", |open: &mut bool| *open = true)
        .unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({
        "id":"reader", "label":"Reader", "hostname":"localhost", "protocol":"local",
        "localStartDir":dir.path(), "localShell":"/bin/sh",
        "localShellArgs":["-c","stty raw -echo && : > ready && exec cat > received"]
    })).unwrap()).unwrap();

    let (app, shell, mut ui) = ui_test_support::window(dir.path());
    let session = ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.activate_vault_host("reader".into(), w, cx);
        let sid = s.workspace_controller.focused_session_id(&s.active_tab_id, cx).unwrap();
        s.workspace_controller.sessions.get_session(&sid).unwrap()
    }));
    let wait = |ui: &mut VisualTestContext, label: &str, done: &dyn Fn() -> bool| {
        let until = Instant::now() + Duration::from_secs(12);
        loop {
            ui.cx.background_executor.advance_clock(Duration::from_millis(25));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if done() { break; }
            assert!(Instant::now() < until, "{label}: {:?}", fs::read(&bytes));
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    wait(&mut ui, "local reader started", &|| ready.exists() && bytes.exists());
    ui.cx.background_executor.advance_clock(Duration::from_millis(100));
    ui.run_until_parked();
    assert!(ui.debug_bounds("compose-command-input").is_some());
    ui.simulate_input("draft only");
    ui.run_until_parked();
    assert_eq!(ui.read(|cx| session.read(cx).compose.draft.clone()), "draft only",
        "typing after restoring the visible command editor should stay in its draft");
    assert_eq!(fs::read(&bytes).unwrap(), b"");
    ui.simulate_keystrokes("enter");
    wait(&mut ui, "Enter submitted the draft", &|| {
        fs::read(&bytes).unwrap_or_default().ends_with(b"\r")
    });
    assert_eq!(fs::read(&bytes).unwrap(), b"draft only\r");
    assert!(ui.read(|cx| session.read(cx).compose.draft.is_empty()));
    click(&mut ui, "compose-close");
    click(&mut ui, "terminal-toolbar-Compose");
    let view = ui.read(|cx| {
        let shell = shell.read(cx);
        let workspace = shell.workspace_controller.get_workspace(&shell.active_tab_id).unwrap();
        let ws = workspace.read(cx);
        ws.panes[&ws.focused_session_id].clone()
    });
    let field = ui.read(|cx| view.read(cx).compose_editor_field().unwrap());
    assert!(!ui.update(|w, cx| field.read(cx).focus_handle(cx).is_focused(w)));
    ui.cx.background_executor.advance_clock(Duration::from_millis(49));
    ui.run_until_parked();
    assert!(!ui.update(|w, cx| field.read(cx).focus_handle(cx).is_focused(w)));
    ui.cx.background_executor.advance_clock(Duration::from_millis(1));
    ui.run_until_parked();
    assert!(ui.update(|w, cx| field.read(cx).focus_handle(cx).is_focused(w)));

    click(&mut ui, "compose-close");
    click(&mut ui, "terminal-toolbar-Compose");
    click(&mut ui, "compose-close");
    ui.cx.background_executor.advance_clock(Duration::from_millis(75));
    ui.run_until_parked();
    assert!(ui.update(|w, cx| view.read(cx).focus_handle.is_focused(w)));
    app.quit();
}

#[::core::prelude::v1::test]
fn compose_visibility_syncs_without_copying_drafts_and_reopens_with_the_profile() {
    use super::{SettingsRuntime, VaultRuntime, ui_test_support};
    let profile = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
    for id in ["a", "b"] {
        vault.upsert_host(serde_json::from_value(serde_json::json!({
            "id": id, "label": id, "hostname": "localhost", "protocol":"local",
            "localShell":"/bin/sh", "localShellArgs":["-i"]
        })).unwrap()).unwrap();
    }
    let launch = |ui: &mut VisualTestContext, shell: &Entity<super::NetcattyShell>, host: &str| {
        ui.update(|w,cx| {
            let session = shell.update(cx, |s,cx| {
                s.activate_vault_host(host.into(),w,cx);
                let sid = s.workspace_controller.focused_session_id(&s.active_tab_id,cx).unwrap();
                s.workspace_controller.sessions.get_session(&sid).unwrap()
            });
            w.render_frame(cx);
            session
        })
    };
    let (app, shell, mut ui) = ui_test_support::window(profile.path());
    let first = launch(&mut ui, &shell, "a");
    assert!(ui.debug_bounds("compose-command-input").is_none());
    click(&mut ui, "terminal-toolbar-Compose");
    click(&mut ui, "compose-command-input");
    ui.simulate_input("first draft");
    let second = launch(&mut ui, &shell, "b");
    assert!(ui.debug_bounds("compose-command-input").is_some());
    ui.read(|cx| {
        assert_eq!(first.read(cx).compose.draft, "first draft");
        assert!(second.read(cx).compose.draft.is_empty());
    });
    click(&mut ui, "compose-close");
    ui.run_until_parked();
    ui.read(|cx| {
        assert!(!first.read(cx).compose.open && !second.read(cx).compose.open);
        assert!(first.read(cx).compose.draft.is_empty());
    });
    click(&mut ui, "terminal-toolbar-Compose");
    ui.update(|w,cx| {
        let id = shell.read(cx).tabs.iter().find(|t| t.id == "tab-a").unwrap().id.clone();
        shell.update(cx, |s,cx| s.select_tab(id,w,cx));
        w.render_frame(cx);
    });
    click(&mut ui, "compose-command-input");
    ui.simulate_input("new");
    assert_eq!(ui.read(|cx| first.read(cx).compose.draft.clone()), "new");
    assert_eq!(SettingsRuntime::open_in_dir(profile.path().into()).unwrap().local_ui::<bool>("netcatty_terminal_compose_bar_open_v1"), Some(true));
    app.quit();

    let (app, shell, mut ui) = ui_test_support::window(profile.path());
    let reopened = launch(&mut ui, &shell, "a");
    assert!(ui.read(|cx| reopened.read(cx).compose.open));
    assert!(ui.debug_bounds("compose-command-input").is_some());
    app.quit();
}


#[::core::prelude::v1::test]
fn compose_repaints_its_background_directory_chip_and_border_on_live_theme_changes() {
    let mut app=TestAppContext::single();
    let (handle,session)=app.update(|cx|{
        gpui_kit::init(cx);
        let session=cx.new(|cx|TerminalSessionEntity::new("compose-theme","Local","Local","local",RecordingByteSink::new(),None,None,TerminalConfig::default(),cx));
        session.update(cx,|s,_|{s.status=SessionStatus::Connected;s.compose.open=true;});
        let (handle,_)=gpui_kit::open_window(WindowOptions::default(),cx,|_,cx|cx.new(|cx|TerminalView::new(session.clone(),Default::default(),cx))).unwrap();
        (handle,session)
    });
    let mut ui=VisualTestContext::from_window(handle,&app);
    // Original CSS, measured using Chromium getComputedStyle for each palette.
    for (bg,fg,border,chip) in [
("#102030","#d0a080",[0.12298,0.165647,0.213333,1.0],[0.107922,0.155608,0.207059,1.0]),
("#faf8f0","#302820",[0.91702,0.907294,0.875922,1.0],[0.932863,0.923608,0.892235,1.0]),
("#10305040","#d0905020",[0.0941177,0.203922,0.313726,0.240941],[0.086032,0.199879,0.313726,0.243451])
    ]{
        ui.update(|w,cx|{
            session.update(cx,|s,cx|{let mut theme=s.theme.clone();theme.background=bg.into();theme.foreground=fg.into();s.set_theme(theme,cx);});
            w.render_frame(cx);
        });
        let bar=ui.debug_bounds("terminal-compose-bar").unwrap();
        let directory=ui.debug_bounds("compose-directory-chip").unwrap();
        let background=netcatty_terminal::themes::parse_hex_hsla(bg).unwrap();
        let rgba:Rgba=background.into();
        ui.update(|w,_|{
            let scale=w.scale_factor();
            let has=|bounds:Bounds<Pixels>,expected:[f32;4],stroke:bool|w.painted_quads().iter().any(|q|{
                if (q.bounds.origin.x.0/scale-f32::from(bounds.origin.x)).abs()>1. ||
                   (q.bounds.origin.y.0/scale-f32::from(bounds.origin.y)).abs()>1. ||
                   (q.bounds.size.width.0/scale-f32::from(bounds.size.width)).abs()>1. ||
                   (q.bounds.size.height.0/scale-f32::from(bounds.size.height)).abs()>1. {return false;}
                let value=if stroke {Some(q.border_color)}else{q.background.as_solid()};
                value.is_some_and(|value|{let c:Rgba=value.into();[c.r,c.g,c.b,c.a].into_iter().zip(expected).all(|(a,b)|(a-b).abs()<0.00002)})
            });
            assert!(has(bar,[rgba.r,rgba.g,rgba.b,rgba.a],false),"compose background {bg}");
            assert!(has(bar,border,true),"compose border {bg}");
            assert!(has(directory,chip,false),"directory chip {bg}");
        });
    }
    app.quit();
}
