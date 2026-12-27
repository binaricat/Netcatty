use super::*;
use netcatty_transport::sftp::RusshSftpSession;
use netcatty_transport::types::{HostKeyPolicy, SshAuthMethod};
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::server::{self, ChannelOpenHandle};
use russh::{Channel, ChannelId};
use russh_sftp::protocol::{
    Attrs, FileAttributes, Handle, OpenFlags, SftpHandle, SftpString, Status, StatusCode,
};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::timeout;

#[derive(Default)]
pub(crate) struct DeleteDirectory {
    pub files: BTreeMap<String, Vec<u8>>,
    pub removes: Vec<String>,
    pub probes: Vec<String>,
}

fn file_attrs(bytes: &[u8]) -> FileAttributes {
    let mut attrs = FileAttributes::empty();
    attrs.permissions = Some(0o100600);
    attrs.size = Some(bytes.len() as u64);
    attrs
}

// One in-memory destination per connection. Apply the first WRITE but hold its
// STATUS so the destination is observably ahead of the acknowledged prefix.
#[derive(Clone, Default)]
pub(crate) struct Target {
    delete_dir: Option<Arc<parking_lot::Mutex<DeleteDirectory>>>,
    pub bytes: Arc<parking_lot::Mutex<Vec<u8>>>,
    pub acknowledged: Arc<parking_lot::Mutex<usize>>,
    pub release: Arc<Notify>,
    first_write: Arc<Notify>,
    first_read: Arc<Notify>,
    hold_next_write: Arc<std::sync::atomic::AtomicBool>,
    hold_write_end: Option<usize>,
    omit_file_type: bool,
    disconnect: Option<Arc<Notify>>,
    endpoint: Option<(Arc<tokio::net::TcpListener>, Arc<server::Config>)>,
    init_received: Option<Arc<Notify>>,
    hold_close_after: Option<usize>,
    hold_close: bool,
    closing: Arc<Notify>,
    writes: Arc<parking_lot::Mutex<Vec<u64>>>,
    fail_close: Arc<std::sync::atomic::AtomicBool>,
    damage: bool,
    partial: bool,
    reject_write: bool,
    read_fault: Option<ReadFault>,
    listed: bool,
    mtime: u32,
}

#[derive(Clone, Copy)]
enum ReadFault {
    Denied,
    EarlyEof,
    HoldDirectory,
    HoldFirst,
    HoldSecond,
    Changed,
}

struct Peer(Target, Option<Channel<server::Msg>>);

impl server::Handler for Peer {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, _: &str) -> Result<server::Auth, Self::Error> {
        Ok(server::Auth::Accept)
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<server::Msg>,
        reply: ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        self.1 = Some(channel);
        reply.accept().await;
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        id: ChannelId,
        name: &str,
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        assert_eq!(name, "sftp");
        session.channel_success(id)?;
        russh_sftp::server::run(self.1.take().unwrap().into_stream(), self.0.clone()).await;
        Ok(())
    }
}

fn ok(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: String::new(),
        language_tag: String::new(),
    }
}

impl russh_sftp::server::Handler for Target {
    type Error = StatusCode;

    async fn init(
        &mut self,
        _: u32,
        _: HashMap<String, String>,
    ) -> Result<russh_sftp::protocol::Version, StatusCode> {
        if let Some(received) = &self.init_received {
            received.notify_one();
            self.disconnect.as_ref().unwrap().notify_one();
            self.release.notified().await;
        }
        Ok(russh_sftp::protocol::Version::new())
    }

    fn unimplemented(&self) -> StatusCode {
        StatusCode::OpUnsupported
    }

    async fn realpath(
        &mut self,
        _: u32,
        _: SftpString,
    ) -> Result<russh_sftp::protocol::Name, StatusCode> {
        Err(StatusCode::PermissionDenied)
    }

    async fn opendir(&mut self, id: u32, path: SftpString) -> Result<Handle, StatusCode> {
        if self.delete_dir.is_some() && path.as_bytes() != b"/lab" {
            return Err(StatusCode::NoSuchFile);
        }
        self.listed = false;
        Ok(Handle { id, handle: path.into() })
    }

    async fn readdir(&mut self, id: u32, _: SftpHandle) -> Result<russh_sftp::protocol::Name, StatusCode> {
        if !self.listed && matches!(self.read_fault, Some(ReadFault::HoldDirectory)) {
            self.first_read.notify_one();
            self.release.notified().await;
        }
        if std::mem::replace(&mut self.listed, true) {
            return Err(StatusCode::Eof);
        }
        if let Some(dir) = &self.delete_dir {
            let files = dir.lock().files.iter().map(|(path, bytes)| {
                russh_sftp::protocol::File::new(path.strip_prefix("/lab/").unwrap(), file_attrs(bytes))
            }).collect();
            return Ok(russh_sftp::protocol::Name { id, files });
        }
        let attrs = self.lstat(id, "/out/data".into()).await?.attrs;
        Ok(russh_sftp::protocol::Name {
            id,
            files: vec![russh_sftp::protocol::File::new("data", attrs)],
        })
    }

    async fn stat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
        self.lstat(id, path).await
    }

    async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
        if let Some(dir) = &self.delete_dir {
            let path = std::str::from_utf8(path.as_bytes()).unwrap();
            let mut dir = dir.lock();
            dir.probes.push(path.into());
            let bytes = dir.files.get(path).ok_or(StatusCode::NoSuchFile)?;
            return Ok(Attrs { id, attrs: file_attrs(bytes) });
        }
        let size = self.bytes.lock().len();
        if size == 0 {
            return Err(StatusCode::NoSuchFile);
        }
        let mut attrs = FileAttributes::empty();
        attrs.permissions = Some(if path.as_bytes().ends_with(b"/data") {
            if self.omit_file_type { 0o600 } else { 0o100600 }
        } else {
            0o40700
        });
        attrs.size = Some(size as u64);
        attrs.atime = Some(1);
        attrs.mtime = Some(self.mtime);
        Ok(Attrs { id, attrs })
    }

    async fn remove(&mut self, id: u32, path: SftpString) -> Result<Status, StatusCode> {
        let mut dir = self.delete_dir.as_ref().ok_or(StatusCode::OpUnsupported)?.lock();
        let path = std::str::from_utf8(path.as_bytes()).unwrap();
        let deny = path == "/lab/b" && !dir.removes.iter().any(|p| p == path);
        dir.removes.push(path.into());
        if deny { return Err(StatusCode::PermissionDenied); }
        dir.files.remove(path).ok_or(StatusCode::NoSuchFile)?;
        Ok(ok(id))
    }

    async fn mkdir(
        &mut self,
        id: u32,
        _: SftpString,
        _: FileAttributes,
    ) -> Result<Status, StatusCode> {
        Ok(ok(id))
    }

    async fn open(
        &mut self,
        id: u32,
        path: SftpString,
        flags: OpenFlags,
        _: FileAttributes,
    ) -> Result<Handle, StatusCode> {
        assert!(path.as_bytes().ends_with(b"/data"));
        assert_eq!(
            flags.contains(OpenFlags::TRUNCATE),
            self.bytes.lock().is_empty()
        );
        Ok(Handle {
            id,
            handle: path.into(),
        })
    }

    async fn read(
        &mut self,
        id: u32,
        _: SftpHandle,
        offset: u64,
        len: u32,
    ) -> Result<russh_sftp::protocol::Data, StatusCode> {
        match self.read_fault {
            Some(ReadFault::HoldFirst) if offset == 0 => {
                self.first_read.notify_one();
                self.release.notified().await;
            }
            Some(ReadFault::Denied) => return Err(StatusCode::PermissionDenied),
            Some(ReadFault::EarlyEof) if offset > 0 => return Err(StatusCode::Eof),
            Some(ReadFault::HoldSecond) if offset == 32768 => self.release.notified().await,
            Some(ReadFault::Changed) => self.mtime = 2,
            _ => {}
        }
        let bytes = self.bytes.lock();
        let start = offset as usize;
        if start >= bytes.len() {
            return Err(StatusCode::Eof);
        }
        Ok(russh_sftp::protocol::Data {
            id,
            data: bytes[start..bytes.len().min(start + len as usize)].to_vec(),
        })
    }

    async fn write(
        &mut self,
        id: u32,
        _: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, StatusCode> {
        self.writes.lock().push(offset);
        if self.reject_write
            && offset > 0
            && self.fail_close.load(std::sync::atomic::Ordering::Relaxed)
        {
            if offset == 32768 {
                self.first_write.notify_one();
                self.release.notified().await;
            }
            return Err(StatusCode::PermissionDenied);
        }
        {
            let mut bytes = self.bytes.lock();
            assert_eq!(offset as usize, bytes.len(), "gap or duplicate WRITE");
            bytes.extend_from_slice(&data);
        }
        if (offset == 0 && !self.reject_write)
            || self.hold_write_end == Some(offset as usize + data.len())
            || self
                .hold_next_write
                .swap(false, std::sync::atomic::Ordering::Acquire)
        {
            self.first_write.notify_one();
            self.release.notified().await;
        }
        *self.acknowledged.lock() += data.len();
        Ok(ok(id))
    }

    async fn close(&mut self, id: u32, _: SftpHandle) -> Result<Status, StatusCode> {
        if self.hold_close || self.hold_close_after == Some(self.bytes.lock().len()) {
            self.closing.notify_one();
            self.release.notified().await;
        }
        if self
            .fail_close
            .swap(false, std::sync::atomic::Ordering::Relaxed)
        {
            let mut bytes = self.bytes.lock();
            if self.damage {
                let end = bytes.len().min(65536);
                bytes[end - 32768..end].fill(0);
            }
            if self.partial {
                bytes.truncate(90123);
            }
            return Ok(Status {
                status_code: StatusCode::Failure,
                error_message: "fixture flush failed".into(),
                ..ok(id)
            });
        }
        Ok(ok(id))
    }
}

impl Target {
    pub(crate) fn for_delete(dir: Arc<parking_lot::Mutex<DeleteDirectory>>) -> Self {
        Self { delete_dir: Some(dir), ..Self::default() }
    }

