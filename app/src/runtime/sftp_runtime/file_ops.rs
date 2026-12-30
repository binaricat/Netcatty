use super::*;
mod listing;
mod batch_binding;
mod delete;

impl LiveSftpController {
    pub async fn mkdir(&self, fs_key: &str, path: &str) -> Result<(), TransportError> {
        self.session(fs_key)?.mkdir(path).await
    }

    pub async fn delete(
        &self,
        fs_key: &str,
        path: &str,
        recursive: bool,
    ) -> Result<(), TransportError> {
        self.session(fs_key)?.delete(path, recursive).await
    }

    pub async fn rename(&self, fs_key: &str, from: &str, to: &str) -> Result<(), TransportError> {
        self.session(fs_key)?.rename(from, to).await
    }

    pub async fn chmod(&self, fs_key: &str, path: &str, mode: u32) -> Result<(), TransportError> {
        self.session(fs_key)?.chmod(path, mode).await
    }

    pub async fn create_archive(
        &self,
        fs_key: &str,
        paths: &[String],
        dest_archive: &str,
    ) -> Result<(), TransportError> {
        self.session(fs_key)?
            .create_archive(paths, dest_archive)
            .await
    }

    pub async fn extract_archive(
        &self,
        fs_key: &str,
        archive_path: &str,
        dest_dir: &str,
    ) -> Result<(), TransportError> {
        self.session(fs_key)?
            .extract_archive(archive_path, dest_dir)
            .await
    }

    /// Read a text file from local or remote SFTP for the built-in `CodeEditorState`.
    pub async fn read_text_file(
        &self,
        fs_key: &str,
        path: &str,
        max_bytes: usize,
    ) -> Result<String, TransportError> {
        self.read_text_file_until(fs_key, path, max_bytes, CancellationToken::new()).await
    }

    pub async fn read_text_file_until(
        &self,
        fs_key: &str,
        path: &str,
        max_bytes: usize,
        cancel: CancellationToken,
    ) -> Result<String, TransportError> {
        self.read_file_bytes_until(fs_key, path, max_bytes, cancel)
            .await
            .and_then(|bytes| decode_editor_contents(&bytes, "UTF-8"))
    }

    pub(crate) async fn read_file_bytes_until(
        &self,
        fs_key: &str,
        path: &str,
        max_bytes: usize,
        cancel: CancellationToken,
    ) -> Result<Vec<u8>, TransportError> {
        Self::read_session_bytes(self.session(fs_key)?, path, max_bytes, cancel).await
    }

    async fn read_session_bytes(
        sess: Arc<dyn SftpSession>,
        path: &str,
        max_bytes: usize,
        cancel: CancellationToken,
    ) -> Result<Vec<u8>, TransportError> {
        // A size or timeout limit stops this read only. Cancelling the caller's
        // token would end the whole chat turn.
        let limit = cancel.child_token();
        let (tx, rx) = async_channel::bounded::<Bytes>(32);
        let cancel_r = limit.clone();
        let path_owned = path.to_string();
        let reader =
            tokio::spawn(async move { sess.read_stream(&path_owned, 0, tx, cancel_r).await });

        let mut buf = Vec::new();
        let read_res = tokio::time::timeout(std::time::Duration::from_secs(30), async {
            while let Ok(chunk) = rx.recv().await {
                if buf.len() + chunk.len() > max_bytes {
                    limit.cancel();
                    drop(rx);
                    let _ = reader.await;
                    return Err(TransportError::Io(format!(
                        "SFTP_READ_TOO_LARGE: File exceeds the {} byte read limit",
                        max_bytes
                    )));
                }
                buf.extend_from_slice(&chunk);
            }
            reader
                .await
                .map_err(|e| TransportError::Io(e.to_string()))??;
            Ok(())
        })
        .await;

        match read_res {
            Ok(Ok(())) => Ok(buf),
            Ok(Err(err)) => Err(err),
            Err(_) => {
                limit.cancel();
                Err(TransportError::Timeout(
                    "SFTP_READ_TIMEOUT: File read timed out after 30s".into(),
                ))
            }
        }
    }

    /// Direct text writes for non-editor operations and fixture setup.
    pub async fn write_text_file(
        &self,
        fs_key: &str,
        path: &str,
        content: &str,
    ) -> Result<u64, TransportError> {
        self.write_text_file_until(fs_key, path, content, CancellationToken::new())
            .await
    }

