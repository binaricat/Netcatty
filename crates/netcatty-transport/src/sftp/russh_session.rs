use super::*;

/// Real SFTP v3 session built on `russh_sftp::client::RawSftpSession` with:
/// - `<= 32 KiB` pipelined streaming reads/writes
/// - Immediate abort on SSH transport disconnect/EOF (#15 #7, #11)
/// - Sticky `GB18030` -> `UTF-8` auto-encoding demotion (#15 #7)
/// - Symlink target resolution & recursive delete cycle protection
pub struct RusshSftpSession {
    #[cfg(feature = "sftp-test")]
    pub on_write_submitted: Option<Arc<dyn Fn(u64, usize) + Send + Sync>>,
    pub(super) pool_lease: Arc<Mutex<Option<crate::ssh::SshChannelLease>>>,
    pub(super) atomic_rename:bool,
    pub(super) raw: Arc<RawSftpSession>,
    pub(super) ssh_conn: Arc<SshClientConnection>,
    pub(super) disconnect_rx: watch::Receiver<bool>,
    pub(super) encoding: FilenameEncodingDetector,
    pub(super) sudo_mode: bool,
    pub(super) closed: Arc<AtomicBool>,
}

pub(super) struct ControlledUpload<'a> {
    pub(super) control: &'a TransferController,
    pub(super) progress: &'a mut (dyn FnMut(u64, TransferState) + Send),
}

pub(super) async fn write_window<F>(
    offset: u64,
    first: Option<Bytes>,
    chunks: async_channel::Receiver<Bytes>,
    cancel: CancellationToken,
    mut disconnected: watch::Receiver<bool>,
    depth: usize,
    mut upload: Option<ControlledUpload<'_>>,
    mut send: impl FnMut(u64, &[u8]) -> Result<F, TransportError>,
) -> Result<u64, TransportError>
where
    F: std::future::Future<Output = Result<(), TransportError>> + Unpin,
{
    let mut pending: VecDeque<(F, u64, u64)> = VecDeque::with_capacity(depth);
    let mut frontier = ConcurrentRangeFrontier::new(offset);
    let mut pos = offset;
    let mut chunk = first.unwrap_or_default();
    let mut eof = false;
    let mut parked = false;
    loop {
        if cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        if *disconnected.borrow_and_update() {
            return Err(TransportError::Io(
                "SFTP transport dropped during write".into(),
            ));
        }
        if eof && pending.is_empty() {
            return Ok(frontier.contiguous_checkpoint().saturating_sub(offset));
        }
        let paused = upload
            .as_ref()
            .is_some_and(|upload| upload.control.is_paused());
        // At a full window the last ACK can precede observing EOF. Look ahead
        // without dispatching another WRITE so a finished file goes to CLOSE.
        let check_eof = paused && pending.is_empty() && chunk.is_empty()
            && upload.as_ref().is_some_and(|u| u.control.parent_paused.is_none());
        if paused && pending.is_empty() && !check_eof {
            let upload = upload.as_mut().unwrap();
            parked = true;
            (upload.progress)(frontier.contiguous_checkpoint(), TransferState::Paused);
            // A rapid resume must not let the writer outrun a queued pause receipt.
            if let Some(receipt) = &upload.control.pause_receipt {
                tokio::select! {
                    _ = cancel.cancelled() => return Err(TransportError::Cancelled),
                    _ = receipt.notified() => {},
                }
            } else {
                upload.control.wait_if_paused().await?;
            }
            continue;
        }
        if !paused && parked {
            let control = upload.as_ref().unwrap().control;
            control.validate_resumed_source().await?;
            if control.is_paused() { continue; }
            parked = false;
        }
        let dispatch = !paused && !eof && pending.len() < depth;
        if dispatch && !chunk.is_empty() {
            let slice = chunk.split_to(chunk.len().min(MAX_SFTP_PACKET_BYTES));
            let slice_start = pos;
            let slice_len = slice.len() as u64;
            let ack = send(slice_start, &slice)?;
            pos += slice_len;
            pending.push_back((ack, slice_start, slice_len));
            continue;
        }
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(TransportError::Cancelled),
            change = disconnected.changed() => {
                if change.is_err() {
                    return Err(TransportError::Io("SFTP connection closed during write".into()));
                }
            }
            data = chunks.recv(), if dispatch || check_eof => match data {
                Ok(data) => chunk = data,
                Err(_) => eof = true,
            },
            result = async { (&mut pending.front_mut().unwrap().0).await }, if !pending.is_empty() => {
                result?;
                let (_, slice_start, slice_len) = pending.pop_front().unwrap();
                let confirmed = frontier.record_completed(slice_start, slice_len);
                if let Some(upload) = &mut upload {
                    (upload.progress)(confirmed, TransferState::Running);
                }
            }
        }
    }
}