    async fn listener() -> (Arc<tokio::net::TcpListener>, Arc<server::Config>) {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let mut cfg = server::Config::default();
        let mut seed = [0; 32];
        for half in seed.chunks_mut(16) {
            half.copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        }
        cfg.keys.push(Ed25519Keypair::from_seed(&seed).into());
        (Arc::new(listener), Arc::new(cfg))
    }

    async fn dial(&self) -> Arc<SshClientConnection> {
        let (listener, config) = match &self.endpoint {
            Some(endpoint) => endpoint.clone(),
            None => Self::listener().await,
        };
        let port = listener.local_addr().unwrap().port();
        let peer = Peer(self.clone(), None);
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let stream = if let Some(signal) = peer.0.disconnect.clone() {
                // Shut down only this accepted socket, without sending an SFTP STATUS.
                let socket = stream.into_std().unwrap();
                let handle = socket.try_clone().unwrap();
                tokio::spawn(async move {
                    signal.notified().await;
                    handle.shutdown(std::net::Shutdown::Both).unwrap();
                });
                tokio::net::TcpStream::from_std(socket).unwrap()
            } else {
                stream
            };
            server::run_stream(config, stream, peer)
                .await
                .unwrap();
        });
        let cfg = SshConnectConfig {
            hostname: "127.0.0.1".into(),
            port,
            username: "test".into(),
            auth_method: SshAuthMethod::Password,
            password: Some(uuid::Uuid::new_v4().to_string()),
            use_ssh_agent: false,
            host_key_policy: HostKeyPolicy::AcceptAll,
            ..Default::default()
        };
        let conn = SshClientConnection::connect(
            &cfg,
            Arc::new(InMemoryHostKeyStore::new()),
            async_channel::bounded(16).0,
        )
        .await
        .unwrap();
        Arc::new(conn)
    }

    pub async fn connect(&self, ctrl: &LiveSftpController, key: &str) {
        let conn = self.dial().await;
        let fingerprint = if self.endpoint.is_some() {
            conn.endpoint_fingerprint().to_owned()
        } else {
            key.into()
        };
        let session = RusshSftpSession::open(conn, SftpFilenameEncoding::Auto)
            .await
            .unwrap();
        ctrl.register_ssh_filesystem(key, fingerprint, Arc::new(session), ActiveFileProtocol::Sftp);
    }

    fn dedicated(&self, ctrl: &LiveSftpController) {
        let target = self.clone();
        ctrl.set_dedicated_opener(Arc::new(move |_| {
            let peer = target.clone();
            Box::pin(async move {
                let conn = peer.dial().await;
                let fingerprint = conn.endpoint_fingerprint().to_owned();
                let options = SftpOpenOptions {
                    protocol: netcatty_transport::scp_protocol::FileProtocolPreference::Sftp,
                    ..Default::default()
                };
                let (session, _) = open_sftp_or_scp(conn, options).await?;
                Ok((session, fingerprint))
            })
        }));
    }

    pub(crate) async fn start_single(
        &self,
        ctrl: Arc<LiveSftpController>,
        profile: &Path,
        bytes: &[u8],
    ) -> tokio::task::JoinHandle<Result<TransferProgress, TransportError>> {
        self.connect(&ctrl, "close").await;
        let path = profile.join("close/data");
        std::fs::create_dir(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        let job = tokio::spawn(async move {
            ctrl.transfer_file(
                "single".into(),
                LOCAL_FS_KEY,
                "close",
                path.to_str().unwrap(),
                "/out/data",
                "local",
                "close",
                None,
            )
            .await
        });
        timeout(Duration::from_secs(8), self.first_write.notified())
            .await
            .unwrap();
        job
    }

    pub async fn start(
        &self,
        ctrl: Arc<LiveSftpController>,
        profile: &Path,
        key: &'static str,
    ) -> tokio::task::JoinHandle<Result<TransferProgress, TransportError>> {
        self.connect(&ctrl, key).await;
        let source = profile.join(key);
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("data"), payload(key)).unwrap();
        let mut job = tokio::spawn(async move {
            ctrl.run_folder_copy(
                LOCAL_FS_KEY,
                key,
                source.to_str().unwrap(),
                &format!("/out-{key}"),
                false,
                None,
            )
            .await
        });
        tokio::select! {
            result = &mut job => panic!("upload ended before WRITE: {result:?}"),
            result = timeout(Duration::from_secs(8), self.first_write.notified()) => result.unwrap(),
        }
        job
    }
}

pub(crate) fn payload(key: &str) -> Vec<u8> {
    (0..3_000_123u32)
        .map(|n| (n % 251) as u8 ^ key.as_bytes()[0])
        .collect()
}

fn controller(profile: &Path) -> Arc<LiveSftpController> {
    Arc::new(
        LiveSftpController::with_local_home(profile.into()).with_transfer_history(Some(profile)),
    )
}

fn records(profile: &Path) -> Vec<PersistedTransferTask> {
    let raw = std::fs::read_to_string(profile.join("sftp-transfer-center.json")).unwrap();
    deserialize_sftp_transfer_center(Some(&raw), false, None).tasks
}

async fn paused_event(ctrl: &LiveSftpController) -> LiveTransferUpdate {
    let events = ctrl.progress_events();
    loop {
        let event = events.recv().await.unwrap();
        if event.progress.state == TransferState::Paused {
            return event;
        }
    }
}

async fn confirmation(ctrl: &LiveSftpController) -> LiveTransferUpdate {
    let event = paused_event(ctrl).await;
    assert!(event.details.is_directory);
    event
}

#[tokio::test]
async fn folder_download_pauses_before_first_data_without_creating_a_partial() {
    pause_before_data(ReadFault::HoldFirst, true, None).await;
}

#[tokio::test]
async fn folder_download_preserves_external_empty_files_on_retry() {
    for during_read in [false, true] {
        pause_before_data(ReadFault::HoldFirst, true, Some(during_read)).await;
    }
}

#[tokio::test]
async fn folder_download_pauses_during_unanswered_readdir() {
    pause_before_data(ReadFault::HoldDirectory, false, None).await;
    pause_before_data(ReadFault::HoldDirectory, true, None).await;
}

async fn pause_before_data(fault: ReadFault, reconnect: bool, external_during_read: Option<bool>) {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path();
    let dest = profile.join("local");
    let file = dest.join("data");
    let mut peer = Target { read_fault: Some(fault), ..Default::default() };
    let source = payload("remote");
    *peer.bytes.lock() = source.clone();
    let hot = controller(profile);
    peer.connect(&hot, "remote").await;
    let worker = hot.clone();
    let job = tokio::spawn(async move {
        worker.run_folder_copy("remote", LOCAL_FS_KEY, "/out", dest.to_str().unwrap(), false, None).await
    });
    timeout(Duration::from_secs(5), peer.first_read.notified()).await.unwrap();
    let root = records(profile).into_iter().find(|row| row.is_directory).unwrap().id;
    assert!(hot.pause_transfer(&root));
    timeout(Duration::from_secs(5), confirmation(&hot)).await.unwrap();
    assert!(!file.exists());
    if reconnect {
        job.abort();
        assert!(job.await.unwrap_err().is_cancelled());
        drop(hot);
        let cold = controller(profile);
        let rows = cold.restored_items().unwrap();
        assert_eq!(rows.len(), if matches!(fault, ReadFault::HoldDirectory) { 1 } else { 2 });
        assert!(rows.iter().all(|row| row.status == SftpTransferStatus::Interrupted && row.details.reconnect_required));
        if let Some(during_read) = external_during_read {
            assert_eq!(records(profile).into_iter().find(|r| !r.is_directory).unwrap().checkpoint_bytes, Some(0));
            let mut retry = Target::default();
            *retry.bytes.lock() = source.clone();
            if during_read {
                retry.read_fault = Some(ReadFault::HoldFirst);
            } else {
                std::fs::File::create_new(&file).unwrap();
            }
            retry.connect(&cold, "remote").await;
            let inject = async {
                if during_read {
                    retry.first_read.notified().await;
                    let replacement = profile.join("replacement");
                    std::fs::File::create_new(&replacement).unwrap();
                    std::fs::rename(replacement, &file).unwrap();
                    retry.release.notify_one();
                }
            };
            let (result, ()) = timeout(Duration::from_secs(10), async {
                tokio::join!(cold.retry_transfer(&root), inject)
            }).await.unwrap();
            peer.release.notify_one();
            assert_eq!(std::fs::metadata(&file).unwrap().len(), 0);
            assert!(result.is_err());
            return;
        }
        peer.read_fault = None;
        peer.connect(&cold, "remote").await;
        timeout(Duration::from_secs(10), cold.retry_transfer(&root)).await.unwrap().unwrap();
        peer.release.notify_one();
    } else {
        assert!(hot.resume_transfer(&root));
        peer.release.notify_one();
        let result = timeout(Duration::from_secs(10), job).await.unwrap().unwrap().unwrap();
        assert_eq!(result.state, TransferState::Completed);
    }
    assert_eq!(std::fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
    assert_eq!(records(profile).iter().filter(|row| !row.is_directory).count(), 1);
    assert_eq!(std::fs::read(file).unwrap(), source);
}

#[tokio::test]
async fn folder_download_pause_waits_for_history_and_survives_cold_resume() {
    use crate::chrome::sftp::transfer_center::TransferTaskStatus as S;
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path();
    let dest = profile.join("local");
    let file = dest.join("data");
    let mut peer = Target { read_fault: Some(ReadFault::HoldSecond), ..Default::default() };
    let source = payload("remote");
    *peer.bytes.lock() = source.clone();
    let hot = controller(profile);
    peer.connect(&hot, "remote").await;
    let worker = hot.clone();
    let job = tokio::spawn(async move {
        worker.run_folder_copy("remote", LOCAL_FS_KEY, "/out", dest.to_str().unwrap(), false, None).await
    });
    let events = hot.progress_events();
    let root = timeout(Duration::from_secs(5), async {
        loop {
            let update = events.recv().await.unwrap();
            if update.progress.bytes_transferred == 32768 {
                break update.details.parent_id.unwrap();
            }
        }
    }).await.unwrap();
    let lock = std::fs::File::open(profile.join("sftp-transfer-center.lock")).unwrap();
    lock.lock().unwrap();
    assert!(hot.pause_transfer(&root));
    assert!(timeout(Duration::from_millis(100), paused_event(&hot)).await.is_err());
    assert!(controller(profile).restored_items().unwrap().iter()
        .all(|row| row.status == SftpTransferStatus::Interrupted));
    drop(lock);
    let paused = timeout(Duration::from_secs(5), confirmation(&hot)).await.unwrap();
    assert_eq!(paused.progress.transfer_id, root);
    let saved = records(profile);
    assert_eq!(saved.len(), 2);
    assert!(saved.iter().all(|t| t.status == S::Paused && t.phase.is_none()));
    assert_eq!(saved.iter().find(|t| !t.is_directory).unwrap().checkpoint_bytes, Some(32768));
    assert_eq!(std::fs::read(&file).unwrap(), source[..32768]);
    job.abort();
    assert!(job.await.unwrap_err().is_cancelled());
    peer.release.notify_one();
    drop(hot);

    let cold = controller(profile);
    let rows = cold.restored_items().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row.status == SftpTransferStatus::Interrupted && row.details.reconnect_required));
    assert_eq!(rows.iter().find(|r| !r.details.is_directory).unwrap().details.checkpoint_bytes, Some(32768));
    assert!(records(profile).iter().all(|task| task.status == S::Paused && task.target_is_local == Some(true)));
    peer.read_fault = None;
    peer.connect(&cold, "remote").await;
    timeout(Duration::from_secs(10), cold.retry_transfer(&root)).await.unwrap().unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), source);
    assert!(records(profile).iter().all(|t| t.status == S::Completed));

    // The child may finish before the parent snapshot reaches disk.
    let mut parent = records(profile).into_iter().find(|t| t.id == root).unwrap();
    parent.status = S::Transferring;
    parent.end_time = None;
    cold.history.as_ref().unwrap().save(parent, None).unwrap();
    drop(cold);
    std::fs::write(&file, &source[1..]).unwrap();
    let retry = controller(profile);
    peer.connect(&retry, "remote").await;
    let error = retry.retry_transfer(&root).await.unwrap_err();
    assert!(error.to_string().contains("Completed destination changed"));
    assert_eq!(std::fs::read(file).unwrap(), source[1..]);
    assert!(peer.writes.lock().is_empty());
    let rows = controller(profile).restored_items().unwrap();
    let child = rows.iter().find(|row| row.details.parent_id.as_ref() == Some(&root)).unwrap();
    assert_eq!(child.status, SftpTransferStatus::Failed);
    assert!(child.error.as_deref().unwrap().contains("Completed destination changed"));
}

