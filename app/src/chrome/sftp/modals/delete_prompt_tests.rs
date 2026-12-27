use super::delete_prompt;
use netcatty_ui::i18n::Messages;

#[test]
fn delete_prompt_localizes_count_and_uses_single_item_warning_after_retry() {
    let zh = Messages::for_locale("zh-CN");
    assert_eq!(
        delete_prompt(zh, 12),
        ("删除 12 个项目？".to_owned(), "此操作不可撤销，将删除以下内容：")
    );
    assert_eq!(
        delete_prompt(zh, 1),
        ("删除 1 个项目？".to_owned(), "此操作不可撤销。")
    );
    assert_eq!(
        delete_prompt(Messages::for_locale("en"), 1),
        ("Delete 1 item(s)?".to_owned(), "This action cannot be undone.")
    );
}

#[cfg(feature = "ui-tests")]
mod interaction {
    use super::super::*;
    use gpui_kit::test::TestWindowExt;

    struct Panel {
        busy: bool,
        failed: bool,
        attempts: usize,
    }

    impl Render for Panel {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let tokens = NetcattyTokens::midnight();
            let targets = if self.failed {
                vec!["/home/docs/report".into()]
            } else {
                vec!["/home/docs/report".into(), "/home/docs/archive".into()]
            };
            div().size_full().child(render_delete_confirm_modal(
                &tokens,
                &to_ui_tokens(&tokens),
                "/home/docs",
                "Lab",
                &targets,
                self.busy,
                self.failed.then_some("Permission denied"),
                |panel: &mut Self, action, _, cx| {
                    assert!(matches!(action, SftpAction::ConfirmDelete));
                    panel.attempts += 1;
                    panel.busy = true;
                    cx.notify();
                },
                cx,
            ))
        }
    }

    #[::core::prelude::v1::test]
    fn delete_confirmation_stacks_on_narrow_windows_and_retries_remaining_file() {
        let mut app = TestAppContext::single();
        let (handle, panel) = app.update(|cx| {
            gpui_kit::init(cx);
            cx.set_global(netcatty_ui::i18n::Messages::for_locale("en"));
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| Panel { busy: false, failed: false, attempts: 0 })
            }).unwrap()
        });
        let mut ui = VisualTestContext::from_window(handle, &app);
        for (width, expected) in [(640., 384.), (639., 607.), (380., 348.)] {
            ui.simulate_resize(size(px(width), px(700.)));
            ui.update(|w, cx| w.render_frame(cx));
            let dialog = ui.debug_bounds("sftp-delete-confirm-dialog").unwrap();
            let cancel = ui.debug_bounds("sftp-delete-cancel").unwrap();
            let confirm = ui.debug_bounds("sftp-delete-confirm").unwrap();
            let host = ui.debug_bounds("sftp-delete-host").unwrap();
            let path = ui.debug_bounds("sftp-delete-path").unwrap();
            let list = ui.debug_bounds("sftp-delete-target-list").unwrap();
            assert_eq!(dialog.size.width, px(expected));
            assert_eq!(path.top() - host.bottom(), px(6.));
            assert_eq!(list.top() - path.bottom(), px(12.));
            assert_eq!(confirm.size.height, px(40.));
            if width < 640. {
                assert_eq!(confirm.bottom(), cancel.top());
                assert_eq!(confirm.size, cancel.size);
                assert_eq!(host.left(), confirm.left());
                assert_eq!(host.right(), confirm.right());
            } else {
                assert_eq!(cancel.right() + px(8.), confirm.left());
                assert_eq!(confirm.top(), cancel.top());
            }
        }
        ui.simulate_keystrokes("enter");
        ui.run_until_parked();
        ui.read(|cx| assert_eq!(panel.read(cx).attempts, 1));
        ui.simulate_keystrokes("enter escape");
        ui.run_until_parked();
        ui.read(|cx| assert_eq!(panel.read(cx).attempts, 1));
        ui.update(|w, cx| {
            panel.update(cx, |panel, cx| {
                panel.busy = false;
                panel.failed = true;
                cx.notify();
            });
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("sftp-delete-target-list").is_none());
        let error = ui.debug_bounds("sftp-modal-error").unwrap();
        assert!(error.bottom() <= ui.debug_bounds("sftp-delete-confirm").unwrap().top());
        ui.simulate_keystrokes("enter");
        ui.run_until_parked();
        ui.read(|cx| assert_eq!(panel.read(cx).attempts, 2));
    }
}

#[cfg(feature = "ui-tests")]
mod long_paths {
    use super::super::*;
    use gpui_kit::test::TestWindowExt;

    struct Preview {
        failure: bool,
    }

    impl Render for Preview {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let tokens = NetcattyTokens::snow();
            let host = "production".repeat(24);
            let targets = vec![format!("/srv/{}/{}", "文档".repeat(30), "x".repeat(220))];
            let failure = format!("Permission denied: {}", targets[0]);
            div().size_full().child(render_delete_confirm_modal(
                &tokens, &to_ui_tokens(&tokens), "/srv", &host, &targets, false,
                self.failure.then_some(failure.as_str()), |_, _, _, _| {}, cx,
            ))
        }
    }

    #[::core::prelude::v1::test]
    fn delete_confirmation_long_metadata_wraps_and_retry_error_is_reachable() {
        let mut app = TestAppContext::single();
        let (handle, preview) = app.update(|cx| {
            gpui_kit::init(cx);
            cx.set_global(netcatty_ui::i18n::Messages::for_locale("en"));
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| Preview { failure: false })
            }).unwrap()
        });
        let mut ui = VisualTestContext::from_window(handle, &app);
        ui.simulate_resize(size(px(360.), px(480.)));
        ui.update(|w, cx| w.render_frame(cx));
        let body = ui.debug_bounds("sftp-delete-confirm-dialog-body").unwrap();
        let host = ui.debug_bounds("sftp-delete-host").unwrap();
        let path = ui.debug_bounds("sftp-delete-path").unwrap();
        let submit = ui.debug_bounds("sftp-delete-confirm").unwrap();
        assert!(host.size.height >= px(48.), "{host:?}");
        assert!(path.size.height >= px(96.), "{path:?}");
        assert!(path.bottom() > body.bottom(), "expected scrollable metadata: {path:?} {body:?}");
        assert!(host.left() >= body.left() && path.right() <= body.right());
        assert!(submit.bottom() <= px(480.) && submit.top() >= body.bottom());
        ui.update(|w, cx| {
            preview.update(cx, |panel, cx| {
                panel.failure = true;
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        let error = ui.debug_bounds("sftp-modal-error").unwrap();
        assert!(error.size.height >= px(96.), "{error:?}");
        assert!(error.top() < body.bottom() && error.bottom() > body.top(), "{error:?} {body:?}");
        assert_eq!(ui.debug_bounds("sftp-delete-confirm"), Some(submit));
        ui.simulate_event(ScrollEvent {
            position: body.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(1200.))),
            ..Default::default()
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("sftp-delete-host").unwrap().top() >= body.top() - px(1.));
    }
}
