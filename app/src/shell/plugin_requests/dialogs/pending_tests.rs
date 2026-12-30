//! Exercise responses that arrive between a policy/lock change and the next frame.
use super::*;
use crate::shell::ui_test_support::{click, wait, window};
use netcatty_transport::{plugin_host::CommandSelection, traits::PluginHostService};
use std::io::Write;

fn package(path: &std::path::Path, owner: &str, key: &str) {
    let command = format!("{owner}.copy");
    let manifest = json!({
        "manifestVersion":1, "name":owner.split('.').last().unwrap(), "id":owner,
        "version":"1.0.0", "publisher":"example", "displayName":owner,
        "main":{"browser":"main.js"},
        "engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
        "activationEvents":[format!("onCommand:{command}")],
        "features":{"optional":["host.interactions"]},
        "permissions":{"required":["commands"],"optional":["clipboard.write"]},
        "contributes":{
            "commands":[{"id":command,"title":"Copy test marker"}],
            "keybindings":[{"key":key,"command":command}]
        }
    });
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("netcatty.plugin.json", options).unwrap();
    writer.write_all(manifest.to_string().as_bytes()).unwrap();
    writer.start_file("main.js", options).unwrap();
    writer
        .write_all(
            br#"
export default {activate(api) {
  api.subscriptions.add(api.commands.registerCommand(api.pluginId + ".copy",
    () => api.clipboard.writeText(api.pluginId, "Copy test marker")));
}};
"#,
        )
        .unwrap();
    writer.finish().unwrap();
}

#[::core::prelude::v1::test]
fn pending_clipboard_approvals_follow_owner_revocation_and_profile_lock() {
    const A: &str = "example.first";
    const B: &str = "example.second";
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    app.background_executor.allow_parking();
    let (host, io) = ui.read(|cx| {
        let profile = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
        (
            views::controller(Some(profile), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    let mode = |owner: &str, permission: &str, choice: &str| {
        let revision = host
            .permission_snapshot(owner, "1.0.0")
            .unwrap()
            .policy_revision;
        host.set_permission_mode(owner, permission, choice, &revision)
            .unwrap();
    };
    for (owner, key) in [(A, "Ctrl+Shift+J"), (B, "Ctrl+Shift+K")] {
        let path = root.path().join(format!("{owner}.ncpkg"));
        package(&path, owner, key);
        io.block_on(host.install_ncpkg(&path)).unwrap();
        io.block_on(host.set_enabled(owner, true)).unwrap();
        mode(owner, "commands", "allow");
        mode(owner, "clipboard.write", "allow");
    }
    let start = |key: &str| {
        let binding = host
            .host_contributions("en")
            .unwrap()
            .bindings
            .into_iter()
            .find(|b| b.key == key)
            .unwrap();
        let execute = host
            .prepare_plugin_command(CommandSelection::Shortcut(
                binding,
                json!({"netcatty.surface":"keybinding"}),
            ))
            .unwrap();
        io.spawn_blocking(execute)
    };
    let preview = |ui: &mut VisualTestContext, owner: &str| {
        wait(ui, "clipboard preview", |ui| {
            ui.debug_bounds("plugin-clipboard-preview").is_some()
                && ui.read(|cx| {
                    shell
                        .read(cx)
                        .plugin_prompts
                        .front()
                        .is_some_and(|p| p.request.plugin_id == owner)
                })
        });
        ui.read(|cx| {
            let prompt = shell.read(cx).plugin_prompts.front().unwrap();
            assert_eq!(prompt.preview.as_ref().unwrap().text, owner);
            (prompt.id, prompt.preview_field())
        })
    };
    let clipboard = |ui: &mut VisualTestContext| {
        ui.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap())
    };
    ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("unchanged".into())));
    let first = start("Ctrl+Shift+J");
    let (old, field) = preview(&mut ui, A);
    let second = start("Ctrl+Shift+K");
    wait(&mut ui, "second owner queued", |ui| {
        ui.read(|cx| shell.read(cx).plugin_prompts.len() == 2)
    });
    mode(A, "clipboard.write", "deny");
    mode(A, "clipboard.write", "allow");
    let (other, _) = preview(&mut ui, B);
    assert_ne!(other, old);
    wait(&mut ui, "revoked preview released", |_| {
        field.upgrade().is_none() && first.is_finished()
    });
    assert!(io.block_on(first).unwrap().is_err());
    ui.update(|w, cx| shell.update(cx, |s, cx| s.respond_plugin_prompt(old, true, w, cx)));
    assert_eq!(clipboard(&mut ui), "unchanged");
    assert_eq!(preview(&mut ui, B).0, other);
    click(&mut ui, "plugin-approve");
    wait(&mut ui, "other owner completed", |_| second.is_finished());
    assert!(io.block_on(second).unwrap().is_ok());
    assert_eq!(clipboard(&mut ui), B);

    let fresh = start("Ctrl+Shift+J");
    let (new, field) = preview(&mut ui, A);
    assert_ne!(new, old);
    let queued = start("Ctrl+Shift+K");
    wait(&mut ui, "queued before profile lock", |ui| {
        ui.read(|cx| shell.read(cx).plugin_prompts.len() == 2)
    });
    let snapshot = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.respond_plugin_prompt(old, true, w, cx);
            assert_eq!(s.plugin_prompts.front().unwrap().id, new);
            // Model another window locking this profile before the shell
            // observer applies the new snapshot in this window.
            let snapshot = s.app_lock_runtime.update(cx, |rt, _| {
                rt.lock(AppLockReason::Manual, app_lock_runtime::now_epoch_ms())
            });
            assert!(!s.app_locked && snapshot.locked);
            s.respond_plugin_prompt(new, true, w, cx);
            snapshot
        })
    });
    assert_eq!(
        clipboard(&mut ui),
        B,
        "late approval wrote while the profile was locked"
    );
    wait(&mut ui, "locked preview released", |_| {
        field.upgrade().is_none() && fresh.is_finished()
    });
    assert!(io.block_on(fresh).unwrap().is_err());
    wait(&mut ui, "no second preview while locked", |ui| {
        queued.is_finished()
            && ui.read(|cx| shell.read(cx).plugin_prompts.is_empty())
            && ui.debug_bounds("plugin-clipboard-preview").is_none()
    });
    assert!(io.block_on(queued).unwrap().is_err());
    ui.update(|_, cx| shell.update(cx, |s, cx| s.apply_profile_lock(snapshot, cx)));
    app.quit();
}