#[tokio::test]
async fn download_short_read_and_corrupt_partial_cannot_complete() {
    use crate::chrome::sftp::transfer_center::TransferTaskStatus as S;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("local");
    let mut peer = Target {
        read_fault: Some(ReadFault::EarlyEof),
        ..Default::default()
    };
    let source = payload("remote");
    *peer.bytes.lock() = source.clone();
    let hot = controller(dir.path());
    peer.connect(&hot, "remote").await;
    let result = hot.transfer_file(
        "download".into(), "remote", LOCAL_FS_KEY, "/out/data", path.to_str().unwrap(),
        "remote", "local", None,
    ).await;
    assert!(result.is_err());
    let saved = records(dir.path()).remove(0);
    assert_eq!(saved.status, S::Failed);
    assert_eq!(saved.checkpoint_bytes, Some(32768));
    assert_eq!(std::fs::read(&path).unwrap(), source[..32768]);
    drop(hot);

    peer.read_fault = None;
    let cold = controller(dir.path());
    peer.connect(&cold, "remote").await;
    let mut damaged = source[..32768].to_vec();
    damaged[31017] ^= 1;
    std::fs::write(&path, &damaged).unwrap();
    assert!(cold.retry_transfer("download").await.is_err());
    assert_eq!(std::fs::read(&path).unwrap(), damaged);
    assert_eq!(records(dir.path())[0].status, S::Failed);
    std::fs::write(&path, &source[..32768]).unwrap();
    cold.retry_transfer("download").await.unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), source);
    assert_eq!(records(dir.path())[0].status, S::Completed);
}

#[tokio::test]
async fn single_pause_at_close_or_eof_waits_for_the_writer_result() {
    use crate::chrome::sftp::transfer_center::TransferTaskStatus as S;
    for at_eof in [false, true] {
        for outcome in [S::Failed, S::Completed, S::Cancelled] {
            let dir = tempfile::tempdir().unwrap();
            let ctrl = controller(dir.path());
            let target = Target {
                hold_close: true,
                fail_close: Arc::new((outcome == S::Failed).into()),
                ..Default::default()
            };
            // The held first STATUS also acknowledges the final packet.
            let data = vec![37; 30_001];
            let job = target.start_single(ctrl.clone(), dir.path(), &data).await;
            let mut ui = SftpWorkspaceState::seeded_for_test();
            ui.transfers.clear();
            let pump = |ui: &mut SftpWorkspaceState| {
                while let Ok(event) = ctrl.progress_events().try_recv() {
                    assert_ne!(event.progress.state, TransferState::Paused);
                    LiveSftpController::apply_transfer_progress_to_workspace(
                        ui,
                        &event.progress,
                        &event.source_label,
                        &event.target_label,
                        event.details,
                    );
                }
            };
            let pause = |ui: &mut SftpWorkspaceState| {
                pump(ui);
                assert!(ctrl.pause_transfer("single"));
                ui.apply(crate::chrome::sftp::SftpAction::PauseTransfer(
                    "single".into(),
                ));
                assert_eq!(ui.transfers[0].status, SftpTransferStatus::Pausing);
            };
            if at_eof {
                pause(&mut ui);
            }
            target.release.notify_one();
            timeout(Duration::from_secs(8), target.closing.notified())
                .await
                .unwrap();
            if !at_eof {
                pause(&mut ui);
            }
            pump(&mut ui);
            assert_eq!(ui.transfers[0].status, SftpTransferStatus::Pausing);
            assert_eq!(*target.acknowledged.lock(), data.len());
            assert_eq!(*target.bytes.lock(), data);
            assert!(!job.is_finished());
            assert!(matches!(
                records(dir.path())[0].status,
                S::Queued | S::Transferring
            ));
            if outcome == S::Cancelled {
                assert!(ctrl.cancel_transfer("single"));
            }
            target.release.notify_one();
            let result = timeout(Duration::from_secs(8), job).await.unwrap().unwrap();
            assert_eq!(result.is_ok(), outcome == S::Completed);
            if outcome == S::Failed {
                let error = result.as_ref().unwrap_err().to_string();
                eprintln!("CLOSE STATUS: {error}");
                assert!(error.contains("fixture flush failed"));
            }
            assert_eq!(
                matches!(result, Err(TransportError::Cancelled)),
                outcome == S::Cancelled
            );
            pump(&mut ui);
            assert_eq!(ui.transfers[0].status.to_task_status(), outcome);
            assert_eq!(records(dir.path())[0].status, outcome);
        }
    }
}

async fn paused_upload_for_reconnect(profile: &Path) -> (Target, Vec<u8>, u64) {
    let hot = controller(profile);
    let target = Target {
        endpoint: Some(Target::listener().await),
        ..Default::default()
    };
    let data = payload("single");
    let job = target.start_single(hot.clone(), profile, &data).await;
    assert!(hot.pause_transfer("single"));
    target.release.notify_one();
    let offset = timeout(Duration::from_secs(8), paused_event(&hot))
        .await.unwrap().progress.bytes_transferred;
    assert!(offset > 0 && offset < data.len() as u64);
    job.abort();
    assert!(job.await.unwrap_err().is_cancelled());
    drop(hot);
    target.writes.lock().clear();
    (target, data, offset)
}

#[tokio::test]
async fn dedicated_resume_disconnect_during_write_and_close_persists_failure() {
    use crate::chrome::sftp::transfer_center::TransferTaskStatus;
    const ROOT: &str = "NETCATTY_TEST_DISCONNECT_ROOT";
    let Some(root) = std::env::var_os(ROOT) else {
        let dir = tempfile::tempdir().unwrap();
        for phase in ["write", "reopen"] {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "runtime::sftp_runtime::pause_tests::dedicated_resume_disconnect_during_write_and_close_persists_failure", "--nocapture"])
                .env(ROOT, dir.path())
                .env("NETCATTY_TEST_DISCONNECT_PHASE", phase)
                .status().unwrap();
            assert!(status.success());
            assert!(dir.path().join(phase).exists());
        }
        return;
    };
    let root = Path::new(&root);
    let phase = std::env::var("NETCATTY_TEST_DISCONNECT_PHASE").unwrap();
    for close in [false, true] {
        let stage = if close { "close" } else { "write" };
        let dir = root.join(format!("upload-{stage}"));
        let profile = dir.as_path();
        let expected = format!("channel/io error: SFTP transport dropped during {stage}");
        let snapshot = profile.join("expected-offsets");
        if phase == "reopen" {
            let restored = controller(profile).restored_items().unwrap().remove(0);
            assert_eq!(restored.status, SftpTransferStatus::Failed);
            assert_eq!(restored.error.as_ref(), Some(&expected));
            let offsets = (restored.transferred_bytes, restored.details.checkpoint_bytes);
            assert_eq!(format!("{offsets:?}"), std::fs::read_to_string(snapshot).unwrap());
            eprintln!("B pid={} Failed {expected} offsets={offsets:?}", std::process::id());
            continue;
        }
        std::fs::create_dir(profile).unwrap();
        let (target, data, offset) = paused_upload_for_reconnect(profile).await;
        let cut = Arc::new(Notify::new());
        let broken = Target {
            disconnect: Some(cut.clone()),
            hold_close_after: close.then_some(data.len()),
            hold_write_end: (!close).then_some(data.len()),
            ..target.clone()
        };
        let cold = controller(profile);
        broken.dedicated(&cold);
        let gate = if close { &broken.closing } else { &broken.first_write };
        let error = timeout(Duration::from_secs(15), async {
            let (result, ()) = tokio::join!(cold.retry_transfer("single"), async {
                gate.notified().await;
                assert_eq!(target.writes.lock().first(), Some(&offset));
                assert!(*target.bytes.lock() == data);
                assert_eq!(*target.acknowledged.lock() == data.len(), close);
                cut.notify_one();
            });
            result.unwrap_err()
        }).await.unwrap();
        broken.release.notify_one();
        assert!(!cold.sessions.read().keys().any(|key| key.starts_with("dedicated-resume:")));
        drop(cold);
        let row = records(profile).remove(0);
        eprintln!("close={close} offset={offset} result={error:?} persisted={:?}", row.error);
        assert_eq!(row.error, Some(error.to_string()));
        assert_eq!(row.error.as_ref(), Some(&expected));
        assert_eq!(row.status, TransferTaskStatus::Failed);
        let offsets = (row.transferred_bytes, row.checkpoint_bytes);
        eprintln!("A pid={} Failed {expected} offsets={offsets:?}", std::process::id());
        std::fs::write(snapshot, format!("{offsets:?}")).unwrap();
        for _ in 0..2 {
            let restored = controller(profile).restored_items().unwrap().remove(0);
            assert_eq!(restored.status, SftpTransferStatus::Failed);
            assert_eq!(restored.error, row.error);
        }
        assert!(*target.bytes.lock() == data);
    }
    std::fs::write(root.join(phase), []).unwrap();
}

