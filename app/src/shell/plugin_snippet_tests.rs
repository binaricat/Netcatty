//! Invoke a separately installable plugin through the real command dispatcher,
//! then use the ordinary vault page to inspect its writes.
use super::ui_test_support::{advance_between_actions, click, wait, window};
use super::*;
use crate::runtime::plugin_host_views;
use gpui_kit::test::TestWindowExt;
use netcatty_transport::{plugin_host::CommandSelection, traits::PluginHostService};
use serde_json::{json, Value};
use std::io::Write;

const OWNER: &str = "example.snippets";

fn package(path: &std::path::Path) {
    if let Some(source) = std::env::var_os("NETCATTY_TEST_SNIPPET_NCPKG") {
        std::fs::copy(source, path).unwrap();
        return;
    }
    let mut archive = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let mut manifest: Value = serde_json::from_str(include_str!(
        "../../../crates/netcatty-transport/src/plugin_host/qjs/snippets/fixture/netcatty.plugin.json"
    )).unwrap();
    manifest["engines"]["api"] = json!(">=0.2.0 <0.3.0");
    for (name, contents) in [
        ("netcatty.plugin.json", manifest.to_string()),
        (
            "main.js",
            include_str!(
                "../../../crates/netcatty-transport/src/plugin_host/qjs/snippets/fixture/main.js"
            )
            .to_owned(),
        ),
    ] {
        archive
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        archive.write_all(contents.as_bytes()).unwrap();
    }
    archive.finish().unwrap();
}

