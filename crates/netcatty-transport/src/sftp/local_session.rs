use super::*;

#[cfg(unix)]
pub(super) fn owner_for_uid(
    uid: u32,
    current_uid: u32,
    current_name: impl FnOnce() -> Option<String>,
) -> String {
    if uid == current_uid {
        if let Some(name) = current_name().filter(|name| !name.is_empty()) {
            return name;
        }
    }
    uid.to_string()
}

#[cfg(all(unix, test))]
pub(super) use crate::local_account::passwd_name;

#[cfg(unix)]
pub(super) fn local_owner_of(meta: &std::fs::Metadata) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let (current_uid, current_name) = crate::local_account::current();
    Some(owner_for_uid(meta.uid(), *current_uid, || current_name.clone()))
}

#[cfg(not(unix))]
pub(super) fn local_owner_of(_meta: &std::fs::Metadata) -> Option<String> {
    None
}

/// Local filesystem implementation of `SftpSession` for unified dual-pane transfers.
#[derive(Debug, Default)]
pub struct LocalFsSession {
    pub(super) root_home: Option<PathBuf>,
}

impl LocalFsSession {
    pub fn new(root_home: Option<PathBuf>) -> Self {
        Self { root_home }
    }

    /// Exchange two existing local names in one filesystem operation. Unlike
    /// ordinary rename this preserves the displaced file for identity checks.
    pub fn exchange_local_files(staged: &std::path::Path, target: &std::path::Path) -> std::io::Result<bool> {
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            use rustix::fs::{renameat_with, RenameFlags, CWD};
            use rustix::io::Errno;
            match renameat_with(CWD, staged, CWD, target, RenameFlags::EXCHANGE) {
                Ok(()) => Ok(true),
                Err(Errno::NOSYS | Errno::NOTSUP | Errno::INVAL) => Ok(false),
                Err(err) => Err(err.into()),
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            let _ = (staged, target);
            Ok(false)
        }
    }

    pub(super) async fn open_writer(&self, path: &str, offset: u64) -> Result<tokio::fs::File, TransportError> {
        let mut opts = tokio::fs::OpenOptions::new();
        opts.write(true);
        if offset == 0 {
            opts.create(true).truncate(true);
        } else {
            // A resumed local transfer must reopen its partial file.
            #[cfg(unix)]
            opts.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
            #[cfg(windows)]
            opts.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
        }
        let mut file = opts.open(path).await?;
        if offset > 0 {
            let partial = file.metadata().await?;
            if !partial.is_file() || partial.len() != offset {
                return Err(TransportError::Protocol(
                    "The partial file changed since the transfer stopped".into(),
                ));
            }
            file.seek(std::io::SeekFrom::Start(offset)).await?;
        }
        Ok(file)
    }

    pub(super) async fn write_folder_download(
        &self,
        path: &str,
        offset: u64,
        mut first: Option<Bytes>,
        chunks: async_channel::Receiver<Bytes>,
        control: &TransferController,
        progress: &mut (dyn FnMut(u64, TransferState) + Send),
    ) -> Result<u64, TransportError> {
        let mut local = control.pause_changes();
        let mut parent = control.parent_paused.as_ref().unwrap_or(&control.paused).subscribe();
        let receipt = control.pause_receipt.as_ref().unwrap();
        let mut file: Option<tokio::fs::File> = None;
        let mut pos = offset;
        let mut parked = false;
        loop {
            if control.cancel.is_cancelled() { return Err(TransportError::Cancelled); }
            if *local.borrow_and_update() || *parent.borrow_and_update() {
                // Tokio may still have a blocking write in flight. Keep the same file
                // open and acknowledge only after it has reached the local filesystem.
                if let Some(file) = &mut file { file.flush().await?; }
                parked = true;
                progress(pos, TransferState::Paused);
                tokio::select! {
                    _ = control.cancel.cancelled() => return Err(TransportError::Cancelled),
                    _ = receipt.notified() => {},
                }
                continue;
            }
            if parked {
                control.validate_resumed_source().await?;
                if control.is_paused() { continue; }
                parked = false;
            }
            // Don't leave an unverifiable empty partial when paused before the first byte.
            if file.is_none() {
                // A different file can appear while the first READ is outstanding.
                file = Some(if let Some(prepared) = &control.prepared_download {
                    let mut output = tokio::fs::File::from_std(prepared.try_clone()?);
                    if offset == 0 {
                        output.set_len(0).await?;
                    } else if output.metadata().await?.len() != offset {
                        return Err(TransportError::Protocol("The partial download changed.".into()));
                    }
                    output.seek(std::io::SeekFrom::Start(offset)).await?;
                    output
                } else if offset == 0 && !control.replace_existing {
                    tokio::fs::File::create_new(path).await?
                } else {
                    self.open_writer(path, offset).await?
                });
            }
            if let Some(chunk) = first.take() {
                file.as_mut().unwrap().write_all(&chunk).await?;
                pos += chunk.len() as u64;
                progress(pos, TransferState::Running);
                continue;
            }
            // A remote READ can stall indefinitely after the last full packet.
            tokio::select! {
                _ = control.cancel.cancelled() => return Err(TransportError::Cancelled),
                _ = local.changed() => {},
                _ = parent.changed() => {},
                chunk = chunks.recv() => match chunk {
                    Ok(chunk) => first = Some(chunk),
                    Err(_) => break,
                },
            }
        }
        file.unwrap().flush().await?;
        Ok(pos - offset)
    }