    pub async fn write_editor_contents(
        &self,
        fs_key: &str,
        path: &str,
        content: &str,
        encoding: &str,
    ) -> Result<u64, TransportError> {
        self.write_editor_session(fs_key, self.session(fs_key)?, path, content, encoding).await
    }

    pub async fn write_text_file_until(
        &self,
        fs_key: &str,
        path: &str,
        content: &str,
        cancel: CancellationToken,
    ) -> Result<u64, TransportError> {
        self.write_text_session(fs_key, self.session(fs_key)?, path, content, None, cancel).await
    }

    pub(crate) async fn write_editor_session(
        &self,
        fs_key: &str,
        sess: Arc<dyn SftpSession>,
        path: &str,
        content: &str,
        encoding: &str,
    ) -> Result<u64, TransportError> {
        if fs_key == LOCAL_FS_KEY || sess.pipelined_writer().is_none() {
            return self
                .write_text_session(fs_key, sess, path, content, Some(encoding), CancellationToken::new())
                .await;
        }
        let normalized;
        let text = if content.contains("\r\n") {
            normalized = content.replace("\r\n", "\n");
            normalized.as_str()
        } else {
            content
        };
        let bytes = Bytes::from(encode_editor_contents(text, encoding)?);
        let physical = Self::physical_entry(sess.as_ref(), path).await?;
        let endpoint = self.endpoint_identity(fs_key);
        let destination_key = format!("overwrite:{endpoint}:{physical}");
        self.publish_editor_bytes(
            sess.as_ref(),
            bytes,
            path,
            destination_key,
            CancellationToken::new(),
        )
        .await
    }

    async fn write_text_session(
        &self,
        fs_key: &str,
        sess: Arc<dyn SftpSession>,
        path: &str,
        content: &str,
        editor_encoding: Option<&str>,
        cancel: CancellationToken,
    ) -> Result<u64, TransportError> {
        let encoding = editor_encoding.unwrap_or("UTF-8");
        // Validate and encode before opening a destination (opening for write truncates it).
        let normalized;
        let text = if fs_key != LOCAL_FS_KEY && content.contains("\r\n") {
            normalized = content.replace("\r\n", "\n");
            normalized.as_str()
        } else {
            content
        };
        let bytes = Bytes::from(encode_editor_contents(text, encoding)?);
        let prior_mode = if fs_key != LOCAL_FS_KEY {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(TransportError::Cancelled),
                res = sess.stat(path) => res.ok().filter(|s| s.kind == TransportEntryKind::File).map(|s| s.mode & 0o7777),
            }
        } else {
            None
        };
        // The remote stat is a round trip and does not open the file. A stop that
        // arrives during it must return before write_stream, which truncates on open.
        // The open itself stays on a fresh token so a later stop cannot cut the write short.
        if cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        let expected = bytes.len() as u64;
        if editor_encoding.is_some() && fs_key != LOCAL_FS_KEY && sess.pipelined_writer().is_none() {
            if let Some(staged_written) =
                transfer_channel::try_staged_scp_editor_write(sess.as_ref(), path, bytes.clone(), prior_mode)
                    .await?
            {
                return Ok(staged_written);
            }
        }
        let (tx, rx) = async_channel::bounded::<Bytes>(8);

