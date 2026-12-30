#![cfg(feature = "ui-tests")]
use super::tests::{field, open_host};
use super::*;
use crate::shell::ui_test_support::{click, window};
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn bookmark_editor_required_fields_radio_keys_and_enter() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    open_host(&shell, &mut ui, "bookmark-editor");
    click(&mut ui, "hb-add-app-toggle");
    let focused = |ui: &mut VisualTestContext, key: &str| {
        ui.update(|w, cx| {
            UiInputRegistry::input(w.window_handle().window_id(), key, cx)
                .unwrap()
                .read(cx)
                .focus_handle(cx)
                .is_focused(w)
        })
    };
    assert!(focused(&mut ui, BROWSER_BM_TITLE_KEY));
    assert_eq!(ui.debug_bounds("hb-preview").unwrap().size.height, px(65.));
    assert_eq!(ui.debug_bounds("hb-title").unwrap().size.height, px(60.));
    ui.simulate_keystrokes("tab");
    ui.run_until_parked();
    assert!(focused(&mut ui, BROWSER_BM_URL_KEY));
    ui.simulate_keystrokes("shift-tab");
    ui.run_until_parked();
    assert!(focused(&mut ui, BROWSER_BM_TITLE_KEY));
    field(&mut ui, BROWSER_BM_TITLE_KEY, "  Team docs  ");
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    assert!(focused(&mut ui, BROWSER_BM_URL_KEY));
    field(&mut ui, BROWSER_BM_URL_KEY, "docs.example.org");
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    assert!(ui.read(|cx| shell.read(cx).side_panel_state.browser.bookmarks.is_empty()));
    click(&mut ui, "hb-scope-all");
    for key in ["left", "right", "up", "down"] {
        ui.simulate_keystrokes(key);
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(
            ui.read(|cx| shell.read(cx).side_panel_state.browser.bookmark_shared),
            matches!(key, "right" | "down"),
            "{key}"
        );
    }
    field(
        &mut ui,
        BROWSER_BM_URL_KEY,
        "https://docs.example.org:8443/guide",
    );
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    ui.read(|cx| {
        let browser = &shell.read(cx).side_panel_state.browser;
        assert!(!browser.add_bookmark_open);
        assert_eq!(browser.bookmarks.len(), 1);
        assert_eq!(browser.bookmarks[0].title, "Team docs");
        assert_eq!(
            browser.bookmarks[0].url,
            "https://docs.example.org:8443/guide"
        );
    });
    click(&mut ui, "hb-drawer-add");
    field(&mut ui, BROWSER_BM_TITLE_KEY, "discard");
    click(&mut ui, "hb-bookmarks-close");
    assert!(ui.debug_bounds("hb-preview").is_none());
    click(&mut ui, "hb-bookmarks-toggle");
    assert!(ui.debug_bounds("hb-preview").is_some());
    assert!(focused(&mut ui, BROWSER_BM_TITLE_KEY));
    assert!(ui
        .update(|w, cx| UiInputRegistry::value(
            w.window_handle().window_id(),
            BROWSER_BM_TITLE_KEY,
            cx
        ))
        .is_empty());
    ui.simulate_resize(size(px(1040.), px(475.)));
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    let body = ui.debug_bounds("hb-editor-body").unwrap();
    let cancel = ui.debug_bounds("hb-bm-cancel").unwrap();
    assert!(body.bottom() <= cancel.top() && cancel.bottom() <= px(475.));
    click(&mut ui, "hb-bm-cancel");
    assert!(ui.debug_bounds("hb-preview").is_none());
    assert!(ui.debug_bounds("hb-drawer-add").is_some());
    app.quit();
}

#[::core::prelude::v1::test]
fn bookmark_icon_text_distinguishes_empty_and_whitespace_and_discards_closed_picker() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    open_host(&shell, &mut ui, "bookmark-text");
    click(&mut ui, "hb-add-app-toggle");
    click(&mut ui, "hb-icon-image");
    click(&mut ui, "hb-icon-choose");
    assert!(app.did_prompt_for_paths());
    click(&mut ui, "hb-bm-cancel");
    click(&mut ui, "hb-drawer-add");
    click(&mut ui, "hb-icon-image");
    let revision = ui.read(|cx| {
        shell
            .read(cx)
            .side_panel_state
            .browser
            .bookmark_icon
            .revision
    });
    app.simulate_path_prompt_response(|_| Some(vec![profile.path().join("stale.png")]));
    ui.run_until_parked();
    ui.read(|cx| {
        let draft = &shell.read(cx).side_panel_state.browser.bookmark_icon;
        assert_eq!(draft.revision, revision);
        assert!(!draft.busy && draft.image.is_none() && draft.error.is_none());
    });
    for (index, (input, expected)) in [("", "D"), ("   ", "◇"), ("\u{feff}树🌲", "树🌲")]
        .into_iter()
        .enumerate()
    {
        if index > 0 {
            click(&mut ui, "hb-drawer-add");
        }
        field(&mut ui, BROWSER_BM_TITLE_KEY, "Docs");
        field(
            &mut ui,
            BROWSER_BM_URL_KEY,
            &format!("https://example.test/{index}"),
        );
        click(&mut ui, "hb-icon-text");
        if !input.is_empty() {
            field(&mut ui, BROWSER_BM_GLYPH_KEY, input);
        }
        click(&mut ui, "hb-bm-save");
        ui.read(|cx| {
            let vault = shell
                .read(cx)
                .vault_runtime
                .as_ref()
                .unwrap()
                .reopen()
                .unwrap();
            let saved = vault
                .payload()
                .browser_bookmarks
                .as_ref()
                .unwrap()
                .iter()
                .find(|row| row.url == format!("https://example.test/{index}"))
                .unwrap();
            assert_eq!(saved.icon, expected);
            assert_eq!(saved.icon_mode, Some(BrowserBookmarkIconMode::Custom));
        });
    }
    app.quit();
}