#[tokio::test]
async fn dedicated_resume_after_init_disconnect_retains_error_and_reconnects() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path();
    let (target, data, offset) = paused_upload_for_reconnect(profile).await;

    let cold = controller(profile);
    let received = Arc::new(Notify::new());
    let broken = Target {
        init_received: Some(received.clone()),
        disconnect: Some(Arc::new(Notify::new())),
        ..target.clone()
    };
    broken.dedicated(&cold);
    timeout(Duration::from_secs(10), cold.retry_transfer("single")).await.unwrap().unwrap();
    timeout(Duration::from_secs(1), received.notified()).await.unwrap();
    broken.release.notify_one();
    let mut ui = SftpWorkspaceState::default();
    LiveSftpController::apply_runtime_event(&mut ui, cold.runtime_events().try_recv().unwrap());
    drop(cold);
    let reason = ui.transfers[0].error.as_deref().unwrap();
    eprintln!("INIT offset={offset} reason={reason}");
    assert_eq!(reason, "Could not reconnect to the original endpoints. Retry.");
    for _ in 0..2 {
        let restored = controller(profile).restored_items().unwrap().remove(0);
        assert_eq!(restored.status, SftpTransferStatus::Attention);
        assert_eq!(restored.error.as_deref(), Some(reason));
        assert_eq!(restored.details.checkpoint_bytes, Some(offset));
    }
    assert!(target.writes.lock().is_empty());
    assert!(*target.bytes.lock() == data[..offset as usize]);
    let retry = controller(profile);
    target.dedicated(&retry);
    timeout(Duration::from_secs(15), retry.retry_transfer("single")).await.unwrap().unwrap();
    assert_eq!(target.writes.lock().first(), Some(&offset));
    assert!(*target.bytes.lock() == data);
    assert!(!retry.sessions.read().keys().any(|key| key.starts_with("dedicated-resume:")));
    let done = controller(profile).restored_items().unwrap().remove(0);
    assert_eq!(done.status, SftpTransferStatus::Completed);
    assert!(done.error.is_none());
}

#[tokio::test]
async fn dedicated_resume_distinguishes_dropped_prompt_from_user_cancel() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path();
    let hot = controller(profile);
    let target = Target::default();
    let job = target
        .start_single(hot.clone(), profile, &payload("single"))
        .await;
    assert!(hot.pause_transfer("single"));
    target.release.notify_one();
    let paused = timeout(Duration::from_secs(8), paused_event(&hot))
        .await
        .unwrap();
    let offset = paused.progress.bytes_transferred;
    assert!(offset > 0);
    job.abort();
    assert!(job.await.unwrap_err().is_cancelled());
    drop(hot);

    let cold = controller(profile);
    cold.set_dedicated_opener(Arc::new(|_| {
        Box::pin(async { Err(TransportError::Cancelled) })
    }));
    cold.retry_transfer("single").await.unwrap();
    let mut ui = SftpWorkspaceState::default();
    LiveSftpController::apply_runtime_event(&mut ui, cold.runtime_events().try_recv().unwrap());
    assert_eq!(ui.transfers[0].status, SftpTransferStatus::Attention);
    assert!(ui.transfers[0].error.is_some());
    let restored = controller(profile).restored_items().unwrap().remove(0);
    assert_eq!(restored.status, SftpTransferStatus::Attention);
    assert_eq!(restored.details.checkpoint_bytes, Some(offset));

    for unsupported in [true, false] {
        cold.set_dedicated_opener(Arc::new(move |_| {
            Box::pin(async move {
                let detail = "private endpoint detail".into();
                Err(if unsupported {
                    TransportError::Unsupported(detail)
                } else {
                    TransportError::Io(detail)
                })
            })
        }));
        cold.retry_transfer("single").await.unwrap();
        LiveSftpController::apply_runtime_event(&mut ui, cold.runtime_events().try_recv().unwrap());
        let restored = controller(profile).restored_items().unwrap().remove(0);
        assert_eq!(restored.status, SftpTransferStatus::Attention);
        assert_eq!(restored.details.checkpoint_bytes, Some(offset));
        assert_eq!(restored.error, ui.transfers[0].error);
        let reason = restored.error.unwrap();
        assert!(!reason.contains("private") && !reason.contains("credentials"));
        assert!(reason.contains(if unsupported { "service unavailable" } else { "endpoints" }));
    }

    let late = SftpRuntimeEvent::RetryRowRefreshed(Box::new(records(profile).remove(0)));
    let waiting = Arc::new(Notify::new());
    let entered = waiting.clone();
    cold.set_dedicated_opener(Arc::new(move |_| {
        entered.notify_one();
        Box::pin(std::future::pending())
    }));
    let (result, ()) = timeout(Duration::from_secs(3), async {
        tokio::join!(cold.retry_transfer("single"), async {
            waiting.notified().await;
            assert!(cold.cancel_transfer("single"));
            ui.apply(crate::chrome::sftp::state::SftpAction::CancelTransfer("single".into()));
            LiveSftpController::apply_runtime_event(&mut ui, late);
            assert_eq!(ui.transfers[0].status, SftpTransferStatus::Cancelled);
            assert!(ui.transfers[0].error.is_none());
        })
    })
    .await
    .unwrap();
    assert!(matches!(result, Err(TransportError::Cancelled)));
    assert!(cold.pending_retries.read().is_empty());
    let restored = controller(profile).restored_items().unwrap().remove(0);
    assert_eq!(restored.status, SftpTransferStatus::Cancelled);
    assert_eq!(restored.details.checkpoint_bytes, Some(offset));
    assert!(restored.error.is_none());
}

#[tokio::test]
async fn single_pause_without_receipts_keeps_the_resume_error_after_reopening() {
    use crate::chrome::sftp::transfer_center::TransferTaskStatus as S;
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path();
    let ctrl = controller(profile);
    let target = Target::default();
    let job = target
        .start_single(ctrl.clone(), profile, &payload("single"))
        .await;
    assert!(ctrl.pause_transfer("single"));
    assert_eq!(*target.acknowledged.lock(), 0);
    job.abort();
    assert!(job.await.unwrap_err().is_cancelled());
    drop(ctrl);
    let writes = target.writes.lock().clone();
    let before = target.bytes.lock().clone();
    assert!(!before.is_empty());
    for expected in [
        SftpTransferStatus::Interrupted,
        SftpTransferStatus::Attention,
    ] {
        let cold = controller(profile);
        let mut ui = SftpWorkspaceState::seeded_for_test();
        ui.transfers = cold.restored_items().unwrap();
        assert_eq!(ui.transfers[0].status, expected);
        target.connect(&cold, "close").await;
        timeout(Duration::from_secs(8), cold.retry_transfer("single"))
            .await
            .unwrap()
            .unwrap();
        let saved = records(profile).remove(0);
        assert_eq!(saved.status, S::Attention);
        assert_eq!(saved.checkpoint_bytes.unwrap_or_default(), 0);
        assert!(saved
            .error
            .as_deref()
            .unwrap()
            .contains("No verified partial file"));
        while let Ok(event) = cold.runtime_events().try_recv() {
            LiveSftpController::apply_runtime_event(&mut ui, event);
        }
        assert_eq!(ui.transfers[0].status, SftpTransferStatus::Attention);
        assert_eq!(ui.transfers[0].error, saved.error);
        assert_eq!(*target.writes.lock(), writes);
        assert_eq!(*target.bytes.lock(), before);
    }
}

#[tokio::test]
async fn single_pause_can_resume_or_cancel_before_first_receipt() {
    use crate::chrome::sftp::transfer_center::TransferTaskStatus as S;
    for cancel in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let ctrl = controller(dir.path());
        let target = Target::default();
        let data = payload("single");
        let job = target.start_single(ctrl.clone(), dir.path(), &data).await;
        assert!(ctrl.pause_transfer("single"));
        if cancel {
            assert!(ctrl.cancel_transfer("single"));
        } else {
            assert!(ctrl.resume_transfer("single"));
        }
        assert_eq!(*target.acknowledged.lock(), 0);
        target.release.notify_one();
        let result = timeout(Duration::from_secs(8), job).await.unwrap().unwrap();
        while let Ok(event) = ctrl.progress_events().try_recv() {
            assert_ne!(event.progress.state, TransferState::Paused);
        }
        if cancel {
            assert!(matches!(result, Err(TransportError::Cancelled)));
            assert_eq!(records(dir.path())[0].status, S::Cancelled);
        } else {
            result.unwrap();
            assert_eq!(*target.bytes.lock(), data);
            assert_eq!(records(dir.path())[0].status, S::Completed);
        }
    }
}