impl RusshSftpSession {
    pub(super) async fn write_pipelined(
        &self,
        path: &str,
        offset: u64,
        first: Option<Bytes>,
        chunk_rx: async_channel::Receiver<Bytes>,
        cancel: CancellationToken,
        upload: Option<ControlledUpload<'_>>,
    ) -> Result<u64, TransportError> {
        self.check_connected()?;
        let archive = upload.as_ref().is_some_and(|u| u.control.archive);
        let flags = if archive {
            OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE
        } else if offset == 0 {
            OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::TRUNCATE
        } else {
            OpenFlags::WRITE | OpenFlags::CREATE
        };

        let open_timeout = Duration::from_millis(SFTP_OPEN_TIMEOUT_MS);
        let handle = rpc_guard::run_bounded_sftp_rpc(
            "open",
            &self.disconnect_rx,
            open_timeout,
            self.raw.open(
                self.encoding.encode_path(path),
                flags,
                FileAttributes::empty(),
            ),
        )
        .await?;
        let banner = self.ssh_conn.remote_ssh_version_banner();
        let pipeline_depth =
            get_sftp_transfer_concurrency(Some(&banner), UPLOAD_TRANSFER_CONCURRENCY);

        let result = write_window(
            offset,
            first,
            chunk_rx,
            cancel.clone(),
            self.disconnect_rx.clone(),
            pipeline_depth,
            upload,
            |pos, slice| {
                let pending = self
                    .raw
                    .write_nowait(&handle.handle, pos, slice)
                    .map_err(map_sftp_err)?;
                #[cfg(feature = "sftp-test")]
                if let Some(record) = &self.on_write_submitted {
                    record(pos, slice.len());
                }
                Ok(pending.map(|result| result.map(|_| ()).map_err(map_sftp_err)))
            },
        )
        .await;
        // A buffered server can acknowledge WRITE but report a flush failure on CLOSE.
        let close = self.raw.close(handle.handle);
        let closed = if archive {
            // A stalled WRITE can also block CLOSE on a serial server.
            tokio::pin!(close);
            let mut disc = self.disconnect_rx.clone();
            tokio::select! {
                biased;
                status = &mut close => Ok(status),
                change = disc.changed() => {
                    if change.is_err() || *disc.borrow() {
                        Err(TransportError::Io("SFTP transport dropped during close".into()))
                    } else {
                        Ok(close.await)
                    }
                }
                _ = cancel.cancelled() => {
                    tokio::time::timeout(Duration::from_secs(2), close).await
                        .map_err(|_| TransportError::Cancelled)
                }
            }
        } else {
            rpc_guard::run_bounded_sftp_rpc_raw(
                "close",
                &self.disconnect_rx,
                rpc_guard::SFTP_RPC_TIMEOUT,
                close,
            )
            .await
            .map_err(|err| match err {
                TransportError::Io(msg) if msg.contains("SFTP channel closed") => {
                    TransportError::Io("SFTP transport dropped during close".into())
                }
                other => other,
            })
        };
        let written = result?;
        closed?.map_err(|error| match error {
            // russh-sftp 4 drops the pending reply sender when the session ends.
            SftpError::UnexpectedBehavior(reason) if reason == "sender dropped" => {
                TransportError::Io("SFTP transport dropped during close".into())
            }
            other => map_sftp_err(other),
        })?;
        Ok(written)
    }

    pub(super) fn with_pool_lease(mut self, lease: Option<crate::ssh::SshChannelLease>) -> Self {
        self.pool_lease = Arc::new(Mutex::new(lease));
        self
    }

    pub fn is_sudo(&self) -> bool {
        self.sudo_mode
    }

    pub async fn open(
        ssh_conn: Arc<SshClientConnection>,
        encoding: SftpFilenameEncoding,
    ) -> Result<Self, TransportError> {
        let channel = ssh_conn.open_sftp_channel().await?;
        Self::from_channel(ssh_conn, encoding, channel, false).await
    }

