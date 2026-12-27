use super::*;
use gpui_kit::test::TestWindowExt;

struct Toolbar {
    state: CodeEditorState,
    mode: EditorChromeMode,
    action: Option<EditorAction>,
}

impl Render for Toolbar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = NetcattyTokens::snow();
        let tab = self.state.modal.as_ref().unwrap().as_tab_projection();
        let toolbar = render_editor_toolbar(
            &tokens,
            &self.state,
            &tab,
            self.mode,
            |view: &mut Self, action, _, _| view.action = Some(action),
            cx,
        );
        div().size_full().font_family("Mona Sans").child(toolbar)
    }
}

#[::core::prelude::v1::test]
fn editor_toolbar_modes_preserve_dirty_title_and_reveal_full_subtitle() {
    use EditorChromeMode::{Modal, Tab, Window as Detached};
    let (mut ui, panel) = mount_toolbar();
    let clean = ui.debug_bounds("editor-header-title").unwrap();
    assert_eq!(clean.size.height, px(20.));
    assert_eq!(
        ui.debug_bounds("editor-toolbar").unwrap().size.height,
        px(36.)
    );
    for mode in [Modal, Tab, Detached] {
        ui.update(|window, cx| {
            panel.update(cx, |p, cx| {
                p.mode = mode;
                let modal = p.state.modal.as_mut().unwrap();
                modal.content = "changed".into();
                modal.save_error = (mode == Detached).then(|| "permission denied".into());
                cx.notify();
            });
            window.render_frame(cx);
        });
        let title = ui.debug_bounds("editor-header-title").unwrap();
        assert!(
            title.size.width > clean.size.width,
            "{mode:?} dirty mark missing"
        );
        assert_eq!(title.size.height, clean.size.height);
        for (id, visible) in [
            ("editor-btn-promote", mode == Modal),
            ("editor-btn-modal-close", mode == Modal),
            ("editor-btn-popout", mode != Detached),
            ("editor-btn-dock", mode == Detached),
        ] {
            assert_eq!(ui.debug_bounds(id).is_some(), visible, "{mode:?} {id}");
        }
        for (id, expected) in [
            (
                "editor-btn-find",
                EditorAction::OpenFind {
                    seed: None,
                    start: 0,
                    caret: 0,
                },
            ),
            (
                "editor-btn-wrap",
                if mode == Modal {
                    EditorAction::ToggleModalWordWrap
                } else {
                    EditorAction::ToggleWordWrap
                },
            ),
            ("editor-btn-modal-close", EditorAction::RequestCloseModal),
            ("editor-btn-promote", EditorAction::PromoteModalToTab),
            (
                "editor-btn-popout",
                if mode == Modal {
                    EditorAction::PopOutModal
                } else {
                    EditorAction::PopOutTab("__modal__".to_owned())
                },
            ),
            (
                "editor-btn-dock",
                EditorAction::DockDetachedTab("__modal__".to_owned()),
            ),
        ] {
            let Some(button) = ui.debug_bounds(id) else {
                continue;
            };
            assert_eq!(button.size, size(px(24.), px(24.)), "{mode:?} {id}");
            ui.simulate_click(button.center(), Default::default());
            ui.read(|cx| {
                assert_eq!(
                    panel.read(cx).action.as_ref(),
                    Some(&expected),
                    "{mode:?} {id}"
                )
            });
        }
        for saving in [true, false] {
            ui.update(|w, cx| {
                panel.update(cx, |p, cx| {
                    p.action = None;
                    p.state.modal.as_mut().unwrap().saving_state = if saving {
                        EditorSavingState::Saving
                    } else {
                        EditorSavingState::Idle
                    };
                    cx.notify();
                });
                w.render_frame(cx);
            });
            if saving {
                for id in ["editor-btn-promote", "editor-btn-popout", "editor-btn-dock"] {
                    if let Some(button) = ui.debug_bounds(id) {
                        ui.simulate_click(button.center(), Default::default());
                        ui.read(|cx| {
                            assert!(
                                panel.read(cx).action.is_none(),
                                "{mode:?} {id} while saving"
                            )
                        });
                    }
                }
            }
        }
        let subtitle = ui.debug_bounds("editor-header-subtitle");
        assert_eq!(subtitle.is_some(), mode != Modal);
        if let Some(bounds) = subtitle {
            assert_eq!(bounds.size.height, px(16.));
            assert_eq!(bounds.left() - title.right(), px(8.));
            assert!(bounds.right() < ui.debug_bounds("editor-btn-find").unwrap().left());
        }
    }
    let subtitle = ui.debug_bounds("editor-header-subtitle").unwrap();
    ui.simulate_mouse_move(subtitle.center(), None, Default::default());
    for _ in 0..16 {
        ui.update(|w, cx| w.render_frame(cx));
        ui.run_until_parked();
        ui.cx
            .background_executor
            .advance_clock(std::time::Duration::from_millis(80));
        ui.run_until_parked();
        if ui.debug_bounds("editor-subtitle-tooltip").is_some() {
            break;
        }
    }
    let tip = ui
        .debug_bounds("editor-subtitle-tooltip")
        .expect("path tooltip");
    assert!(
        tip.size.height > subtitle.size.height,
        "full host and path should wrap: {tip:?}"
    );
    let dock = ui.debug_bounds("editor-btn-dock").unwrap();
    ui.simulate_click(dock.center(), Default::default());
    ui.read(|cx| {
        assert!(matches!(
            &panel.read(cx).action,
            Some(EditorAction::DockDetachedTab(_))
        ))
    });
}

