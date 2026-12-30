use super::{
    map_sftp_err, CancellationToken, RawSftpSession, RusshSftpSession, SftpError, SftpString,
    TransportError,
};
use russh_sftp::protocol::{FileAttributes, OpenFlags, StatusCode};

#[derive(Debug)]
pub enum EditorCopyError {
    Rejected(TransportError),
    WriteFailed(TransportError),
    Unconfirmed(TransportError),
}

fn copy_request_error(
    err: SftpError,
    rejected: fn(TransportError) -> EditorCopyError,
) -> EditorCopyError {
    match &err {
        SftpError::Status(s)
            if !matches!(
                s.status_code,
                StatusCode::ConnectionLost | StatusCode::NoConnection
            ) =>
        {
            rejected(map_sftp_err(err))
        }
        _ => EditorCopyError::Unconfirmed(map_sftp_err(err)),
    }
}

impl RusshSftpSession {
    /// Never reopen a just-created path for writing. A failed copy may be
    /// incomplete; removing it by name could delete another writer's file.
    pub async fn create_editor_copy(
        &self,
        path: &str,
        bytes: &[u8],
    ) -> Result<(), EditorCopyError> {
        self.create_editor_copy_until(path, bytes, &CancellationToken::new())
            .await
    }

    pub async fn create_editor_copy_until(
        &self,
        path: &str,
        bytes: &[u8],
        cancel: &CancellationToken,
    ) -> Result<(), EditorCopyError> {
        self.check_connected().map_err(EditorCopyError::Rejected)?;
        Self::copy_verified(&self.raw, self.encoding.encode_path(path), bytes, cancel).await
    }

    async fn copy_verified(
        raw: &RawSftpSession,
        encoded: SftpString,
        bytes: &[u8],
        cancel: &CancellationToken,
    ) -> Result<(), EditorCopyError> {
        use EditorCopyError::{Rejected, Unconfirmed};
        let check_stop = || {
            if cancel.is_cancelled() {
                Err(Unconfirmed(TransportError::Cancelled))
            } else {
                Ok(())
            }
        };
        check_stop()?;
        let mut attrs = FileAttributes::empty();
        attrs.permissions = Some(0o600);
        let flags = OpenFlags::READ | OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE;
        let handle = raw
            .open(encoded.clone(), flags, attrs)
            .await
            .map_err(|err| copy_request_error(err, Rejected))?
            .handle;
        let result = async {
            check_stop()?;
            let attrs = raw
                .fstat(handle.clone())
                .await
                .map_err(|err| Unconfirmed(map_sftp_err(err)))?
                .attrs;
            if attrs.permissions != Some(0o100600) || attrs.size != Some(0) {
                return Err(Unconfirmed(TransportError::PermissionDenied(
                    "Unsafe new file".into(),
                )));
            }
            let mut offset = 0;
            for chunk in bytes.chunks(32768) {
                // Drain the submitted WRITE, but never dispatch the next chunk after Stop.
                check_stop()?;
                raw.write(handle.clone(), offset, chunk.to_vec())
                    .await
                    .map_err(|err| copy_request_error(err, EditorCopyError::WriteFailed))?;
                offset += chunk.len() as u64;
            }
            let mut read = 0;
            while read < bytes.len() {
                check_stop()?;
                let len = (bytes.len() - read).min(32768) as u32;
                let data = raw
                    .read(handle.clone(), read as u64, len)
                    .await
                    .map_err(|err| Unconfirmed(map_sftp_err(err)))?
                    .data;
                if data.is_empty() || !bytes[read..].starts_with(&data) {
                    return Err(Unconfirmed(TransportError::Io(
                        "New file verification failed".into(),
                    )));
                }
                read += data.len();
            }
            Ok(())
        }
        .await;
        let close = raw.close(handle).await.map_err(map_sftp_err);
        result?;
        close.map_err(Unconfirmed)?;
        check_stop()?;
        let saved = raw
            .lstat(encoded)
            .await
            .map_err(|err| Unconfirmed(map_sftp_err(err)))?
            .attrs;
        if saved.permissions != Some(0o100600) || saved.size != Some(bytes.len() as u64) {
            return Err(Unconfirmed(TransportError::Io(
                "Cannot verify new file after close".into(),
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

    async fn request(peer: &mut DuplexStream, kind: u8) -> Vec<u8> {
        let mut packet = vec![0; peer.read_u32().await.unwrap() as usize];
        peer.read_exact(&mut packet).await.unwrap();
        assert_eq!(packet[0], kind);
        packet
    }

    async fn reply(peer: &mut DuplexStream, kind: u8, req: &[u8], body: &[u8]) {
        peer.write_u32(5 + body.len() as u32).await.unwrap();
        peer.write_u8(kind).await.unwrap();
        peer.write_all(&req[1..5]).await.unwrap();
        peer.write_all(body).await.unwrap();
    }

    #[tokio::test]
    async fn staged_copy_stops_before_next_write_and_rejects_prewrite_disconnect() {
        // Gate FSTAT or a WRITE acknowledgement, not a timer or a progress event.
        for stop_after in [None, Some(0), Some(1), Some(3), Some(4)] {
            let (client, mut peer) = tokio::io::duplex(65536);
            let cancel = CancellationToken::new();
            let token = cancel.clone();
            let server = tokio::spawn(async move {
                let init = request(&mut peer, 1).await;
                reply(&mut peer, 2, &init, &[]).await;
                let open = request(&mut peer, 3).await;
                reply(&mut peer, 102, &open, b"\0\0\0\x01h").await;
                let stat = request(&mut peer, 8).await;
                let Some(count) = stop_after else { return };
                if count == 0 {
                    token.cancel();
                }
                // ATTRS: size zero, regular file with mode 0600.
                reply(
                    &mut peer,
                    105,
                    &stat,
                    &[0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 129, 128],
                )
                .await;
                for index in 0..count {
                    let write = request(&mut peer, 6).await;
                    assert_eq!(&write[10..18], &(index as u64 * 32768).to_be_bytes());
                    assert_eq!(write.len() - 22, if index == 3 { 1701 } else { 32768 });
                    if index + 1 == count {
                        token.cancel();
                    }
                    reply(&mut peer, 101, &write, &[0; 12]).await;
                }
                let close = request(&mut peer, 4).await;
                reply(&mut peer, 101, &close, &[0; 12]).await;
            });
            let raw = RawSftpSession::new(client);
            raw.init().await.unwrap();
            let result = RusshSftpSession::copy_verified(
                &raw,
                SftpString::from("stage".as_bytes()),
                &vec![42; 100005],
                &cancel,
            )
            .await;
            server.await.unwrap();
            if stop_after.is_some() {
                assert!(matches!(
                    result,
                    Err(EditorCopyError::Unconfirmed(TransportError::Cancelled))
                ));
            } else {
                assert!(matches!(result, Err(EditorCopyError::Unconfirmed(_))));
            }
        }
    }
}
