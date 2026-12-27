use super::*;
use crate::chrome::sftp::state::SftpPaneSide;
use gpui_kit::test::TestWindowExt;

struct Panel {
    existing: Option<SftpConflictExistingType>,
    decisions: Vec<(String, Resolution, bool)>,
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let item = SftpConflictItem {
            transfer_id: "batch".into(),
            source_fs_key: "left".into(),
            target_fs_key: "right".into(),
            target_side: SftpPaneSide::Right,
            target_dir: "/dest".into(),
            file_name: "data".into(),
            source_path: "/data".into(),
            target_path: "/dest/data".into(),
            is_directory: true,
            existing_type: self.existing,
            apply_to_all_count: Some(3),
            existing_size: 0,
            new_size: 0,
            existing_modified: String::new(),
            new_modified: String::new(),
        };
        let panel = cx.weak_entity();
        let tokens = UiTokens::dark_midnight();
        let controls = super::render(
            &item,
            &tokens,
            Messages::current(cx),
            move |action, _, cx| {
                let SftpAction::ResolveTransferConflict {
                    id,
                    resolution,
                    apply_to_all,
                } = action
                else {
                    panic!("unexpected conflict action");
                };
                panel
                    .update(cx, |p, _| p.decisions.push((id, resolution, apply_to_all)))
                    .unwrap();
            },
        );
        div().size_full().bg(tokens.background).child(controls)
    }
}

#[::core::prelude::v1::test]
fn transfer_center_folder_warning_and_batch_actions_follow_target_type() {
    let mut app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(Messages::for_locale("en"));
    });
    // Use the application root that owns Tab traversal in real windows.
    let (handle, panel) = app.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| Panel {
                existing: Some(SftpConflictExistingType::Directory),
                decisions: Vec::new(),
            })
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(size(px(410.), px(400.)));
    ui.update(|w, cx| w.render_frame(cx));
    let warning = ui.debug_bounds("tc-conflict-warning-batch").unwrap();
    let replace = ui.debug_bounds("tc-conflict-batch-Overwrite-true").unwrap();
    assert!(warning.bottom() <= replace.top() && replace.right() <= px(410.));
    assert!(ui.debug_bounds("tc-conflict-batch-Stop-true").is_none());
    ui.simulate_click(replace.center(), Modifiers::default());
    let merge = ui.debug_bounds("tc-conflict-batch-Merge-false").unwrap();
    ui.simulate_click(merge.center(), Modifiers::default());
    // GPUI activates focused buttons on key release.
    for key in ["enter", "tab", "space"] {
        let keystroke = Keystroke::parse(key).unwrap();
        ui.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        ui.simulate_event(KeyUpEvent { keystroke });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    }
    assert_eq!(
        ui.read(|cx| panel.read(cx).decisions.clone()),
        [
            ("batch".into(), Resolution::Overwrite, true),
            ("batch".into(), Resolution::Merge, false),
            ("batch".into(), Resolution::Merge, false),
            ("batch".into(), Resolution::Overwrite, false),
        ]
    );
    for (existing, warn, replace) in [
        (None, true, false),
        (Some(SftpConflictExistingType::File), false, false),
        (Some(SftpConflictExistingType::Symlink), false, true),
    ] {
        ui.update(|w, cx| {
            panel.update(cx, |p, cx| {
                p.existing = existing;
                cx.notify();
            });
            w.render_frame(cx);
        });
        assert_eq!(ui.debug_bounds("tc-conflict-warning-batch").is_some(), warn);
        assert!(ui.debug_bounds("tc-conflict-batch-Merge-true").is_none());
        assert_eq!(
            ui.debug_bounds("tc-conflict-batch-Overwrite-true")
                .is_some(),
            replace
        );
        assert_eq!(
            ui.debug_bounds("tc-conflict-batch-Overwrite-false")
                .is_some(),
            replace
        );
    }
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
#[ignore = "set NETCATTY_CONFLICT_CAPTURE to an output directory on macOS"]
fn transfer_center_folder_conflict_capture() {
    use std::sync::Arc;
    let dir = std::path::PathBuf::from(std::env::var_os("NETCATTY_CONFLICT_CAPTURE").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(crate::assets::AppAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    app.allow_parking();
    let (handle, panel) = app.update(|cx| {
        gpui_kit::init(cx);
        crate::assets::register_startup_fonts(cx);
        cx.set_global(Messages::for_locale("en"));
        let (window, panel) = gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(410.), px(240.)),
                ))),
                ..Default::default()
            },
            cx,
            |_, cx| {
                cx.new(|_| Panel {
                    existing: Some(SftpConflictExistingType::Directory),
                    decisions: Vec::new(),
                })
            },
        )
        .unwrap();
        (window.into(), panel)
    });
    for (name, kind) in [
        ("directory", Some(SftpConflictExistingType::Directory)),
        ("unknown", None),
    ] {
        app.update(|cx| {
            panel.update(cx, |p, cx| {
                p.existing = kind;
                cx.notify();
            })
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
            .save(dir.join(format!("{name}.png")))
            .unwrap();
    }
}
