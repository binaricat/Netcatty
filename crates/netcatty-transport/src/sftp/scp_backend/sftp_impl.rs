use super::*;

pub(super) fn join_posix(dir: &str, name: &str) -> String {
    if dir == "/" {
        format!("/{name}")
    } else {
        format!("{}/{}", dir.trim_end_matches('/'), name)
    }
}

#[async_trait]
impl SftpSession for ScpSftpSession {
    fn filename_detector(&self) -> Option<&FilenameEncodingDetector> { Some(&self.encoding) }

    fn with_filename_encoding(&self, mode: SftpFilenameEncoding) -> Option<Arc<dyn SftpSession>> {
        Some(Arc::new(Self {
            pool_lease: self.pool_lease.clone(),
            ssh_conn: self.ssh_conn.clone(),
            disconnect_rx: self.disconnect_rx.clone(),
            encoding: FilenameEncodingDetector::new(mode),
            closed: self.closed.clone(),
            session_cancel: self.session_cancel.clone(),
        }))
    }

    fn ssh_connection(&self) -> Option<Arc<SshClientConnection>> {
        (!self.closed.load(Ordering::Acquire) && !*self.disconnect_rx.borrow())
            .then(|| Arc::clone(&self.ssh_conn))
    }

    async fn home_dir(&self) -> Result<String, TransportError> {
        let out = self
            .run_or_throw(build_home_b64_command(), SCP_PROBE_TIMEOUT_MS, None)
            .await?;
        let trimmed = out.stdout.trim();
        let home = if let Some(b64) = trimmed.strip_prefix("B64:") {
            let raw = base64::engine::general_purpose::STANDARD
                .decode(b64.trim())
                .map_err(|e| TransportError::Protocol(format!("Invalid home base64: {e}")))?;
            self.encoding.decode_directory(&raw)?
        } else {
            trimmed.strip_prefix("RAW:").unwrap_or(trimmed).trim().to_string()
        };
        if home.is_empty() {
            return Err(TransportError::Protocol(
                "Could not determine home directory".into(),
            ));
        }
        Ok(home)
    }

    async fn realpath(&self, path: &str) -> Result<String, TransportError> {
        let target = if path.is_empty() { "." } else { path };
        let cmd = build_realpath_command(target, self.encoding_name())?;
        let out = self.run_or_throw(&cmd, SCP_PROBE_TIMEOUT_MS, None).await?;
        let resolved = out.stdout.lines().next().unwrap_or("").trim().to_string();
        if resolved.is_empty() {
            return Err(TransportError::Io(format!(
                "Could not resolve realpath for {target}"
            )));
        }
        Ok(resolved)
    }

    async fn list(&self, path: &str) -> Result<Vec<SftpEntry>, TransportError> {
        let enc = self.encoding_name();
        let cmd = build_list_command(path, enc)?;
        let out = self.exec_shell(&cmd, 30_000, None).await?;

        let records = if out.exit_code == 0 {
            let raw_names = extract_list_raw_names(&out.stdout);
            let slices: Vec<&[u8]> = raw_names.iter().map(|v| v.as_slice()).collect();
            let resolved = self.encoding.resolve_for_listing(&slices);
            for raw in slices {
                self.encoding.checked_name(raw, resolved)?;
            }
            let decode_enc = resolved.as_str();
            let parsed = parse_list_records(&out.stdout, decode_enc);
            if parsed.is_empty() && !out.stdout.trim().is_empty() {
                let ls_cmd = build_list_command_ls(path, decode_enc)?;
                let ls_out = self.run_or_throw(&ls_cmd, 30_000, None).await?;
                parse_ls_la_output(&ls_out.stdout, path)
            } else {
                parsed
            }
        } else {
            // Fallback to `ls -la` on minimal/restricted hosts (`11c1-101`, `11c1-087`)
            let ls_cmd = build_list_command_ls(path, enc)?;
            let ls_out = self.run_or_throw(&ls_cmd, 30_000, None).await?;
            parse_ls_la_output(&ls_out.stdout, path)
        };

        let mut entries = Vec::with_capacity(records.len());
        for rec in records {
            super::super::transfer_paths::check_entry_name(&rec.name).map_err(TransportError::Protocol)?;
            let link_target = if rec.kind == SftpEntryKind::Symlink {
                self.probe_symlink_target(&join_posix(path, &rec.name))
                    .await
            } else {
                None
            };
            let perms = rec.permissions.unwrap_or_else(|| "---------".to_string());
            let mode = ls_mode_to_number(&perms);
            let hidden = rec.name.starts_with('.');
            entries.push(SftpEntry {
                name: rec.name,
                kind: rec.kind,
                size: rec.size,
                modified_ms: rec.modified_ms,
                mode,
                permissions: perms,
                owner: rec.owner,
                group: None,
                link_target,
                hidden,
            });
        }
        Ok(entries)
    }