    pub(super) async fn create_archive_at(
        options: &ArchiveCreateOptions,
        target: PathBuf,
    ) -> Result<ArchiveCreateResult, TransportError> {
        if !Path::new(&options.directory).is_absolute() {
            return Err(TransportError::Protocol("Archive source directory must be absolute".into()));
        }
        let opts = crate::scp_protocol::validate_archive_entries(options)?;
        tokio::task::spawn_blocking(move || {
            let dir = Path::new(&opts.directory);
            let destination = target.parent().ok_or_else(|| {
                TransportError::Protocol("Archive destination has no parent".into())
            })?;
            if opts
                .paths
                .iter()
                .any(|name| target.starts_with(dir.join(name)))
            {
                return Err(TransportError::Protocol(
                    "Archive output is inside a selected source".into(),
                ));
            }
            let check_target = || -> Result<Option<ArchiveCreateResult>, TransportError> {
                match std::fs::symlink_metadata(&target) {
                    Ok(meta) if !meta.is_file() => Err(TransportError::Protocol(
                        "Archive target must be a regular file".into(),
                    )),
                    Ok(_) => {
                        for src in &opts.paths {
                            if same_file::is_same_file(&target, dir.join(src)).unwrap_or(false) {
                                return Err(TransportError::Protocol(
                                    "Archive output refers to a selected source".into(),
                                ));
                            }
                        }
                        Ok((!opts.overwrite).then_some(ArchiveCreateResult::AlreadyExists))
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                    Err(e) => Err(e.into()),
                }
            };
            if let Some(result) = check_target()? {
                return Ok(result);
            }
            for name in &opts.paths {
                let path = Path::new(name);
                for parent in path
                    .ancestors()
                    .skip(1)
                    .filter(|p| !p.as_os_str().is_empty())
                {
                    if std::fs::symlink_metadata(dir.join(parent))?.is_symlink() {
                        return Err(TransportError::Protocol(
                            "Archive source traverses a symbolic link".into(),
                        ));
                    }
                }
            }
            let mut stage = tempfile::NamedTempFile::new_in(destination)?;
            match opts.format {
                ArchiveCreateFormat::TarGz => {
                    let mut builder = tar::Builder::new(GzEncoder::new(
                        stage.as_file_mut(),
                        Compression::default(),
                    ));
                    builder.follow_symlinks(false);
                    for name in &opts.paths {
                        let source = dir.join(name);
                        if std::fs::symlink_metadata(&source)?.is_dir() {
                            builder.append_dir_all(name, source)?;
                        } else {
                            builder.append_path_with_name(source, name)?;
                        }
                    }
                    builder.into_inner()?.finish()?;
                }
                ArchiveCreateFormat::Zip => {
                    fn include(
                        archive: &mut zip::ZipWriter<&mut std::fs::File>,
                        base: &Path,
                        name: &str,
                    ) -> Result<(), TransportError> {
                        let path = base.join(name);
                        let metadata = std::fs::symlink_metadata(&path)?;
                        let opt = zip::write::SimpleFileOptions::default()
                            .compression_method(zip::CompressionMethod::Deflated);
                        let zip_error =
                            |e: zip::result::ZipError| TransportError::Io(e.to_string());
                        if metadata.is_symlink() {
                            let target = std::fs::read_link(&path)?;
                            archive
                                .add_symlink(name, target.to_string_lossy(), opt)
                                .map_err(zip_error)?;
                        } else if metadata.is_dir() {
                            archive
                                .add_directory(format!("{name}/"), opt)
                                .map_err(zip_error)?;
                            for child in std::fs::read_dir(&path)? {
                                include(
                                    archive,
                                    base,
                                    &format!("{name}/{}", child?.file_name().to_string_lossy()),
                                )?;
                            }
                        } else if metadata.is_file() {
                            archive.start_file(name, opt).map_err(zip_error)?;
                            std::io::copy(&mut std::fs::File::open(path)?, archive)?;
                        } else {
                            return Err(TransportError::Unsupported(format!(
                                "Unsupported archive source: {name}"
                            )));
                        }
                        Ok(())
                    }
                    let mut zip = zip::ZipWriter::new(stage.as_file_mut());
                    for name in &opts.paths {
                        include(&mut zip, dir, name)?;
                    }
                    zip.finish()
                        .map_err(|e| TransportError::Io(e.to_string()))?;
                }
            }
            if let Some(result) = check_target()? {
                return Ok(result);
            }
            if opts.overwrite {
                stage.persist(target).map_err(|e| e.error)?;
            } else if let Err(err) = stage.persist_noclobber(&target) {
                if err.error.kind() == std::io::ErrorKind::AlreadyExists {
                    return check_target()?.ok_or_else(|| {
                        TransportError::Io("Archive target changed during creation".into())
                    });
                }
                return Err(err.error.into());
            }
            Ok(ArchiveCreateResult::Created)
        })
        .await
        .map_err(|e| TransportError::Io(e.to_string()))?
    }

    pub(super) fn metadata_to_entry(
        name: String,
        meta: &std::fs::Metadata,
        link_target: Option<SftpEntryKind>,
    ) -> SftpEntry {
        let kind = if meta.file_type().is_symlink() {
            SftpEntryKind::Symlink
        } else if meta.is_dir() {
            SftpEntryKind::Directory
        } else {
            SftpEntryKind::File
        };
        let modified_ms: TimestampMs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);

        #[cfg(unix)]
        let mode = {
            use std::os::unix::fs::PermissionsExt;
            meta.permissions().mode()
        };
        #[cfg(not(unix))]
        let mode = if meta.permissions().readonly() {
            0o444
        } else {
            0o644
        };

        #[cfg(windows)]
        let hidden = {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_HIDDEN: u32 = 0x02;
            meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0
        };
        #[cfg(not(windows))]
        let hidden = false;

        SftpEntry {
            hidden: hidden || name.starts_with('.'),
            name,
            kind,
            size: meta.len(),
            modified_ms,
            mode,
            permissions: format_unix_permissions(mode),
            owner: local_owner_of(meta),
            group: None,
            link_target,
        }
    }
}

