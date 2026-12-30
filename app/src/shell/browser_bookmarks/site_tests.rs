use super::tests::{field, open_host};
use super::*;
use crate::shell::ui_test_support::{click, wait, window};
use std::fs;

#[::core::prelude::v1::test]
fn browser_site_icons_follow_owner_origin_and_custom_mode_without_syncing() {
    let profile = tempfile::tempdir().unwrap();
    let root = profile.path().canonicalize().unwrap();
    let icons = serde_json::json!([
        {"hostId":"west","origin":"https://docs.test:8443", "glyph":"X"},
        {"hostId":"west","origin":"https://docs.test", "glyph":"W", "color":"#ffaabb","dataUrl":"data:text/html;base64,YQ=="},
        {"hostId":"east","origin":"https://DOCS.test:443/sub", "glyph":"东🌲京尾", "color":"#123abc"},
    ]);
    fs::write(root.join("host-browser-site-icons.json"), icons.to_string()).unwrap();
    let (app, shell, mut ui) = window(&root);
    app.background_executor.allow_parking();
    open_host(&shell, &mut ui, "west");
    click(&mut ui, "hb-add-app-toggle");
    field(&mut ui, BROWSER_BM_TITLE_KEY, "Site");
    field(&mut ui, BROWSER_BM_URL_KEY, "https://docs.test/help");
    click(&mut ui, "hb-scope-all");
    click(&mut ui, "hb-bm-save");
    let first = |ui: &VisualTestContext| {
        ui.read(|cx| shell.read(cx).side_panel_state.browser.bookmarks[0].clone())
    };
    wait(&mut ui, "website icon for west", |ui| {
        first(ui).glyph == "W"
    });
    assert!(first(&ui).custom_image.is_none());
    let edit = &*Box::leak(format!("hb-edit-{}", first(&ui).id).into_boxed_str());
    click(&mut ui, edit);
    click(&mut ui, "hb-icon-text");
    field(&mut ui, BROWSER_BM_GLYPH_KEY, "text");
    click(&mut ui, "hb-bm-save");
    assert_eq!(first(&ui).glyph, "text");
    assert!(first(&ui).site_icon_glyph.is_none());
    // Vault requests reuse the existing terminal and its bookmark owner.
    ui.update(|w, cx| shell.update(cx, |s, cx| s.open_vault_browser("west", w, cx)));
    wait(&mut ui, "vault bookmark", |ui| {
        ui.debug_bounds("hb-bookmarks-toggle").is_some()
    });
    if ui.debug_bounds(edit).is_none() {
        click(&mut ui, "hb-bookmarks-toggle");
    }
    click(&mut ui, edit);
    click(&mut ui, "hb-icon-website");
    wait(&mut ui, "custom to website preview", |ui| {
        ui.read(|cx| {
            shell
                .read(cx)
                .side_panel_state
                .browser
                .bookmark_icon
                .site_icon_color
                .as_deref()
                == Some("#ffaabb")
        })
    });
    click(&mut ui, "hb-bm-save");
    assert_eq!(first(&ui).glyph, "W");
    let west_tab = ui.read(|cx| shell.read(cx).active_tab_id.clone());
    open_host(&shell, &mut ui, "east");
    wait(&mut ui, "shared bookmark uses current owner", |ui| {
        first(ui).glyph == "东🌲京"
    });
    ui.update(|w, cx| shell.update(cx, |s, cx| s.open_vault_browser("west", w, cx)));
    wait(
        &mut ui,
        "vault browser restores the original terminal",
        |ui| {
            ui.read(|cx| {
                shell
                    .read(cx)
                    .side_panel_state
                    .browser
                    .bookmarks
                    .first()
                    .is_some_and(|b| b.glyph == "W")
            })
        },
    );
    assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), west_tab);
    if ui.debug_bounds(edit).is_none() {
        click(&mut ui, "hb-bookmarks-toggle");
    }
    click(&mut ui, edit);
    click(&mut ui, "hb-scope-host");
    click(&mut ui, "hb-bm-save");
    app.quit();
    let vault = VaultRuntime::open_in_dir(root, true).unwrap();
    let saved = &vault.payload().browser_bookmarks.as_ref().unwrap()[0];
    assert_eq!(saved.scope, BrowserBookmarkScope::Host);
    assert_eq!(saved.host_id.as_deref(), Some("west"));
    assert_eq!(saved.icon_mode, Some(BrowserBookmarkIconMode::Auto));
    assert_eq!(saved.icon, "S");
    assert!(saved.icon_data_url.is_none());
    assert!(!serde_json::to_string(saved).unwrap().contains("siteIcon"));
}

#[::core::prelude::v1::test]
fn image_replacement_failure_keeps_previous_file_and_clears_on_mode_change() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    open_host(&shell, &mut ui, "pictures");
    click(&mut ui, "hb-add-app-toggle");
    click(&mut ui, "hb-icon-image");
    let path = profile.path().join("photo.png");
    image::RgbaImage::from_pixel(4, 4, image::Rgba([68, 20, 11, 255]))
        .save(&path)
        .unwrap();
    let invalid = profile.path().join("bad.png");
    fs::write(&invalid, b"bad").unwrap();
    let draft = |ui: &VisualTestContext| {
        ui.read(|cx| {
            shell
                .read(cx)
                .side_panel_state
                .browser
                .bookmark_icon
                .clone()
        })
    };
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.read_browser_bookmark_image(invalid.clone(), cx);
            s.read_browser_bookmark_image(path, cx);
        })
    });
    wait(&mut ui, "latest picture decode", |ui| !draft(ui).busy);
    let valid = draft(&ui);
    assert_eq!(valid.filename.as_deref(), Some("photo.png"));
    assert!(valid.image.is_some() && valid.error.is_none());
    ui.update(|_, cx| shell.update(cx, |s, cx| s.read_browser_bookmark_image(invalid, cx)));
    wait(&mut ui, "invalid replacement", |ui| !draft(ui).busy);
    let failed = draft(&ui);
    assert!(failed.error.is_some());
    assert_eq!(
        (failed.image, failed.filename),
        (valid.image, valid.filename)
    );
    click(&mut ui, "hb-icon-text");
    assert!(draft(&ui).error.is_none());
    click(&mut ui, "hb-icon-image");
    click(&mut ui, "hb-icon-remove");
    assert!(draft(&ui).filename.is_none() && draft(&ui).image.is_none());
    app.quit();
}