#[tokio::test]
async fn single_pause_waits_for_ack_and_save_and_invalidates_old_confirmation() {
    use crate::chrome::sftp::transfer_center::TransferTaskStatus as S;
    for fail_save in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path();
        let ctrl = controller(profile);
        let target = Target::default();
        let data = payload("single");
        let job = target.start_single(ctrl.clone(), profile, &data).await;
        assert!(ctrl.pause_transfer("single"));
        assert_eq!(*target.acknowledged.lock(), 0);
        assert_eq!(records(profile)[0].checkpoint_bytes, None);
        let path = profile.join("sftp-transfer-center.lock");
        let lock = std::fs::File::open(&path).unwrap();
        lock.lock().unwrap();
        if fail_save {
            std::fs::remove_file(&path).unwrap();
            std::fs::create_dir(&path).unwrap();
        }
        target.release.notify_one();
        assert!(
            timeout(Duration::from_millis(200), paused_event(&ctrl))
                .await
                .is_err()
        );
        assert_ne!(records(profile)[0].status, S::Paused);
        if fail_save {
            let events = ctrl.runtime_events();
            timeout(Duration::from_secs(8), async {
                while !matches!(
                    events.recv().await.unwrap(),
                    SftpRuntimeEvent::StatusBanner(_)
                ) {}
            })
            .await
            .unwrap();
            std::fs::remove_dir(&path).unwrap();
            assert!(ctrl.resume_transfer("single"));
            assert!(ctrl.pause_transfer("single"));
        }
        drop(lock);
        let old = timeout(Duration::from_secs(8), paused_event(&ctrl))
            .await
            .unwrap();
        let n = *target.acknowledged.lock();
        assert!(n > 0 && n < data.len());
        assert_eq!(*target.bytes.lock(), data[..n]);
        assert_eq!(old.progress.bytes_transferred, n as u64);
        assert_eq!(records(profile)[0].checkpoint_bytes, Some(n as u64));
        assert_eq!(records(profile)[0].status, S::Paused);
        assert!(ctrl.resume_transfer("single"));
        assert!(ctrl.pause_transfer("single"));
        assert!(old.pause_guard.unwrap().has_changed().unwrap());
        let new = timeout(Duration::from_secs(8), paused_event(&ctrl))
            .await
            .unwrap();
        assert!(!new.pause_guard.unwrap().has_changed().unwrap());
        if fail_save {
            assert!(ctrl.cancel_transfer("single"));
        } else {
            assert!(ctrl.resume_transfer("single"));
        }
        let result = timeout(Duration::from_secs(8), job).await.unwrap().unwrap();
        if fail_save {
            assert!(matches!(result, Err(TransportError::Cancelled)));
            assert_eq!(records(profile)[0].status, S::Cancelled);
        } else {
            result.unwrap();
            assert_eq!(*target.bytes.lock(), data);
            assert_eq!(records(profile)[0].status, S::Completed);
        }
    }
}

#[tokio::test]
async fn upload_retry_checks_bytes_before_reusing_a_failed_write() {
    use crate::chrome::sftp::transfer_center::TransferTaskStatus as S;
    use sha2::{Digest, Sha256};
    for folder in [false, true] {
        for cold in [false, true] {
            for case in [
                "damage",
                "partial_damage",
                "unreadable",
                "early_eof",
                "changed",
                "both_damage",
                "both",
                "partial",
                "full",
                "drain_damage",
                "legacy_damage",
            ] {
                if case == "legacy_damage" && !(folder && cold) {
                    continue;
                }
                let dir = tempfile::tempdir().unwrap();
                let profile = dir.path();
                let ctrl = controller(profile);
                let target = Target {
                    fail_close: Arc::new(true.into()),
                    damage: case.ends_with("damage"),
                    partial: case.starts_with("partial"),
                    reject_write: matches!(case, "both" | "both_damage" | "drain_damage"),
                    mtime: 1,
                    read_fault: match case {
                        "unreadable" => Some(ReadFault::Denied),
                        "early_eof" => Some(ReadFault::EarlyEof),
                        "changed" => Some(ReadFault::Changed),
                        _ => None,
                    },
                    ..Default::default()
                };
                let job = if folder {
                    target.start(ctrl.clone(), profile, "close").await
                } else {
                    target
                        .start_single(ctrl.clone(), profile, &payload("close"))
                        .await
                };
                let id = records(profile)
                    .into_iter()
                    .find(|r| r.is_directory == folder)
                    .unwrap()
                    .id;
                if case == "drain_damage" {
                    assert!(ctrl.pause_transfer(&id));
                }
                target.release.notify_one();
                let error = timeout(Duration::from_secs(10), job)
                    .await
                    .unwrap()
                    .unwrap()
                    .unwrap_err();
                eprintln!("folder={folder} cold={cold} case={case} error={error:?}");
                assert_eq!(
                    matches!(error, TransportError::PermissionDenied(_)),
                    target.reject_write
                );
                assert!(records(profile).iter().all(|r| r.status == S::Failed));
                if case == "legacy_damage" {
                    let mut child = records(profile)
                        .into_iter()
                        .find(|r| !r.is_directory)
                        .unwrap();
                    child.status = S::Completed;
                    child.checkpoint_bytes = None;
                    child.source_last_modified = None;
                    ctrl.history.as_ref().unwrap().save(child, None).unwrap();
                }
                let before = target.bytes.lock().clone();
                target.writes.lock().clear();
                let retry = if cold {
                    drop(ctrl);
                    let fresh = controller(profile);
                    target.connect(&fresh, "close").await;
                    fresh
                } else {
                    ctrl
                };
                let result = timeout(Duration::from_secs(10), retry.retry_transfer(&id))
                    .await
                    .unwrap();
                let after = target.bytes.lock().clone();
                let writes = target.writes.lock();
                let rows = records(profile);
                let source = std::fs::read(profile.join("close/data")).unwrap();
                assert!(source == payload("close"));
                assert_eq!(rows.len(), 1 + usize::from(folder));
                eprintln!(
                    "retry={result:?} prefix={} writes={writes:?} rows={:?} src={:x} before={:x} after={:x}",
                    before.len(), rows.iter().map(|r| (r.status,r.checkpoint_bytes)).collect::<Vec<_>>(),
                    Sha256::digest(&source), Sha256::digest(&before), Sha256::digest(&after)
                );
                if target.damage || target.read_fault.is_some() {
                    assert!(result
                        .unwrap_err()
                        .to_string()
                        .contains("confirm the destination"));
                    assert!(writes.is_empty());
                    assert!(before == after);
                    assert!(rows.iter().all(|r| r.status == S::Failed));
                } else {
                    result.unwrap();
                    assert!(rows.iter().all(|r| r.status == S::Completed));
                    let offset = match case {
                        "both" => 32768,
                        "partial" => 90123,
                        _ => 3_000_123,
                    };
                    assert_eq!(before.len(), offset);
                    assert_eq!(
                        writes.first().copied(),
                        (offset < source.len()).then_some(offset as u64)
                    );
                    assert!(source == after);
                }
            }
        }
    }
}

#[tokio::test]
async fn folder_upload_disconnect_before_tail_ack_or_close_checks_bytes_on_cold_retry() {
    use crate::chrome::sftp::transfer_center::TransferTaskStatus as S;
    let data = payload("peer");
    for (stage, end) in [("middle", Some(65536)), ("tail", Some(data.len())), ("close", None)] {
        for changed in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let profile = dir.path();
            let ctrl = controller(profile);
            let cut = Arc::new(Notify::new());
            let mut target = Target {
                disconnect: Some(cut.clone()),
                hold_write_end: end,
                hold_close: end.is_none(),
                ..Default::default()
            };
            let job = target.start(ctrl.clone(), profile, "peer").await;
            target.release.notify_one();
            let gate = if end.is_some() { &target.first_write } else { &target.closing };
            timeout(Duration::from_secs(10), gate.notified()).await.unwrap();
            let len = end.unwrap_or(data.len());
            assert!(*target.bytes.lock() == data[..len]);
            let ack = *target.acknowledged.lock();
            if end.is_some() {
                assert!(ack < len);
            } else {
                assert_eq!(ack, len);
            }
            cut.notify_one();
            let error = timeout(Duration::from_secs(15), job).await.unwrap().unwrap().unwrap_err();
            target.release.notify_one();
            let rows = records(profile);
            assert_eq!(rows.len(), 2);
            assert!(rows.iter().all(|r| r.status == S::Failed));
            let root = rows.iter().find(|r| r.is_directory).unwrap();
            let checkpoint = rows.iter().find(|r| !r.is_directory).unwrap().checkpoint_bytes;
            assert!(checkpoint.unwrap_or_default() <= ack as u64);
            drop(ctrl);

            if changed {
                target.bytes.lock()[len - 1] ^= 1;
            }
            let before = target.bytes.lock().clone();
            target.writes.lock().clear();
            target.disconnect = None;
            target.hold_write_end = None;
            target.hold_close = false;
            let cold = controller(profile);
            target.connect(&cold, "peer").await;
            let result = timeout(Duration::from_secs(15), cold.retry_transfer(&root.id)).await.unwrap();
            let writes = target.writes.lock();
            let saved = records(profile);
            eprintln!("{stage} changed={changed} ack={ack} stored={len} checkpoint={checkpoint:?} error={error:?} retry={result:?} writes={}", writes.len());
            assert_eq!(saved.len(), 2);
            assert!(std::fs::read(profile.join("peer/data")).unwrap() == data);
            // Even a full-length file is not a verified checkpoint after transport loss.
            assert!(result.unwrap_err().to_string().contains("No verified partial file"));
            assert!(writes.is_empty());
            assert!(*target.bytes.lock() == before);
            assert!(saved.iter().all(|r| r.status == S::Failed));
            drop(writes);

            // Move the unverified destination aside before explicitly retrying from zero.
            let original = std::mem::take(&mut *target.bytes.lock());
            target.release.notify_one();
            timeout(Duration::from_secs(15), cold.retry_transfer(&root.id)).await.unwrap().unwrap();
            assert_eq!(target.writes.lock().first(), Some(&0));
            assert!(*target.bytes.lock() == data);
            assert!(original == before);
            let completed = records(profile);
            assert_eq!(completed.len(), 2);
            assert!(completed.iter().all(|r| r.status == S::Completed));
        }
    }
}