    /// Starts a dedicated non-PTY SFTP server using the authenticated user's sudo configuration.
    pub async fn open_elevated(
        ssh_conn: Arc<SshClientConnection>,
        encoding: SftpFilenameEncoding,
        password: Option<zeroize::Zeroizing<String>>,
    ) -> Result<Self, TransportError> {
        let channel = sudo_channel::open(&ssh_conn, password).await?;
        Self::from_channel(ssh_conn, encoding, channel, true).await
    }

    pub(super) async fn from_channel(
        ssh_conn: Arc<SshClientConnection>,
        encoding: SftpFilenameEncoding,
        channel: russh::Channel<russh::client::Msg>,
        sudo_mode: bool,
    ) -> Result<Self, TransportError> {
        let raw = RawSftpSession::new(channel.into_stream());
        raw.set_timeout(30);
        let version=raw.init().await.map_err(map_sftp_err)?;
        let atomic_rename=version.extensions.get("posix-rename@openssh.com").is_some_and(|v|v=="1");
        let disconnect_rx = ssh_conn.subscribe_disconnect();

        Ok(Self {
            #[cfg(feature = "sftp-test")]
            on_write_submitted: None,
            pool_lease: Arc::default(),
            raw: Arc::new(raw),
            atomic_rename,
            ssh_conn,
            disconnect_rx,
            encoding: FilenameEncodingDetector::new(encoding),
            sudo_mode,
            closed: Arc::default(),
        })
    }

    pub fn endpoint_fingerprint(&self) -> &str {
        self.ssh_conn.endpoint_fingerprint()
    }

    pub fn current_charset(&self) -> ResolvedCharset {
        self.encoding.current()
    }

    pub(super) fn check_connected(&self) -> Result<(), TransportError> {
        if self.closed.load(Ordering::Relaxed) || self.ssh_conn.is_disconnected() {
            return Err(TransportError::Io("SFTP transport disconnected".into()));
        }
        Ok(())
    }

    async fn rpc<T>(
        &self,
        op: &'static str,
        fut: impl std::future::Future<Output = Result<T, SftpError>>,
    ) -> Result<T, TransportError> {
        self.check_connected()?;
        rpc_guard::run_bounded_sftp_rpc(op, &self.disconnect_rx, rpc_guard::SFTP_RPC_TIMEOUT, fut)
            .await
    }

    async fn rpc_raw<T>(
        &self,
        op: &'static str,
        fut: impl std::future::Future<Output = Result<T, SftpError>>,
    ) -> Result<Result<T, SftpError>, TransportError> {
        self.check_connected()?;
        rpc_guard::run_bounded_sftp_rpc_raw(
            op,
            &self.disconnect_rx,
            rpc_guard::SFTP_RPC_TIMEOUT,
            fut,
        )
        .await
    }

    /// Bounded `readlink` helper used when `lstat` is unsupported to distinguish
    /// missing destinations from broken symlinks (`11c1-184`).
    pub async fn readlink(&self, path: &str) -> Result<String, TransportError> {
        let name = self
            .rpc("readlink", self.raw.readlink(self.encoding.encode_path(path)))
            .await?;
        let first = name
            .files
            .first()
            .ok_or_else(|| TransportError::Io("readlink returned empty list".into()))?;
        self.encoding.decode_directory(first.filename.as_bytes())
    }

    pub(super) fn attrs_to_entry(
        name: String,
        attrs: &FileAttributes,
        link_target: Option<SftpEntryKind>,
        longname: Option<&str>,
    ) -> SftpEntry {
        let mode = attrs.permissions.unwrap_or(0);
        let kind = kind_from_attrs(attrs);
        let hidden = name.starts_with('.');
        let modified_ms = i64::from(attrs.mtime.unwrap_or(0)) * 1000;
        let owner = resolve_listing_owner(attrs.user.as_deref(), longname, attrs.uid);
        let group = attrs
            .group
            .clone()
            .or_else(|| attrs.gid.map(|g| g.to_string()));

        SftpEntry {
            name,
            kind,
            size: attrs.size.unwrap_or(0),
            modified_ms,
            mode,
            permissions: format_unix_permissions(mode),
            owner,
            group,
            link_target,
            hidden,
        }
    }

