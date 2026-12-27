use super::*;

struct ComposeHost {
    view: Entity<TerminalView>,
    width: Pixels,
}
impl Render for ComposeHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .relative()
            .font_family(netcatty_ui::tokens::UI_FONT_FAMILY)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom(px(12.))
                    .left(px(16.))
                    .w(self.width)
                    .child(self.view.clone()),
            )
    }
}

#[::core::prelude::v1::test]
fn compose_layout_and_repeated_menu_clicks_in_wide_and_narrow_hosts() {
    for width in [760., 236.] {
        #[cfg(target_os = "macos")]
        let mut test = TestAppContext::build_with_text_system(
            TestDispatcher::new(0),
            None,
            Arc::new(gpui_apple::AppleTextSystem::new()),
        );
        #[cfg(not(target_os = "macos"))]
        let mut test = TestAppContext::single();
        let (handle, view, session) = test.update(|cx| {
            gpui_kit::init(cx);
            crate::assets::register_bundled_fonts(cx);
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    "layout",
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
            session.update(cx, |s, _| {
                s.status = SessionStatus::Connected;
                s.compose.open = true;
                let bus = BroadcastBus::new();
                bus.register("peer", RecordingByteSink::new());
                s.attach_broadcast(bus);
            });
            let view = cx.new(|cx| TerminalView::new(session.clone(), Default::default(), cx));
            let hosted = view.clone();
            let (handle, _) = gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(800.), px(600.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |_, cx| {
                    cx.new(|_| ComposeHost {
                        view: hosted,
                        width: px(width),
                    })
                },
            )
            .unwrap();
            (handle, view, session)
        });
        let mut ui = VisualTestContext::from_window(handle, &test);
        ui.update(|w, cx| w.render_frame(cx));
        let bar = ui.debug_bounds("terminal-compose-bar").unwrap();
        let rect = |ui: &mut VisualTestContext, id: &'static str| {
            let b = ui
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("missing {id}"));
            [
                f32::from(b.left() - bar.left()),
                f32::from(b.top() - bar.top()),
                f32::from(b.size.width),
                f32::from(b.size.height),
            ]
        };
        let compare = |actual: [f32; 4], expected: [f32; 4]| {
            assert!(
                actual
                    .iter()
                    .zip(expected)
                    .all(|(a, e)| (a - e).abs() <= 0.51),
                "actual {actual:?}, expected {expected:?}"
            );
        };
        for (id, expected) in [
            ("terminal-compose-bar", [0., 0., width, 120.]),
            ("compose-resize-handle", [0., 1., width, 6.]),
            ("compose-send-target", [12., 43., 14., 16.]),
            ("compose-command-input", [32., 43., width - 74., 69.]),
            ("compose-close", [width - 36., 43., 24., 24.]),
            ("compose-manage-snippets", [width - 32., 10., 24., 24.]),
        ] {
            compare(rect(&mut ui, id), expected);
        }
        if width == 236. {
            compare(rect(&mut ui, "compose-directory-chip"), [8., 10., 99., 24.]);
        }
        let initial = rect(&mut ui, "compose-command-input");
        let field = ui.read(|cx| view.read(cx).compose_editor_field().unwrap());
        ui.update(|w, cx| field.update(cx, |f, cx| f.set_value("one\ntwo\nthree", w, cx)));
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(initial, rect(&mut ui, "compose-command-input"));
        let bounds = ui.debug_bounds("compose-command-input").unwrap();
        let lines = ui.update(|w, cx| {
            field.update(cx, |f, cx| {
                [0, 4, 8].map(|offset| f.bounds_for_range(offset..offset, bounds, w, cx).unwrap())
            })
        });
        // The textarea currently rounds each native caret row from CSS 19.5px to 20px.
        for (line, b) in lines.iter().enumerate() {
            assert!(
                (f32::from(b.top() - bounds.top()) - 20. * line as f32).abs() <= 0.5,
                "{lines:?}"
            );
        }
        for (trigger, open) in [
            ("compose-manage-snippets", "quick-manager"),
            ("compose-directory-chip", "compose-directory-picker"),
        ] {
            click(&mut ui, trigger);
            ui.update(|w, cx| w.render_frame(cx));
            let r = rect(&mut ui, open);
            assert_eq!(r[2], if open == "quick-manager" { 288. } else { 360. });
            assert!((r[1] + r[3] - 4.).abs() <= 0.51);
            if open == "quick-manager" {
                compare(
                    r,
                    [if width == 760. { 464. } else { -8. }, -142., 288., 146.],
                );
                assert_eq!(rect(&mut ui, "quick-search")[3], 28.);
                assert_eq!(rect(&mut ui, "quick-empty")[3], 40.5);
            } else {
                compare(
                    rect(&mut ui, "compose-directory-search"),
                    [9., r[1] + 1., 358., 41.],
                );
                assert_eq!(rect(&mut ui, "compose-directory-footer")[3], 33.5);
                #[cfg(target_os = "macos")]
                compare(r, [8., -104.5, 360., 108.5]);
            }
            click(&mut ui, trigger);
            ui.update(|w, cx| w.render_frame(cx));
            assert!(ui.debug_bounds(open).is_none());
        }
        ui.update(|_, cx| {
            session.update(cx, |s, cx| {
                s.cwd = Some("/sample".into());
                s.compose.git_branch = Some("main".into());
                s.compose.context_worktree = Some("/sample".into());
                cx.notify();
            })
        });
        ui.update(|w, cx| w.render_frame(cx));
        click(&mut ui, "compose-git-branch");
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(rect(&mut ui, "compose-branch-picker")[2], 360.);
        assert_eq!(rect(&mut ui, "compose-branch-search")[3], 41.);
        click(&mut ui, "compose-git-branch");
        assert!(ui.debug_bounds("compose-branch-picker").is_none());
        let draft = (0..24).map(|i| format!("命令-{i}")).collect::<Vec<_>>().join("\n");
        let selected = draft.find("命令-4").unwrap()..draft.find("命令-8").unwrap();
        ui.update(|w, cx| {
            field.update(cx, |f, cx| {
                f.set_value(draft.clone(), w, cx);
                f.set_selected_range_with_direction(selected.clone(), true, cx);
                f.set_scroll_y_f64(-80., cx);
            });
            w.render_frame(cx);
        });
        let initial_scroll = ui.read(|cx| field.read(cx).scroll_y_f64());
        assert!(initial_scroll < 0.);
        // Closing by clicking the trigger leaves it focused. Its neighbor is reachable
        // in source order, and both Enter and Space open the new picker's search field.
        for (origin, picker, backward) in [
            ("compose-git-branch", "compose-directory-picker", true),
            ("compose-directory-chip", "compose-branch-picker", false),
        ] {
            for key in ["enter", "space"] {
                click(&mut ui, origin);
                click(&mut ui, origin);
                ui.update(|w, cx| {
                    w.press(if backward { "shift-tab" } else { "tab" }, cx);
                    w.press(key, cx);
                });
                assert!(ui.debug_bounds(picker).is_some(), "{key} failed to open {picker}");
                assert!(ui.update(|w, cx| {
                    view.read(cx).directory_search_field().unwrap().read(cx).focus_handle(cx).is_focused(w)
                }));
                ui.simulate_keystrokes("escape");
                assert!(ui.debug_bounds(picker).is_none());
                ui.update(|w, cx| {
                    let editor = field.read(cx);
                    assert!(editor.focus_handle(cx).is_focused(w));
                    assert_eq!(editor.value().as_str(), draft);
                    assert_eq!(editor.selected_range(), selected);
                    assert!(editor.is_selection_reversed());
                    assert_eq!(editor.scroll_y_f64(), initial_scroll);
                });
            }
        }
        test.quit();
    }
}
