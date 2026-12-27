use super::*;
use crate::chrome::settings::sync_overview::{header, set_pending};
use crate::runtime::cloud_connections::{self, Connection};
use std::time::Duration;

#[::core::prelude::v1::test]
fn external_restore_records_only_healthy_local_policy() {
    crate::upgrade_startup::isolated_health_case(|| {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            let now = Instant::now();
            s.sync_runtime.try_lock().unwrap().unlock_master_key("synthetic only").unwrap();
            s.pending_sync.capture_actions = Some(Vec::new());
            let open = || SettingsRuntime::open_in_dir(root.path().into()).unwrap();
            let mut peer = open();
            peer.update_local_ui("netcatty_ai_external_mcp_mode_v1", |v: &mut String| {
                *v = "persistent".into();
            }).unwrap();
            peer.update_settings(|p| {
                p.external_mcp_enabled = true;
                p.ai.extras.insert("defaultAgentId".into(), serde_json::json!("codex"));
                p.ai.extras.insert("agentModelMap".into(), serde_json::json!({"codex":"old"}));
                p.extras.insert("syncPrefs".into(), serde_json::json!({"autoSyncEnabled":true}));
            }).unwrap();
            let vault = s.vault_runtime.as_ref().unwrap();
            cloud_connections::remember(&mut peer, vault, "webdav", &serde_json::json!({}), Connection::default()).unwrap();
            let path = vault.create_local_backup("manual").unwrap().unwrap();
            let starts = std::cell::Cell::new(0);
            let probe = || open().restore_external_mcp(|_| {
                starts.set(starts.get() + 1);
                Ok(())
            }).unwrap();
            probe();
            s.tick_at(now, 1000, cx, || panic!("consumed online edge before health"));
            assert_eq!(starts.get(), 0);
            assert!(s.pending_sync.capture_actions.as_ref().unwrap().is_empty());
            crate::upgrade_startup::commit_or_exit(|| Ok(()), || panic!("commit"));
            probe();
            s.tick_at(now, 1000, cx, || false);
            assert_eq!(starts.get(), 1);
            assert_eq!(s.pending_sync.capture_actions.as_deref(), Some(&[Tick::Inspect][..]));

            let vault = s.vault_runtime.as_mut().unwrap();
            cloud_connections::disconnect(&mut peer, vault, "webdav").unwrap();
            peer.update_settings(|p| {
                p.external_mcp_enabled = false;
                p.ai.extras.remove("defaultAgentId");
                p.ai.extras.remove("agentModelMap");
            }).unwrap();
            for success in [false, true] {
                let result = s.vault_runtime.as_mut().unwrap().restore_selected_backup(
                    &path, (!success).then_some([0; 32]),
                );
                assert_eq!(result.is_ok(), success, "{result:?}");
                probe();
                assert!(cloud_connections::list(&open()).is_empty());
                s.tick_at(now + Duration::from_secs(600), 601000, cx, || false);
                assert_eq!(starts.get(), 1);
                assert_eq!(s.pending_sync.capture_actions.as_deref(), Some(&[Tick::Inspect][..]));
            }
        }));
    });
}

#[::core::prelude::v1::test]
fn disconnect_last_provider_cancels_pending_edits_even_with_auto_off() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let now = Instant::now();
            s.sync_runtime
                .try_lock()
                .unwrap()
                .unlock_master_key("pending fixture")
                .unwrap();
            let mut peer = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
            let connect = |s: &NetcattyShell, peer: &mut SettingsRuntime| {
                cloud_connections::remember(
                    peer,
                    s.vault_runtime.as_ref().unwrap(),
                    "webdav",
                    &serde_json::json!({}),
                    Connection::default(),
                )
                .unwrap();
            };
            connect(s, &mut peer);
            s.pending_sync.capture_actions = Some(Vec::new());
            s.tick_auto_sync(now, cx);
            assert_eq!(s.pending_sync.due, Some(now + Duration::from_millis(200)));
            set_pending(&peer, true, cx);
            cloud_connections::disconnect(&mut peer, s.vault_runtime.as_ref().unwrap(), "webdav")
                .unwrap();
            s.tick_auto_sync(now + Duration::from_millis(10), cx);
            assert!(!header(Some(&peer), None, cx).pending_edits);
            assert!(s.pending_sync.input.is_none() && s.pending_sync.due.is_none());
            connect(s, &mut peer);
            s.tick_auto_sync(now + Duration::from_millis(20), cx);
            assert_eq!(s.pending_sync.due, Some(now + Duration::from_millis(220)));
        })
    });
}