#[tokio::test]
async fn folder_pause_resumed_child_checkpoints_the_last_ack_before_close() {
    use crate::chrome::sftp::transfer_center::TransferTaskStatus as S;
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path();
    let ctrl = controller(profile);
    let mut target = Target {
        hold_close: true,
        ..Default::default()
    };
    let data = payload("peer");
    let job = target.start(ctrl.clone(), profile, "peer").await;
    let root = records(profile)
        .into_iter()
        .find(|t| t.is_directory)
        .unwrap();
    let child = || {
        records(profile)
            .into_iter()
            .find(|t| !t.is_directory)
            .unwrap()
    };
    assert!(ctrl.pause_transfer(&root.id));
    target.release.notify_one();
    timeout(Duration::from_secs(8), confirmation(&ctrl))
        .await
        .unwrap();
    let prefix = *target.acknowledged.lock();
    assert_eq!(child().status, S::Paused);
    assert_eq!(child().checkpoint_bytes, Some(prefix as u64));

    // Resume clears the pause but must not count the unacknowledged WRITE.
    target
        .hold_next_write
        .store(true, std::sync::atomic::Ordering::Release);
    assert!(ctrl.resume_transfer(&root.id));
    timeout(Duration::from_secs(8), target.first_write.notified())
        .await
        .unwrap();
    assert!(target.bytes.lock().len() > prefix);
    assert_eq!(*target.acknowledged.lock(), prefix);
    assert_eq!(child().status, S::Transferring);
    assert_eq!(child().checkpoint_bytes, Some(prefix as u64));
    target.release.notify_one();
    timeout(Duration::from_secs(8), target.closing.notified())
        .await
        .unwrap();
    assert_eq!(*target.acknowledged.lock(), data.len());
    assert!(*target.bytes.lock() == data);
    timeout(Duration::from_secs(4), async {
        while child().checkpoint_bytes != Some(data.len() as u64) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert!(records(profile).iter().all(|t| t.status == S::Transferring));

    job.abort();
    assert!(job.await.unwrap_err().is_cancelled());
    drop(ctrl);
    let cold = controller(profile);
    let items = cold.restored_items().unwrap();
    assert_eq!(items.len(), 2);
    assert!(items
        .iter()
        .all(|i| i.status == SftpTransferStatus::Interrupted));
    target.hold_close = false;
    target.connect(&cold, "peer").await;
    let writes = target.writes.lock().len();
    timeout(
        Duration::from_secs(10),
        cold.resume_folder(
            &root.id,
            LOCAL_FS_KEY,
            "peer",
            &root.source_path,
            &root.target_path,
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(target.writes.lock().len(), writes);
    assert!(*target.bytes.lock() == data);
    assert!(records(profile).iter().all(|t| t.status == S::Completed));
}

#[tokio::test]
async fn folder_pause_cold_reopen_requires_durable_contiguous_receipts() {
    use crate::chrome::sftp::transfer_center::TransferTaskStatus as Status;
    for drained in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path();
        let ctrl = controller(profile);
        let target = Target::default();
        let job = target.start(ctrl.clone(), profile, "peer").await;
        let root = records(profile)
            .into_iter()
            .find(|t| t.is_directory)
            .unwrap();
        assert!(ctrl.pause_transfer(&root.id));
        assert!(timeout(Duration::from_millis(80), confirmation(&ctrl))
            .await
            .is_err());
        assert_eq!(*target.acknowledged.lock(), 0);
        assert!(!target.bytes.lock().is_empty());
        if drained {
            let lock = std::fs::File::open(profile.join("sftp-transfer-center.lock")).unwrap();
            lock.lock().unwrap();
            target.release.notify_one();
            assert!(timeout(Duration::from_millis(200), confirmation(&ctrl))
                .await
                .is_err());
            assert!(*target.acknowledged.lock() > 0);
            assert!(records(profile).iter().all(|t| t.status != Status::Paused));
            drop(lock);
            let event = timeout(Duration::from_secs(8), confirmation(&ctrl))
                .await
                .unwrap();
            assert_eq!(event.progress.transfer_id, root.id);
            let saved = records(profile);
            assert_eq!(saved.len(), 2);
            assert!(saved.iter().all(|t| t.status == Status::Paused));
            let child = saved.iter().find(|t| !t.is_directory).unwrap();
            let prefix = *target.acknowledged.lock();
            assert_eq!(child.checkpoint_bytes, Some(prefix as u64));
            assert_eq!(*target.bytes.lock(), payload("peer")[..prefix]);
        }
        job.abort();
        assert!(job.await.unwrap_err().is_cancelled());
        drop(ctrl);
        let cold = controller(profile);
        let restored = cold.restored_items().unwrap();
        assert_eq!(restored.len(), 2);
        assert!(restored
            .iter()
            .all(|t| t.status == SftpTransferStatus::Interrupted));
        target.connect(&cold, "peer").await;
        let before = target.bytes.lock().clone();
        let result = timeout(
            Duration::from_secs(10),
            cold.resume_folder(
                &root.id,
                LOCAL_FS_KEY,
                "peer",
                &root.source_path,
                &root.target_path,
            ),
        )
        .await
        .unwrap();
        if drained {
            assert_eq!(result.unwrap().state, TransferState::Completed);
            assert_eq!(*target.bytes.lock(), payload("peer"));
            assert!(records(profile)
                .iter()
                .all(|t| t.status == Status::Completed));
        } else {
            assert!(result
                .unwrap_err()
                .to_string()
                .contains("No verified partial file"));
            assert_eq!(*target.bytes.lock(), before);
        }
    }
}

#[tokio::test]
async fn folder_pause_can_resume_or_cancel_before_first_receipt() {
    use crate::chrome::sftp::transfer_center::TransferTaskStatus as Status;
    for cancel in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path();
        let ctrl = controller(profile);
        let target = Target::default();
        let job = target.start(ctrl.clone(), profile, "peer").await;
        let root = records(profile).into_iter().find(|t| t.is_directory).unwrap();
        assert!(ctrl.pause_transfer(&root.id));
        assert_eq!(*target.acknowledged.lock(), 0);
        if cancel {
            assert!(ctrl.cancel_transfer(&root.id));
        } else {
            assert!(ctrl.resume_transfer(&root.id));
        }
        target.release.notify_one();
        let result = timeout(Duration::from_secs(8), job).await.unwrap().unwrap();
        let expected = if cancel {
            assert!(matches!(result, Err(TransportError::Cancelled)));
            let bytes = target.bytes.lock();
            assert_eq!(*bytes, payload("peer")[..bytes.len()]);
            Status::Cancelled
        } else {
            assert_eq!(result.unwrap().state, TransferState::Completed);
            assert_eq!(*target.bytes.lock(), payload("peer"));
            Status::Completed
        };
        assert!(records(profile).iter().all(|t| t.status == expected));
        while let Ok(event) = ctrl.progress_events().try_recv() {
            assert_ne!(event.progress.state, TransferState::Paused);
        }
    }
}

#[tokio::test]
async fn folder_pause_failed_checkpoint_can_resume_repause_and_cancel() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path();
    let ctrl = controller(profile);
    let target = Target::default();
    let job = target.start(ctrl.clone(), profile, "peer").await;
    let root = records(profile)
        .into_iter()
        .find(|t| t.is_directory)
        .unwrap();
    let lock = profile.join("sftp-transfer-center.lock");
    std::fs::remove_file(&lock).unwrap();
    std::fs::create_dir(&lock).unwrap();
    assert!(ctrl.pause_transfer(&root.id));
    target.release.notify_one();
    let events = ctrl.runtime_events();
    timeout(Duration::from_secs(8), async {
        while !matches!(
            events.recv().await.unwrap(),
            SftpRuntimeEvent::StatusBanner(_)
        ) {}
    })
    .await
    .unwrap();
    let failure = timeout(Duration::from_secs(5), async {
        let updates = ctrl.progress_events();
        loop {
            let update = updates.recv().await.unwrap();
            if update.details.pause_failure.is_some() {
                break update;
            }
        }
    }).await.unwrap();
    assert_eq!(failure.progress.transfer_id, root.id);
    let guard = failure.pause_guard.unwrap();
    assert!(!guard.has_changed().unwrap());
    assert!(timeout(Duration::from_millis(150), confirmation(&ctrl))
        .await
        .is_err());
    std::fs::remove_dir(&lock).unwrap();
    assert!(ctrl.resume_transfer(&root.id));
    assert!(guard.has_changed().unwrap());
    assert!(ctrl.pause_transfer(&root.id));
    let event = timeout(Duration::from_secs(8), confirmation(&ctrl))
        .await
        .unwrap();
    assert_eq!(event.progress.transfer_id, root.id);
    let offset = *target.acknowledged.lock();
    assert_eq!(
        records(profile)
            .iter()
            .find(|t| !t.is_directory)
            .unwrap()
            .checkpoint_bytes,
        Some(offset as u64)
    );
    assert!(ctrl.cancel_transfer(&root.id));
    assert!(matches!(
        timeout(Duration::from_secs(8), job).await.unwrap().unwrap(),
        Err(TransportError::Cancelled)
    ));
    assert!(ctrl
        .restored_items()
        .unwrap()
        .iter()
        .all(|t| t.status == SftpTransferStatus::Cancelled));
}

#[cfg(feature = "ui-tests")]
#[tokio::test]
async fn folder_pause_waits_for_parent_save_and_invalidates_queued_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path();
    let ctrl = controller(profile);
    let target = Target::default();
    target.connect(&ctrl, "peer").await;
    let source = profile.join("source");
    std::fs::create_dir(&source).unwrap();
    for n in 0..8 {
        std::fs::write(source.join(n.to_string()), [n]).unwrap();
    }
    let (admit, admitted) = std::sync::mpsc::channel();
    *ctrl.before_test_folder_copy.write() = Some(admit);
    let worker = ctrl.clone();
    let job = tokio::spawn(async move {
        worker
            .run_folder_copy(
                LOCAL_FS_KEY,
                "peer",
                source.to_str().unwrap(),
                "/dest",
                false,
                None,
            )
            .await
    });
    let (children, admitted) = tokio::task::spawn_blocking(move || {
        let children: Vec<_> = (0..6)
            .map(|_| admitted.recv_timeout(Duration::from_secs(5)).unwrap().1)
            .collect();
        (children, admitted)
    })
    .await
    .unwrap();
    let root = records(profile).pop().unwrap();
    assert_eq!(root.total_bytes, 8);
    let lock = std::fs::File::open(profile.join("sftp-transfer-center.lock")).unwrap();
    lock.lock().unwrap();
    assert!(ctrl.pause_transfer(&root.id));
    for child in children {
        child.send(()).unwrap();
    }
    assert!(timeout(Duration::from_millis(100), confirmation(&ctrl))
        .await
        .is_err());
    assert!(ctrl.resume_transfer(&root.id));
    assert!(ctrl.pause_transfer(&root.id));
    drop(lock);
    let old = timeout(Duration::from_secs(5), confirmation(&ctrl))
        .await
        .unwrap();
    assert!(!old.pause_guard.as_ref().unwrap().has_changed().unwrap());
    assert_eq!(old.progress.total_bytes, Some(8));
    assert_eq!(records(profile).len(), 1);
    assert!(admitted.try_recv().is_err());
    assert!(ctrl.resume_transfer(&root.id));
    assert!(ctrl.pause_transfer(&root.id));
    assert!(old.pause_guard.unwrap().has_changed().unwrap());
    let new = timeout(Duration::from_secs(5), confirmation(&ctrl))
        .await
        .unwrap();
    assert!(!new.pause_guard.unwrap().has_changed().unwrap());
    assert!(ctrl.cancel_transfer(&root.id));
    assert!(matches!(
        timeout(Duration::from_secs(5), job).await.unwrap().unwrap(),
        Err(TransportError::Cancelled)
    ));
    assert!(target.bytes.lock().is_empty());
}

