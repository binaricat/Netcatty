use super::ui_test_support::window;
use crate::runtime::settings_runtime::SettingsRuntime;
use gpui_kit::{test::TestWindowExt, *};
use netcatty_ui::i18n::Messages;

mod notes_paint;

#[::core::prelude::v1::test]
fn notes_sidebar_localizes_empty_tree_and_no_matches() {
    use super::ui_test_support::click;
    use crate::chrome::side_panel::state::SidePanelTool;
    let dir = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(dir.path());
    ui.update(|w, cx| {
        w.activate_window();
        shell.update(cx, |s, cx| {
            let host = serde_json::from_value(serde_json::json!({
                "id":"lab", "label":"Lab", "hostname":"localhost", "protocol":"local",
                "localShell":"/bin/sh", "localShellArgs":["-i"], "localStartDir":dir.path()
            })).unwrap();
            s.vault_runtime.as_mut().unwrap().upsert_host(host).unwrap();
            s.refresh_named_rows();
            s.activate_vault_host("lab".into(), w, cx);
            s.side_panel_state.open_tool(SidePanelTool::Notes);
            cx.notify();
        });
        w.render_frame(cx);
    });
    let buttons = ["notes-tree-search-toggle", "notes-new", "notes-new-folder", "notes-import",
        "notes-export", "notes-expand-all", "notes-collapse-all"].map(|id| ui.debug_bounds(id).unwrap());
    assert!(buttons.windows(2).all(|pair| pair[0].right() <= pair[1].left()));
    let check = |ui: &mut VisualTestContext, key| {
        for &(locale, _) in netcatty_domain::locale::SUPPORTED_UI_LOCALES {
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.appearance.update(cx, |store, cx| store.set_ui_language(locale, cx));
                    cx.notify();
                });
                w.render_frame(cx);
            });
            assert!(ui.debug_bounds(Messages::for_locale(locale).text(key)).is_some(), "{locale} {key}");
            if key == "notes.empty.group" {
                for (button, tip) in buttons.iter().zip([
                    "notes.search.placeholder", "notes.action.newNote", "notes.action.newGroup",
                    "notes.action.importMarkdown", "notes.action.exportAll",
                    "vault.tree.expandAll", "vault.tree.collapseAll",
                ]) {
                    for offset in [0., 1.] {
                        ui.simulate_mouse_move(button.center() + point(px(offset), px(0.)), None, Modifiers::default());
                        ui.update(|w, cx| w.render_frame(cx));
                        ui.run_until_parked();
                        ui.cx.background_executor.advance_clock(std::time::Duration::from_secs(1));
                        ui.run_until_parked();
                        ui.update(|w, cx| w.render_frame(cx));
                    }
                    let label = Messages::for_locale(locale).text(tip);
                    assert_ne!(label, tip);
                    assert!(ui.debug_bounds(label).is_some(), "{locale} {label}");
                }
            }
        }
    };
    check(&mut ui, "notes.empty.group");
    click(&mut ui, "notes-tree-search-toggle");
    click(&mut ui, "notes-tree-search-row");
    let check_search = |ui: &mut VisualTestContext, query: &str| {
        for &(locale, _) in netcatty_domain::locale::SUPPORTED_UI_LOCALES {
            ui.update(|w, cx| {
                shell.read(cx).appearance.clone().update(cx, |store, cx| store.set_ui_language(locale, cx));
                w.render_frame(cx);
            });
            ui.run_until_parked();
            ui.update(|w, cx| {
                let input = crate::ui_bridge::UiInputRegistry::input(
                    w.window_handle().window_id(), "vault.notes.search.0", cx,
                ).unwrap();
                let state = input.read(cx);
                assert_eq!(state.presentation().placeholder().as_ref(), Messages::for_locale(locale).text("notes.search.placeholder"));
                assert_eq!(state.value().as_ref(), query);
                assert!(state.focus_handle(cx).is_focused(w));
            });
        }
    };
    check_search(&mut ui, "");
    ui.simulate_input("zzz");
    ui.run_until_parked();
    check_search(&mut ui, "zzz");
    check(&mut ui, "notes.search.noResults");
    app.quit();
}

#[::core::prelude::v1::test]
fn vault_reads_saved_language_at_launch_and_updates_existing_labels() {
    let root = std::env::temp_dir().join(format!("netcatty-locale-ui-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let mut persisted = SettingsRuntime::open_in_dir(root.clone()).unwrap();
    persisted
        .update_settings(|s| s.ui_language = "zh-TW".into())
        .unwrap();
    drop(persisted);
    let (mut test, shell, mut ui) = window(&root);
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("vault-nav-label-主機").is_some());
    ui.update(|_, cx| {
        shell
            .read(cx)
            .appearance
            .clone()
            .update(cx, |store, cx| store.set_ui_language("ru", cx));
        assert_eq!(
            Messages::current(cx).text("vault.nav.hosts"),
            Messages::for_locale("ru").text("vault.nav.hosts")
        );
    });
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("vault-nav-label-Хосты").is_some());
    assert!(ui.debug_bounds("vault-nav-label-主機").is_none());
    for locale in ["en", "ru", "es", "zh-CN", "zh-TW"] {
        for mode in [
            crate::model::VaultViewMode::Grid,
            crate::model::VaultViewMode::List,
            crate::model::VaultViewMode::Tree,
        ] {
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.vault_view_mode = mode;
                    s.appearance
                        .update(cx, |store, cx| store.set_ui_language(locale, cx));
                    cx.notify();
                });
                w.render_frame(cx);
            });
            let messages = Messages::for_locale(locale);
            if mode == crate::model::VaultViewMode::Tree {
                assert!(
                    ui.debug_bounds(messages.text("vault.hosts.empty"))
                        .is_some()
                );
            } else {
                assert!(
                    ui.debug_bounds(messages.text("vault.hosts.empty.title"))
                        .is_some()
                );
                assert!(
                    ui.debug_bounds(messages.text("vault.hosts.empty.desc"))
                        .is_some()
                );
            }
        }
    }
    for locale in ["en", "ru", "es", "zh-CN", "zh-TW"] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.vault_view_mode = crate::model::VaultViewMode::Grid;
                s.appearance
                    .update(cx, |store, cx| store.set_ui_language(locale, cx));
                cx.notify();
            });
            w.render_frame(cx);
        });
        let label = Messages::for_locale(locale).text("common.terminal");
        let selector: &'static str =
            Box::leak(format!("vault-terminal-label-{label}").into_boxed_str());
        assert!(ui.debug_bounds(selector).is_some());
        assert!(ui.debug_bounds("vault-terminal-label-vault.hosts.terminal").is_none());
    }
    test.quit();
    std::fs::remove_dir_all(root).unwrap();
}
