//! Editors can save by replacing the whole file. Pin the current regular file
//! per watcher tick and never follow a replacement link into unrelated data.
use super::*;
use tokio::io::AsyncReadExt;

pub(super) struct Draft<'a> {
    path: &'a Path,
    file: std::fs::File,
    identity: LocalIdentity,
    pub(super) len: u64,
}

impl<'a> Draft<'a> {
    pub(super) fn open(path: &'a Path) -> Result<Self, TransportError> {
        let identity = LocalIdentity::capture(path)?;
        let file = std::fs::File::open(path)?;
        let len = file.metadata()?.len();
        let draft = Self {
            path,
            file,
            identity,
            len,
        };
        draft.verify()?;
        Ok(draft)
    }

    pub(super) fn verify(&self) -> Result<(), TransportError> {
        LocalIdentity::stage_key(&self.file, self.path)?;
        if LocalIdentity::capture(self.path)? != self.identity {
            return Err(TransportError::Io(
                "External edit changed during sync".into(),
            ));
        }
        Ok(())
    }

    pub(super) async fn stream(
        &self,
        session: &dyn SftpSession,
        remote_path: &str,
        cancel: CancellationToken,
    ) -> Result<u64, TransportError> {
        self.verify()?;
        let mut input = tokio::fs::File::from_std(self.file.try_clone()?);
        let (tx, rx) = async_channel::bounded::<Bytes>(16);
        let stop = cancel.child_token();
        let read_stop = stop.clone();
        let read = async move {
            let mut data = vec![0; 64 * 1024];
            let mut count = 0u64;
            while count < self.len {
                let remaining = (self.len - count).min(data.len() as u64) as usize;
                let n = tokio::select! {
                    biased;
                    _ = read_stop.cancelled()=>return Err(TransportError::Cancelled),
                    n=input.read(&mut data[..remaining])=>n?,
                };
                if n == 0 {
                    break;
                }
                tokio::select! {
                    biased;
                    _ = read_stop.cancelled()=>return Err(TransportError::Cancelled),
                    sent=tx.send(Bytes::copy_from_slice(&data[..n]))=>if sent.is_err(){break;},
                }
                count += n as u64;
            }
            Ok(count)
        };
        let write = async {
            let result = session
                .write_stream_sized(remote_path, 0, Some(self.len), rx, stop.clone())
                .await;
            if result.is_err() {
                stop.cancel();
            }
            result
        };
        let (read, written) = tokio::join!(read, write);
        let written = written?;
        if read? != written || self.len != written {
            return Err(TransportError::Io(format!(
                "Incomplete external edit upload: {remote_path}"
            )));
        }
        Ok(written)
    }
}