mod folder_tail;
mod single_retry;
mod cancel_retry;
mod save_as;

#[tokio::test]
async fn queued_file_pause_releases_capacity_until_explicit_resume() {
    for folder in [false, true] {
        timeout(Duration::from_secs(12), async {
            let dir = tempfile::tempdir().unwrap();
            let ctrl = controller(dir.path());
            let target = Target::default();
            target.connect(&ctrl, "peer").await;
            ctrl.set_transfer_concurrency(1);
            let cancel = CancellationToken::new();
            let held = ctrl.concurrency_gate.acquire(&cancel).await.unwrap();
            let source = dir.path().join("source");
            std::fs::create_dir(&source).unwrap();
            let data = b"queued transfer";
            std::fs::write(source.join("data"), data).unwrap();
            let worker = ctrl.clone();
            let job = tokio::spawn(async move {
                if folder {
                    worker.run_folder_copy(
                        LOCAL_FS_KEY, "peer", source.to_str().unwrap(), "/out-peer", false, None,
                    ).await
                } else {
                    worker.transfer_file(
                        "single".into(), LOCAL_FS_KEY, "peer", source.join("data").to_str().unwrap(),
                        "/out/data", "local", "peer", None,
                    ).await
                }
            });
            let events = ctrl.progress_events();
            let id = loop {
                let update = events.recv().await.unwrap();
                if update.progress.state == TransferState::Queued {
                    break update.details.parent_id.unwrap_or(update.progress.transfer_id);
                }
            };
            assert!(ctrl.pause_transfer(&id));
            assert!(ctrl.pause_transfer(&id));
            let first = paused_event(&ctrl).await;
            assert_eq!(first.progress.transfer_id, id);
            assert_eq!(first.details.is_directory, folder);
            drop(held);
            // A different writer gets the only slot even while the original is parked.
            let other = ctrl.concurrency_gate.acquire(&cancel).await.unwrap();
            assert!(target.writes.lock().is_empty());
            assert!(ctrl.resume_transfer(&id));
            assert!(ctrl.pause_transfer(&id));
            assert!(first.pause_guard.unwrap().has_changed().unwrap());
            loop {
                let next = paused_event(&ctrl).await;
                assert_eq!(next.progress.transfer_id, id);
                if !next.pause_guard.unwrap().has_changed().unwrap() { break; }
            }
            assert!(ctrl.resume_transfer(&id));
            loop {
                let update = events.recv().await.unwrap();
                if update.progress.state == TransferState::Queued { break; }
            }
            assert!(target.writes.lock().is_empty());
            target.release.notify_one();
            drop(other);
            job.await.unwrap().unwrap();
            assert_eq!(*target.writes.lock(), vec![0]);
            assert_eq!(target.bytes.lock().as_slice(), data);
        }).await.unwrap();
    }
}

#[tokio::test]
async fn queued_file_pause_compressed_upload_can_cancel_without_starting() {
    timeout(Duration::from_secs(8), async {
        let dir = tempfile::tempdir().unwrap();
        let ctrl = controller(dir.path());
        ctrl.set_transfer_concurrency(1);
        let cancel = CancellationToken::new();
        let held = ctrl.concurrency_gate.acquire(&cancel).await.unwrap();
        let upload = ctrl.upload_folder_compressed("peer", dir.path(), "/out", Some("packed"));
        let commands = async {
            let events = ctrl.progress_events();
            assert_eq!(events.recv().await.unwrap().progress.state, TransferState::Queued);
            assert!(ctrl.pause_transfer("packed"));
            assert!(ctrl.pause_transfer("packed"));
            assert_eq!(paused_event(&ctrl).await.progress.transfer_id, "packed");
            drop(held);
            let _other = ctrl.concurrency_gate.acquire(&cancel).await.unwrap();
            assert!(ctrl.cancel_transfer("packed"));
        };
        let (outcome, ()) = tokio::join!(upload, commands);
        assert!(matches!(outcome, Err(TransportError::Cancelled)));
        assert_eq!(records(dir.path())[0].status,
            crate::chrome::sftp::transfer_center::TransferTaskStatus::Cancelled);
    }).await.unwrap();
}

#[tokio::test]
async fn queued_file_pause_failed_save_can_retry_then_resume_or_cancel() {
    use crate::chrome::sftp::{SftpAction, transfer_center::TransferTaskStatus as Status};
    for compressed in [false, true] {
        timeout(Duration::from_secs(8), async {
            let dir = tempfile::tempdir().unwrap();
            let profile = dir.path();
            let ctrl = controller(profile);
            ctrl.set_transfer_concurrency(1);
            let held = ctrl.concurrency_gate.acquire(&CancellationToken::new()).await.unwrap();
            let src = profile.join("source");
            let dst = profile.join("target");
            std::fs::write(&src, b"queued").unwrap();
            let job = async {
                if compressed {
                    ctrl.upload_folder_compressed("peer", profile, "/out", Some("queued")).await
                } else {
                    ctrl.transfer_file(
                        "queued".into(), LOCAL_FS_KEY, LOCAL_FS_KEY,
                        src.to_str().unwrap(), dst.to_str().unwrap(), "local", "local", None,
                    ).await
                }
            };
            let commands = async {
                let events = ctrl.progress_events();
                let mut ui = SftpWorkspaceState::seeded_for_test();
                ui.transfers.clear();
                let apply = |ui: &mut SftpWorkspaceState, update: LiveTransferUpdate| {
                    LiveSftpController::apply_transfer_progress_to_workspace(
                        ui, &update.progress, &update.source_label, &update.target_label, update.details,
                    );
                };
                apply(&mut ui, events.recv().await.unwrap());
                assert_eq!(ui.transfers[0].status, SftpTransferStatus::Queued);
                let lock = profile.join("sftp-transfer-center.lock");
                std::fs::remove_file(&lock).unwrap();
                std::fs::create_dir(&lock).unwrap();
                assert!(ctrl.pause_transfer("queued"));
                ui.apply(SftpAction::PauseTransfer("queued".into()));
                let failure = events.recv().await.unwrap();
                assert_ne!(failure.progress.state, TransferState::Paused);
                let guard = failure.pause_guard.clone().unwrap();
                apply(&mut ui, failure);
                assert!(ui.transfers[0].pause_failed());
                assert_eq!(records(profile)[0].status, Status::Queued);
                assert!(!dst.exists());

                std::fs::remove_dir(&lock).unwrap();
                assert!(ctrl.pause_transfer("queued"));
                ui.apply(SftpAction::PauseTransfer("queued".into()));
                assert!(guard.has_changed().unwrap());
                apply(&mut ui, events.recv().await.unwrap());
                assert_eq!(ui.transfers[0].status, SftpTransferStatus::Paused);
                assert!(ui.transfers[0].details.pause_failure.is_none());
                assert_eq!(records(profile)[0].status, Status::Paused);
                if compressed {
                    assert!(ctrl.cancel_transfer("queued"));
                } else {
                    assert!(ctrl.resume_transfer("queued"));
                    ui.apply(SftpAction::ResumeTransfer("queued".into()));
                    apply(&mut ui, events.recv().await.unwrap());
                    assert_eq!(ui.transfers[0].status, SftpTransferStatus::Queued);
                }
                drop(held);
            };
            let (result, ()) = tokio::join!(job, commands);
            if compressed {
                assert!(matches!(result, Err(TransportError::Cancelled)));
                assert_eq!(records(profile)[0].status, Status::Cancelled);
            } else {
                result.unwrap();
                assert_eq!(std::fs::read(&dst).unwrap(), b"queued");
                assert_eq!(records(profile)[0].status, Status::Completed);
            }
        }).await.unwrap();
    }
}

