use super::super::tests::{field, open_host};
use super::*;
use crate::shell::ui_test_support::{click, wait, window};

const URL: &str = "https://docs.example.org:8443/guide";
const PIXEL:&str="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";

#[::core::prelude::v1::test]
fn browser_site_icon_rejects_undecodable_bytes_before_rendering() {
    assert!(readable_favicon(PIXEL));
    assert!(!readable_favicon("data:image/png;base64,iVBORw0KGgo="));
    assert!(!readable_favicon("data:image/svg+xml;base64,PHN2Zy8+"));
}

fn menu(ui: &mut VisualTestContext, tab: &'static str, action: &'static str) {
    let position = ui.debug_bounds(tab).unwrap().center();
    ui.simulate_event(MouseDownEvent {
        position,
        button: MouseButton::Right,
        click_count: 1,
        ..Default::default()
    });
    ui.simulate_event(MouseUpEvent {
        position,
        button: MouseButton::Right,
        click_count: 1,
        ..Default::default()
    });
    wait(ui, "site menu", |ui| ui.debug_bounds(action).is_some());
    click(ui, action);
}

#[::core::prelude::v1::test]
fn browser_site_icon_tab_edit_auto_protection_reset_and_reload() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    open_host(&shell, &mut ui, "north");
    let tab: &'static str = Box::leak(
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_side_panel_action(SidePanelAction::BrowserNavigateUrl(URL.into()), w, cx);
                format!("hb-tab-{}", s.side_panel_state.browser.active_tab_id)
            })
        })
        .into_boxed_str(),
    );
    let state =
        |ui: &VisualTestContext| ui.read(|cx| shell.read(cx).side_panel_state.browser.clone());
    let auto = |ui: &mut VisualTestContext| {
        ui.update(|_, cx| shell.update(cx, |s, cx| s.accept_browser_favicon(PIXEL.into(), cx)))
    };
    wait(&mut ui, "tab ready", |ui| {
        state(ui).url == URL && ui.debug_bounds(tab).is_some()
    });
    auto(&mut ui);
    wait(&mut ui, "page icon", |ui| {
        state(ui).site_icon(URL).is_some_and(|i| i.mode == "auto")
    });
    menu(&mut ui, tab, "hb-site-edit");
    assert_eq!(
        state(&ui).site_icon_editor.unwrap().draft.mode,
        BookmarkIconChoice::Image
    );
    click(&mut ui, "hb-site-icon-text");
    field(&mut ui, BROWSER_SITE_GLYPH_KEY, "树🌲");
    click(&mut ui, "hb-site-color-#7c3aed");
    click(&mut ui, "hb-site-save");
    wait(&mut ui, "glyph save", |ui| {
        state(ui).site_icon_editor.is_none()
            && state(ui).site_icon(URL).is_some_and(|i| i.mode == "custom")
    });
    auto(&mut ui);
    let page = state(&ui);
    let saved = page
        .site_icon("https://docs.example.org:8443/other")
        .unwrap();
    assert_eq!(
        (saved.glyph.as_str(), saved.color.as_str()),
        ("树🌲", "#7c3aed")
    );
    assert!(page.site_icon("https://docs.example.org/").is_none());
    assert!(page.site_icon("http://docs.example.org:8443/").is_none());
    let root = ui.read(|cx| {
        shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .root_dir()
            .to_owned()
    });
    assert!(FileVaultStore::browser_site_icons(&root, "south").is_empty());
    assert_eq!(
        FileVaultStore::browser_site_icons(&root, "north")[&icons::origin(URL).unwrap()],
        *saved
    );
    menu(&mut ui, tab, "hb-site-edit");
    field(&mut ui, BROWSER_SITE_GLYPH_KEY, "X");
    ui.simulate_keystrokes("escape");
    wait(&mut ui, "cancel", |ui| state(ui).site_icon_editor.is_none());
    assert_eq!(state(&ui).site_icon(URL), Some(saved));
    // Image editing on a background tab must not select it or change
    // the current page's icon.
    click(&mut ui, "hb-new-tab");
    let active = state(&ui).active_tab_id;
    assert_ne!(active, page.active_tab_id);
    menu(&mut ui, tab, "hb-site-edit");
    click(&mut ui, "hb-site-icon-image");
    let path = profile.path().join("photo.png");
    image::RgbaImage::from_pixel(4, 4, image::Rgba([68, 20, 11, 255]))
        .save(&path)
        .unwrap();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_side_panel_action(SidePanelAction::BrowserDropBookmarkImage(path), w, cx);
        })
    });
    wait(&mut ui, "image upload", |ui| {
        ui.debug_bounds("hb-site-icon-remove").is_some()
    });
    click(&mut ui, "hb-site-save");
    wait(&mut ui, "image saved", |ui| {
        state(ui).site_icon_editor.is_none()
            && state(ui)
                .site_icon(URL)
                .is_some_and(|i| i.mode == "custom" && i.data_url.is_some())
    });
    assert_eq!(active, state(&ui).active_tab_id);
    assert!(state(&ui).bookmark_icon.image.is_none());
    click(&mut ui, tab);
    menu(&mut ui, tab, "hb-site-reset");
    wait(&mut ui, "reset", |ui| state(ui).site_icon(URL).is_none());
    assert!(FileVaultStore::browser_site_icons(&root, "north").is_empty());
    auto(&mut ui);
    wait(&mut ui, "auto after reset", |ui| {
        state(ui).site_icon(URL).is_some_and(|i| i.mode == "auto")
    });
    app.quit();
}
