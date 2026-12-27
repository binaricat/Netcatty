use crate::{ssh::SshClientConnection, TransportError};
use russh::{client::Msg, Channel, ChannelMsg};
use std::time::Duration;
use zeroize::Zeroizing;

pub(super) async fn open(
    connection: &SshClientConnection,
    mut password: Option<Zeroizing<String>>,
) -> Result<Channel<Msg>, TransportError> {
    let id = uuid::Uuid::new_v4().simple();
    let prompt = format!("NetcattyPassword-{id}:");
    let ready = format!("NetcattySftp-{id}:");
    // Both markers are emitted on stderr. stdout stays reserved for binary SFTP packets.
    let command = format!(
        "sudo -S -p '{prompt}' -- sh -c 'for p in /usr/lib/openssh/sftp-server /usr/libexec/openssh/sftp-server /usr/lib/ssh/sftp-server /usr/libexec/sftp-server /usr/local/libexec/sftp-server /usr/local/lib/sftp-server; do if test -x \"$p\"; then printf {ready} >&2; exec \"$p\"; fi; done; exit 127'"
    );
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let timeout_error = || TransportError::Timeout("SFTP sudo did not start within 20 seconds".into());
    let mut ch = tokio::time::timeout_at(deadline, connection.open_session_channel())
        .await
        .map_err(|_| timeout_error())??;
    let handshake = tokio::time::timeout_at(deadline, async {
        ch.exec(true, command.as_bytes())
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;
        let mut stderr = Vec::new();
        while let Some(msg) = ch.wait().await {
            match msg {
                ChannelMsg::ExtendedData { ext: 1, data } => {
                    stderr.extend_from_slice(&data);
                    if stderr.windows(ready.len()).any(|s| s == ready.as_bytes()) {
                        return Ok(());
                    }
                    if stderr.windows(prompt.len()).any(|s| s == prompt.as_bytes()) {
                        let mut secret = password.take().ok_or_else(|| {
                            TransportError::Auth(
                                "SFTP sudo authentication required or rejected".into(),
                            )
                        })?;
                        if secret.contains(['\0', '\r', '\n']) {
                            return Err(TransportError::Auth(
                                "SFTP sudo password cannot be submitted".into(),
                            ));
                        }
                        secret.push('\n');
                        ch.data(secret.as_bytes())
                            .await
                            .map_err(|e| TransportError::Io(e.to_string()))?;
                        stderr.clear();
                    } else if stderr.len() > 16384 {
                        return Err(TransportError::Io(
                            "SFTP sudo responded without starting the file server".into(),
                        ));
                    }
                }
                ChannelMsg::ExitStatus { exit_status } => {
                    return Err(TransportError::Io(format!(
                        "SFTP sudo exited with status {exit_status}"
                    )))
                }
                ChannelMsg::Failure => {
                    return Err(TransportError::Io("SFTP sudo exec was rejected".into()))
                }
                ChannelMsg::Close | ChannelMsg::Eof => break,
                _ => {}
            }
        }
        Err(TransportError::Io(
            "SFTP sudo closed before the file server started".into(),
        ))
    })
    .await
    .unwrap_or_else(|_| Err(timeout_error()));
    match handshake {
        Ok(()) => Ok(ch),
        Err(error) => {
            // Dropping a bare russh Channel does not close it. In particular,
            // sudo can keep waiting for stdin and hold a timestamp lock, so a
            // subsequent correct password on the same SSH session never prompts.
            // Close only this failed channel; never disconnect another SFTP or
            // terminal sharing the authenticated connection.
            let _ = tokio::time::timeout(Duration::from_secs(2), async {
                let _ = ch.eof().await;
                let _ = ch.close().await;
            }).await;
            Err(error)
        }
    }
}
