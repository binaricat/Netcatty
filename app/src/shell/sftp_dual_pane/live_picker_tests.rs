use super::super::ui_test_support::{click, connection_action, window};
use super::*;
use crate::chrome::sftp::SftpConnectionStatus;
use crate::runtime::vault_runtime::domain_host_to_ui;
use gpui_kit::test::TestWindowExt;

fn until(ui: &mut VisualTestContext, label: &str, check: impl Fn(&mut VisualTestContext) -> bool) {
    let end = Instant::now() + std::time::Duration::from_secs(18);
    loop {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if check(ui) {
            break;
        }
        assert!(Instant::now() < end, "timed out: {label}");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[::core::prelude::v1::test]
#[ignore = "requires the isolated SSH fixture on 127.0.0.1:22222"]
fn connected_picker_preserves_live_ssh_after_saved_endpoint_changes() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    let mut host = Host {
        id: "live-picker".into(),
        label: "Picker".into(),
        hostname: "127.0.0.1".into(),
        port: Some(22222),
        username: "testuser".into(),
        ..Default::default()
    };
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.vault_runtime
                .as_mut()
                .unwrap()
                .save_host_form_with_password(
                    host.clone(),
                    Some(std::env::var("NETCATTY_SSH_TEST_PASSWORD").unwrap()),
                )
                .unwrap();
            s.insert_host_in_group(domain_host_to_ui(&host), "");
            s.handle_vault_action(VaultAction::ActivateHost(host.id.clone()), w, cx);
        })
    });
    let save = connection_action(&mut ui, "terminal.hostKey.addAndContinue");
    until(&mut ui, "host key", |ui| ui.debug_bounds(save).is_some());
    click(&mut ui, save);
    until(&mut ui, "SSH", |ui| {
        ui.update(|_, cx| !shell.read(cx).sftp_connected_hosts(cx).is_empty())
    });
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let old_key = s.sftp_endpoint_key(&domain_host_to_ui(&host));
            host.port = Some(1);
            host.username = "other".into();
            s.vault_runtime
                .as_mut()
                .unwrap()
                .upsert_host(host.clone())
                .unwrap();
            let saved = domain_host_to_ui(&host);
            *s.ungrouped_hosts
                .iter_mut()
                .find(|e| e.id == host.id)
                .unwrap() = saved.clone();
            let live = s
                .sftp_connected_hosts(cx)
                .into_iter()
                .find(|item| item.host.id == host.id)
                .unwrap();
            assert_eq!(live.host.port, 22222);
            assert_eq!(live.host.username, "testuser");
            assert!(s
                .sftp_ssh_source_for_session(&saved, "", Some(&live.session_id), cx)
                .is_none());
            assert!(s
                .sftp_ssh_source_for_session(&live.host, "", Some("missing"), cx)
                .is_none());
            let (dial, reused, _) = s
                .sftp_ssh_source_for_session(&live.host, "", Some(&live.session_id), cx)
                .unwrap();
            assert_eq!(dial.port, 22222);
            assert!(reused.is_some(), "must reuse the selected SSH transport");
            s.select_tab(SFTP_TAB_ID.into(), w, cx);
            s.handle_sftp_action(
                SftpAction::OpenConnectedHostTab {
                    side: SftpPaneSide::Right,
                    host: live.host,
                    source_session_id: Some(live.session_id),
                },
                cx,
            );
            let tab = s.sftp_state.right.active_tab().unwrap();
            assert_eq!(
                tab.fs_key, old_key,
                "live picker must not use the edited vault endpoint"
            );
            assert_ne!(tab.fs_key, s.sftp_endpoint_key(&saved));
            assert!(matches!(s.sftp_resume_config(&tab.fs_key), Err(crate::runtime::sftp_runtime::RECONNECT_ENDPOINTS)));
        })
    });
    until(&mut ui, "SFTP", |ui| {
        ui.update(|_, cx| {
            let s = shell.read(cx);
            let tab = s.sftp_state.right.active_tab().unwrap();
            assert_ne!(
                tab.connection_status,
                SftpConnectionStatus::Failed,
                "{:?}",
                tab.error
            );
            if tab.connection_status != SftpConnectionStatus::Connected {
                return false;
            }
            let source = tab.browse_source.as_ref().unwrap();
            assert_eq!(source.config.port, 22222);
            assert_eq!(source.config.username, "testuser");
            assert!(!s
                .sftp_state
                .visible_entries_for_tab(tab, &tab.current_path)
                .is_empty());
            true
        })
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn sftp_endpoint_cache_tracks_the_actual_ssh_port_override() {
    let mut host = Host {
        id: "port".into(),
        hostname: "example.invalid".into(),
        username: "ops".into(),
        port: Some(22),
        ..Default::default()
    };
    let default_key = endpoint_key(&host);
    host.extras.insert(
        "protocols".into(),
        serde_json::json!([{"protocol":"ssh","port":22222,"enabled":true}]),
    );
    assert_ne!(default_key, endpoint_key(&host));
    assert_eq!(
        endpoint_key(&host),
        endpoint_key_for(&host, &host.hostname, &host.username, 22222)
    );
}
