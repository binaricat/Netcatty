use crate::runtime::sftp_runtime::LiveSftpController;
use netcatty_transport::{traits::SftpSession, types::TransportError};
use std::{sync::Arc, time::Duration};

pub(super) async fn write_once(
    ctrl: &LiveSftpController,
    key: &str,
    files: Arc<dyn SftpSession>,
    path: &str,
    content: &str,
    encoding: &str,
) -> Result<u64, TransportError> {
    let result = ctrl
        .write_editor_session(key, files.clone(), path, content, encoding)
        .await;
    if result.is_err() && key != crate::chrome::sftp::state::LOCAL_FS_KEY {
        // The SSH transport can survive a dead SFTP subsystem. Probe the exact
        // handle, preserving it on timeout. Only a new user save may reconnect
        // and write again, since the previous write may already have landed.
        let _ = tokio::time::timeout(
            Duration::from_secs(3),
            ctrl.check_session_handle(key, &files),
        )
        .await;
    }
    result
}

#[cfg(test)]
mod tests;
