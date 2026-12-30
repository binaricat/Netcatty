use super::*;
use crate::chrome::settings::SettingsWindowView;
use crate::runtime::{
    cloud_connections::{self, SyncProviderCredentials},
    plugin_host_views,
};
use crate::shell::ui_test_support::scroll_click;

fn wait(
    ui: &mut VisualTestContext,
    label: &str,
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let start = std::time::Instant::now();
    loop {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if done(ui) {
            eprintln!("finished {label} in {:?}", start.elapsed());
            return;
        }
        assert!(start.elapsed().as_secs() < 75, "timed out: {label}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}
use netcatty_transport::traits::PluginHostService;
use std::io::Write;

const OWNER: &str = "example.offline";
const SERVICE: &str = "example.offline.store";
const CONNECT: &str = "sync-provider-connect-example.offline.store";
const DISCONNECT: &str = "sync-provider-disconnect-example.offline.store";
const INPUT: &str = "settings.sync.plugin.configuration";

fn package(path: &std::path::Path) {
    if let Some(source) = std::env::var_os("NETCATTY_TEST_CLOUD_NCPKG") {
        std::fs::copy(source, path).unwrap();
        return;
    }
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let mut manifest: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../crates/netcatty-transport/src/sync/plugin/tests/netcatty.plugin.json"
    ))
    .unwrap();
    manifest["engines"]["api"] = serde_json::json!(">=0.2.0 <0.3.0");
    for (name, data) in [
        ("netcatty.plugin.json", manifest.to_string()),
        (
            "store.js",
            include_str!("../../../../crates/netcatty-transport/src/sync/plugin/tests/store.js")
                .to_owned(),
        ),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(data.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

#[::core::prelude::v1::test]
fn installed_sync_provider_shares_cloud_settings_and_vault() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("offline.ncpkg");
    package(&path);
    let (app, shell, mut main) = window(root.path());
    app.background_executor.allow_parking();
    let (host, io) = main.read(|cx| {
        let dir = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
        (
            plugin_host_views::controller(Some(dir), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    io.block_on(host.install_ncpkg(&path)).unwrap();
    io.block_on(host.set_enabled(OWNER, true)).unwrap();
    for permission in ["provider.sync", "storage", "secrets"] {
        let rev = host
            .permission_snapshot(OWNER, "1.0.0")
            .unwrap()
            .policy_revision;
        host.set_permission_mode(
            OWNER,
            permission,
            if permission == "provider.sync" {
                "ask"
            } else {
                "allow"
            },
            &rev,
        )
        .unwrap();
    }
    assert_eq!(host.providers("sync", "en").unwrap().len(), 1);
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let view = main.update(|_, cx| {
        handle
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<SettingsWindowView>()
                    .unwrap()
            })
            .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-sync");
    click(&mut ui, "sync-setup-start");
    wait_for_control(&mut ui, "sync-master-ack-box");
    credentials(&mut ui, "offline cloud fixture", "offline cloud fixture");
    click(&mut ui, "sync-master-ack-box");
    click(&mut ui, "sync-toggle-master-key");
    wait_for_control(&mut ui, "sync-change-master-key");
    wait_for_control(&mut ui, CONNECT);
    // The unlock notice overlaps the final provider at 980 × 720. Let its
    // actual timer fire before clicking the underlying Connect button.
    ui.run_until_parked();
    ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(3100));
    ui.run_until_parked();
    let saved =
        || cloud_connections::list(&SettingsRuntime::open_in_dir(root.path().into()).unwrap());
    let entry = |ui: &mut VisualTestContext| {
        ui.read(|cx| {
            view.read(cx)
                .state
                .sync_providers
                .iter()
                .find(|p| p.id == SERVICE)
                .cloned()
                .unwrap()
        })
    };
    let input = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| UiInputRegistry::value(w.window_handle().window_id(), INPUT, cx))
    };
    let configure = |ui: &mut VisualTestContext, value: &str| {
        ui.update(|w, cx| UiInputRegistry::set_value(INPUT, value, w, cx));
        click(ui, "sync-plugin-submit");
        wait(ui, "provider operation", |ui| !entry(ui).busy);
    };
    let cycles = std::env::var("NETCATTY_CLOUD_CYCLES")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, 100);
    for _ in 0..cycles {
        scroll_click(&mut ui, CONNECT);
        wait_for_control(&mut ui, "sync-plugin-submit");
        ui.update(|w, cx| {
            assert!(UiInputRegistry::contains(
                w.window_handle().window_id(),
                INPUT,
                cx
            ));
            UiInputRegistry::set_value(INPUT, "discard me", w, cx);
        });
        click(&mut ui, "sync-plugin-cancel");
        ui.update(|w, cx| {
            assert!(!UiInputRegistry::contains(
                w.window_handle().window_id(),
                INPUT,
                cx
            ))
        });
    }
    eprintln!("cleared {cycles} canceled dialogs");
    scroll_click(&mut ui, CONNECT);
    wait_for_control(&mut ui, "sync-plugin-submit");
    configure(&mut ui, "{");
    assert!(entry(&mut ui).last_error.is_some());
    assert!(saved().is_empty());
    click(&mut ui, "sync-plugin-cancel");
    assert!(input(&mut ui).is_empty());
    scroll_click(&mut ui, CONNECT);
    for bad in [r#"{"user":"offline"}"#, r#"{"user":"offline","token":"x"}"#] {
        configure(&mut ui, bad);
        assert!(entry(&mut ui).last_error.is_some());
        assert!(saved().is_empty());
    }
    let submit = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            w.activate_window();
            UiInputRegistry::set_value(
                INPUT,
                r#"{"user":"offline","token":"private-fixture-2345"}"#,
                w,
                cx,
            );
        });
        click(ui, "sync-plugin-submit");
    };
    submit(&mut ui);
    wait_for_control(&mut main, "plugin-cancel");
    assert!(entry(&mut ui).busy);
    click(&mut main, "plugin-cancel");
    wait(&mut ui, "denied approval", |ui| !entry(ui).busy);
    assert!(entry(&mut ui).last_error.is_some());
    assert!(saved().is_empty());
    submit(&mut ui);
    wait_for_control(&mut main, "plugin-cancel");
    click(&mut ui, "sync-plugin-cancel");
    wait_until_missing(&mut main, "plugin-cancel");
    assert!(saved().is_empty());
    assert!(input(&mut ui).is_empty());
    scroll_click(&mut ui, CONNECT);
    submit(&mut ui);
    for _ in 0..2 {
        wait_for_control(&mut main, "plugin-approve");
        click(&mut main, "plugin-approve");
    }
    wait(&mut ui, "approved connect", |ui| !entry(ui).busy);
    let row = entry(&mut ui);
    assert!(row.connected, "{:?}", row.last_error);
    assert_eq!(row.account.as_deref(), Some("Demo"));
    assert!(input(&mut ui).is_empty());
    let rev = host
        .permission_snapshot(OWNER, "1.0.0")
        .unwrap()
        .policy_revision;
    // A policy change invalidates the open form. Check cleanup before
    // starting the next edit against the newly discovered provider.
    scroll_click(&mut ui, CONNECT);
    wait_for_control(&mut ui, "sync-plugin-submit");
    ui.update(|w, cx| UiInputRegistry::set_value(INPUT, "old draft", w, cx));
    host.set_permission_mode(OWNER, "provider.sync", "allow", &rev)
        .unwrap();
    wait_until_missing(&mut ui, "sync-plugin-submit");
    assert!(input(&mut ui).is_empty());
    let slot = saved()[SERVICE].credential_slot.clone();
    ui.update(|_, cx| {
        view.update(cx, |v, _| {
            let vault = v.vault_runtime.as_mut().unwrap();
            let creds = vault
                .cloud_credentials::<SyncProviderCredentials>(&slot)
                .unwrap()
                .unwrap();
            let cfg = creds.plugin.unwrap();
            assert_eq!(cfg.owner, OWNER);
            assert_eq!(cfg.configuration, serde_json::json!({"user":"offline"}));
            assert_eq!(cfg.credential.unwrap()["kind"], "secret");
            let mut payload = vault.portable_payload().unwrap();
            payload.custom_groups.push("private-group-in-vault".into());
            vault.replace_payload(payload).unwrap();
        });
    });
    scroll_click(&mut ui, CONNECT);
    wait_for_control(&mut ui, "sync-plugin-submit");
    assert!(!input(&mut ui).contains("private-fixture"));
    assert!(!input(&mut ui).contains("old draft"));
    configure(&mut ui, r#"{"user":false}"#);
    assert!(entry(&mut ui).last_error.is_some());
    assert_eq!(saved()[SERVICE].credential_slot, slot);
    click(&mut ui, "sync-plugin-cancel");
    scroll_click(&mut ui, "sync-subtab-seg-status");
    scroll_click(&mut ui, "sync-now-btn");
    eprintln!("requested sync, busy={}", entry(&mut ui).busy);
    wait(&mut ui, "sync completion", |ui| !entry(ui).busy);
    assert!(
        saved()[SERVICE].last_version.is_some(),
        "{:?}",
        entry(&mut ui).last_error
    );
    scroll_click(&mut ui, "sync-change-master-key");
    wait_for_control(&mut ui, "sync-change-submit");
    ui.update(|w, cx| {
        UiInputRegistry::set_value(
            "settings.sync.rotate.current",
            "offline cloud fixture",
            w,
            cx,
        );
        for key in ["settings.sync.rotate.new", "settings.sync.rotate.confirm"] {
            UiInputRegistry::set_value(key, "updated offline fixture", w, cx);
        }
        w.render_frame(cx);
    });
    click(&mut ui, "sync-change-submit");
    wait(&mut ui, "key rotation", |ui| {
        assert!(
            ui.debug_bounds("sync-change-error").is_none(),
            "rotation failed"
        );
        ui.debug_bounds("sync-change-submit").is_none()
    });
    let legacy_slot = saved()[SERVICE].credential_slot.clone();
    scroll_click(&mut ui, "sync-convergent");
    wait_for_control(&mut ui, "sync-replica-preview");
    scroll_click(&mut ui, "sync-replica-confirm");
    wait(&mut ui, "convergent synchronization", |ui| {
        ui.read(|cx| view.read(cx).state.sync_convergent_enabled)
    });
    assert_ne!(
        saved()[SERVICE].credential_slot,
        legacy_slot,
        "{}",
        ui.read(|cx| view.read(cx).state.sync_last_status.clone())
    );
    assert!(
        entry(&mut ui).last_error.is_none(),
        "{:?}",
        entry(&mut ui).last_error
    );
    // Run the same edit tick as a background sync using a reopened profile.
    let (runtime, mut vault) = ui.read(|cx| {
        let settings = view.read(cx);
        (
            settings.sync_runtime.clone(),
            settings.vault_runtime.as_ref().unwrap().reopen().unwrap(),
        )
    });
    let mut settings = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    let mut payload = vault.portable_payload().unwrap();
    payload.custom_groups.push("background-edit".into());
    vault.replace_payload(payload).unwrap();
    let previous = saved()[SERVICE].last_version.unwrap();
    io.block_on(async {
        let mut sync = runtime.lock().await;
        sync.plugin_host = std::sync::Arc::downgrade(&host);
        let mut progress = crate::runtime::sync_runtime::ProfileProgress::default();
        sync.sync_profile(
            &mut vault,
            &mut settings,
            &mut progress,
            Some(netcatty_sync_core::Tick::Edits),
        )
        .await
        .unwrap();
        assert_eq!(progress.checked.get(SERVICE), Some(&None));
    });
    assert!(saved()[SERVICE].last_version.unwrap() > previous);
    eprintln!("automatic edit synchronized");
    scroll_click(&mut ui, "sync-subtab-seg-providers");
    scroll_click(&mut ui, DISCONNECT);
    wait_for_control(&mut ui, "sync-disconnect-confirm");
    io.block_on(host.set_enabled(OWNER, false)).unwrap();
    wait_until_missing(&mut ui, "sync-disconnect-confirm");
    wait(&mut ui, "disabled provider", |ui| {
        entry(ui).subtitle.contains("unavailable")
    });
    assert!(entry(&mut ui).connected);
    let disconnect = ui.debug_bounds(DISCONNECT).unwrap();
    assert!(disconnect.right() <= ui.update(|w, _| w.viewport_size().width));
    let slot = saved()[SERVICE].credential_slot.clone();
    scroll_click(&mut ui, DISCONNECT);
    click(&mut ui, "sync-disconnect-cancel");
    assert!(entry(&mut ui).connected);
    assert_eq!(saved()[SERVICE].credential_slot, slot);
    scroll_click(&mut ui, DISCONNECT);
    click(&mut ui, "sync-disconnect-confirm");
    wait(&mut ui, "disconnect completion", |ui| !entry(ui).busy);
    assert!(!entry(&mut ui).connected, "{:?}", entry(&mut ui).last_error);
    assert!(saved().is_empty());
    eprintln!("plugin sync: invalid input, cancel, secret separation, rejected edit, encrypted sync, replica, disable, logout");
}
