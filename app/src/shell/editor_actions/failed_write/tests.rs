use super::*;
use netcatty_transport::scp_protocol::{ArchiveCreateOptions, ArchiveCreateResult};
use netcatty_transport::types::SftpEntry;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio_util::sync::CancellationToken;

const KEY: &str = "sidebar:old";

struct Files {
    writes: AtomicUsize,
    succeed: bool,
    probe: Box<dyn Fn() -> Result<String, TransportError> + Send + Sync>,
}

impl Files {
    fn new(
        succeed: bool,
        probe: impl Fn() -> Result<String, TransportError> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            writes: AtomicUsize::new(0),
            succeed,
            probe: Box::new(probe),
        })
    }
}

#[async_trait::async_trait]
impl SftpSession for Files {
    async fn close(&self) -> Result<(), TransportError> {
        Ok(())
    }
    async fn realpath(&self, path: &str) -> Result<String, TransportError> {
        assert_eq!(path, ".");
        assert_eq!(self.writes.load(Ordering::SeqCst), 1);
        (self.probe)()
    }
    async fn stat(&self, path: &str) -> Result<SftpEntry, TransportError> {
        Err(TransportError::NotFound(path.to_owned()))
    }
    async fn write_stream(
        &self,
        _: &str,
        _: u64,
        rx: async_channel::Receiver<bytes::Bytes>,
        _: CancellationToken,
    ) -> Result<u64, TransportError> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        let bytes = rx.recv().await.unwrap();
        if self.succeed {
            Ok(bytes.len() as u64)
        } else {
            Err(TransportError::Io("write failed".into()))
        }
    }
    async fn delete(&self, _: &str, _: bool) -> Result<(), TransportError> {
        Ok(())
    }
    async fn rename(&self, _: &str, _: &str) -> Result<(), TransportError> {
        Ok(())
    }
    async fn list(&self, _: &str) -> Result<Vec<SftpEntry>, TransportError> {
        unreachable!()
    }
    async fn home_dir(&self) -> Result<String, TransportError> {
        unreachable!()
    }
    async fn lstat(&self, _: &str) -> Result<SftpEntry, TransportError> {
        unreachable!()
    }
    async fn read_stream(
        &self,
        _: &str,
        _: u64,
        _: async_channel::Sender<bytes::Bytes>,
        _: CancellationToken,
    ) -> Result<u64, TransportError> {
        unreachable!()
    }
    async fn create_empty_file(&self, _: &str, _: bool) -> Result<(), TransportError> {
        unreachable!()
    }
    async fn mkdir(&self, _: &str) -> Result<(), TransportError> {
        unreachable!()
    }
    async fn chmod(&self, _: &str, _: u32) -> Result<(), TransportError> {
        unreachable!()
    }
    async fn create_archive_checked(
        &self,
        _: &ArchiveCreateOptions,
    ) -> Result<ArchiveCreateResult, TransportError> {
        unreachable!()
    }
    async fn extract_archive(&self, _: &str, _: &str) -> Result<(), TransportError> {
        unreachable!()
    }
}

async fn save(ctrl: &LiveSftpController, files: Arc<Files>) {
    ctrl.register_session(KEY, "same", files.clone());
    let result = write_once(ctrl, KEY, files.clone(), "/file", "draft", "UTF-8").await;
    assert_eq!(files.writes.load(Ordering::SeqCst), 1);
    if files.succeed {
        assert_eq!(result.unwrap(), 5);
    } else {
        assert!(matches!(result,Err(TransportError::Io(msg)) if msg=="write failed"));
    }
}

#[tokio::test]
async fn only_failed_writes_probe_and_only_dead_channels_are_removed() {
    let tmp = tempfile::tempdir().unwrap();
    let ctrl = LiveSftpController::with_local_home(tmp.path().into());
    save(
        &ctrl,
        Files::new(true, || panic!("successful write must not probe")),
    )
    .await;
    assert!(ctrl.session(KEY).is_ok());
    save(
        &ctrl,
        Files::new(false, || Err(TransportError::PermissionDenied(".".into()))),
    )
    .await;
    assert!(ctrl.session(KEY).is_ok());
    save(
        &ctrl,
        Files::new(false, || Err(TransportError::Io("channel closed".into()))),
    )
    .await;
    assert!(ctrl.session(KEY).is_err());
}

#[tokio::test]
async fn replacement_during_failed_write_probe_survives() {
    let tmp = tempfile::tempdir().unwrap();
    let ctrl = Arc::new(LiveSftpController::with_local_home(tmp.path().into()));
    let weak = Arc::downgrade(&ctrl);
    let replacement: Arc<dyn SftpSession> = Files::new(true, || unreachable!());
    let new = replacement.clone();
    save(
        &ctrl,
        Files::new(false, move || {
            weak.upgrade()
                .unwrap()
                .register_session(KEY, "same", new.clone());
            Err(TransportError::Io("old channel closed".into()))
        }),
    )
    .await;
    assert!(Arc::ptr_eq(&ctrl.session(KEY).unwrap(), &replacement));
}