    // Preserve a missing SIZE attribute separately from the listing's zero placeholder.
    pub(super) fn transfer_entry(
        path: &str,
        attrs: &FileAttributes,
        link_target: Option<SftpEntryKind>,
    ) -> (SftpEntry, Option<u64>) {
        let name = path.rsplit('/').next().unwrap_or(path).to_string();
        (Self::attrs_to_entry(name, attrs, link_target, None), attrs.size)
    }

    pub(super) async fn delete_recursive_inner(
        &self,
        path: &str,
        visited: &mut HashSet<String>,
    ) -> Result<(), TransportError> {
        let entry = self.lstat(path).await?;
        if entry.kind != SftpEntryKind::Directory {
            self.rpc("remove", self.raw.remove(self.encoding.encode_path(path)))
                .await?;
            return Ok(());
        }

        let canonical = self.realpath(path).await.unwrap_or_else(|_| path.to_string());
        if !visited.insert(canonical) {
            return Ok(());
        }

        let children = self.list(path).await?;
        for child in children {
            let child_path = join_posix_path(path, &child.name);
            if child.kind == SftpEntryKind::Directory {
                Box::pin(self.delete_recursive_inner(&child_path, visited)).await?;
            } else {
                self.rpc(
                    "remove",
                    self.raw.remove(self.encoding.encode_path(&child_path)),
                )
                .await?;
            }
        }
        self.rpc("rmdir", self.raw.rmdir(self.encoding.encode_path(path)))
            .await?;
        Ok(())
    }
}

#[async_trait]
impl SftpSession for RusshSftpSession {
    fn filename_detector(&self) -> Option<&FilenameEncodingDetector> { Some(&self.encoding) }

    fn with_filename_encoding(&self, mode: SftpFilenameEncoding) -> Option<Arc<dyn SftpSession>> {
        Some(Arc::new(Self {
            #[cfg(feature = "sftp-test")]
            on_write_submitted: self.on_write_submitted.clone(),
            pool_lease: self.pool_lease.clone(),
            atomic_rename: self.atomic_rename,
            raw: self.raw.clone(),
            ssh_conn: self.ssh_conn.clone(),
            disconnect_rx: self.disconnect_rx.clone(),
            encoding: FilenameEncodingDetector::new(mode),
            sudo_mode: self.sudo_mode,
            closed: self.closed.clone(),
        }))
    }

    fn pipelined_writer(&self) -> Option<&RusshSftpSession> {
        Some(self)
    }

    fn ssh_connection(&self) -> Option<Arc<SshClientConnection>> {
        (!self.closed.load(Ordering::Acquire) && !*self.disconnect_rx.borrow()).then(||self.ssh_conn.clone())
    }
    async fn home_dir(&self) -> Result<String, TransportError> {
        self.realpath(".").await
    }

    async fn realpath(&self, path: &str) -> Result<String, TransportError> {
        let name = self
            .rpc("realpath", self.raw.realpath(self.encoding.encode_path(path)))
            .await?;
        let first = name
            .files
            .first()
            .ok_or_else(|| TransportError::Io("realpath returned empty list".into()))?;
        self.encoding.decode_directory(first.filename.as_bytes())
    }