#[tokio::test]
async fn folder_resume_tree_releases_individually_parked_upload() {
    timeout(Duration::from_secs(10), async {
        let dir = tempfile::tempdir().unwrap();
        let ctrl = controller(dir.path());
        let target = Target::default();
        target.connect(&ctrl, "peer").await;
        ctrl.set_transfer_concurrency(1);
        let held = ctrl.concurrency_gate.acquire(&CancellationToken::new()).await.unwrap();
        let src = dir.path().join("folder");
        std::fs::create_dir(&src).unwrap();
        std::fs::write(src.join("data"), b"resume folder").unwrap();
        let job = ctrl.run_folder_copy(
            LOCAL_FS_KEY, "peer", src.to_str().unwrap(), "/out-peer", false, None,
        );
        let controls = async {
            let events = ctrl.progress_events();
            let (parent, child) = loop {
                let event = events.recv().await.unwrap();
                if let Some(parent) = event.details.parent_id {
                    assert_eq!(event.progress.state, TransferState::Queued);
                    break (parent, event.progress.transfer_id);
                }
            };
            assert!(ctrl.pause_transfer(&child));
            assert_eq!(paused_event(&ctrl).await.progress.transfer_id, child);
            assert!(ctrl.pause_transfer(&parent));
            // The parent pause can also republish the child's durable checkpoint.
            while paused_event(&ctrl).await.progress.transfer_id != parent {}
            assert!(ctrl.resume_transfer(&parent));
            assert!(!ctrl.control_epochs.is_pause_latched(&child));
            assert!(target.writes.lock().is_empty());
            target.release.notify_one();
            drop(held);
        };
        let (outcome, ()) = tokio::join!(job, controls);
        assert_eq!(outcome.unwrap().state, TransferState::Completed);
        assert_eq!(*target.writes.lock(), vec![0]);
        assert_eq!(target.bytes.lock().as_slice(), b"resume folder");
    }).await.unwrap();
}

#[test]
fn folder_resume_tree_preserves_terminal_siblings_and_child_only_resume_stays_parked() {
    use crate::chrome::sftp::SftpAction;
    use SftpTransferStatus::{Active, Cancelled, Completed, Failed, Paused, Queued};
    let mut ui = SftpWorkspaceState::default();
    for (id, state) in [
        ("folder", TransferState::Running), ("one", TransferState::Running),
        ("two", TransferState::Running), ("denied", TransferState::Failed),
        ("stopped", TransferState::Cancelled), ("done", TransferState::Completed),
    ] {
        let progress = TransferProgress {
            transfer_id: id.into(), direction: TransferDirection::Upload, state,
            source_path: format!("/source/{id}"), dest_path: format!("/target/{id}"),
            bytes_transferred: 1, bytes_per_sec: 0, total_bytes: Some(2), checkpoint: None,
            error: (id == "denied").then(|| "Permission denied".into()),
        };
        LiveSftpController::apply_transfer_progress_to_workspace(
            &mut ui, &progress, "local", "peer", TransferDetails {
                is_directory: id == "folder",
                parent_id: (id != "folder").then(|| "folder".into()),
                ..Default::default()
            },
        );
    }
    let check = |ui: &SftpWorkspaceState, id: &str, status: SftpTransferStatus| {
        assert_eq!(ui.transfers.iter().find(|row| row.id == id).unwrap().status, status);
        assert_eq!(ui.transfer_center.get_task(id).unwrap().status, status.to_task_status());
    };
    check(&ui, "one", Active);
    for id in ["one", "two", "folder"] {
        ui.apply(SftpAction::PauseTransfer(id.into()));
    }
    ui.apply(SftpAction::ResumeTransfer("one".into()));
    check(&ui, "one", Paused);
    check(&ui, "folder", Paused);
    ui.apply(SftpAction::ResumeTransfer("folder".into()));
    for id in ["folder", "one", "two"] {
        check(&ui, id, Queued);
        assert!(!ui.user_paused.contains(id));
    }
    check(&ui, "denied", Failed);
    check(&ui, "stopped", Cancelled);
    check(&ui, "done", Completed);
    assert_eq!(ui.transfers.iter().find(|row| row.id == "denied").unwrap().error.as_deref(), Some("Permission denied"));
}

#[tokio::test]
async fn compressed_pause_delayed_tick_does_not_repark_resumed_upload() {
    use crate::chrome::sftp::{SftpAction, transfer_center::TransferTaskStatus as Status};
    timeout(Duration::from_secs(8), async {
        let dir = tempfile::tempdir().unwrap();
        let ctrl = controller(dir.path());
        ctrl.set_transfer_concurrency(1);
        let held = ctrl.concurrency_gate.acquire(&CancellationToken::new()).await.unwrap();
        let job = ctrl.upload_folder_compressed("peer", dir.path(), "/out", Some("packed"));
        tokio::pin!(job);
        let events = ctrl.progress_events();
        let mut tick = tokio::select! {
            update = events.recv() => update.unwrap().progress,
            _ = &mut job => panic!("upload ran without admission"),
        };
        // Drive the registered stream directly, without polling admission again
        // until the end. The queued copy alone uses writer pause receipts.
        let handle = ctrl.active_transfers.read().get("packed").unwrap().clone();
        assert!(!handle.details.confirm_pause);
        let mut ui = SftpWorkspaceState::seeded_for_test();
        ui.transfers.clear();
        let apply = |ui: &mut SftpWorkspaceState, progress: &TransferProgress| {
            LiveSftpController::apply_transfer_progress_to_workspace(
                ui, progress, &handle.source_label, &handle.target_label, handle.details.clone(),
            );
        };
        tick.state = TransferState::Running;
        tick.total_bytes = Some(100);
        tick.bytes_transferred = 40;
        apply(&mut ui, &tick);
        assert!(ctrl.pause_transfer("packed"));
        ui.apply(SftpAction::PauseTransfer("packed".into()));
        tick.state = TransferState::Paused;
        let old = LiveSftpController::progress_update(&handle, &tick);
        apply(&mut ui, &tick);
        assert_eq!(ui.transfers[0].status, SftpTransferStatus::Paused);

        assert!(ctrl.resume_transfer("packed"));
        ui.apply(SftpAction::ResumeTransfer("packed".into()));
        assert!(old.pause_guard.unwrap().has_changed().unwrap());
        assert!(ctrl.record_transfer(&handle, &tick).await);
        assert_eq!(records(dir.path())[0].status, Status::Transferring);
        let mut current = tick.clone();
        current.state = TransferState::Running;
        current.bytes_transferred = 60;
        apply(&mut ui, &current);
        apply(&mut ui, &old.progress);
        assert_eq!(ui.transfers[0].status, SftpTransferStatus::Active);
        assert_eq!(ui.transfer_center.get_task("packed").unwrap().status, Status::Transferring);

        assert!(ctrl.pause_transfer("packed"));
        ui.apply(SftpAction::PauseTransfer("packed".into()));
        current.state = TransferState::Paused;
        let next = LiveSftpController::progress_update(&handle, &current);
        assert!(!next.pause_guard.unwrap().has_changed().unwrap());
        apply(&mut ui, &current);
        assert_eq!(ui.transfers[0].status, SftpTransferStatus::Paused);
        assert!(ctrl.cancel_transfer("packed"));
        drop(held);
        assert!(matches!(job.await, Err(TransportError::Cancelled)));
    }).await.unwrap();
}

#[tokio::test]
async fn queued_file_pause_keeps_priority_while_regular_resume_rejoins_the_tail() {
    use crate::chrome::sftp::SftpAction;
    for prioritize in [false, true] {
        timeout(Duration::from_secs(8), async {
            let dir = tempfile::tempdir().unwrap();
            let ctrl = controller(dir.path());
            ctrl.set_transfer_concurrency(1);
            let held = ctrl.concurrency_gate.acquire(&CancellationToken::new()).await.unwrap();
            let events = ctrl.progress_events();
            let mut ui = SftpWorkspaceState::seeded_for_test();
            ui.transfers.clear();
            let apply = |ui: &mut SftpWorkspaceState, event: LiveTransferUpdate| {
                LiveSftpController::apply_transfer_progress_to_workspace(
                    ui, &event.progress, &event.source_label, &event.target_label, event.details,
                );
            };
            let mut jobs = Vec::new();
            for id in ["a", "b", "c"] {
                let worker = ctrl.clone();
                let src = dir.path().join(format!("{id}-source"));
                let dst = dir.path().join(id);
                std::fs::write(&src, id).unwrap();
                jobs.push(tokio::spawn(async move {
                    worker.transfer_file(id.into(), LOCAL_FS_KEY, LOCAL_FS_KEY,
                        src.to_str().unwrap(), dst.to_str().unwrap(), "local", "local", None).await
                }));
                let queued = events.recv().await.unwrap();
                assert_eq!(queued.progress.state, TransferState::Queued);
                assert_eq!(queued.progress.transfer_id, id);
                apply(&mut ui, queued);
            }
            if prioritize {
                assert!(ctrl.prioritize_transfer("b"));
                ui.apply(SftpAction::PrioritizeTransfer("b".into()));
            }
            assert!(ctrl.pause_transfer("b"));
            assert!(ctrl.pause_transfer("b"));
            ui.apply(SftpAction::PauseTransfer("b".into()));
            apply(&mut ui, paused_event(&ctrl).await);
            if prioritize {
                assert!(ctrl.prioritize_transfer("c"));
                ui.apply(SftpAction::PrioritizeTransfer("c".into()));
            }
            assert!(ctrl.resume_transfer("b"));
            ui.apply(SftpAction::ResumeTransfer("b".into()));
            let resumed = events.recv().await.unwrap();
            assert_eq!(resumed.progress.state, TransferState::Queued);
            assert_eq!(resumed.progress.transfer_id, "b");
            apply(&mut ui, resumed);
            let row = ui.transfers.iter().find(|t| t.id == "b").unwrap();
            assert_eq!(row.details.priority > 0, prioritize);
            assert!(!row.details.reconnect_required);
            drop(held);

            let mut order = Vec::new();
            while order.len() < 3 {
                let update = events.recv().await.unwrap();
                if update.progress.state == TransferState::Completed {
                    order.push(update.progress.transfer_id);
                }
            }
            assert_eq!(order, if prioritize { ["c", "b", "a"] } else { ["a", "c", "b"] });
            for job in jobs { job.await.unwrap().unwrap(); }
            for id in ["a", "b", "c"] {
                assert_eq!(std::fs::read_to_string(dir.path().join(id)).unwrap(), id);
            }
        }).await.unwrap();
    }
}
