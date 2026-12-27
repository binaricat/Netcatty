use super::*;
use crate::runtime::sftp_runtime::pause_tests::Target;
use netcatty_transport::sftp::LocalFsSession;

#[tokio::test]
async fn sidebar_closed_sftp_subsystem_fails_only_the_original_listing() {
    let root = tempfile::tempdir().unwrap();
    let ctrl = LiveSftpController::with_local_home(root.path().into());
    let key = "host:fixture#sidebar=terminal";
    Target::default().connect(&ctrl, key).await;
    let files = ctrl.session(key).unwrap();
    let ssh = files.ssh_connection().unwrap();
    let owner = Arc::downgrade(&files);
    let request = Arc::downgrade(&ctrl.session(key).unwrap());
    files.close().await.unwrap();
    assert!(!ssh.is_disconnected());
    let error = LiveSftpController::read_listing("/", files.clone())
        .await
        .unwrap_err();
    assert!(listing_lost_session(&error));
    assert!(failed_listing_is_current(
        &ctrl,
        key,
        Some(&owner),
        Some(&request)
    ));

    // A reply can arrive after the same filesystem key has already reopened.
    let replacement: Arc<dyn SftpSession> = Arc::new(LocalFsSession::new(Some(root.path().into())));
    ctrl.register_session(key, "new", replacement.clone());
    let fresh = Arc::downgrade(&replacement);
    assert!(!failed_listing_is_current(
        &ctrl,
        key,
        Some(&owner),
        Some(&request)
    ));
    assert!(!failed_listing_is_current(
        &ctrl,
        key,
        Some(&fresh),
        Some(&request)
    ));
    assert!(!failed_listing_is_current(
        &ctrl,
        key,
        Some(&owner),
        Some(&fresh)
    ));
    assert!(Arc::ptr_eq(&ctrl.session(key).unwrap(), &replacement));

    let local = Arc::downgrade(&ctrl.session(LOCAL_FS_KEY).unwrap());
    assert!(!failed_listing_is_current(
        &ctrl,
        LOCAL_FS_KEY,
        Some(&local),
        Some(&local)
    ));
}

#[::core::prelude::v1::test]
fn sidebar_path_errors_and_superseded_requests_keep_the_login() {
    for error in [
        TransportError::NotFound("channel closed".into()),
        TransportError::PermissionDenied("session lost".into()),
        TransportError::Io("not a directory".into()),
        TransportError::Cancelled,
    ] {
        assert!(!listing_lost_session(&error));
    }
    for error in [
        TransportError::Io("SFTP channel closed during readdir".into()),
        TransportError::Io("SFTP connection lost".into()),
        TransportError::Timeout("SFTP request timed out".into()),
    ] {
        assert!(listing_lost_session(&error));
    }
}