    async fn list(&self, path: &str) -> Result<Vec<SftpEntry>, TransportError> {
        let handle = self
            .rpc("opendir", self.raw.opendir(self.encoding.encode_path(path)))
            .await?;

        let mut raw_files = Vec::new();
        loop {
            match self.rpc_raw("readdir", self.raw.readdir(handle.handle.clone())).await? {
                Ok(name) => {
                    if name.files.is_empty() {
                        break;
                    }
                    raw_files.extend(name.files);
                }
                Err(SftpError::Status(st)) if st.status_code == StatusCode::Eof => break,
                Err(err) => {
                    let _ = self.rpc("close", self.raw.close(handle.handle)).await;
                    return Err(map_sftp_err(err));
                }
            }
        }
        let _ = self.rpc("close", self.raw.close(handle.handle)).await;

        let slices: Vec<&[u8]> = raw_files.iter().map(|f| f.filename.as_ref()).collect();
        let charset = self.encoding.resolve_for_listing(&slices);
        let names = slices.into_iter().map(|raw| self.encoding.checked_name(raw, charset))
            .collect::<Result<Vec<_>, _>>()?;
        if self.encoding.mode == SftpFilenameEncoding::Auto {
            let prefix = format!("{}/", path.trim_end_matches('/'));
            self.encoding.directories.lock().insert(prefix, charset);
        }

        let mut entries = Vec::with_capacity(raw_files.len());
        for (file, decoded) in raw_files.into_iter().zip(names) {
            if decoded == "." || decoded == ".." {
                continue;
            }
            transfer_paths::check_entry_name(&decoded).map_err(TransportError::Protocol)?;
            let kind = kind_from_attrs(&file.attrs);
            // Resolve symlink target kind via bounded `stat` without crashing on broken symlinks (#15 #552, #4739)
            let link_target = if kind == SftpEntryKind::Symlink {
                let full_path = join_posix_path(path, &decoded);
                match self
                    .rpc("stat", self.raw.stat(self.encoding.encode_path(&full_path)))
                    .await
                {
                    Ok(target_attrs) => Some(kind_from_attrs(&target_attrs.attrs)),
                    Err(TransportError::Io(_)) | Err(TransportError::Timeout(_)) => {
                        if self.check_connected().is_err() {
                            return Err(TransportError::Io("SFTP channel closed during list".into()));
                        }
                        None
                    }
                    Err(_) => None,
                }
            } else {
                None
            };
            let longname = String::from_utf8_lossy(file.longname.as_ref());
            entries.push(Self::attrs_to_entry(
                decoded,
                &file.attrs,
                link_target,
                Some(longname.as_ref()),
            ));
        }

        Ok(entries)
    }

    async fn stat(&self, path: &str) -> Result<SftpEntry, TransportError> {
        self.download_stat(path).await.map(|(entry, _)| entry)
    }

    async fn download_stat(&self, path: &str) -> Result<(SftpEntry, Option<u64>), TransportError> {
        let attrs = self
            .rpc("stat", self.raw.stat(self.encoding.encode_path(path)))
            .await?;
        Ok(Self::transfer_entry(path, &attrs.attrs, None))
    }

    async fn lstat(&self, path: &str) -> Result<SftpEntry, TransportError> {
        self.lstat_with_size(path).await.map(|(entry, _)| entry)
    }

    async fn lstat_with_size(&self, path: &str) -> Result<(SftpEntry, Option<u64>), TransportError> {
        let attrs = self
            .rpc("lstat", self.raw.lstat(self.encoding.encode_path(path)))
            .await?;
        let kind = kind_from_attrs(&attrs.attrs);
        let link_target = if kind == SftpEntryKind::Symlink {
            self.rpc("stat", self.raw.stat(self.encoding.encode_path(path)))
                .await
                .ok()
                .map(|a| kind_from_attrs(&a.attrs))
        } else {
            None
        };
        Ok(Self::transfer_entry(path, &attrs.attrs, link_target))
    }