#[::core::prelude::v1::test]
fn snippet_commands_use_vault_approvals_and_release_pending_requests() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("snippets.ncpkg");
    package(&path);
    let (app, shell, mut ui) = window(dir.path());
    app.background_executor.allow_parking();
    let (host, io) = ui.read(|cx| {
        let root = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
        (
            plugin_host_views::controller(Some(root), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    io.block_on(host.install_ncpkg(&path)).unwrap();
    io.block_on(host.set_enabled(OWNER, true)).unwrap();
    let mode = |permission: &str, choice: &str| {
        let revision = host
            .permission_snapshot(OWNER, "1.0.0")
            .unwrap()
            .policy_revision;
        host.set_permission_mode(OWNER, permission, choice, &revision)
            .unwrap();
    };
    mode("commands", "allow");
    mode("snippets.read", "ask");
    mode("snippets.write", "ask");
    let start = |key: &str| {
        let binding = host
            .host_contributions("en")
            .unwrap()
            .bindings
            .into_iter()
            .find(|b| b.key == key)
            .expect("installed shortcut");
        let execute = host
            .prepare_plugin_command(CommandSelection::Shortcut(
                binding,
                json!({"netcatty.surface":"keybinding"}),
            ))
            .unwrap();
        io.spawn_blocking(execute)
    };
    let ready = |ui: &mut VisualTestContext, method: &str| {
        wait(ui, method, |u| {
            u.read(|cx| {
                shell
                    .read(cx)
                    .plugin_prompts
                    .front()
                    .is_some_and(|p| p.asks_snippet(method))
            })
        });
        assert!(ui.debug_bounds("plugin-approve").is_some());
    };
    let invoke =
        |ui: &mut VisualTestContext, key: &str, method: &str, answer: Option<&'static str>| {
            let operation = start(key);
            if let Some(button) = answer {
                ready(ui, method);
                click(ui, button);
            }
            wait(ui, "completed snippet request", |_| operation.is_finished());
            assert!(ui.read(|cx| shell.read(cx).plugin_prompts.is_empty()));
            io.block_on(operation).unwrap()
        };
    let disk = || {
        VaultRuntime::open_in_dir(dir.path().into(), true)
            .unwrap()
            .payload()
            .snippets
            .clone()
    };
    // A fresh profile can contain the app's starter snippets. A denied
    // operation must preserve the whole library, including these defaults.
    let initial = disk();
    assert!(initial.iter().all(|s| s.id != "fixture-note"));
    let assert_library = |expected: Option<&str>| {
        let mut current = disk();
        let item = current
            .iter()
            .position(|s| s.id == "fixture-note")
            .map(|i| current.remove(i));
        assert_eq!(item.as_ref().map(|x| x.command.as_str()), expected);
        assert_eq!(current, initial);
    };
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "vault-nav-snippets");
    let approve = Some("plugin-approve");
    let reject = Some("plugin-cancel");
    assert!(invoke(&mut ui, "Ctrl+Shift+J", "snippets.save", reject).is_err());
    assert_library(None);
    let saved = invoke(&mut ui, "Ctrl+Shift+J", "snippets.save", approve).unwrap();
    assert_eq!(saved["snippet"]["label"], "初次保存");
    assert_library(Some("echo sample"));
    wait(&mut ui, "live vault card", |u| {
        u.debug_bounds("snip-item-fixture-note").is_some()
    });
    assert!(invoke(&mut ui, "Ctrl+Shift+G", "snippets.get", reject).is_err());
    let read = invoke(&mut ui, "Ctrl+Shift+G", "snippets.get", approve).unwrap();
    assert_eq!(read["snippet"], saved["snippet"]);
    let updated = invoke(&mut ui, "Ctrl+Shift+K", "snippets.save", approve).unwrap();
    assert_eq!(updated["snippet"]["command"], "echo revised");
    assert_eq!(updated["snippet"]["tags"], json!(["lab"]));
    assert_eq!(updated["snippet"]["shortcut"], "demo");
    let listed = invoke(&mut ui, "Ctrl+Shift+L", "snippets.list", approve).unwrap();
    assert_eq!(listed["snippets"], json!([updated["snippet"]]));
    assert_library(Some("echo revised"));
    assert!(invoke(&mut ui, "Ctrl+Shift+D", "snippets.delete", reject).is_err());
    assert_library(Some("echo revised"));
    let pending = start("Ctrl+Shift+D");
    ready(&mut ui, "snippets.delete");
    io.block_on(host.set_enabled(OWNER, false)).unwrap();
    wait(&mut ui, "withdrawn confirmation", |u| {
        pending.is_finished() && u.read(|cx| shell.read(cx).plugin_prompts.is_empty())
    });
    assert!(io.block_on(pending).unwrap().is_err());
    assert_library(Some("echo revised"));
    io.block_on(host.set_enabled(OWNER, true)).unwrap();
    mode("commands", "allow");
    mode("snippets.write", "ask");
    mode("snippets.read", "deny");
    assert!(invoke(&mut ui, "Ctrl+Shift+G", "snippets.get", None).is_err());
    let deleted = invoke(&mut ui, "Ctrl+Shift+D", "snippets.delete", approve).unwrap();
    assert_eq!(deleted, json!({"deleted":true}));
    if let Some(path) = std::env::var_os("NETCATTY_SNIPPET_EXPECTED") {
        let expected: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(json!([saved, read, updated, listed, deleted]), expected);
        eprintln!("all five results match the Electron vault");
    }
    wait(&mut ui, "removed vault card", |u| {
        u.debug_bounds("snip-item-fixture-note").is_none()
    });
    assert_library(None);
    let cycles = std::env::var("NETCATTY_SNIPPET_CYCLES")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, 100);
    for _ in 0..cycles {
        assert!(invoke(&mut ui, "Ctrl+Shift+J", "snippets.save", reject).is_err());
        advance_between_actions(&mut ui);
    }
    assert_library(None);

    // An unanswered approval must die with the original installation. A new
    // copy with the same ID and shortcut must obtain an independent decision.
    let pending = start("Ctrl+Shift+J");
    ready(&mut ui, "snippets.save");
    io.block_on(host.uninstall_package(OWNER, true)).unwrap();
    wait(&mut ui, "uninstalled snippet request", |u| {
        pending.is_finished()
            && u.read(|cx| shell.read(cx).plugin_prompts.is_empty())
            && u.debug_bounds("plugin-approve").is_none()
    });
    assert!(io.block_on(pending).unwrap().is_err());
    assert!(host.permission_snapshot(OWNER, "1.0.0").is_err());
    assert!(host.host_contributions("en").unwrap().bindings.is_empty());
    assert_library(None);
    io.block_on(host.install_ncpkg(&path)).unwrap();
    io.block_on(host.set_enabled(OWNER, true)).unwrap();
    mode("commands", "allow");
    mode("snippets.write", "ask");
    assert!(invoke(&mut ui, "Ctrl+Shift+J", "snippets.save", reject).is_err());
    assert_library(None);
    invoke(&mut ui, "Ctrl+Shift+J", "snippets.save", approve).unwrap();
    let stale = start("Ctrl+Shift+D");
    ready(&mut ui, "snippets.delete");
    {
        // Another application window saves a revision while the original
        // plugin is waiting for a decision. It must not inherit that prompt.
        let (second_app, second, mut other) = window(dir.path());
        second_app.background_executor.allow_parking();
        other.update(|w, cx| w.render_frame(cx));
        click(&mut other, "vault-nav-snippets");
        wait(&mut other, "second window reads snippet", |u| {
            u.debug_bounds("snip-item-fixture-note").is_some()
        });
        assert!(other.debug_bounds("plugin-approve").is_none());
        other.update(|_, cx| {
            second.update(cx, |window, cx| {
                let vault = window.vault_runtime.as_mut().unwrap();
                let mut row = vault
                    .payload()
                    .snippets
                    .iter()
                    .find(|s| s.id == "fixture-note")
                    .unwrap()
                    .clone();
                row.command = "echo second-window".into();
                vault.save_quick_script(row, false).unwrap();
                cx.notify();
            })
        });
        assert_library(Some("echo second-window"));
        click(&mut ui, "plugin-approve");
        wait(&mut ui, "stale deletion rejected", |_| stale.is_finished());
        assert!(io.block_on(stale).unwrap().is_err());
        assert_library(Some("echo second-window"));
        assert!(ui.read(|cx| shell.read(cx).plugin_prompts.is_empty()));
        second_app.quit();
    }
    eprintln!("stale approval preserved the other window's saved revision");
    io.block_on(host.uninstall_package(OWNER, true)).unwrap();
    assert!(host.host_contributions("en").unwrap().bindings.is_empty());
    eprintln!("snippet create, edit, list, read, delete, disable, denied read, uninstall, reinstall and {cycles} cancellations passed");
}
