use super::*;
use crate::shell::ui_test_support::{click, scroll_click, test_app, wait, window_with_app};
use gpui_kit::test::TestWindowExt;
use netcatty_transport::traits::PluginHostService;
use std::io::Write;

const CHOOSE: &str = "vault-import-provider-org.example.file.reader";
const BACK: &str = "vault-import-plugin-back";
const COMMIT: &str = "vault-import-plugin-commit";

fn package(path: &std::path::Path) {
    if let Some(package) = std::env::var_os("NETCATTY_TEST_IMPORTER_NCPKG") {
        std::fs::copy(package, path).unwrap();
        return;
    }
    // The same source also runs without Node on a clean Rust test checkout.
    let mut manifest: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../scripts/plugin-baseline/importer/netcatty.plugin.json"
    ))
    .unwrap();
    manifest["engines"]["api"] = serde_json::json!(">=0.2.0 <0.3.0");
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("netcatty.plugin.json", options).unwrap();
    writer.write_all(manifest.to_string().as_bytes()).unwrap();
    writer.start_file("browser.js", options).unwrap();
    writer
        .write_all(include_bytes!(
            "../../../../scripts/plugin-baseline/importer/src/index.tsx"
        ))
        .unwrap();
    writer.finish().unwrap();
}

#[::core::prelude::v1::test]
fn installed_importer_preview_back_validate_revoke_and_commit() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("import.ncpkg");
    package(&path);
    let input = root.path().join("selection.txt");
    let app = test_app();
    app.background_executor.allow_parking();
    let (app, shell, mut ui) = window_with_app(root.path(), app);
    let (host, runtime) = ui.read(|cx| {
        let dir = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
        (
            views::controller(Some(dir), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    let plugin = runtime.block_on(host.install_ncpkg(&path)).unwrap();
    runtime
        .block_on(host.set_enabled(&plugin.id, true))
        .unwrap();
    let permission = |mode: &str| {
        let policy = host
            .permission_snapshot(&plugin.id, &plugin.version)
            .unwrap();
        host.set_permission_mode(
            &plugin.id,
            "provider.importer",
            mode,
            &policy.policy_revision,
        )
        .unwrap();
    };
    permission("ask");
    ui.update(|w, cx| {
        w.activate_window();
        views::sync_vault_pages(cx);
        shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx))
    });
    let open = |ui: &mut VisualTestContext| {
        click(ui, "vault-new-host-chevron");
        click(ui, "new-host-menu-import");
        wait(ui, "plugin importer appears", |u| {
            u.debug_bounds(CHOOSE).is_some()
        });
    };
    let choose = |ui: &mut VisualTestContext, content: &str| {
        wait(ui, "import format list", |u| {
            u.debug_bounds(CHOOSE).is_some()
        });
        scroll_click(ui, CHOOSE);
        assert!(app.did_prompt_for_paths());
        std::fs::write(&input, content).unwrap();
        app.simulate_path_prompt_response(|options| {
            assert!(options.files && !options.multiple && !options.directories);
            Some(vec![input.clone()])
        });
        wait(ui, "import preview", |u| {
            u.read(|cx| {
                if let Some(dialog) = shell.read(cx).plugin_import.as_ref() {
                    assert_eq!(dialog.ui.error, None);
                }
            });
            u.debug_bounds(COMMIT).is_some()
        });
    };
    let no_writes = || {
        let saved = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
        assert!(!saved
            .snapshot()
            .payload
            .snippets
            .iter()
            .any(|i| i.label == "Inventory report"));
        assert!(!saved
            .snapshot()
            .payload
            .hosts
            .iter()
            .any(|h| h.hostname == "inventory.invalid"));
    };
    let asks = |ui: &mut VisualTestContext, operation: &str| {
        wait(ui, operation, |u| {
            u.debug_bounds("plugin-approve").is_some()
                && u.read(|cx| {
                    shell
                        .read(cx)
                        .plugin_prompts
                        .front()
                        .is_some_and(|p| p.asks_provider("org.example.file.reader", operation))
                })
        });
        assert!(ui.debug_bounds(COMMIT).is_none());
    };
    let ask_to_read = |ui: &mut VisualTestContext| {
        open(ui);
        scroll_click(ui, CHOOSE);
        std::fs::write(&input, "ok").unwrap();
        app.simulate_path_prompt_response(|_| Some(vec![input.clone()]));
        asks(ui, "detect");
        click(ui, "plugin-approve");
        asks(ui, "parse");
    };
    let close = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_vault_action(VaultAction::CloseModal, w, cx)
            });
            w.render_frame(cx);
        });
        wait(ui, "importer and prompts released", |u| {
            u.read(|cx| {
                let shell = shell.read(cx);
                shell.plugin_import.is_none() && shell.plugin_prompts.is_empty()
            })
        });
        no_writes();
    };
    ask_to_read(&mut ui);
    let position = ui.debug_bounds("plugin-approve").unwrap().center();
    ui.simulate_event(MouseDownEvent {
        position,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    ui.simulate_event(MouseUpEvent {
        position,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    asks(&mut ui, "parse");
    click(&mut ui, "plugin-cancel");
    wait(&mut ui, "denied full file access", |u| {
        u.debug_bounds("vault-import-plugin-error").is_some()
    });
    ui.read(|cx| {
        let s = shell.read(cx);
        let dialog = s.plugin_import.as_ref().unwrap();
        assert!(
            s.plugin_prompts.is_empty() && dialog.records.is_empty() && dialog.ui.preview.is_none()
        );
    });
    close(&mut ui);
    ask_to_read(&mut ui);
    close(&mut ui);
    ask_to_read(&mut ui);
    click(&mut ui, "plugin-approve");
    wait(&mut ui, "approved preview only", |u| {
        u.debug_bounds(COMMIT).is_some()
    });
    close(&mut ui);

    permission("allow");
    open(&mut ui);
    choose(&mut ui, "!broken");
    ui.read(|cx| {
        let dialog = shell.read(cx).plugin_import.as_ref().unwrap();
        assert!(!dialog.ui.can_commit());
        assert!(dialog.records.is_empty());
        assert_eq!(
            dialog.ui.preview.as_ref().unwrap().errors,
            ["unsupported line"]
        );
    });
    click(&mut ui, COMMIT);
    no_writes();
    click(&mut ui, BACK);
    choose(&mut ui, "ok");
    ui.read(|cx| {
        let dialog = shell.read(cx).plugin_import.as_ref().unwrap();
        assert!(dialog.ui.can_commit());
        assert_eq!(
            dialog.ui.preview.as_ref().unwrap().items,
            [
                ("host", "Inventory".into(), "inventory.invalid".into()),
                ("snippet", "Inventory report".into(), "snippet".into())
            ]
        );
    });
    no_writes();
    permission("deny");
    wait(&mut ui, "permission invalidates preview", |u| {
        u.debug_bounds("vault-import-plugin-error").is_some()
    });
    assert!(ui.debug_bounds(COMMIT).is_none());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            assert!(s.plugin_import.as_ref().unwrap().records.is_empty());
            s.handle_vault_action(VaultAction::CommitPluginImport, w, cx);
            s.handle_vault_action(VaultAction::CloseModal, w, cx);
        })
    });
    no_writes();
    permission("allow");
    ui.update(|w, cx| w.render_frame(cx));
    open(&mut ui);
    scroll_click(&mut ui, CHOOSE);
    assert!(app.did_prompt_for_paths());
    let token = ui.read(|cx| shell.read(cx).plugin_import.as_ref().unwrap().stop.clone());
    click(&mut ui, BACK);
    assert!(token.is_cancelled());
    app.simulate_path_prompt_response(|_| Some(vec![input.clone()]));
    wait(&mut ui, "old picker result discarded", |u| {
        u.debug_bounds(CHOOSE).is_some()
    });
    no_writes();
    let cycles = std::env::var("NETCATTY_IMPORT_CYCLES")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1);
    for _ in 0..cycles {
        choose(&mut ui, "ok");
        let token = ui.read(|cx| shell.read(cx).plugin_import.as_ref().unwrap().stop.clone());
        click(&mut ui, BACK);
        assert!(token.is_cancelled());
        crate::shell::ui_test_support::advance_between_actions(&mut ui);
    }
    no_writes();
    choose(&mut ui, "ok");
    click(&mut ui, COMMIT);
    ui.read(|cx| {
        let s = shell.read(cx);
        assert!(s.plugin_import.is_none() && s.vault_modal.is_none());
        assert!(s
            .vault_subpages
            .snippets
            .items
            .iter()
            .any(|i| i.name == "Inventory report" && i.code == "echo private"));
    });
    let saved = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    assert_eq!(
        saved
            .snapshot()
            .payload
            .hosts
            .iter()
            .filter(|h| h.hostname == "inventory.invalid")
            .count(),
        1
    );
    runtime
        .block_on(host.set_enabled(&plugin.id, false))
        .unwrap();
}