    async fn stat(&self, path: &str) -> Result<SftpEntry, TransportError> {
        let entry = self.lstat(path).await?;
        if entry.kind == SftpEntryKind::Symlink {
            // Follow symlink target kind/size if possible
            if let Some(target_kind) = self.probe_symlink_target(path).await {
                let mut followed = entry;
                followed.link_target = Some(target_kind);
                return Ok(followed);
            }
        }
        Ok(entry)
    }

    async fn lstat(&self, path: &str) -> Result<SftpEntry, TransportError> {
        self.download_stat(path).await.map(|(entry, _)| entry)
    }

    async fn download_stat(&self, path: &str) -> Result<(SftpEntry, Option<u64>), TransportError> {
        let cmd = build_stat_command(path, self.encoding_name())?;
        let out = self.exec_shell(&cmd, SCP_PROBE_TIMEOUT_MS, None).await?;
        let rec = parse_stat_record(&out.stdout, &out.stderr, Some(out.exit_code))?;
        let name = path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or(path)
            .to_string();
        let link_target = if rec.kind == SftpEntryKind::Symlink {
            self.probe_symlink_target(path).await
        } else {
            None
        };
        let hidden = name.starts_with('.');
        let entry = SftpEntry {
            name,
            kind: rec.kind,
            size: rec.size.unwrap_or(0),
            modified_ms: rec.modified_ms,
            mode: rec.mode,
            permissions: rec
                .permissions
                .unwrap_or_else(|| format_unix_permissions(rec.mode)),
            owner: None,
            group: None,
            link_target,
            hidden,
        };
        Ok((entry, rec.size))
    }

    /// Preserve the link node and unknown file lengths for folder merge decisions.
    async fn lstat_with_size(&self, path: &str) -> Result<(SftpEntry, Option<u64>), TransportError> {
        self.download_stat(path).await
    }