#[::core::prelude::v1::test]
fn restore_lease_expires_without_another_settings_write() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let now = Instant::now();
            s.sync_runtime
                .try_lock()
                .unwrap()
                .unlock_master_key("restore fixture")
                .unwrap();
            let mut peer = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
            let set = |peer: &mut SettingsRuntime, deadline: i64| {
                peer.update_settings(|settings| {
                    settings
                        .extras
                        .insert("vaultRestoreInProgressUntil".into(), deadline.into());
                    settings
                        .extras
                        .insert("syncConfig".into(), serde_json::json!({"autoSync":true}));
                })
                .unwrap();
            };
            cloud_connections::remember(
                &mut peer,
                s.vault_runtime.as_ref().unwrap(),
                "webdav",
                &serde_json::json!({}),
                Connection::default(),
            )
            .unwrap();
            set(&mut peer, 2100);
            s.pending_sync.capture_actions = Some(Vec::new());
            s.tick_at(now, 2000, cx, || true);
            assert!(s.auto_sync_prefs.as_ref().unwrap().auto);
            assert_eq!(s.pending_sync.capture_actions.as_ref().unwrap().len(), 0);
            let mut stale = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
            set(&mut peer, 2200);
            stale.clear_expired_restore(2100);
            assert_eq!(stale.active_restore_deadline(2100), Some(2200));
            s.tick_at(now, 2100, cx, || true);
            assert_eq!(s.pending_sync.capture_actions.as_ref().unwrap().len(), 0);
            s.tick_at(now, 2200, cx, || false);
            assert_eq!(
                s.pending_sync.capture_actions.as_deref(),
                Some(&[Tick::Inspect][..])
            );
            let reopened = || SettingsRuntime::open_in_dir(root.path().into()).unwrap();
            assert!(
                !reopened()
                    .settings()
                    .extras
                    .contains_key("vaultRestoreInProgressUntil")
            );
            set(&mut peer, 602201);
            peer.update_settings(|settings| {
                settings.extras.insert(
                    "syncPrefs".into(),
                    serde_json::json!({"autoSyncEnabled":false}),
                );
            })
            .unwrap();
            s.tick_at(now, 2200, cx, || false);
            assert!(
                !reopened()
                    .settings()
                    .extras
                    .contains_key("vaultRestoreInProgressUntil")
            );
            assert!(!s.auto_sync_prefs.as_ref().unwrap().auto);
        })
    });
}

#[::core::prelude::v1::test]
fn pending_edits_survive_peer_progress_and_failure_until_success() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    ui.update(|_, cx| {
        let mut peer = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
        cloud_connections::remember(
            &mut peer,
            shell.read(cx).vault_runtime.as_ref().unwrap(),
            "webdav",
            &serde_json::json!({}),
            Connection {
                name: "WebDAV".into(),
                last_version: Some(7),
                ..Default::default()
            },
        )
        .unwrap();
        let original = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
        set_pending(&original, true, cx);
        publish_profile(&peer, 7, true, None, &[], cx);
        let busy = header(Some(&original), None, cx);
        assert!(busy.is_syncing && busy.has_pending());
        publish_profile(&peer, 7, false, Some("offline".into()), &["webdav"], cx);
        let failed = header(Some(&original), None, cx);
        assert!(failed.has_pending() && failed.error_message.is_some());
        publish_profile(&peer, 7, false, None, &[], cx);
        assert!(!header(Some(&original), None, cx).has_pending());
    });
}

#[::core::prelude::v1::test]
fn online_inspection_during_edit_debounce_keeps_the_original_deadline() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let now = Instant::now();
            s.sync_runtime.try_lock().unwrap().unlock_master_key("online fixture").unwrap();
            s.auto_sync_prefs = Some(Preferences {
                restore_until: None,
                modified: s.settings_runtime.as_ref().unwrap().settings_modified(),
                connected: true,
                auto: true,
                minutes: 5,
                portable: None,
                portable_changed: None,
            });
            s.pending_sync.capture_actions = Some(Vec::new());
            s.tick_auto_sync(now, cx);
            let changed = now + Duration::from_secs(1);
            let stamp = s.vault_runtime.as_ref().unwrap().vault_modified().unwrap_or(std::time::UNIX_EPOCH);
            s.auto_sync_prefs.as_mut().unwrap().portable_changed = Some(stamp + Duration::from_secs(1));
            s.tick_auto_sync(changed, cx);
            // Exercise only the upload timer. A concurrent indicator hash job
            // would contend for the runtime lock between these synthetic ticks.
            s.pending_sync.due = None;
            s.tick_with_online(changed + Duration::from_secs(1), cx, || true);
            s.tick_auto_sync(changed + Duration::from_millis(2999), cx);
            assert_eq!(s.pending_sync.capture_actions.as_deref(), Some(&[Tick::Inspect; 2][..]));
            s.tick_auto_sync(changed + Duration::from_secs(3), cx);
            assert_eq!(
                s.pending_sync.capture_actions.as_deref(),
                Some(&[Tick::Inspect, Tick::Inspect, Tick::Edits][..])
            );
        })
    });
}
