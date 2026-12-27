use super::tests::open_host;
use super::*;
use crate::shell::ui_test_support::{click, window};
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn browser_viewport_follows_drawer_and_drops_covered_pixels_on_close() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    open_host(&shell, &mut ui, "viewport");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.side_panel_state
                .apply(SidePanelAction::SetPanelSizeWithGuard {
                    size: 720.,
                    commit_persist: false,
                });
            s.handle_side_panel_action(
                SidePanelAction::BrowserNavigateUrl("https://docs.example.test/guide".into()),
                w,
                cx,
            );
        })
    });
    let viewport = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        let bounds = ui
            .read(|cx| {
                *shell
                    .read(cx)
                    .side_panel_state
                    .browser
                    .viewport_bounds
                    .lock()
            })
            .unwrap();
        assert_eq!(Some(bounds), ui.debug_bounds("host-browser-panel"));
        bounds.size.width
    };
    let full = viewport(&mut ui);
    click(&mut ui, "hb-bookmarks-toggle");
    let beside = viewport(&mut ui);
    assert!(
        beside > px(0.) && full - beside == px(380.),
        "{full:?} {beside:?}"
    );
    for action in [
        SidePanelAction::BrowserOpenBookmark("https://docs.example.test/next".into()),
        SidePanelAction::BrowserNavigateUrl("https://docs.example.test/guide".into()),
    ] {
        ui.update(|w, cx| shell.update(cx, |s, cx| s.handle_side_panel_action(action, w, cx)));
        assert_eq!(viewport(&mut ui), beside);
        assert!(ui.debug_bounds("hb-drawer-add").is_some());
    }
    click(&mut ui, "hb-bookmarks-toggle");
    assert_eq!(viewport(&mut ui), full);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let panel = &mut s.side_panel_state.browser;
            panel.on_download_started();
            let png = image::RgbaImage::new(2, 2);
            let mut bytes = std::io::Cursor::new(Vec::new());
            png.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
            panel.page_snapshot = Some(crate::chrome::side_panel::state::BrowserPageSnapshot {
                tab_id: panel.active_tab_id.clone(),
                url: panel.url.clone(),
                image: Arc::new(gpui_kit::Image::from_bytes(
                    gpui_kit::ImageFormat::Png,
                    bytes.into_inner(),
                )),
            });
            cx.notify();
        })
    });
    assert_eq!(viewport(&mut ui), full);
    assert!(ui.debug_bounds("hb-page-snapshot").is_some());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.side_panel_state.open = false;
            cx.notify();
        })
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    ui.read(|cx| {
        let panel = &shell.read(cx).side_panel_state.browser;
        assert!(panel.page_snapshot.is_none());
        assert!(panel.viewport_bounds.lock().is_none());
    });
}

#[::core::prelude::v1::test]
fn browser_address_focus_after_new_and_close_and_invalid_submission() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    open_host(&shell, &mut ui, "address");
    let focused = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            shell
                .read(cx)
                .browser_address_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(w)
        })
    };
    click(&mut ui, "hb-new-tab");
    assert!(focused(&mut ui));
    let enter = |ui: &mut VisualTestContext, url: &str| {
        ui.update(|w, cx| {
            let input = shell.read(cx).browser_address_input.clone();
            input.update(cx, |input, cx| input.set_value(url.to_owned(), w, cx));
            input.read(cx).focus_handle(cx).focus(w, cx);
        });
        ui.simulate_keystrokes("enter");
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    enter(&mut ui, "file:///tmp/invalid");
    assert!(!focused(&mut ui));
    assert_eq!(
        ui.read(|cx| shell
            .read(cx)
            .side_panel_state
            .browser
            .status_notice
            .clone())
            .as_deref(),
        Some("Only HTTP and HTTPS pages can open here")
    );
    assert!(ui.debug_bounds("hb-notice").is_some());
    click(&mut ui, "hb-dismiss");
    assert!(ui.debug_bounds("hb-notice").is_none());
    enter(&mut ui, "");
    assert!(ui.debug_bounds("hb-notice").is_some());
    enter(&mut ui, "https://docs.example.test/");
    assert!(ui.debug_bounds("hb-notice").is_none());
    assert!(!focused(&mut ui));
    assert!(ui.read(|cx| shell.read(cx).host_browsers.live.focus_page.is_none()));
    let id = ui.read(|cx| {
        shell
            .read(cx)
            .side_panel_state
            .browser
            .active_tab_id
            .clone()
    });
    click(
        &mut ui,
        Box::leak(format!("hb-tab-close-{id}").into_boxed_str()),
    );
    assert!(focused(&mut ui));
    assert!(ui.read(|cx| {
        shell
            .read(cx)
            .browser_address_input
            .read(cx)
            .value()
            .is_empty()
    }));
}

#[::core::prelude::v1::test]
fn browser_device_certificate_retry_only_on_reported_failure_and_clears_on_close() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    open_host(&shell, &mut ui, "certificate");
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let panel = &mut s.side_panel_state.browser;
            panel.status_notice = Some("Untrusted issuer".into());
            panel.certificate_retry = true;
            cx.notify();
        })
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("hb-trust-device").is_some());
    click(&mut ui, "hb-dismiss");
    assert!(ui.debug_bounds("hb-trust-device").is_none());
    assert!(!ui.read(|cx| shell.read(cx).side_panel_state.browser.certificate_retry));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_side_panel_action(
                SidePanelAction::BrowserNavigateUrl("file:///bad".into()),
                w,
                cx,
            )
        })
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("hb-notice").is_some());
    assert!(ui.debug_bounds("hb-trust-device").is_none());
}
