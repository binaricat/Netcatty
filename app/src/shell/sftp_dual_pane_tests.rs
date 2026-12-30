use super::super::ui_test_support::window;
use super::*;
use crate::chrome::sftp::state::{ConnectionStatus, LOCAL_FS_KEY, SftpBookmark, make_tab};

#[::core::prelude::v1::test]
fn dual_pane_open_reloads_failed_local_and_keeps_the_matching_login() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let host = Host {
                id: "dual-login".into(),
                hostname: "127.0.0.1".into(),
                username: "fixture".into(),
                ..Default::default()
            };
            let entry = crate::runtime::vault_runtime::domain_host_to_ui(&host);
            s.insert_host_in_group(entry.clone(), "");
            let key = s.sftp_endpoint_key(&entry);
            let mut left = make_tab("dead-local", "Local", true, None, LOCAL_FS_KEY, "/", false);
            left.connection_status = ConnectionStatus::Failed;
            s.sftp_state.left.tabs = vec![left];
            s.sftp_local_loaded = true;
            let idle = make_tab("idle", "Idle", false, None, "", "/", false);
            let mut dead = make_tab(
                "dead",
                "Host",
                false,
                Some(host.id.clone()),
                &key,
                "/",
                false,
            );
            dead.connection_status = ConnectionStatus::Failed;
            let mut login = make_tab(
                "login",
                "Host",
                false,
                Some(host.id.clone()),
                &key,
                "/",
                false,
            );
            let request = uuid::Uuid::new_v4();
            login.connect_request = Some(request);
            login.connection_status = ConnectionStatus::Connecting;
            s.sftp_state.right.tabs = vec![idle, dead, login];
            s.sftp_state.right.active_tab_id = "idle".into();
            let bookmark = SftpBookmark {
                id: "private".into(),
                label: "Fixture".into(),
                path: "/fixture".into(),
                global: false,
            };
            s.sftp_state.global_bookmarks.clear();
            s.sftp_state
                .host_bookmarks
                .insert(host.id.clone(), vec![bookmark]);
            s.open_dual_pane_sftp(&host.id, w, cx);
            let left = s.sftp_state.left.active_tab().unwrap();
            assert_eq!(left.id, "dead-local");
            assert_eq!(left.connection_status, ConnectionStatus::Connected);
            let listing = left.listing_request.expect("fresh local listing");
            s.open_dual_pane_sftp(&host.id, w, cx);
            assert_eq!(
                s.sftp_state.left.active_tab().unwrap().listing_request,
                Some(listing)
            );
            assert_eq!(s.sftp_state.left.tabs.len(), 1);
            let right = &s.sftp_state.right;
            assert_eq!(right.active_tab_id, "login");
            assert_eq!(right.tabs.len(), 3);
            assert_eq!(right.active_tab().unwrap().connect_request, Some(request));
            assert_eq!(right.bookmarks[0].path, "/fixture");
        });
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn dual_pane_open_ignores_hosts_without_an_ssh_endpoint() {
    use crate::model::HostProtocol;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let active = s.active_tab_id.clone();
            let tabs = s.sftp_state.right.tabs.len();
            for protocol in [
                HostProtocol::Local,
                HostProtocol::Serial,
                HostProtocol::Vnc,
                HostProtocol::Rdp,
                HostProtocol::Plugin,
            ] {
                let id = format!("no-sftp-{}", protocol.as_str());
                let mut entry = crate::runtime::vault_runtime::domain_host_to_ui(&Host {
                    id: id.clone(),
                    ..Default::default()
                });
                entry.protocol = protocol;
                s.insert_host_in_group(entry, "");
                s.open_dual_pane_sftp(&id, w, cx);
                assert_eq!(s.active_tab_id, active);
                assert_eq!(s.sftp_state.right.tabs.len(), tabs);
            }
        });
    });
    app.quit();
}