    async fn read_stream(
        &self,
        path: &str,
        offset: u64,
        chunk_tx: async_channel::Sender<Bytes>,
        cancel: CancellationToken,
    ) -> Result<u64, TransportError> {
        let handle = self
            .rpc(
                "open",
                self.raw.open(
                    self.encoding.encode_path(path),
                    OpenFlags::READ,
                    FileAttributes::empty(),
                ),
            )
            .await?;

        let banner = self.ssh_conn.remote_ssh_version_banner();
        let mut pipeline_depth =
            get_sftp_transfer_concurrency(Some(&banner), DOWNLOAD_TRANSFER_CONCURRENCY);
        let known_size = self
            .rpc("fstat", self.raw.fstat(handle.handle.clone()))
            .await
            .ok()
            .and_then(|a| a.attrs.size);
        if known_size.is_none() {
            pipeline_depth = 1;
        }

        let mut next_req_pos = offset;
        let mut total = 0u64;
        let mut disc = self.disconnect_rx.clone();
        let mut inflight: VecDeque<(
            u64,
            u32,
            tokio::task::JoinHandle<Result<russh_sftp::protocol::Data, SftpError>>,
        )> = VecDeque::with_capacity(pipeline_depth);

        let abort_all = |queue: &mut VecDeque<(
            u64,
            u32,
            tokio::task::JoinHandle<Result<russh_sftp::protocol::Data, SftpError>>,
        )>| {
            while let Some((_, _, jh)) = queue.pop_front() {
                jh.abort();
            }
        };

        let result: Result<u64, TransportError> = async {
            loop {
                if cancel.is_cancelled() {
                    abort_all(&mut inflight);
                    return Err(TransportError::Cancelled);
                }
                if *disc.borrow() {
                    abort_all(&mut inflight);
                    return Err(TransportError::Io("SFTP transport dropped during read".into()));
                }

                // Refill pipelined SFTP read window up to `pipeline_depth` (64 x 32 KiB = 2 MiB)
                while inflight.len() < pipeline_depth {
                    let req_len = if let Some(size) = known_size {
                        if next_req_pos >= size {
                            break;
                        }
                        ((size - next_req_pos).min(MAX_SFTP_PACKET_BYTES as u64)) as u32
                    } else {
                        MAX_SFTP_PACKET_BYTES as u32
                    };
                    let req_pos = next_req_pos;
                    next_req_pos = next_req_pos.saturating_add(u64::from(req_len));
                    let raw = Arc::clone(&self.raw);
                    let h = handle.handle.clone();
                    let jh = tokio::spawn(async move { raw.read(h, req_pos, req_len).await });
                    inflight.push_back((req_pos, req_len, jh));
                }

                let Some((req_pos, req_len, mut oldest)) = inflight.pop_front() else {
                    break;
                };

                let joined = loop {
                    tokio::select! {
                        biased;
                        _ = cancel.cancelled() => {
                            oldest.abort();
                            abort_all(&mut inflight);
                            return Err(TransportError::Cancelled);
                        }
                        Ok(()) = disc.changed() => {
                            if *disc.borrow() {
                                oldest.abort();
                                abort_all(&mut inflight);
                                return Err(TransportError::Io("SFTP transport dropped during read".into()));
                            }
                        }
                        res = &mut oldest => break res,
                    }
                };

                let data_res = joined.map_err(|e| TransportError::Io(e.to_string()))?;
                match data_res {
                    Ok(pkt) => {
                        if pkt.data.is_empty() {
                            abort_all(&mut inflight);
                            rpc_guard::check_read_stream_empty_packet(
                                *disc.borrow() || self.check_connected().is_err(),
                            )?;
                            break;
                        }
                        let got = pkt.data.len() as u32;
                        total = total.saturating_add(u64::from(got));
                        if chunk_tx.send(Bytes::from(pkt.data)).await.is_err() {
                            abort_all(&mut inflight);
                            return Err(TransportError::Cancelled);
                        }
                        // Handle SFTP v3 short reads safely without data gaps
                        if got < req_len {
                            abort_all(&mut inflight);
                            next_req_pos = req_pos.saturating_add(u64::from(got));
                            pipeline_depth = 1;
                        }
                    }
                    Err(SftpError::Status(st)) if st.status_code == StatusCode::Eof => {
                        abort_all(&mut inflight);
                        break;
                    }
                    Err(err) => {
                        abort_all(&mut inflight);
                        return Err(map_sftp_err(err));
                    }
                }
            }
            Ok(total)
        }
        .await;

        abort_all(&mut inflight);
        let _ = self.rpc("close", self.raw.close(handle.handle)).await;
        result
    }

    async fn write_stream(
        &self,
        path: &str,
        offset: u64,
        chunk_rx: async_channel::Receiver<Bytes>,
        cancel: CancellationToken,
    ) -> Result<u64, TransportError> {
        self.write_pipelined(path, offset, None, chunk_rx, cancel, None).await
    }

    async fn create_empty_file(&self, path: &str, overwrite: bool) -> Result<(), TransportError> {
        let flags = if overwrite {
            OpenFlags::WRITE | OpenFlags::TRUNCATE
        } else {
            OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE
        };
        let handle = self
            .rpc(
                "open",
                self.raw.open(self.encoding.encode_path(path), flags, FileAttributes::empty()),
            )
            .await?;
        self.rpc("close", self.raw.close(handle.handle)).await?;
        Ok(())
    }

    async fn mkdir(&self, path: &str) -> Result<(), TransportError> {
        self.rpc(
            "mkdir",
            self.raw
                .mkdir(self.encoding.encode_path(path), FileAttributes::empty()),
        )
        .await?;
        Ok(())
    }

    async fn delete(&self, path: &str, recursive: bool) -> Result<(), TransportError> {
        self.check_connected()?;
        if recursive {
            let mut visited = HashSet::new();
            return self.delete_recursive_inner(path, &mut visited).await;
        }
        let entry = self.lstat(path).await?;
        if entry.kind == SftpEntryKind::Directory {
            self.rpc("rmdir", self.raw.rmdir(self.encoding.encode_path(path)))
                .await?;
        } else {
            self.rpc("remove", self.raw.remove(self.encoding.encode_path(path)))
                .await?;
        }
        Ok(())
    }