    async fn read_stream(
        &self,
        path: &str,
        offset: u64,
        chunk_tx: async_channel::Sender<Bytes>,
        cancel: CancellationToken,
    ) -> Result<u64, TransportError> {
        self.check_connected()?;
        let enc = self.encoding_name();
        let cmd = build_scp_source_command(path, enc)?;
        let mut ch = self.ssh_conn.open_session_channel().await?;
        ch.exec(true, cmd.as_bytes())
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;

        ch.data(&build_ack()[..])
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;

        let mut parser = ScpSourceStreamParser::new(enc);
        let mut stderr = String::new();
        let mut disc = self.disconnect_rx.clone();
        let mut skipped = 0u64;
        let mut sent = 0u64;
        let mut got_file = false;
        let mut remote_exit: Option<u32> = None;

        let res: Result<u64, TransportError> = async {
            loop {
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return Err(TransportError::Cancelled),
                    _ = self.session_cancel.cancelled() => return Err(TransportError::Cancelled),
                    Ok(()) = disc.changed() => {
                        if *disc.borrow() {
                            return Err(TransportError::Io("SCP transport dropped during read_stream".into()));
                        }
                    }
                    msg = ch.wait() => {
                        let Some(msg) = msg else { break; };
                        match msg {
                            ChannelMsg::Data { data } => {
                                let events = parser.feed(&data)?;
                                for ev in events {
                                    match ev {
                                        ScpStreamEvent::FileStart { .. } => {
                                            got_file = true;
                                            ch.data(&build_ack()[..])
                                                .await
                                                .map_err(|e| TransportError::Io(e.to_string()))?;
                                        }
                                        ScpStreamEvent::FileData(chunk) => {
                                            let slice = if skipped < offset {
                                                let need_skip = (offset - skipped) as usize;
                                                if chunk.len() <= need_skip {
                                                    skipped += chunk.len() as u64;
                                                    continue;
                                                }
                                                skipped = offset;
                                                Bytes::copy_from_slice(&chunk[need_skip..])
                                            } else {
                                                Bytes::from(chunk)
                                            };
                                            let len = slice.len() as u64;
                                            if chunk_tx.send(slice).await.is_err() {
                                                return Err(TransportError::Cancelled);
                                            }
                                            sent = sent.saturating_add(len);
                                        }
                                        ScpStreamEvent::FileEnd { .. }
                                        | ScpStreamEvent::Time(_)
                                        | ScpStreamEvent::Directory { .. }
                                        | ScpStreamEvent::EndDirectory => {
                                            ch.data(&build_ack()[..])
                                                .await
                                                .map_err(|e| TransportError::Io(e.to_string()))?;
                                        }
                                    }
                                }
                            }
                            ChannelMsg::ExtendedData { ext: 1, data } => {
                                if stderr.len() < 8192 {
                                    stderr.push_str(&String::from_utf8_lossy(&data));
                                }
                            }
                            ChannelMsg::ExitStatus { exit_status } => {
                                remote_exit = Some(exit_status);
                            }
                            ChannelMsg::Eof | ChannelMsg::Close => break,
                            _ => {}
                        }
                    }
                }
            }
            parser.finish()?;
            if !got_file {
                let detail = stderr.trim();
                return Err(TransportError::Io(if detail.is_empty() {
                    format!("SCP source closed without file data (exit {remote_exit:?})")
                } else {
                    format!("SCP source failed: {detail}")
                }));
            }
            if let Some(code) = remote_exit.filter(|&c| c != 0) {
                return Err(TransportError::Io(format!(
                    "SCP source exited with status {code}: {}",
                    stderr.trim()
                )));
            }
            Ok(sent)
        }
        .await;

