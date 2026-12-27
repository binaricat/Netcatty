use super::*;
use crate::shell::ui_test_support::offline_window;
use gpui_kit::test::TestWindowExt;
use netcatty_ui::i18n::Messages;

#[::core::prelude::v1::test]
fn resolved_global_search_keystrokes_tracks_scheme_and_custom_overrides() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| {
        crate::shell::bind_global_keybindings(cx);
        w.activate_window();
    });
    // Publish after registration, as on cold start, then rebind in the same window.
    for (scheme, custom, key, expected) in [
        ("pc", false, "ctrl-f", true),
        ("pc", true, "ctrl-f", false),
        ("pc", true, "ctrl-alt-k", true),
        ("disabled", true, "ctrl-alt-k", false),
        ("disabled", false, "ctrl-f", false),
        ("mac", false, "cmd-f", true),
    ] {
        let mut settings = netcatty_domain::models::AppSettings::default();
        settings.extras.insert("hotkeyScheme".into(), scheme.into());
        if custom {
            settings.custom_key_bindings = serde_json::from_value(serde_json::json!({
                "search-terminal": {"pc": "Ctrl + Alt + K"}
            })).unwrap();
        }
        ui.update(|w, cx| {
            crate::chrome::settings::font_zoom::publish(Some(&settings), cx);
            shell.read(cx).focus_handle.clone().focus(w, cx);
            w.render_frame(cx);
        });
        ui.simulate_keystrokes(key);
        ui.update(|w, cx| {
            let input = shell.read(cx).visible_vault_search(w, cx).unwrap();
            assert_eq!(input.read(cx).focus_handle(cx).is_focused(w), expected, "{scheme} {custom} {key}");
        });
    }
}

#[::core::prelude::v1::test]
fn shortcut_targets_visible_search_and_live_locale_keeps_the_query() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| {
        crate::shell::bind_global_keybindings(cx);
        w.activate_window();
    });
    for (section, key) in [
        (VaultNavSection::Hosts, "vault.hosts.search.placeholder"),
        (VaultNavSection::Keychain, "common.searchPlaceholder"),
        (VaultNavSection::Proxies, "proxyProfiles.search.placeholder"),
    ] {
        let mut previous = None;
        for lang in ["ar", "zh-CN", "es", "ru", "zh-TW", "en", "ar"] {
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.vault_nav_section = section;
                    s.appearance
                        .update(cx, |store, cx| store.set_ui_language(lang, cx));
                    if previous.is_none() {
                        s.focus_handle.focus(w, cx);
                    }
                    cx.notify();
                });
            });
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            ui.run_until_parked();
            let input = ui.update(|w, cx| {
                w.render_frame(cx);
                let input = shell.read(cx).visible_vault_search(w, cx).expect(key);
                let presentation = input.read(cx).presentation();
                assert_eq!(
                    presentation.text_align(),
                    if lang == "ar" {
                        TextAlign::Right
                    } else {
                        TextAlign::Left
                    },
                    "{key} {lang}"
                );
                assert_eq!(
                    presentation.placeholder().as_ref(),
                    Messages::for_locale(lang).text(key),
                    "{key} {lang}"
                );
                if let Some(id) = previous {
                    assert_eq!(input.entity_id(), id);
                }
                input
            });
            if previous.is_none() {
                ui.simulate_keystrokes(if cfg!(target_os = "macos") {
                    "cmd-f"
                } else {
                    "ctrl-f"
                });
                ui.update(|w, cx| {
                    assert!(
                        input.read(cx).focus_handle(cx).is_focused(w),
                        "{key} {lang} immediately after search shortcut"
                    );
                });
                ui.simulate_input("مثال");
                previous = Some(input.entity_id());
            }
            ui.update(|w, cx| {
                assert!(
                    input.read(cx).focus_handle(cx).is_focused(w),
                    "{key} {lang}"
                );
                assert_eq!(input.read(cx).value().as_ref(), "مثال", "{key} {lang}");
            });
        }
        ui.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a backspace"
        } else {
            "ctrl-a backspace"
        });
        ui.update(|w, cx| {
            w.render_frame(cx);
            assert!(
                shell
                    .read(cx)
                    .visible_vault_search(w, cx)
                    .unwrap()
                    .read(cx)
                    .value()
                    .is_empty()
            );
        });
    }
}