#[async_trait]
impl SftpSession for LocalFsSession {
    fn local_writer(&self) -> Option<&LocalFsSession> { Some(self) }

    async fn home_dir(&self) -> Result<String, TransportError> {
        let dir = self
            .root_home
            .clone()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("/"));
        Ok(dir.to_string_lossy().into_owned())
    }

    async fn realpath(&self, path: &str) -> Result<String, TransportError> {
        let p = tokio::fs::canonicalize(path).await?;
        Ok(p.to_string_lossy().into_owned())
    }

    async fn list(&self, path: &str) -> Result<Vec<SftpEntry>, TransportError> {
        let mut rd = tokio::fs::read_dir(path).await?;
        let mut entries = Vec::new();
        while let Some(ent) = rd.next_entry().await? {
            let name = ent.file_name().to_string_lossy().into_owned();
            let full_path = ent.path();
            // Match official `localFsBridge.cjs:164-226`:
            // - valid symlinks expose target size/mtime and `link_target`
            // - broken/cyclic symlinks fall back to `lstat` (`link_target: None`)
            // - per-entry errors never abort the entire directory listing
            let Ok(lmeta) = tokio::fs::symlink_metadata(&full_path).await else {
                continue;
            };
            if lmeta.file_type().is_symlink() {
                match tokio::fs::metadata(&full_path).await {
                    Ok(target_meta) => {
                        let target_kind = if target_meta.is_dir() {
                            SftpEntryKind::Directory
                        } else {
                            SftpEntryKind::File
                        };
                        let mut item = Self::metadata_to_entry(name, &lmeta, Some(target_kind));
                        item.size = target_meta.len();
                        if let Ok(mtime) = target_meta.modified() {
                            if let Ok(dur) = mtime.duration_since(UNIX_EPOCH) {
                                item.modified_ms = dur.as_millis() as i64;
                            }
                        }
                        entries.push(item);
                    }
                    Err(_) => {
                        // Broken or looping symlink: preserve entry with `link_target: None`
                        entries.push(Self::metadata_to_entry(name, &lmeta, None));
                    }
                }
            } else {
                entries.push(Self::metadata_to_entry(name, &lmeta, None));
            }
        }
        Ok(entries)
    }

    async fn stat(&self, path: &str) -> Result<SftpEntry, TransportError> {
        let meta = tokio::fs::metadata(path).await?;
        let name = Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string());
        Ok(Self::metadata_to_entry(name, &meta, None))
    }

    async fn lstat(&self, path: &str) -> Result<SftpEntry, TransportError> {
        let meta = tokio::fs::symlink_metadata(path).await?;
        let name = Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string());
        let link_target = if meta.file_type().is_symlink() {
            tokio::fs::metadata(path).await.ok().map(|m| {
                if m.is_dir() {
                    SftpEntryKind::Directory
                } else {
                    SftpEntryKind::File
                }
            })
        } else {
            None
        };
        Ok(Self::metadata_to_entry(name, &meta, link_target))
    }

    async fn read_stream(
        &self,
        path: &str,
        offset: u64,
        chunk_tx: async_channel::Sender<Bytes>,
        cancel: CancellationToken,
    ) -> Result<u64, TransportError> {
        let mut file = tokio::fs::File::open(path).await?;
        if offset > 0 {
            file.seek(std::io::SeekFrom::Start(offset)).await?;
        }
        let mut buf = vec![0u8; MAX_SFTP_PACKET_BYTES];
        let mut total = 0u64;
        loop {
            if cancel.is_cancelled() {
                return Err(TransportError::Cancelled);
            }
            let n = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(TransportError::Cancelled),
                result = file.read(&mut buf) => result?,
            };
            if n == 0 {
                break;
            }
            total += n as u64;
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(TransportError::Cancelled),
                sent = chunk_tx.send(Bytes::copy_from_slice(&buf[..n])) => sent.map_err(|_| TransportError::Cancelled)?,
            }
        }
        Ok(total)
    }

    async fn write_stream(
        &self,
        path: &str,
        offset: u64,
        chunk_rx: async_channel::Receiver<Bytes>,
        cancel: CancellationToken,
    ) -> Result<u64, TransportError> {
        let mut file = self.open_writer(path, offset).await?;

        let mut total = 0u64;
        loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(TransportError::Cancelled),
                item = chunk_rx.recv() => {
                    let Ok(chunk) = item else { break; };
                    file.write_all(&chunk).await?;
                    total += chunk.len() as u64;
                }
            }
        }
        file.flush().await?;
        Ok(total)
    }

    async fn create_empty_file(&self, path: &str, overwrite: bool) -> Result<(), TransportError> {
        let mut options = tokio::fs::OpenOptions::new();
        options.write(true);
        if overwrite {
            options.truncate(true);
        } else {
            options.create_new(true);
        }
        options.open(path).await?;
        Ok(())
    }

    async fn mkdir(&self, path: &str) -> Result<(), TransportError> {
        tokio::fs::create_dir_all(path).await?;
        Ok(())
    }

    async fn delete(&self, path: &str, recursive: bool) -> Result<(), TransportError> {
        let meta = tokio::fs::symlink_metadata(path).await?;
        if meta.is_dir() && !meta.file_type().is_symlink() {
            if recursive {
                tokio::fs::remove_dir_all(path).await?;
            } else {
                tokio::fs::remove_dir(path).await?;
            }
        } else {
            tokio::fs::remove_file(path).await?;
        }
        Ok(())
    }

    async fn rename(&self, from: &str, to: &str) -> Result<(), TransportError> {
        tokio::fs::rename(from, to).await?;
        Ok(())
    }

    async fn try_atomic_file_replace(&self,from:&str,to:&str)->Result<bool,TransportError>{
        self.rename(from,to).await.map(|_|true)
    }

    async fn rename_no_replace(&self, from:&str,to:&str)->Result<(),TransportError> {
        let (from,to)=(PathBuf::from(from),PathBuf::from(to));
        tokio::task::spawn_blocking(move || -> std::io::Result<()>{
            #[cfg(any(target_os="macos",target_os="linux"))]
            {use rustix::fs::{renameat_with,CWD,RenameFlags};
                match renameat_with(CWD,&from,CWD,&to,RenameFlags::NOREPLACE) {
                    Ok(()) => Ok(()),
                    Err(err) => {
                        let io_err: std::io::Error = err.into();
                        if is_hardlink_unsupported(&io_err)
                            && std::fs::symlink_metadata(&from).is_ok_and(|m| m.file_type().is_file())
                        {
                            publish_local_file_exclusive(
                                &from,
                                &to,
                                PublishLocalFileOptions {
                                    copy_only: false,
                                    preserve_mode: true,
                                },
                                None,
                            )
                            .map_err(|e| std::io::Error::other(e.to_string()))?;
                            let _ = std::fs::remove_file(&from);
                            Ok(())
                        } else {
                            Err(io_err)
                        }
                    }
                }
            }
            #[cfg(target_os="windows")]
            {
                use std::os::windows::ffi::OsStrExt;
                let path=|p:&std::path::Path| -> std::io::Result<Vec<u16>> {
                    let mut value=p.as_os_str().encode_wide().collect::<Vec<_>>();
                    if value.contains(&0){return Err(std::io::ErrorKind::InvalidInput.into());}
                    value.push(0);Ok(value)
                };
                let (from,to)=(path(&from)?,path(&to)?);
                // The buffers remain alive for MoveFileW, which never replaces an existing entry.
                if unsafe {windows_sys::Win32::Storage::FileSystem::MoveFileW(from.as_ptr(),to.as_ptr())}==0{
                    Err(std::io::Error::last_os_error())
                }else{Ok(())}
            }
            #[cfg(not(any(target_os="macos",target_os="linux",target_os="windows")))]
            {let _=(from,to);Err(std::io::Error::new(std::io::ErrorKind::Unsupported,"Exclusive rename is unavailable on this platform"))}
        }).await.map_err(|e|TransportError::Io(e.to_string()))??;
        Ok(())
    }

    async fn chmod(&self, path: &str, mode: u32) -> Result<(), TransportError> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = std::fs::Permissions::from_mode(mode & 0o7777);
            tokio::fs::set_permissions(path, perms).await?;
        }
        #[cfg(not(unix))]
        {
            let _ = (path, mode);
        }
        Ok(())
    }

    async fn create_archive(
        &self,
        paths: &[String],
        dest_archive: &str,
    ) -> Result<(), TransportError> {
        let target = std::path::absolute(dest_archive)?;
        let output_dir = target
            .parent()
            .ok_or_else(|| TransportError::Protocol("Archive destination has no parent".into()))?;
        let paths = paths.iter().map(|p| output_dir.join(p)).collect::<Vec<_>>();
        let mut common = paths
            .first()
            .and_then(|p| p.parent())
            .ok_or_else(|| TransportError::Protocol("Choose at least one item".into()))?
            .to_owned();
        for p in &paths {
            let parent = p
                .parent()
                .ok_or_else(|| TransportError::Protocol("Invalid archive source".into()))?;
            while !parent.starts_with(&common) {
                if !common.pop() {
                    return Err(TransportError::Protocol(
                        "Archive sources have no common directory".into(),
                    ));
                }
            }
        }
        let opts = ArchiveCreateOptions {
            directory: common.to_string_lossy().into_owned(),
            archive_name: target
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            format: if dest_archive.to_ascii_lowercase().ends_with(".zip") {
                ArchiveCreateFormat::Zip
            } else {
                ArchiveCreateFormat::TarGz
            },
            paths: paths
                .iter()
                .map(|p| {
                    p.strip_prefix(&common)
                        .unwrap()
                        .components()
                        .map(|part| part.as_os_str().to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("/")
                })
                .collect(),
            overwrite: false,
        };
        match Self::create_archive_at(&opts, target).await? {
            ArchiveCreateResult::Created => Ok(()),
            ArchiveCreateResult::AlreadyExists => {
                Err(TransportError::Io("Archive already exists".into()))
            }
        }
    }

    async fn create_archive_checked(
        &self,
        options: &ArchiveCreateOptions,
    ) -> Result<ArchiveCreateResult, TransportError> {
        Self::create_archive_at(
            options,
            Path::new(&options.directory).join(&options.archive_name),
        )
        .await
    }

    async fn extract_archive(
        &self,
        archive_path: &str,
        dest_dir: &str,
    ) -> Result<(), TransportError> {
        let meta = tokio::fs::metadata(archive_path).await?;
        if meta.is_dir() {
            return Err(TransportError::Protocol(
                "Cannot extract a directory".into(),
            ));
        }
        let plan = build_local_extract_plan(archive_path, Some(dest_dir), cfg!(windows))?;
        tokio::fs::create_dir_all(dest_dir).await?;
        let timeout = extract_timeout(meta.len());
        match plan {
            LocalExtractPlan::BuiltinGunzip {
                archive_path,
                stdout_file,
            } => tokio::task::spawn_blocking(move || -> Result<(), TransportError> {
                let mut decoder =
                    flate2::read::MultiGzDecoder::new(std::fs::File::open(archive_path)?);
                let deadline = Instant::now() + timeout;
                let out = Path::new(&stdout_file);
                let mut stage =
                    tempfile::NamedTempFile::new_in(out.parent().unwrap_or(Path::new(".")))?;
                let mut buf = [0; 65536];
                loop {
                    if Instant::now() >= deadline {
                        return Err(TransportError::Io("Local gzip extraction timed out".into()));
                    }
                    let count = decoder.read(&mut buf)?;
                    if count == 0 {
                        break;
                    }
                    stage.write_all(&buf[..count])?;
                }
                stage.flush()?;
                stage.persist(out).map_err(|e| e.error)?;
                Ok(())
            })
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?,
            LocalExtractPlan::Command {
                command,
                args,
                fallback,
                stdout_file,
            } => {
                let stage = if let Some(out) = &stdout_file {
                    Some(tempfile::NamedTempFile::new_in(
                        Path::new(out).parent().unwrap_or(Path::new(".")),
                    )?)
                } else {
                    None
                };
                let output = || -> std::io::Result<std::process::Stdio> {
                    match &stage {
                        Some(stage) => Ok(stage.as_file().try_clone()?.into()),
                        None => Ok(std::process::Stdio::null()),
                    }
                };
                if let Err(error) = run_extract_tool(&command, &args, output()?, timeout).await {
                    match fallback {
                        Some((tool, args)) if error.kind() == std::io::ErrorKind::NotFound => {
                            run_extract_tool(&tool, &args, output()?, timeout).await?;
                        }
                        _ => return Err(error.into()),
                    }
                }
                if let (Some(stage), Some(out)) = (stage, stdout_file) {
                    stage.persist(out).map_err(|e| e.error)?;
                }
                Ok(())
            }
        }
    }

    async fn close(&self) -> Result<(), TransportError> {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Pause / Resume / Cancel / Verified-Checkpoint Transfer Engine (#15 #7)
// ---------------------------------------------------------------------------

