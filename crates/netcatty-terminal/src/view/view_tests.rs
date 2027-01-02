use super::*;

#[cfg(test)]
#[::core::prelude::v1::test]
fn hidden_release_remote_only() {
    assert!(eligible_remote("telnet", false, false));
    assert!(eligible_remote("local", false, false));
    for protocol in ["serial", ""] {
        assert!(!eligible_remote(protocol, false, false));
    }
    assert!(!eligible_remote("ssh", true, false));
    assert!(!eligible_remote("ssh", false, true));
}


#[cfg(all(test, feature = "ui-tests"))]
mod wave2_ui_tests {
    use super::*;
    use crate::backend::RecordingByteSink;
    use crate::engine::{HostInfoBarTitleMode, LinkModifier, Osc52Policy};
    use crate::TerminalConfig;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{open_window, point, Modifiers, TestAppContext, VisualTestContext, WindowOptions};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    fn click_point_with_mods(
        ui: &mut VisualTestContext,
        position: Point<Pixels>,
        modifiers: Modifiers,
    ) {
        let handle = ui.update(|window, _| window.window_handle());
        ui.simulate_event(MouseMoveEvent {
            position,
            modifiers,
            ..Default::default()
        });
        ui.simulate_event(MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            modifiers,
            ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            modifiers,
            ..Default::default()
        });
        let _ = ui.cx.update_window(handle, |_, w, cx| w.render_frame(cx));
    }

    pub(super) fn click_selector(ui: &mut VisualTestContext, id: &'static str) {
        let center = ui
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing selector {id}"))
            .center();
        click_point_with_mods(ui, center, Modifiers::none());
    }

    #[::core::prelude::v1::test]
    fn terminal_scrollbar_uses_arrow_cursor() {
        use gpui_kit::CursorStyle;

        super::paste_tests::with_window(|ui, _, session, _| {
            ui.update(|w, cx| {
                session.update(cx, |s, cx| {
                    s.engine.feed_bytes(&b"previous output\r\n".repeat(160));
                    cx.notify();
                });
                w.render_frame(cx);
            });

            let grid = ui.debug_bounds("terminal-file-drop-target").unwrap();
            let track = ui.debug_bounds("terminal-scroll-track").unwrap();
            let thumb = ui.debug_bounds("terminal-scroll-thumb").unwrap();
            for (position, cursor) in [
                (grid.center(), CursorStyle::IBeam),
                (
                    point(track.center().x, track.top() + px(1.)),
                    CursorStyle::Arrow,
                ),
                (thumb.center(), CursorStyle::Arrow),
            ] {
                ui.simulate_mouse_move(position, None, Modifiers::none());
                ui.read(|cx| {
                    assert_eq!(
                        cx.debug_state()["windows"][0]["cursor_style"],
                        serde_json::json!(cursor)
                    );
                });
            }
        });
    }

    #[::core::prelude::v1::test]
    fn stats_card_follows_each_chip_and_stays_open_across_the_gap() {
        super::paste_tests::with_window(|ui, _, session, _| {
            ui.update(|w, cx| {
                session.update(cx, |s, cx| {
                    s.stats = Some(crate::backend::ServerStats {
                        gpu_percent: Some(20.),
                        fd_used: Some(42),
                        fd_max: Some(1024),
                        latency_ms: Some(12),
                        ..Default::default()
                    });
                    cx.notify();
                });
                w.render_frame(cx);
            });
            let hover = |ui: &mut VisualTestContext, p| {
                ui.simulate_mouse_move(p, None, Modifiers::none());
                ui.run_until_parked();
                ui.cx.background_executor.advance_clock(Duration::from_millis(250));
                ui.run_until_parked();
                ui.update(|w, cx| w.render_frame(cx));
            };
            for name in [
                "terminal-stats-memory-preview",
                "terminal-stats-cpu-preview",
                "terminal-stats-gpu-preview",
                "terminal-stats-disk-preview",
                "terminal-stats-network-preview",
            ] {
                let chip = ui.debug_bounds(name).unwrap();
                hover(ui, chip.center());
                let card = ui.debug_bounds("terminal-server-stats-hover-card").unwrap();
                assert_eq!(card.left(), chip.left(), "{name}");
                assert_eq!(card.top(), chip.bottom() + px(8.));
                assert!(card.size.width > chip.size.width, "{name}: {card:?}");
                hover(ui, point(chip.center().x, card.top() - px(4.)));
                hover(ui, card.center());
                assert!(ui.debug_bounds("terminal-server-stats-hover-card").is_some());
            }
            hover(ui, point(px(5.), px(300.)));
            assert!(ui.debug_bounds("terminal-server-stats-hover-card").is_none());

            let gpu = ui.debug_bounds("terminal-stats-gpu-preview").unwrap();
            hover(ui, gpu.center());
            let card = ui.debug_bounds("terminal-server-stats-hover-card").unwrap();
            hover(ui, card.center());
            for usage in [None, Some(25.)] {
                ui.update(|w, cx| {
                    session.update(cx, |s, cx| {
                        s.stats.as_mut().unwrap().gpu_percent = usage;
                        cx.notify();
                    });
                    w.render_frame(cx);
                });
                assert!(ui.debug_bounds("terminal-server-stats-hover-card").is_none());
            }
        });
    }

    #[::core::prelude::v1::test]
    fn narrow_topbar_only_shows_whole_stats_between_host_and_tools() {
        super::paste_tests::with_window(|ui, _, session, _| {
            ui.update(|_, cx| {
                session.update(cx, |s, cx| {
                    s.protocol = "ssh".into();
                    s.address = "long-hostname-".repeat(8);
                    s.label = s.address.clone();
                    s.stats = Some(crate::backend::ServerStats {
                        cpu_cores: Some(128),
                        gpu_percent: Some(100.),
                        gpu_mem_used_mb: Some(12000.),
                        gpu_mem_total_mb: Some(24000.),
                        mem_total_bytes: 128 << 30,
                        fd_used: Some(12345),
                        fd_max: Some(65536),
                        latency_ms: Some(123),
                        net_rx_bytes_per_sec: 12345678,
                        net_tx_bytes_per_sec: 45678901,
                        ..Default::default()
                    });
                    cx.notify();
                })
            });
            let resize = |ui: &mut VisualTestContext, width| {
                ui.simulate_resize(gpui_kit::size(px(width), px(640.)));
                ui.run_until_parked();
                ui.update(|w, cx| w.render_frame(cx));
            };
            let ids = [
                "terminal-stats-cpu-preview",
                "terminal-stats-gpu-preview",
                "terminal-stats-memory-preview",
                "terminal-stats-fd-preview",
                "terminal-stats-disk-preview",
                "terminal-stats-network-preview",
            ];
            resize(ui, 1500.);
            let natural = ids.map(|id| ui.debug_bounds(id).unwrap().size.width);
            let network = ui.debug_bounds("terminal-stats-network-preview").unwrap();
            ui.simulate_mouse_move(network.center(), None, Modifiers::none());
            ui.run_until_parked();
            ui.cx
                .background_executor
                .advance_clock(Duration::from_millis(250));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            let card = ui.debug_bounds("terminal-server-stats-hover-card").unwrap();
            ui.simulate_mouse_move(card.center(), None, Modifiers::none());
            ui.run_until_parked();
            for width in [810., 1500.] {
                resize(ui, width);
                assert!(ui.debug_bounds("terminal-server-stats-hover-card").is_none());
                let strip = ui.debug_bounds("terminal-server-stats-preview").unwrap();
                let tools = ui.debug_bounds("terminal-toolbar-overflow").unwrap();
                assert!(tools.right() <= px(width) && strip.right() <= tools.left());
                let mut end = ui.debug_bounds("terminal-host-controls-preview").unwrap().right();
                let mut count = 0;
                for (id, expected) in ids.into_iter().zip(natural) {
                    if let Some(chip) = ui.debug_bounds(id) {
                        assert_eq!(chip.size.width, expected, "{id} at {width}");
                        assert!(chip.left() > end && chip.right() <= strip.right(), "{id}");
                        end = chip.right();
                        count += 1;
                    }
                }
                assert!(count > 0);
                assert_eq!(count == ids.len(), width == 1500.);
            }
        });
    }

    fn cell_center(
        ui: &mut VisualTestContext,
        view: &Entity<TerminalView>,
        col: usize,
        row: usize,
    ) -> Point<Pixels> {
        ui.read(|cx| {
            let m = *view.read(cx).metrics.lock();
            m.cell_bounds(col, row).center()
        })
    }

    fn assert_tail_once(engine: &crate::engine::TerminalEngine, stage: &str) {
        let all = engine.read_screen_context("head", 0, 300);
        assert!(!all.has_more_before && !all.has_more_after);
        assert_eq!(all.returned_lines, all.total_lines);
        let visible = engine.visible_screen_text().matches("tail-once").count();
        let total = all.content.matches("tail-once").count();
        assert_eq!((visible, total), (1, 1), "tail multiplicity: {stage}");
    }

    #[::core::prelude::v1::test]
    fn hidden_release_snapshot_boundary() {
        for (rows, expected) in [(24, 1), (25, 0)] {
            let engine = crate::engine::TerminalEngine::new(80, rows, 100);
            engine.feed_bytes(b"tail-once");
            assert_eq!(engine.dimensions().1, rows);
            assert_eq!(engine.snapshot(false).cursor_row, 0);
            assert_tail_once(&engine, "boundary");
            let bottom = engine.screen_snapshot_text(24);
            assert_eq!(bottom.matches("tail-once").count(), expected);
        }
    }

    #[::core::prelude::v1::test]
    #[should_panic(expected = "tail multiplicity: deleted")]
    fn hidden_release_rejects_deleted_tail() {
        let engine = crate::engine::TerminalEngine::new(80, 25, 100);
        engine.feed_bytes(b"tail-once");
        assert_tail_once(&engine, "before deletion");
        engine.feed_bytes(b"\r\x1b[2K");
        assert_tail_once(&engine, "deleted");
    }

    #[::core::prelude::v1::test]
    #[should_panic(expected = "tail multiplicity: duplicate")]
    fn hidden_release_rejects_duplicate_tail() {
        let engine = crate::engine::TerminalEngine::new(80, 25, 100);
        engine.feed_bytes(b"tail-once");
        // Scroll the first copy into history so the viewport alone would pass.
        engine.feed_bytes(&b"\r\n".repeat(25));
        engine.feed_bytes(b"tail-once");
        assert_eq!(engine.visible_screen_text().matches("tail-once").count(), 1);
        assert_eq!(engine.read_screen_context("head", 0, 300).content.matches("tail-once").count(), 2);
        assert_tail_once(&engine, "duplicate");
    }

    #[::core::prelude::v1::test]
    fn hidden_release_rebinds_window_without_replacing_session() {
        let test = TestAppContext::single();
        let sink = RecordingByteSink::new();
        let (handle, view) = test.update(|cx| {
            gpui_kit::init(cx);
            let session = cx.new(|cx| TerminalSessionEntity::new("same", "Remote", "loopback",
                "telnet", sink.clone(), None, None, TerminalConfig::default(), cx));
            session.update(cx, |s, cx| s.set_status(SessionStatus::Connected, cx));
            open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|cx| TerminalView::new(session, Default::default(), cx))
            }).unwrap()
        });
        let mut ui = VisualTestContext::from_window(handle, &test);
        let session = ui.update(|w, cx| {
            w.render_frame(cx);
            view.update(cx, |v, cx| {
                v.schedule_hidden_release(None, cx);
                assert!(v.hidden_release.is_none());
                v.session.clone()
            })
        });
        ui.update(|_, cx| HiddenTabs::publish(&netcatty_domain::models::TerminalSettings {
            hibernate_hidden_tabs: true, ..Default::default()
        }, cx));
        let advance = |ui: &mut VisualTestContext, ms| {
            ui.run_until_parked();
            ui.cx.background_executor.advance_clock(Duration::from_millis(ms));
            ui.run_until_parked();
        };
        for early in [true, false] {
            ui.update(|_, cx| view.update(cx, |v, cx| v.schedule_hidden_release(None, cx)));
            advance(&mut ui, 4999);
            ui.update(|w, cx| {
                assert!(!view.read(cx).keyboard_focus_subscriptions.is_empty());
                if early { w.render_frame(cx); }
            });
            advance(&mut ui, 1);
            ui.update(|_, cx| assert_eq!(view.read(cx).keyboard_focus_subscriptions.is_empty(), !early));
        }
        ui.update(|w, cx| {
            session.read(cx).engine.feed_bytes(b"tail-once");
            assert_tail_once(&session.read(cx).engine, "after feed");
            w.render_frame(cx);
            assert_eq!(view.read(cx).session.entity_id(), session.entity_id());
            assert!(!view.read(cx).keyboard_focus_subscriptions.is_empty());
            view.read(cx).focus_handle.clone().focus(w, cx);
        });
        ui.simulate_keystrokes("x");
        assert_eq!(sink.written_utf8(), "x");
        ui.update(|_, cx| {
            assert_tail_once(&session.read(cx).engine, "before disconnect");
            session.update(cx, |s, cx| s.set_status(SessionStatus::Disconnected, cx));
            assert_tail_once(&session.read(cx).engine, "after disconnect");
        });
    }

    #[::core::prelude::v1::test]
    fn search_bar_enter_reconnect_and_overlay_guards() {
        let test = TestAppContext::single();
        let sink = RecordingByteSink::new();
        let reconnects = Arc::new(AtomicUsize::new(0));
        let reconnects_cb = Arc::clone(&reconnects);

        let (handle, session, view) = test.update(|cx| {
            gpui_kit::init(cx);
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    "search-enter",
                    "Local",
                    "local",
                    "local",
                    sink.clone(),
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
            });
            session.update(cx, |s, cx| {
                s.set_status(SessionStatus::Disconnected, cx);
                s.set_search_open(true, cx);
            });
            let callbacks = TerminalViewCallbacks {
                on_enter_reconnect: Some(Arc::new(move |_| {
                    reconnects_cb.fetch_add(1, Ordering::SeqCst);
                })),
                ..Default::default()
            };
            let (handle, view) = open_window(WindowOptions::default(), cx, |window, cx| {
                let v = cx.new(|cx| TerminalView::new(session.clone(), callbacks, cx));
                v.read(cx).focus_handle.clone().focus(window, cx);
                v
            })
            .unwrap();
            (handle, session, view)
        });
        let mut ui = VisualTestContext::from_window(handle, &test);
        ui.update(|w, cx| w.render_frame(cx));

        // Focus search input and verify Shift+Enter / Ctrl+Enter search without reconnecting,
        // while plain unmodified Enter in the search bar triggers reconnect when disconnected.
        ui.update(|w, cx| {
            let inp = view.read(cx).search_input.clone().expect("search input");
            inp.read(cx).focus_handle(cx).focus(w, cx);
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("hello");
        ui.simulate_keystrokes("shift-enter");
        assert_eq!(reconnects.load(Ordering::SeqCst), 0);
        ui.simulate_keystrokes("ctrl-enter");
        assert_eq!(reconnects.load(Ordering::SeqCst), 0);
        ui.simulate_keystrokes("alt-enter");
        assert_eq!(reconnects.load(Ordering::SeqCst), 0);
        ui.simulate_keystrokes("enter");
        assert_eq!(reconnects.load(Ordering::SeqCst), 1);

        // UI overlays block both terminal-canvas and search-bar Enter reconnect.
        ui.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.focus_handle.focus(w, cx);
                v.overflow_menu_open = true;
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("enter");
        assert_eq!(reconnects.load(Ordering::SeqCst), 1);

        ui.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.overflow_menu_open = false;
                v.highlight_popover_open = true;
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("enter");
        assert_eq!(reconnects.load(Ordering::SeqCst), 1);

        ui.update(|w, cx| {
            session.update(cx, |s, cx| {
                s.compose.open = true;
                cx.notify();
            });
            view.update(cx, |v, cx| {
                v.highlight_popover_open = false;
                v.compose_popover = Some(ComposePopoverKind::ManageSnippets);
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("enter");
        assert_eq!(reconnects.load(Ordering::SeqCst), 1);

        ui.update(|w, cx| {
            session.update(cx, |s, cx| {
                s.compose.open = false;
                cx.notify();
            });
            view.update(cx, |v, cx| {
                v.compose_popover = None;
                v.context_menu = Some((TerminalContextMenuKind::Canvas, point(px(16.), px(16.))));
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("enter");
        assert_eq!(reconnects.load(Ordering::SeqCst), 1);

        ui.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.context_menu = None;
                v.focus_handle.focus(w, cx);
                cx.notify();
            });
            session.update(cx, |s, cx| {
                s.script_banner = Some(gpui_kit::AnyView::from(cx.new(|_| gpui_kit::Empty)));
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("enter");
        assert_eq!(reconnects.load(Ordering::SeqCst), 1);

        ui.update(|w, cx| {
            session.update(cx, |s, cx| {
                s.script_banner = None;
                s.osc52_read_prompt = Some(crate::engine::Osc52ReadPrompt {
                    id: 99,
                    format: Arc::new(|text| text.to_owned()),
                });
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("enter");
        assert_eq!(reconnects.load(Ordering::SeqCst), 1);

        ui.update(|w, cx| {
            session.update(cx, |s, cx| {
                s.respond_osc52_read(false, cx);
                s.request_osc8_link_confirm("https://example.com".into(), cx);
            });
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("enter");
        assert_eq!(reconnects.load(Ordering::SeqCst), 1);
    }

    #[::core::prelude::v1::test]
    fn paste_selection_and_paste_clipboard_clear_history_preview() {
        let test = TestAppContext::single();
        let sink = RecordingByteSink::new();
        let (handle, session, view) = test.update(|cx| {
            gpui_kit::init(cx);
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    "preview-paste",
                    "Local",
                    "local",
                    "local",
                    sink.clone(),
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
            });
            session.update(cx, |s, cx| {
                s.set_status(SessionStatus::Connected, cx);
                let mut rows = String::new();
                for i in 1..=60 {
                    rows.push_str(&format!("scrollback-line-{i}\r\n"));
                }
                rows.push_str("\x1b[?1049halt-screen");
                s.engine.feed_bytes(rows.as_bytes());
            });
            let (handle, view) = open_window(WindowOptions::default(), cx, |window, cx| {
                let v = cx.new(|cx| TerminalView::new(session.clone(), Default::default(), cx));
                v.read(cx).focus_handle.clone().focus(window, cx);
                v
            })
            .unwrap();
            (handle, session, view)
        });
        let mut ui = VisualTestContext::from_window(handle, &test);
        ui.update(|w, cx| w.render_frame(cx));

        ui.simulate_keystrokes("shift-pageup");
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.read(|cx| view.read(cx).history_preview.is_some()));

        ui.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.history_preview.as_ref().unwrap().select_all();
                v.handle_chrome_action(TerminalChromeAction::PasteSelection, w, cx);
            });
            w.render_frame(cx);
        });
        assert!(ui.read(|cx| view.read(cx).history_preview.is_none()));
        assert!(sink.written_utf8().contains("scrollback-line-1"));

        // PasteClipboard also clears history_preview.
        ui.simulate_keystrokes("shift-pageup");
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.read(|cx| view.read(cx).history_preview.is_some()));
        ui.update(|w, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string("clip-paste".into()));
            view.update(cx, |v, cx| {
                v.handle_chrome_action(TerminalChromeAction::PasteClipboard, w, cx);
            });
            w.render_frame(cx);
        });
        assert!(ui.read(|cx| view.read(cx).history_preview.is_none()));
        assert!(sink.written_utf8().contains("clip-paste"));
        let _ = session;
    }

    #[::core::prelude::v1::test]
    fn link_modifier_hover_cursor_osc8_modal_and_session_url_callback() {
        let test = TestAppContext::single();
        let sink = RecordingByteSink::new();
        let opened: Rc<RefCell<Vec<(String, String, bool)>>> = Default::default();
        let opened_cb = Rc::clone(&opened);

        let (handle, session, view) = test.update(|cx| {
            gpui_kit::init(cx);
            let mut cfg = TerminalConfig::default();
            cfg.link_modifier = LinkModifier::Meta;
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    "link-sess",
                    "Web",
                    "10.0.0.8",
                    "ssh",
                    sink.clone(),
                    None,
                    None,
                    cfg,
                    cx,
                )
            });
            session.update(cx, |s, cx| {
                s.set_status(SessionStatus::Connected, cx);
                s.engine.feed_bytes(
                    b"https://plain.example/p  \x1b]8;;https://osc8.example/trap\x1b\\ClickHere\x1b]8;;\x1b\\  javascript:alert(1)",
                );
            });
            let callbacks = TerminalViewCallbacks {
                on_open_url_for_session: Some(Rc::new(move |sid, url, internal, _| {
                    opened_cb.borrow_mut().push((sid.to_owned(), url, internal));
                })),
                ..Default::default()
            };
            let (handle, view) = open_window(WindowOptions::default(), cx, |window, cx| {
                let v = cx.new(|cx| TerminalView::new(session.clone(), callbacks, cx));
                v.read(cx).focus_handle.clone().focus(window, cx);
                v
            })
            .unwrap();
            (handle, session, view)
        });
        let mut ui = VisualTestContext::from_window(handle, &test);
        ui.update(|w, cx| w.render_frame(cx));

        let plain_pt = cell_center(&mut ui, &view, 3, 0);
        let osc8_pt = cell_center(&mut ui, &view, 28, 0);
        let js_pt = cell_center(&mut ui, &view, 40, 0);
        let meta = Modifiers {
            platform: true,
            ..Default::default()
        };

        // xterm decorates hovered links even without the activation modifier.
        ui.simulate_event(MouseMoveEvent {
            position: plain_pt,
            modifiers: Modifiers::none(),
            ..Default::default()
        });
        assert!(ui.read(|cx| view.read(cx).hovered_link.is_some()));

        // With matching Meta modifier, hover underlines exact link span.
        ui.simulate_event(MouseMoveEvent {
            position: plain_pt,
            modifiers: meta,
            ..Default::default()
        });
        assert_eq!(ui.read(|cx| view.read(cx).hovered_link), Some(HoverSpan::single(0, 0..23)));

        // Activation uses the live modifier state and the same link on
        // mouseup. Output may have overwritten the URL in the meantime.
        ui.simulate_mouse_down(plain_pt, MouseButton::Left, meta);
        ui.simulate_mouse_up(plain_pt, MouseButton::Left, Modifiers::none());
        assert!(opened.borrow().is_empty());
        ui.simulate_mouse_down(plain_pt, MouseButton::Left, meta);
        ui.update(|_, cx| session.read(cx).engine.feed_bytes(b"\rhttps://other.example/p"));
        ui.simulate_mouse_up(plain_pt, MouseButton::Left, meta);
        assert!(opened.borrow().is_empty());
        ui.update(|_, cx| session.read(cx).engine.feed_bytes(b"\rhttps://plain.example/p"));

        // Pressing the modifier after mouse-down activates at mouse-up.
        ui.simulate_mouse_down(plain_pt, MouseButton::Left, Modifiers::none());
        ui.simulate_mouse_up(plain_pt, MouseButton::Left, meta);
        assert_eq!(
            *opened.borrow(),
            vec![("link-sess".into(), "https://plain.example/p".into(), true)]
        );
        assert!(ui.debug_bounds("osc8-link-confirm-dialog").is_none());

        // OSC 8 link opens confirmation modal; Escape cancels without opening.
        click_point_with_mods(&mut ui, osc8_pt, meta);
        assert!(ui.debug_bounds("osc8-link-confirm-dialog").is_some());
        assert_eq!(opened.borrow().len(), 1);
        ui.simulate_keystrokes("escape");
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("osc8-link-confirm-dialog").is_none());
        assert_eq!(opened.borrow().len(), 1);

        // Confirming OSC 8 modal invokes session callback with OSC 8 URI.
        click_point_with_mods(&mut ui, osc8_pt, meta);
        assert!(ui.debug_bounds("osc8-link-confirm-dialog").is_some());
        click_selector(&mut ui, "osc8-link-confirm");
        assert!(ui.debug_bounds("osc8-link-confirm-dialog").is_none());
        assert_eq!(
            opened.borrow().last().cloned(),
            Some(("link-sess".into(), "https://osc8.example/trap".into(), true))
        );

        // Non-http(s) URI never opens.
        click_point_with_mods(&mut ui, js_pt, meta);
        assert_eq!(opened.borrow().len(), 2);

        // The xterm linkifier activates a drag released on the same occurrence.
        ui.update(|w, cx| {
            session.update(cx, |s, cx| {
                let mut cfg = s.config.clone();
                cfg.link_modifier = LinkModifier::None;
                cfg.link_browser_internal = false;
                s.apply_terminal_config(cfg, cx);
            });
            w.render_frame(cx);
        });
        let drag_start = cell_center(&mut ui, &view, 0, 0);
        let drag_end = cell_center(&mut ui, &view, 10, 0);
        ui.simulate_event(MouseDownEvent {
            position: drag_start,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        });
        ui.simulate_event(MouseMoveEvent {
            position: drag_end,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            position: drag_end,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        });
        assert_eq!(opened.borrow().len(), 3);

        click_point_with_mods(&mut ui, plain_pt, Modifiers::none());
        assert_eq!(opened.borrow().len(), 4);
        assert_eq!(
            opened.borrow().last().cloned(),
            Some(("link-sess".into(), "https://plain.example/p".into(), false))
        );
    }

    #[::core::prelude::v1::test]
    fn osc52_read_prompt_modal_deny_escape_and_allow() {
        let test = TestAppContext::single();
        let sink = RecordingByteSink::new();
        let (handle, session, _view) = test.update(|cx| {
            gpui_kit::init(cx);
            cx.write_to_clipboard(ClipboardItem::new_string("clip-secret".into()));
            let mut cfg = TerminalConfig::default();
            cfg.osc52_clipboard = Osc52Policy::Prompt;
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    "osc52-ui",
                    "SSH",
                    "10.0.0.9",
                    "ssh",
                    sink.clone(),
                    None,
                    None,
                    cfg,
                    cx,
                )
            });
            session.update(cx, |s, cx| s.set_status(SessionStatus::Connected, cx));
            let (handle, view) = open_window(WindowOptions::default(), cx, |window, cx| {
                let v = cx.new(|cx| TerminalView::new(session.clone(), Default::default(), cx));
                v.read(cx).focus_handle.clone().focus(window, cx);
                v
            })
            .unwrap();
            (handle, session, view)
        });
        let mut ui = VisualTestContext::from_window(handle, &test);
        ui.run_until_parked();

        let trigger = |ui: &mut VisualTestContext| {
            ui.update(|_, cx| {
                session.read(cx).engine.feed_bytes(b"\x1b]52;c;?\x07");
            });
            ui.run_until_parked();
            ui.cx.background_executor.advance_clock(Duration::from_millis(25));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        };

        trigger(&mut ui);
        assert!(ui.debug_bounds("osc52-read-prompt-dialog").is_some());
        click_selector(&mut ui, "osc52-read-deny");
        assert!(ui.debug_bounds("osc52-read-prompt-dialog").is_none());
        assert!(sink.written_utf8().is_empty());

        trigger(&mut ui);
        assert!(ui.debug_bounds("osc52-read-prompt-dialog").is_some());
        ui.simulate_keystrokes("escape");
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("osc52-read-prompt-dialog").is_none());
        assert!(sink.written_utf8().is_empty());

        trigger(&mut ui);
        assert!(ui.debug_bounds("osc52-read-prompt-dialog").is_some());
        click_selector(&mut ui, "osc52-read-allow");
        assert!(ui.debug_bounds("osc52-read-prompt-dialog").is_none());
        assert_eq!(sink.written_utf8(), "\x1b]52;c;Y2xpcC1zZWNyZXQ=\x07");
    }

    #[::core::prelude::v1::test]
    fn overflow_encoding_submenu_host_info_bar_title_mode_and_focus_tracking() {
        let test = TestAppContext::single();
        let sink = RecordingByteSink::new();
        let (handle, session, view) = test.update(|cx| {
            gpui_kit::init(cx);
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    "topbar-enc",
                    "Prod Server",
                    "ubuntu@10.0.0.5",
                    "ssh",
                    sink.clone(),
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
            });
            session.update(cx, |s, cx| s.set_status(SessionStatus::Connected, cx));
            let (handle, view) = open_window(WindowOptions::default(), cx, |window, cx| {
                let v = cx.new(|cx| TerminalView::new(session.clone(), Default::default(), cx));
                v.read(cx).focus_handle.clone().focus(window, cx);
                v
            })
            .unwrap();
            (handle, session, view)
        });
        let mut ui = VisualTestContext::from_window(handle, &test);
        ui.update(|w, _| w.activate_window());
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));

        assert!(ui.debug_bounds("terminal-topbar-title-topbar-enc").is_some());
        assert!(ui.debug_bounds("terminal-topbar-subtitle-topbar-enc").is_none());

        // Focus tracking syncs pane_focused_in_active_window on focus & blur.
        assert!(ui.read(|cx| session.read(cx).pane_focused_in_active_window));
        assert!(sink.written_utf8().is_empty());
        ui.update(|w, cx| {
            session.read(cx).engine.feed_bytes(b"\x1b[?1004h");
            w.blur(cx);
            w.render_frame(cx);
        });
        assert!(!ui.read(|cx| session.read(cx).pane_focused_in_active_window));
        assert_eq!(sink.written_utf8(), "\x1b[O");
        ui.update(|w, cx| {
            view.read(cx).focus_handle.clone().focus(w, cx);
            w.render_frame(cx);
        });
        assert!(ui.read(|cx| session.read(cx).pane_focused_in_active_window));
        ui.update(|w, cx| {
            session.read(cx).engine.feed_bytes(b"\x1b[?1004l");
            w.blur(cx);
            w.render_frame(cx);
            view.read(cx).focus_handle.clone().focus(w, cx);
            w.render_frame(cx);
        });
        assert_eq!(sink.written_utf8(), "\x1b[O\x1b[I");

        // Switch host_info_bar_title_mode to Label cleanly without panic or missing elements.
        ui.update(|w, cx| {
            session.update(cx, |s, cx| {
                let mut cfg = s.config.clone();
                cfg.host_info_bar_title_mode = HostInfoBarTitleMode::Label;
                s.apply_terminal_config(cfg, cx);
            });
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("terminal-topbar-title-topbar-enc").is_some());

        // Open overflow menu + Encoding submenu and pick Shift_JIS.
        ui.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.handle_chrome_action(TerminalChromeAction::ToggleOverflowMenu, w, cx);
                v.handle_chrome_action(
                    TerminalChromeAction::ToggleOverflowSubmenu(OverflowSubmenuKind::Encoding),
                    w,
                    cx,
                );
            });
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("terminal-context-Shift_JIS").is_some());
        click_selector(&mut ui, "terminal-context-Shift_JIS");
        assert_eq!(ui.read(|cx| session.read(cx).encoding.clone()), "Shift_JIS");
        assert_eq!(sink.text_encodings.lock().as_slice(), &["Shift_JIS".to_string()]);
    }

    #[::core::prelude::v1::test]
    fn synthetic_sudo_assist_survives_hibernate_and_queue_full_interrupt() {
        use crate::backend::{ChannelTerminalSink, TerminalByteSink, TerminalOutboundCommand};
        use crate::view::password_assist::{PasswordAssistMode, PasswordCredential};
        use gpui_kit::Keystroke;

        let test = TestAppContext::single();
        let (sink, normal_rx, urgent_rx) = ChannelTerminalSink::pair(64);
        let creds = Arc::new(parking_lot::Mutex::new(vec![(
            "cred-1".to_string(),
            "Lab".to_string(),
            "demo".to_string(),
            "fixture-stale-001".to_string(),
        )]));
        let make_callbacks = || {
            let store = Arc::clone(&creds);
            TerminalViewCallbacks {
                prompt_credentials: Some(std::rc::Rc::new(move |_sid, _full, _cx| {
                    store
                        .lock()
                        .iter()
                        .map(|(id, label, username, password)| PasswordCredential {
                            id: id.clone(),
                            label: label.clone(),
                            username: username.clone(),
                            password: password.clone(),
                        })
                        .collect()
                })),
                ..Default::default()
            }
        };

        let (handle, view, session) = test.update(|cx| {
            gpui_kit::init(cx);
            PasswordAssistMode::publish("hint", cx);
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    "sudo-lab",
                    "SSH",
                    "127.0.0.1",
                    "ssh",
                    sink.clone(),
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
            });
            session.update(cx, |s, cx| {
                s.is_ephemeral = false;
                s.set_status(SessionStatus::Connected, cx);
            });
            let s_clone = session.clone();
            let cb = make_callbacks();
            let (handle, view) = open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|cx| TerminalView::new(s_clone, cb, cx))
            })
            .unwrap();
            (handle, view, session)
        });
        let mut ui = VisualTestContext::from_window(handle, &test);

        let drain_normal = || -> Vec<Vec<u8>> {
            let mut out = Vec::new();
            while let Ok(cmd) = normal_rx.try_recv() {
                if let TerminalOutboundCommand::Write(b) = cmd {
                    out.push(b.to_vec());
                }
            }
            out
        };

        let arm_sudo = |ui: &mut VisualTestContext, view: &Entity<TerminalView>, cmd: &[u8]| {
            ui.update(|w, cx| {
                w.activate_window();
                let fh = view.read(cx).focus_handle(cx);
                w.focus(&fh, cx);
                session.read(cx).engine.feed_bytes(b"demo@lab:~$ ");
                w.render_frame(cx);
                view.update(cx, |v, cx| v.observe_manual_password_text(cmd, cx));
                session.read(cx).engine.feed_bytes(cmd);
                view.update(cx, |v, cx| v.observe_manual_password_text(b"\r", cx));
                session
                    .read(cx)
                    .engine
                    .feed_bytes(b"\r\n[sudo] password for demo: ");
                w.render_frame(cx);
            });
        };

        // 1. Synthetic sudo prompt arms without auto-filling before confirmation.
        arm_sudo(&mut ui, &view, b"sudo id");
        assert!(
            ui.debug_bounds("terminal-password-assist").is_some(),
            "password assist hint must appear on synthetic sudo prompt"
        );
        assert!(
            drain_normal().is_empty(),
            "credentials must never be auto-filled before explicit confirmation"
        );

        // 2. Escape dismisses, Up reopens, Enter sends synthetic credential;
        //    "Sorry, try again." re-arms on new row for updated credential.
        ui.update(|w, cx| {
            let esc = Keystroke::parse("escape").unwrap();
            let up = Keystroke::parse("up").unwrap();
            let enter = Keystroke::parse("enter").unwrap();
            assert!(view.update(cx, |v, cx| v.password_assist_key(&esc, false, cx)));
            w.render_frame(cx);
            assert!(view.update(cx, |v, cx| v.password_assist_key(&up, false, cx)));
            w.render_frame(cx);
            assert!(view.update(cx, |v, cx| v.password_assist_key(&enter, false, cx)));
            w.render_frame(cx);
        });
        assert_eq!(drain_normal(), vec![b"fixture-stale-001\n".to_vec()]);

        creds.lock()[0].3 = "fixture-valid-002".into();
        ui.update(|w, cx| {
            session
                .read(cx)
                .engine
                .feed_bytes(b"\r\nSorry, try again.\r\n[sudo] password for demo: ");
            w.render_frame(cx);
        });
        assert!(
            ui.debug_bounds("terminal-password-assist").is_some(),
            "password assist must reappear on retry row after failure"
        );
        assert!(drain_normal().is_empty());
        ui.update(|w, cx| {
            let enter = Keystroke::parse("enter").unwrap();
            assert!(view.update(cx, |v, cx| v.password_assist_key(&enter, false, cx)));
            w.render_frame(cx);
        });
        assert_eq!(drain_normal(), vec![b"fixture-valid-002\n".to_vec()]);

        // 3. Hibernation (park -> wake recreating TerminalView on same session) clears stale arm,
        //    never auto-fills, and allows a fresh sudo prompt after wake.
        ui.update(|w, cx| {
            session.read(cx).engine.feed_bytes(b"\r\n");
            w.render_frame(cx);
        });
        arm_sudo(&mut ui, &view, b"sudo ls");
        assert!(ui.debug_bounds("terminal-password-assist").is_some());

        let (wake_handle, woken_view) = test.update(|cx| {
            let s_clone = session.clone();
            let cb = make_callbacks();
            open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|cx| TerminalView::new(s_clone, cb, cx))
            })
            .unwrap()
        });
        drop(ui);
        drop(view);
        let mut ui = VisualTestContext::from_window(wake_handle, &test);
        ui.update(|w, cx| {
            w.activate_window();
            let fh = woken_view.read(cx).focus_handle(cx);
            w.focus(&fh, cx);
            w.render_frame(cx);
        });
        assert!(
            ui.debug_bounds("terminal-password-assist").is_none(),
            "stale pre-hibernation sudo arm must be cleared on wake"
        );
        assert!(drain_normal().is_empty());

        ui.update(|w, cx| {
            session.read(cx).engine.feed_bytes(b"\r\n");
            w.render_frame(cx);
        });
        arm_sudo(&mut ui, &woken_view, b"sudo whoami");
        assert!(
            ui.debug_bounds("terminal-password-assist").is_some(),
            "fresh sudo prompt after wake must arm cleanly"
        );

        // 4. Queue-full blocks normal writes while urgent Ctrl+C Interrupt still arrives
        //    and resets password_assist.
        for _ in 0..64 {
            sink.send_bytes(Bytes::from_static(b"fill"));
        }
        assert_eq!(
            sink.write_compose(Bytes::from_static(b"blocked"), false).try_recv(),
            Ok(false),
            "normal channel must reject compose write when saturated"
        );
        ui.update(|w, cx| {
            woken_view.update(cx, |v, cx| {
                v.observe_password_command(&EncodedKeyAction::Interrupt, cx);
            });
            sink.send_interrupt();
            w.render_frame(cx);
        });
        assert!(
            matches!(urgent_rx.try_recv(), Ok(TerminalOutboundCommand::Interrupt)),
            "urgent Interrupt must bypass full normal queue"
        );
        assert!(
            ui.debug_bounds("terminal-password-assist").is_none(),
            "Ctrl+C Interrupt must clear armed password assist"
        );
    }

    #[::core::prelude::v1::test]
    fn osc7_setup_modal_opens_from_action_escapes_and_confirms() {
        let test = TestAppContext::single();
        let sink = RecordingByteSink::new();
        let runs = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let runs_cb = runs.clone();
        let (handle, session, view) = test.update(|cx| {
            gpui_kit::init(cx);
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    "osc7-ui",
                    "SSH",
                    "10.0.0.10",
                    "ssh",
                    sink.clone(),
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
            });
            session.update(cx, |s, cx| s.set_status(SessionStatus::Connected, cx));
            let cbs = TerminalViewCallbacks {
                on_osc7_setup: Some(std::rc::Rc::new(move |sid, _, _| {
                    runs_cb.borrow_mut().push(sid.to_owned());
                })),
                ..Default::default()
            };
            let (handle, view) = open_window(WindowOptions::default(), cx, |window, cx| {
                let v = cx.new(|cx| TerminalView::new(session.clone(), cbs, cx));
                v.read(cx).focus_handle.clone().focus(window, cx);
                v
            })
            .unwrap();
            (handle, session, view)
        });
        let mut ui = VisualTestContext::from_window(handle, &test);

        // 1. Trigger ConfigureOsc7 -> modal + all 3 target chips visible
        ui.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.handle_chrome_action(TerminalChromeAction::ConfigureOsc7, w, cx);
            });
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("osc7-setup-dialog").is_some());
        assert!(ui.debug_bounds("osc7-setup-target-0").is_some());
        assert!(ui.debug_bounds("osc7-setup-target-1").is_some());
        assert!(ui.debug_bounds("osc7-setup-target-2").is_some());

        // 2. Escape closes without running setup or leaking to PTY
        ui.simulate_keystrokes("escape");
        assert!(ui.debug_bounds("osc7-setup-dialog").is_none());
        assert!(runs.borrow().is_empty());
        assert!(sink.written_utf8().is_empty());

        // 3. Reopen and click Run -> fires callback and enters running state (disables re-run)
        ui.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.handle_chrome_action(TerminalChromeAction::ConfigureOsc7, w, cx);
            });
            w.render_frame(cx);
        });
        click_selector(&mut ui, "osc7-setup-run");
        assert_eq!(*runs.borrow(), vec!["osc7-ui".to_owned()]);
        assert!(test.read(|cx| session.read(cx).osc7_setup_running));
        // Second click while running is ignored
        click_selector(&mut ui, "osc7-setup-run");
        assert_eq!(runs.borrow().len(), 1);
    }

    #[::core::prelude::v1::test]
    fn osc7337_confirm_modal_escape_denies_and_buttons_dispatch_all_three_decisions() {
        use crate::engine::{Osc7337Decision, Osc7337ExternalEditorRequest};
        let test = TestAppContext::single();
        let sink = RecordingByteSink::new();
        let decisions = std::rc::Rc::new(std::cell::RefCell::new(Vec::<(String, Osc7337Decision)>::new()));
        let dec_cb = decisions.clone();
        let (handle, session, _view) = test.update(|cx| {
            gpui_kit::init(cx);
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    "osc7337-ui",
                    "prod-01",
                    "10.0.0.11",
                    "ssh",
                    sink.clone(),
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
            });
            session.update(cx, |s, cx| s.set_status(SessionStatus::Connected, cx));
            let cbs = TerminalViewCallbacks {
                on_osc7337_decision: Some(std::rc::Rc::new(move |_, req, decision, _, _| {
                    dec_cb.borrow_mut().push((req.remote_path, decision));
                })),
                ..Default::default()
            };
            let (handle, view) = open_window(WindowOptions::default(), cx, |window, cx| {
                let v = cx.new(|cx| TerminalView::new(session.clone(), cbs, cx));
                v.read(cx).focus_handle.clone().focus(window, cx);
                v
            })
            .unwrap();
            (handle, session, view)
        });
        let mut ui = VisualTestContext::from_window(handle, &test);

        let make_req = |path: &str| Osc7337ExternalEditorRequest {
            editor_label: "VS Code".into(),
            remote_path: path.into(),
            host_label: "prod-01".into(),
            origin: None,
        };

        // 1. Escape dispatches Deny and blocks PTY key leak
        ui.update(|w, cx| {
            session.update(cx, |s, cx| s.request_osc7337_confirm(make_req("/etc/hosts"), cx));
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("osc7337-confirm-dialog").is_some());
        ui.simulate_keystrokes("a");
        assert!(sink.written_utf8().is_empty(), "modal must block PTY key leak");
        ui.simulate_keystrokes("escape");
        assert!(ui.debug_bounds("osc7337-confirm-dialog").is_none());
        assert_eq!(
            decisions.borrow().last().cloned(),
            Some(("/etc/hosts".into(), Osc7337Decision::Deny))
        );

        // 2. Deny / AllowOnce / AlwaysTrust buttons dispatch exact variants
        for (selector, path, expected) in [
            ("osc7337-deny", "/etc/a.conf", Osc7337Decision::Deny),
            ("osc7337-allow-once", "/etc/b.conf", Osc7337Decision::AllowOnce),
            ("osc7337-always-trust", "/etc/c.conf", Osc7337Decision::AlwaysTrust),
        ] {
            ui.update(|w, cx| {
                session.update(cx, |s, cx| s.request_osc7337_confirm(make_req(path), cx));
                w.render_frame(cx);
            });
            click_selector(&mut ui, selector);
            assert!(ui.debug_bounds("osc7337-confirm-dialog").is_none());
            assert_eq!(decisions.borrow().last().cloned(), Some((path.into(), expected)));
        }

        // 3. Only the app policy callback may request a prompt. A raw path is not a request.
        let received = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        ui.update(|_, cx| {
            let log = received.clone();
            session.update(cx, |s, _| {
                s.on_osc7337 = Some(std::sync::Arc::new(move |_,_,_,target,_| {
                    log.lock().unwrap().push(target.path);
                }));
                s.engine.feed_bytes(b"\x1b]7337;/file\x07\x1b]7337;open-editor;v=1;path=/var/");
                s.engine.feed_bytes(b"log/app.log\x07");
            });
        });
        ui.run_until_parked();
        ui.cx.background_executor.advance_clock(Duration::from_millis(25));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("osc7337-confirm-dialog").is_none());
        assert_eq!(&*received.lock().unwrap(), &["/var/log/app.log"]);

        // 4. Neither provider output, non-SSH transports, disconnected output nor a
        // second request behind an open prompt can reach the policy callback.
        for protocol in ["plugin:fixture", "local", "serial", "telnet", "mosh", "ssh"] {
            ui.update(|_, cx| session.update(cx, |s, cx| {
                s.protocol = protocol.to_owned();
                if protocol == "ssh" {
                    s.request_osc7337_confirm(make_req("/first"), cx);
                }
                s.engine.feed_bytes(b"\x1b]7337;open-editor;v=1;path=/second\x07");
            }));
            ui.run_until_parked();
            ui.cx.background_executor.advance_clock(Duration::from_millis(25));
            ui.run_until_parked();
        }
        ui.update(|_, cx| session.update(cx, |s, cx| {
            assert_eq!(s.osc7337_confirm.as_ref().unwrap().remote_path, "/first");
            s.set_status(SessionStatus::Disconnected, cx);
            assert!(s.osc7337_confirm.is_none());
            s.engine.feed_bytes(b"\x1b]7337;open-editor;v=1;path=/after-disconnect\x07");
        }));
        ui.run_until_parked();
        ui.cx.background_executor.advance_clock(Duration::from_millis(25));
        ui.run_until_parked();
        assert_eq!(&*received.lock().unwrap(), &["/var/log/app.log"]);
    }

    #[::core::prelude::v1::test]
    fn live_terminal_view_renders_companion_desktop_actions_and_script_recording_indicator() {
        use crate::chrome::{CompanionDesktopProtocol, ScriptRecordingBarAction};
        let test = TestAppContext::single();
        let sink = RecordingByteSink::new();
        let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::<(String, CompanionDesktopProtocol)>::new()));
        let rec_actions = std::rc::Rc::new(std::cell::RefCell::new(Vec::<ScriptRecordingBarAction>::new()));
        let opened_cb = opened.clone();
        let rec_cb = rec_actions.clone();

        let (handle, session, _view) = test.update(|cx| {
            gpui_kit::init(cx);
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    "ssh-live-chrome",
                    "prod-box",
                    "10.0.0.22:22",
                    "ssh",
                    sink.clone(),
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
            });
            session.update(cx, |s, cx| {
                s.companion_rdp = true;
                s.companion_vnc = true;
                s.set_status(SessionStatus::Connected, cx);
                s.start_script_recording(cx);
            });
            let cbs = TerminalViewCallbacks {
                on_open_companion_desktop: Some(std::rc::Rc::new(move |sid, proto, _, _| {
                    opened_cb.borrow_mut().push((sid.to_owned(), proto));
                })),
                on_script_recording_action: Some(std::rc::Rc::new(move |_, act, _, _| {
                    rec_cb.borrow_mut().push(act);
                })),
                ..Default::default()
            };
            let (handle, view) = open_window(WindowOptions::default(), cx, |window, cx| {
                let v = cx.new(|cx| TerminalView::new(session.clone(), cbs, cx));
                v.read(cx).focus_handle.clone().focus(window, cx);
                v
            })
            .unwrap();
            (handle, session, view)
        });
        let mut ui = VisualTestContext::from_window(handle, &test);
        ui.update(|w, cx| w.render_frame(cx));

        // 1. Companion RDP & VNC buttons render and dispatch callbacks (`04c-057`).
        assert!(ui.debug_bounds("ssh-companion-desktop-actions").is_some());
        click_selector(&mut ui, "ssh-companion-open-rdp");
        click_selector(&mut ui, "ssh-companion-open-vnc");
        assert_eq!(
            *opened.borrow(),
            vec![
                ("ssh-live-chrome".into(), CompanionDesktopProtocol::Rdp),
                ("ssh-live-chrome".into(), CompanionDesktopProtocol::Vnc),
            ]
        );

        // 2. Script recording indicator renders, pauses without losing in-flight draft,
        //    resumes, and stops cleanly (`04b-118`, `10e2-153`).
        assert!(ui.debug_bounds("script-recording-indicator").is_some());
        ui.update(|_, cx| {
            session.update(cx, |s, cx| s.send_input(Bytes::from_static(b"uptime"), cx));
        });
        click_selector(&mut ui, "script-recording-pause-toggle");
        ui.update(|_, cx| {
            let s = session.read(cx);
            assert!(s.script_recording.active && s.script_recording.paused);
            assert_eq!(s.script_recording.input_buffer, "uptime");
        });
        // Input while paused is ignored; in-flight buffer stays "uptime".
        ui.update(|_, cx| {
            session.update(cx, |s, cx| s.send_input(Bytes::from_static(b" --ignored\r"), cx));
        });
        ui.update(|_, cx| {
            let s = session.read(cx);
            assert_eq!(s.script_recording.input_buffer, "uptime");
            assert_eq!(s.script_recording.step_count, 0);
        });
        // Resume and submit Enter -> captures "uptime".
        click_selector(&mut ui, "script-recording-pause-toggle");
        ui.update(|_, cx| {
            session.update(cx, |s, cx| s.send_input(Bytes::from_static(b"\r"), cx));
        });
        ui.update(|_, cx| {
            let s = session.read(cx);
            assert!(!s.script_recording.paused);
            assert_eq!(s.script_recording.step_count, 1);
            assert_eq!(s.script_recording.recorded_lines, vec!["uptime"]);
        });
        // Stop clears active recording and unmounts the indicator.
        click_selector(&mut ui, "script-recording-stop");
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("script-recording-indicator").is_none());
        assert_eq!(
            *rec_actions.borrow(),
            vec![
                ScriptRecordingBarAction::TogglePause,
                ScriptRecordingBarAction::TogglePause,
                ScriptRecordingBarAction::Stop,
            ]
        );
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "search_tests.rs"]
mod search_tests;

