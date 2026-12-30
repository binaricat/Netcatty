use super::transfer_target::{exact_remote_browser, Navigation};
use super::*;
use crate::chrome::sftp::state::{make_tab, ConnectionStatus};
use crate::shell::ui_test_support::offline_window;
use netcatty_domain::models::{settings::SessionNetworkTarget, SftpFileProtocol};

#[::core::prelude::v1::test]
fn sidebar_location_requires_a_connected_remote_and_the_exact_pending_target() {
    let mut browser = make_tab(
        "tab",
        "A",
        false,
        Some("host".into()),
        "channel-b",
        "/",
        false,
    );
    let location = Navigation {
        host_id: "host".into(),
        path: Some("/srv/b".into()),
    };
    assert_eq!(location.path_for("host"), Some("/srv/b"));
    assert_eq!(location.path_for("other"), None);
    for status in [
        ConnectionStatus::Idle,
        ConnectionStatus::Connecting,
        ConnectionStatus::Failed,
    ] {
        browser.connection_status = status;
        assert!(!exact_remote_browser(&browser, "host", "channel-b"));
    }
    browser.connection_status = ConnectionStatus::Connected;
    assert!(exact_remote_browser(&browser, "host", "channel-b"));
    assert!(!exact_remote_browser(&browser, "other", "channel-b"));
    assert!(!exact_remote_browser(&browser, "host", "channel-a"));
    browser.is_local = true;
    assert!(!exact_remote_browser(&browser, "host", "channel-b"));
    browser.is_local = false;
    for invalid in ["", LOCAL_FS_KEY] {
        browser.fs_key = invalid.into();
        assert!(!exact_remote_browser(&browser, "host", invalid));
    }
    assert_eq!(
        Navigation {
            path: Some(String::new()),
            ..location
        }
        .path_for("host"),
        None
    );
}

#[::core::prelude::v1::test]
fn sidebar_session_prune_immediately_releases_closed_browsers_and_pending_locations() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            for index in 0..100 {
                let id = format!("tab-{index}");
                let key = format!("channel-{index}");
                s.sidebar_files.transfer_targets.insert(
                    id.clone(),
                    Navigation {
                        host_id: id.clone(),
                        path: Some(format!("/path/{index}")),
                    },
                );
                s.sftp_state.sidebar.tabs.push(make_tab(
                    &id,
                    &id,
                    false,
                    Some(id.clone()),
                    &key,
                    "/",
                    false,
                ));
            }
            s.sidebar_files.active = Some("tab-2".into());
            s.sftp_state.sidebar.active_tab_id = "tab-2".into();
            let keep = (97..100)
                .map(|n| format!("tab-{n}"))
                .collect::<HashSet<_>>();
            s.prune_sidebar_file_sessions(&keep, cx);
            assert!(s.sidebar_files.active.is_none());
            assert!(s.sftp_state.sidebar.active_tab_id.is_empty());
            assert_eq!(s.sftp_state.sidebar.tabs.len(), 3);
            assert_eq!(s.sidebar_files.transfer_targets.len(), 3);
            for browser in &s.sftp_state.sidebar.tabs {
                assert!(keep.contains(&browser.id));
                let location = &s.sidebar_files.transfer_targets[&browser.id];
                assert_eq!(location.host_id, browser.id);
                assert!(location.path.is_some());
            }
            s.sidebar_files.active = Some("tab-99".into());
            s.sftp_state.sidebar.active_tab_id = "tab-99".into();
            s.prune_sidebar_file_sessions(&keep, cx);
            assert_eq!(s.sidebar_files.active.as_deref(), Some("tab-99"));
            assert_eq!(s.sftp_state.sidebar.active_tab_id, "tab-99");
        })
    });
}

#[::core::prelude::v1::test]
fn sidebar_path_memory_keeps_the_last_32_accounts_promoting_reads_during_churn() {
    let endpoint = |index| FilePanelEndpoint {
        host_id: "shared".into(),
        protocol: "ssh".into(),
        target: SessionNetworkTarget {
            username: format!("user-{index}"),
            hostname: "files.example".into(),
            port: Some(22),
        },
        identity_id: None,
        sudo: None,
        file_protocol: SftpFileProtocol::Auto,
    };
    let mut paths = path_memory::EndpointPaths::default();
    for index in 0..100 {
        if index > 0 {
            assert_eq!(paths.recall(&endpoint(0)).as_deref(), Some("/path/0"));
        }
        paths.remember(&endpoint(index), &format!("/path/{index}"));
    }
    for index in 0..100 {
        let expected = (index == 0 || index >= 69).then(|| format!("/path/{index}"));
        assert_eq!(paths.recall(&endpoint(index)), expected);
    }
}