        let feeder = tokio::spawn(async move {
            let _ = tx.send(bytes).await;
        });
        let written = sess.write_stream(path, 0, rx, CancellationToken::new()).await?;
        let _ = feeder.await;
        if written != expected {
            return Err(TransportError::Io(format!(
                "Wrote {written} of {expected} bytes"
            )));
        }
        let verify = editor_encoding.is_some() && fs_key != LOCAL_FS_KEY;
        if prior_mode.is_some() || verify {
            // Restricted SCP shells without stat support can still use the stream receipt.
            let after = match overwrite::published_file_stat(sess.as_ref(), path).await {
                Ok(entry) => entry,
                Err(error) if verify && (prior_mode.is_some()
                    || self.active_protocol(fs_key) != Some(ActiveFileProtocol::Scp)) => return Err(error),
                Err(_) => return Ok(written),
            };
            if let Some(mode) = prior_mode.filter(|mode| {
                after.kind == TransportEntryKind::File && after.mode & 0o7777 != *mode
            }) {
                if let Err(err) = sess.chmod(path, mode).await {
                    self.report_error(format!(
                        "File saved, but restoring permissions failed: {err}"
                    ))
                    .await;
                }
            }
            if verify {
                return overwrite::verify_direct_upload(path, expected, written, &after);
            }
        }
        Ok(written)
    }

    /// Read a text file for the built-in editor with the official 10 MB pre-read guard
    /// (`components/sftp/sftpEditorFileLimits.ts`).
    pub async fn read_text_file_for_editor(
        &self,
        fs_key: &str,
        path: &str,
    ) -> Result<String, TransportError> {
        self.read_editor_contents(fs_key, path, "UTF-8").await
    }

    pub async fn read_editor_contents(
        &self,
        fs_key: &str,
        path: &str,
        encoding: &str,
    ) -> Result<String, TransportError> {
        self.read_editor_session(fs_key, self.session(fs_key)?, path, encoding).await
    }

    pub(crate) async fn read_editor_session(
        &self,
        fs_key: &str,
        sess: Arc<dyn SftpSession>,
        path: &str,
        encoding: &str,
    ) -> Result<String, TransportError> {
        match sess.stat(path).await {
            Ok(stat) => {
                if let Err(msg) = assert_sftp_file_fits_builtin_editor(Some(stat.size)) {
                    return Err(TransportError::Io(msg));
                }
            }
            Err(err @ (TransportError::NotFound(_) | TransportError::PermissionDenied(_))) => {
                return Err(err);
            }
            Err(_) if self.active_protocol(fs_key) == Some(ActiveFileProtocol::Scp) => {
                // Restricted SCP shells may not support `stat`; fall back to stream read
                // where `read_session_bytes` enforces `MAX_BUILTIN_SFTP_EDITOR_BYTES`.
            }
            Err(err) => return Err(err),
        }
        let bytes = Self::read_session_bytes(sess, path, MAX_BUILTIN_SFTP_EDITOR_BYTES as usize, CancellationToken::new())
            .await?;
        decode_editor_contents(&bytes, encoding)
    }

    /// Execute real same-session Move or Copy (`SubmitMoveCopy` parity).
    pub async fn move_or_copy_entries(
        &self,
        fs_key: &str,
        source_dir: &str,
        source_names: &[String],
        target_dir: &str,
        is_copy: bool,
    ) -> Result<(Arc<Vec<SftpFileEntry>>, Arc<Vec<SftpFileEntry>>), TransportError> {
        let sess = self.session(fs_key)?;
        let norm_src = absolute_sftp_path(source_dir);
        let norm_dst = absolute_sftp_path(target_dir);
        if !is_copy && (norm_src == norm_dst || sess.realpath(&norm_src).await? == sess.realpath(&norm_dst).await?) {
            return Err(TransportError::Io(
                "Destination matches the current folder.".into(),
            ));
        }
        let existing_dst_names: Vec<String> = self
            .list_dir(fs_key, &norm_dst)
            .await
            .unwrap_or_default()
            .iter()
            .map(|e| e.name.clone())
            .collect();

        for name in source_names {
            let from = Self::entry_path(&norm_src, name)?;
            let final_name = if is_copy && existing_dst_names.iter().any(|n| n == name) {
                compute_conflict_rename(name, &existing_dst_names)
            } else {
                name.clone()
            };
            let to = join_transfer_entry(target_dir, &final_name).map_err(TransportError::Protocol)?;
            if is_copy {
                let stat = sess.stat(&from).await?;
                if stat.kind == TransportEntryKind::Directory {
                    self.copy_directory_recursive(fs_key, fs_key, &from, &to, false)
                        .await?;
                } else {
                    let tid = format!("copy-{}", uuid::Uuid::new_v4());
                    let _ = self
                        .transfer_file(tid, fs_key, fs_key, &from, &to, fs_key, fs_key, None)
                        .await?;
                }
            } else {
                if sess.lstat(&from).await?.kind == TransportEntryKind::Directory {
                    self.guard_folder_destination(fs_key, fs_key, &from, &to).await?;
                }
                sess.rename_no_replace(&from, &to).await?;
            }
        }

        let src_entries = self.list_dir(fs_key, &norm_src).await?;
        let dst_entries = self.list_dir(fs_key, &norm_dst).await?;
        let _ = self.event_tx.try_send(SftpRuntimeEvent::DirectoryListed {
            fs_key: fs_key.to_string(),
            dir_path: norm_src,
            entries: src_entries.clone(),
        });
        let _ = self.event_tx.try_send(SftpRuntimeEvent::DirectoryListed {
            fs_key: fs_key.to_string(),
            dir_path: norm_dst,
            entries: dst_entries.clone(),
        });
        Ok((src_entries, dst_entries))
    }

    /// Resolve a live SFTP transfer conflict (`Overwrite`/`Rename`/`Merge`/`Skip`/`Stop`)
    /// honoring `can_replace_sftp_conflict` and `should_unlink_sftp_conflict_before_replace`.
    pub async fn resolve_conflict_item(
        &self,
        item: &SftpConflictItem,
        resolution: SftpConflictResolution,
        source_label: &str,
        target_label: &str,
    ) -> Result<Option<String>, TransportError> {
        match resolution {
            SftpConflictResolution::Skip | SftpConflictResolution::Stop => Ok(None),
            SftpConflictResolution::Overwrite => self.overwrite_item(item,source_label,target_label).await,
            SftpConflictResolution::Merge => {
                if !(item.is_directory
                    && item.existing_type == Some(SftpConflictExistingType::Directory))
                {
                    return Err(TransportError::Io(format!(
                        "Cannot merge '{}' into a non-directory target",
                        item.file_name
                    )));
                }
                self.start_folder_copy(
                    &item.source_fs_key,
                    &item.target_fs_key,
                    &item.source_path,
                    &item.target_path,
                    true,
                    folder::FolderStart::Conflict(&item.transfer_id),
                )
                .await?;
                self.refresh_after_conflict(item).await;
                Ok(Some(item.target_path.clone()))
            }
            SftpConflictResolution::Rename => {
                let (new_target, _reservation) = match self.reserve_duplicate(item).await {
                    Ok(reserved) => reserved,
                    Err(error) => {
                        // The prompt row is already queued, but no writer exists yet.
                        let cancelled = matches!(error, TransportError::Cancelled);
                        self.notify_selection_result(
                            source_label, target_label, item.transfer_id.clone(),
                            item.source_path.clone(), item.target_path.clone(), item.is_directory,
                            item.new_size, if cancelled { TransferState::Cancelled } else { TransferState::Failed },
                            (!cancelled).then(|| error.to_string()),
                        );
                        return Err(error);
                    }
                };
                if item.is_directory {
                    self.start_folder_copy(
                        &item.source_fs_key,
                        &item.target_fs_key,
                        &item.source_path,
                        &new_target,
                        false,
                        folder::FolderStart::Conflict(&item.transfer_id),
                    )
                    .await?;
                } else {
                    self.publish_new_transfer(item, &new_target, source_label, target_label, None).await?;
                }
                self.refresh_after_conflict(item).await;
                Ok(Some(new_target))
            }
        }
    }

    pub(super) fn conflict_target_type(
        &self,
        key: &str,
        entry: &TransportSftpEntry,
    ) -> Option<SftpConflictExistingType> {
        match entry.kind {
            TransportEntryKind::Directory => Some(SftpConflictExistingType::Directory),
            TransportEntryKind::Symlink => Some(SftpConflictExistingType::Symlink),
            // SFTP v3 READDIR may omit the mode. The listing's file fallback is not a confirmed type.
            TransportEntryKind::File if entry.mode & 0o170000 == 0
                && self.active_protocol(key) == Some(ActiveFileProtocol::Sftp) => None,
            TransportEntryKind::File => Some(SftpConflictExistingType::File),
        }
    }

    /// Only jobs with overlapping destinations or unknown preflight results need
    /// ordered prompts. Pending paths also include ordinary jobs for batch Stop.
    #[cfg(test)]
    pub(crate) async fn prepare_batch_conflicts(
        &self,
        source_fs: &str,
        dest_fs: &str,
        dest_dir: &str,
        paths: &[String],
        cut: bool,
    ) -> SftpBatchConflicts {
        let batch = self.bind_batch(source_fs, dest_fs, false).expect("test endpoints");
        self.probe_bound_batch(batch, dest_dir, paths, cut, false)
            .await.expect("non-dialog probes can fall back to serial transfer")
    }

    /// Move To validates the entered directory before acting on any source,
    /// including a single selection. Reuse this listing for conflict counts.
    pub(crate) async fn checked_batch_conflicts(
        &self,
        source_fs: &str,
        dest_fs: &str,
        dest_dir: &str,
        paths: &[String],
        cut: bool,
        require_listing: bool,
    ) -> Result<SftpBatchConflicts, TransportError> {
        let mut batch = SftpBatchConflicts::default();
        let captured = self.checked_transfer_endpoints("", source_fs, dest_fs)?;
        let source = captured.source.clone();
        let destination = captured.target.clone();
        batch.endpoints.get_or_init(|| Arc::new(SelectionEndpoints {
            source: source_fs.into(), target: dest_fs.into(), captured,
        }));
        // Move To explicitly loads the entered directory before moving anything.
        // Other transfers can still write to drop boxes which deny READDIR.
        let candidates = match destination.list(dest_dir).await {
            Ok(entries) => Some(entries.into_iter().map(|entry| entry.name.to_lowercase())
                .collect::<std::collections::HashSet<_>>()),
            Err(error) => {
                if require_listing || destination.stat(dest_dir).await?.kind != TransportEntryKind::Directory {
                    return Err(error);
                }
                None
            }
        };
        if paths.len() < 2 {
            return Ok(batch);
        }
        let mut names = std::collections::HashSet::new();
        for path in paths {
            batch.pending.insert(path.clone(), (false, 0, None));
            let Some(name) = file_name(path) else {
                batch.serial = true;
                continue;
            };
            // Two sources may share a basename even in an empty destination.
            let folded = name.to_lowercase();
            // Non-ASCII paths may also have normalization aliases.
            let probe = !name.is_ascii() || candidates.as_ref().is_none_or(|set| set.contains(&folded));
            if !names.insert(folded) {
                batch.serial = true;
            }
            if !probe { continue; }
            let path_at_dest = join_transfer_entry(dest_dir, name).map_err(TransportError::Protocol)?;
            let kind = match destination.lstat(&path_at_dest).await {
                Ok(info) => self.conflict_target_type(dest_fs, &info),
                Err(TransportError::NotFound(_)) => continue,
                Err(_) => {
                    batch.serial = true;
                    continue;
                }
            };
            batch.serial = true;
            let follow = !cut && source_fs != LOCAL_FS_KEY && dest_fs == LOCAL_FS_KEY;
            if let Ok((_, entry)) = selected_source(source.as_ref(), path, follow).await {
                let directory = entry.kind == TransportEntryKind::Directory;
                let key = get_sftp_conflict_type_key(directory, kind);
                batch.pending.insert(path.clone(), (directory, entry.size, Some(key.clone())));
                *batch.counts.entry(key).or_default() += 1;
            }
        }
        Ok(batch)
    }

    pub(super) fn notify_selection_result(
        &self,
        source: &str,
        dest: &str,
        transfer_id: String,
        source_path: String,
        dest_path: String,
        is_directory: bool,
        size: u64,
        state: TransferState,
        error: Option<String>,
    ) {
        let _ = self.progress_tx.try_send(LiveTransferUpdate {
            pause_guard: None,
            progress: TransferProgress {
                transfer_id,
                direction: transfer_direction(source, dest),
                state,
                source_path,
                dest_path,
                bytes_transferred: if state == TransferState::Completed { size } else { 0 },
                total_bytes: Some(size),
                bytes_per_sec: 0,
                error,
                checkpoint: None,
            },
            source_label: source.into(),
            target_label: dest.into(),
            details: TransferDetails { is_directory, start_time: history::now(), retryable: Some(false), ..Default::default() },
        });
    }

    /// Copy a selection item to a concrete directory pinned at picker/paste time.
    pub(crate) async fn copy_or_move_to_directory(
        &self,
        source_fs: &str,
        dest_fs: &str,
        path: &str,
        dest_dir: &str,
        cut: bool,
        target_side: SftpPaneSide,
        batch: &mut SftpBatchConflicts,
    ) -> Result<bool, TransportError> {
        if self.window_closed.is_cancelled() || batch.stop.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        let endpoints = if let Some(pin) = batch.endpoints.get() {
            pin.clone()
        } else {
            let captured = self.checked_transfer_endpoints("", source_fs, dest_fs)?;
            batch.endpoints.get_or_init(|| Arc::new(SelectionEndpoints {
                source: source_fs.into(), target: dest_fs.into(), captured,
            })).clone()
        };
        if endpoints.source != source_fs || endpoints.target != dest_fs {
            return Err(TransportError::Io("Transfer batch endpoints changed.".into()));
        }
        let control = SelectionControl {
            member: CancellationToken::new(),
            batch: batch.stop.clone(),
            upload_results: batch.upload_results.clone(),
        };
        let member = self.copy_selection_member(
            source_fs, dest_fs, path, dest_dir, cut, target_side, batch,
        );
        let result = SELECTION_ENDPOINTS.scope(endpoints,
            SELECTION_CONTROL.scope(control.clone(), member),
        ).await;
        // Only a confirmed user cancellation of this row is equivalent to Skip.
        // A closed prompt, a closed window and Stop must still abort the loop.
        if matches!(result, Err(TransportError::Cancelled))
            && control.member.is_cancelled()
            && !batch.stop.is_cancelled()
            && !self.window_closed.is_cancelled()
        {
            return Ok(false);
        }
        result
    }

    async fn copy_selection_member(
        &self,
        source_fs: &str,
        dest_fs: &str,
        path: &str,
        dest_dir: &str,
        cut: bool,
        target_side: SftpPaneSide,
        batch: &mut SftpBatchConflicts,
    ) -> Result<bool, TransportError> {
        // Remove the preflight category even if this item changed or vanished.
        // The current prompt adds itself back using the observed target type.
        if let Some((_, _, Some(key))) = batch.pending.remove(path) {
            if let Some(count) = batch.counts.get_mut(&key) {
                *count = count.saturating_sub(1);
            }
        }
        let source = self.session(source_fs)?;
        let dest = self.session(dest_fs)?;
        let name = file_name(path)
            .ok_or_else(|| TransportError::Io(format!("Invalid transfer source: {path}")))?;
        let target = join_transfer_entry(dest_dir, name).map_err(TransportError::Protocol)?;
        let follow = !cut && source_fs != LOCAL_FS_KEY && dest_fs == LOCAL_FS_KEY;
        let (link_node, entry) = selected_source(source.as_ref(), path, follow).await?;
        // A terminal sidebar and the dedicated file workbench can have different
        // keys for the same authenticated filesystem.
        let same_fs = source_fs == dest_fs || Arc::ptr_eq(&source,&dest)
            || source.ssh_connection().zip(dest.ssh_connection()).is_some_and(|(a,b)|{
                if Arc::ptr_eq(&a,&b) {return true}
                let profile=|key:&str|key.split("#sidebar=").next().unwrap_or("").to_owned();
                let source_profile=profile(source_fs);
                original_host_key(&source_profile).is_some()
                    && source_profile==profile(dest_fs)
                    && a.peer_endpoint()==b.peer_endpoint()
                    && !a.peer_public_key().is_empty()
                    && a.peer_public_key()==b.peer_public_key()
            });
        let canonical_dest = dest.realpath(dest_dir).await?;
        let same_parent = same_fs
            && normalize_for_compare(&source.realpath(&parent_posix_path(path)).await?)
                == normalize_for_compare(&canonical_dest);
        if same_fs && entry.kind == TransportEntryKind::Directory {
            let canonical_source = source.realpath(path).await?;
            if normalize_for_compare(&canonical_dest) == normalize_for_compare(&canonical_source)
                || is_descendant(&canonical_dest, &canonical_source)
            {
                return Err(TransportError::Io(
                    "Cannot transfer a folder into itself.".into(),
                ));
            }
        }
        if same_parent && cut {
            return Err(TransportError::Io(
                "The cut items are already in this folder.".into(),
            ));
        }
        // The filesystem resolves case, normalization and symlinks. Only an
        // explicit missing-path response permits a new transfer without a prompt.
        let existing = match dest.lstat(&target).await {
            Ok(info) => Some(info),
            Err(TransportError::NotFound(_)) => None,
            Err(error) => return Err(error),
        };
        if let Some(collision) = existing.as_ref() {
            if !same_parent && same_fs && entry.kind == TransportEntryKind::Directory {
                let resolved_target = dest.realpath(&target).await?;
                let resolved_source = source.realpath(path).await?;
                if normalize_for_compare(&resolved_source) == normalize_for_compare(&resolved_target)
                    || is_descendant(&resolved_source, &resolved_target)
                {
                    return Err(TransportError::Io(
                        "Cannot replace a folder containing the source.".into(),
                    ));
                }
            }
            let existing = convert_entry(collision.clone());
            let incoming = convert_entry(entry.clone());
            let existing_type = self.conflict_target_type(dest_fs, collision);
            let category = get_sftp_conflict_type_key(
                entry.kind == TransportEntryKind::Directory,
                existing_type,
            );
            let item = SftpConflictItem {
                transfer_id: uuid::Uuid::new_v4().to_string(),
                source_fs_key: source_fs.into(),
                target_fs_key: dest_fs.into(),
                target_side,
                target_dir: dest_dir.into(),
                file_name: name.into(),
                source_path: path.into(),
                target_path: target,
                is_directory: entry.kind == TransportEntryKind::Directory,
                existing_type,
                apply_to_all_count: batch.counts.get(&category).map(|remaining| remaining + 1),
                existing_size: existing.size,
                new_size: incoming.size,
                existing_modified: crate::chrome::sftp::state::format_conflict_modified(existing.modified_ts),
                new_modified: crate::chrome::sftp::state::format_conflict_modified(incoming.modified_ts),
            };
            let choice = if let Some(saved) = batch.decisions.get(&category) {
                *saved
            } else {
                let (choice, repeat) = self.request_conflict_choice(&item).await?;
                if repeat {
                    batch.decisions.insert(category, choice);
                }
                choice
            };
            if choice == SftpConflictResolution::Stop {
                batch.stop.cancel();
                // Preserve the source listing for pending rows without making
                // additional remote calls while stopping a batch.
                let mut snapshots = HashMap::new();
                for (pending, (mut directory, mut size, category)) in std::mem::take(&mut batch.pending) {
                    let Some(name) = file_name(&pending) else { continue };
                    let Ok(target) = join_transfer_entry(dest_dir, name) else { continue };
                    if category.is_none() {
                        let parent = parent_posix_path(&pending);
                        let listing = snapshots.entry(parent).or_insert_with_key(|dir| {
                            self.cached_entries(source_fs, dir).iter()
                                .map(|e| (e.name.clone(), (e.kind == SftpEntryKind::Directory, e.size)))
                                .collect::<HashMap<_, _>>()
                        });
                        if let Some(snapshot) = listing.get(name) {
                            (directory, size) = *snapshot;
                        } else if source_fs == LOCAL_FS_KEY {
                            if let Ok(info) = source.lstat(&pending).await {
                                directory = info.kind == TransportEntryKind::Directory;
                                size = info.size;
                            }
                        }
                    }
                    self.notify_selection_result(
                        source_fs, dest_fs, uuid::Uuid::new_v4().to_string(), pending, target, directory, size, TransferState::Cancelled, None,
                    );
                }
                return Err(TransportError::Cancelled);
            }
            if choice == SftpConflictResolution::Skip {
                self.notify_selection_result(
                    source_fs, dest_fs, item.transfer_id, item.source_path, item.target_path,
                    item.is_directory, item.new_size, TransferState::Cancelled, None,
                );
                return Ok(false);
            }
            let recheck = async {
                self.validate_selection_sessions(&self.sessions.read())?;
                let current = dest.lstat(&item.target_path).await?;
                if &current != collision {
                    return Err(TransportError::Io(
                        "Destination changed while resolving the conflict.".into(),
                    ));
                }
                let (node, fresh) = selected_source(source.as_ref(), path, follow).await?;
                if node != link_node || fresh != entry {
                    return Err(TransportError::Io(
                        "Source changed while resolving the conflict.".into(),
                    ));
                }
                self.validate_selection_sessions(&self.sessions.read())
            }.await;
            if let Err(error) = recheck {
                self.notify_selection_result(
                    source_fs, dest_fs, item.transfer_id, item.source_path, item.target_path,
                    item.is_directory, item.new_size, TransferState::Failed, Some(error.to_string()),
                );
                return Err(error);
            }
            if same_parent && matches!(choice, SftpConflictResolution::Overwrite | SftpConflictResolution::Merge) {
                // No worker will send progress for a no-op. Settle the prompt
                // row here, without rewriting the source or walking its children.
                let error = (collision.kind == TransportEntryKind::Symlink).then(|| {
                    TransportError::Io("Cannot replace the source link with itself. Choose Duplicate or Skip.".into())
                });
                self.notify_selection_result(
                    source_fs, dest_fs, item.transfer_id, item.source_path, item.target_path,
                    item.is_directory, item.new_size,
                    if error.is_some() { TransferState::Failed } else { TransferState::Completed },
                    error.as_ref().map(ToString::to_string),
                );
                return error.map_or(Ok(true), Err);
            }
            let originals = if cut {
                match self.capture_move_sources(source.as_ref(), path).await {
                    Ok(originals) => originals,
                    Err(error) => {
                        self.notify_selection_result(
                            source_fs, dest_fs, item.transfer_id, item.source_path, item.target_path,
                            item.is_directory, item.new_size, TransferState::Failed, Some(error.to_string()),
                        );
                        return Err(error);
                    }
                }
            } else {
                Vec::new()
            };
            self.resolve_conflict_item(&item, choice, source_fs, dest_fs)
                .await?;
            self.remove_moved_sources(source.as_ref(), &originals)
                .await?;
            return Ok(true);
        }
        if cut && same_fs {
            return source.rename_no_replace(path, &target).await.map(|_| true);
        }
        let originals = if cut {
            self.capture_move_sources(source.as_ref(), path).await?
        } else {
            Vec::new()
        };
        if entry.kind == TransportEntryKind::Directory {
            let start = if batch.ordinary_download {
                folder::FolderStart::OrdinaryDownload
            } else {
                folder::FolderStart::New
            };
            self.start_folder_copy(source_fs, dest_fs, path, &target, false, start).await?;
        } else {
            self.transfer_file(
                uuid::Uuid::new_v4().to_string(),
                source_fs,
                dest_fs,
                path,
                &target,
                source_fs,
                dest_fs,
                None,
            )
            .await?;
        }
        self.remove_moved_sources(source.as_ref(), &originals)
            .await?;
        Ok(true)
    }

    pub(super) async fn capture_move_sources(
        &self,
        source: &dyn SftpSession,
        root: &str,
    ) -> Result<Vec<(String, TransportSftpEntry)>, TransportError> {
        let mut pending = vec![root.to_owned()];
        let mut captured = Vec::new();
        while let Some(path) = pending.pop() {
            let entry = source.lstat(&path).await?;
            if entry.kind == TransportEntryKind::Directory {
                for child in source.list(&path).await? {
                    pending.push(Self::entry_path(&path, &child.name)?);
                }
            }
            captured.push((path, entry));
        }
        Ok(captured)
    }

    pub(super) async fn remove_moved_sources(
        &self,
        source: &dyn SftpSession,
        captured: &[(String, TransportSftpEntry)],
    ) -> Result<(), TransportError> {
        for (path, before) in captured {
            if source.lstat(path).await? != *before {
                return Err(TransportError::Io(format!(
                    "Source changed during transfer: {path}"
                )));
            }
        }
        for (path, before) in captured.iter().rev() {
            let now = source.lstat(path).await?;
            // Removing children changes their parent's mtime. A non-empty directory still fails rmdir.
            if now.kind != before.kind || (now.kind != TransportEntryKind::Directory && &now != before)
            {
                return Err(TransportError::Io(format!(
                    "Source changed during transfer: {path}"
                )));
            }
            source.delete(path, false).await?;
        }
        Ok(())
    }

    pub(super) fn entry_path(parent: &str, name: &str) -> Result<String, TransportError> {
        if netcatty_sftp_core::path::windows_path(parent) {
            return join_transfer_entry(parent, name).map_err(TransportError::Protocol);
        }
        check_entry_name(name).map_err(TransportError::Protocol)?;
        Ok(join_posix_path(parent, name))
    }

    pub(super) async fn prepare_copy_dir(
        dest: &dyn SftpSession,
        path: &str,
        merge: bool,
    ) -> Result<(), TransportError> {
        match dest.lstat(path).await {
            Ok(entry) if merge && entry.kind == TransportEntryKind::Directory => Ok(()),
            Ok(_) => Err(TransportError::Io(format!(
                "Destination already exists: {path}"
            ))),
            Err(TransportError::NotFound(_)) => dest.mkdir(path).await,
            Err(error) => Err(error),
        }
    }

}


#[cfg(test)]
#[path="selection_batch_tests.rs"]
mod selection_batch_tests;


// Follow only an explicitly selected download root. Preserve the original
// node too, so a replacement while a conflict dialog is open invalidates it.
async fn selected_source(
    source: &dyn SftpSession,
    path: &str,
    follow: bool,
) -> Result<(Option<TransportSftpEntry>, TransportSftpEntry), TransportError> {
    let node = source.lstat(path).await?;
    if !follow || node.kind != TransportEntryKind::Symlink {
        return Ok((None, node));
    }
    let mut target = source.stat(path).await?;
    if target.kind == TransportEntryKind::Symlink {
        target.kind = target.link_target.filter(|kind| *kind != TransportEntryKind::Symlink)
            .ok_or_else(|| TransportError::Io("Cannot verify the current remote source before download".into()))?;
        target.size = 0; // SCP transfers learn the file size from the wire.
    }
    Ok((Some(node), target))
}