    async fn rename(&self, from: &str, to: &str) -> Result<(), TransportError> {
        self.rpc(
            "rename",
            self.raw
                .rename(self.encoding.encode_path(from), self.encoding.encode_path(to)),
        )
        .await?;
        Ok(())
    }

    async fn try_atomic_file_replace(&self, from: &str, to: &str) -> Result<bool, TransportError> {
        if !self.atomic_rename {
            return Ok(false);
        }
        match self
            .rpc_raw(
                "posix_rename",
                self.raw
                    .posix_rename(self.encoding.encode_path(from), self.encoding.encode_path(to)),
            )
            .await?
        {
            Ok(_) => Ok(true),
            Err(SftpError::Status(st))
                if matches!(st.status_code, StatusCode::OpUnsupported | StatusCode::Failure) =>
            {
                Ok(false)
            }
            // A v3 rename can create a backup hard link before a sticky directory
            // denies unlinking the original. Respect an explicit access denial.
            Err(e) => Err(map_sftp_err(e)),
        }
    }

    async fn restore_owner(&self, path: &str, original: &SftpEntry) -> Result<(), TransportError> {
        // STAT and LSTAT return numeric IDs in v3. Never resolve names locally.
        let (Some(uid), Some(gid)) = (
            original.owner.as_deref().and_then(|v| v.parse::<u32>().ok()),
            original.group.as_deref().and_then(|v| v.parse::<u32>().ok()),
        ) else {
            return Ok(());
        };
        let mut attrs = FileAttributes::empty();
        attrs.uid = Some(uid);
        attrs.gid = Some(gid);
        self.rpc(
            "setstat",
            self.raw.setstat(self.encoding.encode_path(path), attrs),
        )
        .await?;
        Ok(())
    }

    async fn chmod(&self, path: &str, mode: u32) -> Result<(), TransportError> {
        let mut attrs = FileAttributes::empty();
        attrs.permissions = Some(mode & 0o7777);
        self.rpc(
            "setstat",
            self.raw.setstat(self.encoding.encode_path(path), attrs),
        )
        .await?;
        Ok(())
    }

    async fn create_archive_checked(
        &self,
        options: &ArchiveCreateOptions,
    ) -> Result<ArchiveCreateResult, TransportError> {
        self.check_connected()?;
        let encoding = self.encoding.current().as_str();
        let command = build_create_archive_command(options, encoding)?;
        let out = self
            .ssh_conn
            .exec_archive(&command, std::time::Duration::from_secs(30 * 60), false)
            .await?;
        if out.exit_code != 0 {
            return Err(TransportError::Io(format!(
                "Remote archive creation failed (exit {}): {}",
                out.exit_code,
                out.stderr.trim()
            )));
        }
        parse_create_archive_result(&out.stdout)
    }

    async fn extract_archive(
        &self,
        archive_path: &str,
        dest_dir: &str,
    ) -> Result<(), TransportError> {
        self.check_connected()?;
        let encoding = self.encoding.current().as_str();
        let extract_cmd = build_extract_command(archive_path, Some(dest_dir), encoding)?;
        let cmd = if dest_dir == crate::scp_protocol::posix_parent_dir(archive_path)? {
            extract_cmd
        } else {
            format!("mkdir -p -- {} && {}", shell_quote_path(dest_dir, encoding)?, extract_cmd)
        };
        let size = self.lstat(archive_path).await.ok().map_or(0, |s| s.size);

        let out = self
            .ssh_conn
            .exec_archive(&cmd, extract_timeout(size), true)
            .await?;
        if out.exit_code != 0 {
            return Err(TransportError::Io(format!(
                "remote archive extract failed (exit {}): {}",
                out.exit_code,
                out.stderr.trim()
            )));
        }
        Ok(())
    }

    async fn close(&self) -> Result<(), TransportError> {
        if !self.closed.swap(true, Ordering::SeqCst) {
            let _ = self.raw.close_session();
            self.pool_lease.lock().take();
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// LocalFsSession (Unified SftpSession for Dual-Pane Local<->Remote Transfers)
// ---------------------------------------------------------------------------