        let _ = ch.eof().await;
        let _ = ch.close().await;
        res
    }

    async fn write_stream(
        &self,
        path: &str,
        offset: u64,
        chunk_rx: async_channel::Receiver<Bytes>,
        cancel: CancellationToken,
    ) -> Result<u64, TransportError> {
        self.write_stream_sized(path, offset, None, chunk_rx, cancel)
            .await
    }

    async fn write_stream_sized(
        &self,
        path: &str,
        offset: u64,
        expected_size: Option<u64>,
        chunk_rx: async_channel::Receiver<Bytes>,
        cancel: CancellationToken,
    ) -> Result<u64, TransportError> {
        if offset > 0 {
            return Err(TransportError::Unsupported(
                "SCP write protocol does not support non-zero offset resume".into(),
            ));
        }
        if let Some(size) = expected_size {
            return self.upload_stream(path, 0o644, size, chunk_rx, cancel).await;
        }
        // Unsized fallback: keep small streams in memory (<= 4 MiB) and spill larger
        // streams to a temporary file so SCP never buffers unbounded payloads in RAM.
        const SPOOL_THRESHOLD: usize = 4 * 1024 * 1024;
        let mut mem_buf = Vec::new();
        let mut spool: Option<(tempfile::NamedTempFile, tokio::fs::File)> = None;
        loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(TransportError::Cancelled),
                _ = self.session_cancel.cancelled() => return Err(TransportError::Cancelled),
                next = chunk_rx.recv() => {
                    match next {
                        Ok(chunk) => {
                            if let Some((_, ref mut file)) = spool {
                                file.write_all(&chunk)
                                    .await
                                    .map_err(|e| TransportError::Io(format!("SCP spool write failed: {e}")))?;
                            } else if mem_buf.len().saturating_add(chunk.len()) > SPOOL_THRESHOLD {
                                let tmp = tempfile::Builder::new()
                                    .prefix("nc-scp-spool-")
                                    .tempfile()
                                    .map_err(|e| TransportError::Io(format!("SCP spool create failed: {e}")))?;
                                let mut file = tokio::fs::File::create(tmp.path())
                                    .await
                                    .map_err(|e| TransportError::Io(format!("SCP spool open failed: {e}")))?;
                                if !mem_buf.is_empty() {
                                    file.write_all(&mem_buf)
                                        .await
                                        .map_err(|e| TransportError::Io(format!("SCP spool flush failed: {e}")))?;
                                    mem_buf.clear();
                                    mem_buf.shrink_to_fit();
                                }
                                file.write_all(&chunk)
                                    .await
                                    .map_err(|e| TransportError::Io(format!("SCP spool write failed: {e}")))?;
                                spool = Some((tmp, file));
                            } else {
                                mem_buf.extend_from_slice(&chunk);
                            }
                        }
                        Err(_) => break,
                    }
                }
            }
        }
        if let Some((tmp, mut file)) = spool {
            file.flush()
                .await
                .map_err(|e| TransportError::Io(format!("SCP spool flush failed: {e}")))?;
            drop(file);
            self.upload_file(tmp.path(), path, cancel).await
        } else {
            self.upload_bytes(path, 0o644, &mem_buf, cancel).await
        }
    }

    async fn create_empty_file(&self, path: &str, overwrite: bool) -> Result<(), TransportError> {
        if !overwrite {
            match self.lstat(path).await {
                Ok(_) => {
                    return Err(TransportError::Io(format!(
                        "File already exists: {path}"
                    )));
                }
                Err(TransportError::NotFound(_)) => {}
                Err(err) => return Err(err),
            }
        }
        self.upload_bytes(path, 0o644, &[], CancellationToken::new())
            .await?;
        Ok(())
    }

    async fn mkdir(&self, path: &str) -> Result<(), TransportError> {
        let cmd = build_mkdir_command(path, true, self.encoding_name())?;
        self.run_or_throw(&cmd, SCP_PROBE_TIMEOUT_MS, None).await?;
        Ok(())
    }

    async fn delete(&self, path: &str, recursive: bool) -> Result<(), TransportError> {
        let enc = self.encoding_name();
        // Never follow/recursively delete a symlink (`11c1-103`, `11c1-147`)
        let is_symlink = self
            .lstat(path)
            .await
            .is_ok_and(|e| e.kind == SftpEntryKind::Symlink);
        let cmd = if is_symlink {
            build_unlink_command(path, enc)?
        } else {
            build_delete_command(path, recursive, enc)?
        };
        self.run_or_throw(&cmd, 60_000, None).await?;
        Ok(())
    }

    async fn rename(&self, from: &str, to: &str) -> Result<(), TransportError> {
        let cmd = build_rename_command(from, to, self.encoding_name())?;
        self.run_or_throw(&cmd, SCP_PROBE_TIMEOUT_MS, None).await?;
        Ok(())
    }

    async fn rename_no_replace(&self, from: &str, to: &str) -> Result<(), TransportError> {
        let source = shell_quote_path(from, self.encoding_name())?;
        let target = shell_quote_path(to, self.encoding_name())?;
        let helper = crate::scp_protocol::shell_quote_posix(SCP_RENAME_EXCLUSIVE)?;
        let command = format!(
            "command -v python3 >/dev/null 2>&1 || exit 70; exec python3 -I -c {helper} {source} {target}"
        );
        let output = self.exec_shell(&command, SCP_PROBE_TIMEOUT_MS, None).await?;
        let detail = output.stderr.trim();
        match output.exit_code {
            0 => Ok(()),
            // Preserve basic SCP compatibility on hosts without the Linux helper.
            // This branch checks the destination but cannot reserve its name.
            70 | 71 => match self.lstat(to).await {
                Err(TransportError::NotFound(_)) => self.rename(from, to).await,
                Err(error) => Err(error),
                Ok(_) => Err(TransportError::Io(format!("Another entry already exists at {to}."))),
            },
            72 => Err(TransportError::Io(format!("Another entry already exists at {to}."))),
            73 => Err(TransportError::NotFound(format!("{from} or its destination parent: {detail}"))),
            74 => Err(TransportError::PermissionDenied(format!("{from} to {to}: {detail}"))),
            code => Err(TransportError::Io(format!("SCP rename failed (exit {code}): {detail}"))),
        }
    }

    async fn publish_new_file(&self, staged: &str, target: &str) -> Result<Option<String>, TransportError> {
        // Plain mv replaces existing files. Link the complete sibling without permitting
        // either replacement or treating a competing directory as a destination folder.
        let from = crate::scp_protocol::shell_quote_path(staged, self.encoding_name())?;
        let to = crate::scp_protocol::shell_quote_path(target, self.encoding_name())?;
        self.run_or_throw(&format!("link {from} {to}"), SCP_PROBE_TIMEOUT_MS, None).await?;
        Ok(self.delete(staged, false).await.err().map(|error|
            format!("Transfer completed. Could not remove the temporary file at {staged}: {error}")))
    }

    async fn chmod(&self, path: &str, mode: u32) -> Result<(), TransportError> {
        let masked = mode & 0o7777;
        let mode_str = if masked <= 0o777 {
            format!("{masked:03o}")
        } else {
            format!("{masked:04o}")
        };
        let cmd = build_chmod_command(path, &mode_str, self.encoding_name())?;
        self.run_or_throw(&cmd, SCP_PROBE_TIMEOUT_MS, None).await?;
        Ok(())
    }

    async fn create_archive_checked(
        &self,
        options: &ArchiveCreateOptions,
    ) -> Result<ArchiveCreateResult, TransportError> {
        self.check_connected()?;
        let cmd = build_create_archive_command(options, self.encoding_name())?;
        let out = self
            .ssh_conn
            .exec_archive(&cmd, Duration::from_secs(30 * 60), false)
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
        let enc = self.encoding_name();
        let extract_cmd = build_extract_command(archive_path, Some(dest_dir), enc)?;
        let cmd = if dest_dir == posix_parent_dir(archive_path)? {
            extract_cmd
        } else {
            format!(
                "mkdir -p -- {} && {}",
                shell_quote_path(dest_dir, enc)?,
                extract_cmd
            )
        };
        let size = self.lstat(archive_path).await.ok().map_or(0, |s| s.size);
        let timeout_secs = if size == 0 {
            600
        } else {
            60 + size.div_ceil(10 * 1024 * 1024).min(18) * 30
        };
        let out = self
            .ssh_conn
            .exec_archive(&cmd, Duration::from_secs(timeout_secs), true)
            .await?;
        if out.exit_code != 0 {
            return Err(TransportError::Io(format!(
                "Remote archive extraction failed (exit {}): {}",
                out.exit_code,
                out.stderr.trim()
            )));
        }
        Ok(())
    }

    async fn close(&self) -> Result<(), TransportError> {
        self.closed.store(true, Ordering::Release);
        // Cancel active SCP channels without tearing down shared terminal SSH connections (`11c1-114`).
        self.session_cancel.cancel();
        self.pool_lease.lock().take();
        Ok(())
    }
}