fn mount_toolbar() -> (VisualTestContext, Entity<Toolbar>) {
    use EditorChromeMode::Modal;
    let app = TestAppContext::single();
    let (handle, panel) = app.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(netcatty_ui::i18n::Messages::for_locale("en"));
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            let mut state = CodeEditorState::default();
            state
                .open_modal(
                    "remote",
                    "owner",
                    "host",
                    "production",
                    "test.ini",
                    format!("/srv/{}/test.ini", "long folder/".repeat(15)),
                    "original",
                    None,
                )
                .unwrap();
            cx.new(|_| Toolbar {
                state,
                mode: Modal,
                action: None,
            })
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(size(px(900.), px(440.)));
    ui.update(|window, cx| {
        window.activate_window();
        window.render_frame(cx);
    });
    (ui, panel)
}

#[::core::prelude::v1::test]
fn editor_toolbar_matches_chromium_spacing_and_shrinks_at_narrow_widths() {
    use EditorChromeMode::{Modal, Tab, Window as Detached};
    let (mut ui, panel) = mount_toolbar();
    for mode in [Modal, Tab, Detached] {
        for (width, saving) in [
            (900., false),
            (900., true),
            (480., false),
            (420., false),
            (375., false),
        ] {
            ui.simulate_resize(size(px(width), px(440.)));
            ui.update(|window, cx| {
                panel.update(cx, |p, cx| {
                    p.mode = mode;
                    let modal = p.state.modal.as_mut().unwrap();
                    modal.saving_state = if saving {
                        EditorSavingState::Saving
                    } else {
                        EditorSavingState::Idle
                    };
                    cx.notify();
                });
                window.render_frame(cx);
            });
            let search = ui.debug_bounds("editor-btn-find").unwrap();
            let wrap = ui.debug_bounds("editor-btn-wrap").unwrap();
            let language = ui.debug_bounds("editor-btn-language").unwrap();
            let save = ui.debug_bounds("editor-btn-save").unwrap();
            let last = ui
                .debug_bounds(match mode {
                    Modal => "editor-btn-modal-close",
                    Tab => "editor-btn-popout",
                    Detached => "editor-btn-dock",
                })
                .unwrap();
            // TestAppContext uses fixed-width glyphs. Check the Chromium
            // spacing relative to the measured translated button label.
            let count = if mode == Modal { 5. } else { 3. };
            let free = width - 36. - (count + 1.) * 8. - f32::from(save.size.width);
            let icon = ((free - 170.) / count).clamp(13., 24.);
            let picker = (free - count * icon).clamp(112., 170.);
            assert!((search.size.width - px(icon)).abs() <= px(1.));
            assert!((language.size.width - px(picker)).abs() <= px(1.));
            for (prev, next) in [(search, wrap), (wrap, language), (language, save)] {
                assert_eq!(next.left() - prev.right(), px(8.));
            }
            let min_right =
                24. + count * 13. + 112. + (count + 1.) * 8. + f32::from(save.size.width);
            assert!((last.right() - px((width - 12.).max(min_right))).abs() <= px(1.));
            assert!(ui.debug_bounds("editor-btn-reload").is_none());
            for control in [search, wrap, language, save, last] {
                assert_eq!(control.size.height, px(24.));
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
#[ignore = "native Metal and NETCATTY_EDITOR_TOOLBAR_CAPTURE"]
fn native_editor_toolbar_capture() {
    use std::{path::PathBuf, sync::Arc};
    let out = PathBuf::from(std::env::var_os("NETCATTY_EDITOR_TOOLBAR_CAPTURE").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    let mut app = HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(crate::assets::AppAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    app.allow_parking();
    app.update(|cx| {
        gpui_kit::init(cx);
        crate::assets::register_startup_fonts(cx);
        cx.set_reduce_motion(true);
    });
    for locale in ["en", "zh-CN"] {
        for (width, mode, saving) in [
            (900., EditorChromeMode::Tab, false),
            (900., EditorChromeMode::Window, true),
            (480., EditorChromeMode::Modal, false),
            (420., EditorChromeMode::Tab, false),
        ] {
            let handle = app.update(|cx| {
                cx.set_global(netcatty_ui::i18n::Messages::for_locale(locale));
                let (h, _) = gpui_kit::open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            point(px(0.), px(0.)),
                            size(px(width), px(64.)),
                        ))),
                        ..Default::default()
                    },
                    cx,
                    |_, cx| {
                        let mut state = CodeEditorState::default();
                        state
                            .open_modal(
                                "remote",
                                "owner",
                                "host",
                                "production",
                                "test.ini",
                                format!("/srv/{}/test.ini", "long folder/".repeat(15)),
                                "original",
                                None,
                            )
                            .unwrap();
                        let modal = state.modal.as_mut().unwrap();
                        modal.content = "changed".into();
                        if saving {
                            modal.saving_state = EditorSavingState::Saving;
                        }
                        cx.new(|_| Toolbar {
                            state,
                            mode,
                            action: None,
                        })
                    },
                )
                .unwrap();
                h.into()
            });
            for _ in 0..3 {
                app.run_until_parked();
                app.update_window(handle, |_, w, cx| {
                    w.simulate_next_frame(cx);
                    w.render_frame(cx);
                })
                .unwrap();
            }
            app.capture_screenshot(handle)
                .unwrap()
                .save(out.join(format!("{locale}-{mode:?}-{width}.png")))
                .unwrap();
        }
    }
}