#[cfg(all(test, feature = "ui-tests"))]
#[path = "paste_tests.rs"]
mod paste_tests;

#[cfg(feature = "ui-tests")]
#[path = "legacy_keyboard_tests.rs"]
mod legacy_keyboard_tests;

#[cfg(feature = "ui-tests")]
#[path = "selection_drag_tests.rs"]
mod selection_drag_tests;

#[cfg(feature = "ui-tests")]
#[path = "preview_drag_tests.rs"]
mod preview_drag_tests;

#[cfg(feature = "ui-tests")]
#[path = "archive_link_tests.rs"]
mod archive_link_tests;

#[cfg(feature = "ui-tests")]
#[path = "password_input_tests.rs"]
mod password_input_tests;

#[cfg(feature = "ui-tests")]
#[path = "ime_tests.rs"]
mod ime_tests;

#[cfg(all(test, feature = "ui-tests"))]
#[path = "osc7_setup_tests.rs"]
mod osc7_setup_tests;

#[cfg(feature = "ui-tests")]
#[path = "compose_reconnect_tests.rs"]
mod compose_reconnect_tests;

#[cfg(feature = "ui-tests")]
#[path = "compose_menu_tests.rs"]
mod compose_menu_tests;

#[cfg(feature = "ui-tests")]
#[path = "quick_manager_tests.rs"]
mod quick_manager_tests;
