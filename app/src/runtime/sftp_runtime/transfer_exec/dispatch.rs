//! Live transfer stream dispatch wiring:
//! - Per-host isolated `TransferChannelPool` routing (`> 2 MiB` uploads/downloads, `10d2-040`, `11c2-088`, `11c2-105`)
//! - 1-shot fresh-channel retry on stale `<= 2 MiB` downloads (`11c2-105`)
//! - Two-stage Server-to-Server (S2S) local temp staging (`run_two_stage_s2s_transfer`, `11c2-131`, `11c2-161`)
//! - Staged `.part` active-panel uploads/downloads (`run_staged_remote_upload` / `run_staged_local_download`, `10d2-032`, `11c2-089`, `11c2-106`)
//! - Unified `BackgroundTransferIngestor` progress fan-out (`11c1-179`, `10d2-101`, `10d2-122`)

use super::*;
use crate::runtime::sftp_runtime::background_events::{
    BackgroundTransferEvent, BackgroundTransferEventKind, TransferOrigin,
};
use crate::runtime::sftp_runtime::s2s_staging::{run_two_stage_s2s_transfer, S2sTransferResume};
use crate::runtime::sftp_runtime::staged_resume::{
    build_local_transfer_stage_path, build_remote_transfer_stage_path, can_retry_from_checkpoint,
    run_staged_local_download, run_staged_remote_upload,
};
use crate::runtime::sftp_runtime::transfer_channel::{
    is_retryable_small_download_error, resolve_download_channel_strategy,
    resolve_upload_channel_strategy, TransferChannelStrategy,
};

pub(super) struct StreamDispatchContext<'a> {
    pub transfer_id: String,
    pub direction: TransferDirection,
    pub source_fs_key: &'a str,
    pub dest_fs_key: &'a str,
    pub source: Arc<dyn SftpSession>,
    pub dest: Arc<dyn SftpSession>,
    pub source_path: &'a str,
    pub dest_path: &'a str,
    pub endpoint_fp: &'a str,
    pub checkpoint: Option<TransferCheckpoint>,
    pub controller: TransferController,
    pub progress_tx: async_channel::Sender<TransferProgress>,
    pub allow_s2s_staging: bool,
    pub use_staged_part: bool,
    pub has_prepared_download: bool,
}

impl LiveSftpController {
    /// Persist transfer center tasks to disk (pruning to 200 items / 30 days and stripping secrets).
    pub fn save_transfer_center(
        path: &Path,
        tasks: &[PersistedTransferTask],
        now_ms: u64,
    ) -> Result<(), TransportError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let pruned = prune_sftp_transfer_history(tasks, now_ms);
        let raw = serialize_sftp_transfer_center(&pruned);
        std::fs::write(path, raw)?;
        Ok(())
    }

    /// Load and recover persisted transfer center tasks after restart.
    pub fn load_transfer_center(path: &Path) -> PersistedSftpTransferCenter {
        let raw = std::fs::read_to_string(path).ok();
        deserialize_sftp_transfer_center(raw.as_deref(), true, None)
    }

    /// Read a file and open it directly inside `CodeEditorState`.
    pub async fn open_in_editor(
        &self,
        fs_key: &str,
        host_label: &str,
        path: &str,
        editor: &mut CodeEditorState,
    ) -> Result<(), TransportError> {
        let content = self.read_text_file_for_editor(fs_key, path).await?;
        let title = Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string());
        editor.open_file_scoped(
            fs_key.into(),
            String::new(),
            fs_key.into(),
            host_label.into(),
            title,
            path.into(),
            content,
        );
        Ok(())
    }

    /// Save the active dirty tab of `CodeEditorState` back to its backing SFTP/local session.
    pub async fn save_active_editor_tab(
        &self,
        fs_key: &str,
        editor: &mut CodeEditorState,
    ) -> Result<u64, TransportError> {
        if editor.active_tab().is_some_and(|t| t.session_id != fs_key) {
            return Err(TransportError::Io("Editor connection changed".into()));
        }
        let ticket = editor
            .begin_save_active()
            .ok_or_else(|| TransportError::Io("No writable active editor tab".into()))?;
        editor.pending_save_tickets.retain(|t| t != &ticket);
        match self
            .write_editor_contents(fs_key, &ticket.path, &ticket.content, &ticket.encoding)
            .await
        {
            Ok(written) => {
                editor.complete_save_success(&ticket.tab_id, ticket.generation, None);
                Ok(written)
            }
            Err(error) => {
                editor.complete_save_error(&ticket.tab_id, ticket.generation, error.to_string());
                Err(error)
            }
        }
    }

    /// Run an active-panel file transfer using staged `.part` sibling promotion for
    /// non-collision uploads/downloads and two-stage local temp staging for S2S.
    #[allow(clippy::too_many_arguments)]
    pub async fn transfer_file_staged(
        &self,
        transfer_id: String,
        source_fs_key: &str,
        dest_fs_key: &str,
        source_path: &str,
        dest_path: &str,
        source_label: &str,
        target_label: &str,
        resume_checkpoint: Option<&TransferCheckpoint>,
    ) -> Result<TransferProgress, TransportError> {
        self.run_file_transfer_inner(
            transfer_id,
            source_fs_key,
            dest_fs_key,
            source_path,
            dest_path,
            source_label,
            target_label,
            resume_checkpoint,
            None,
            None,
            None,
            None,
            true,
        )
        .await
    }

    pub(super) fn has_s2s_resume(&self, transfer_id: &str) -> bool {
        self.s2s_resumes.read().contains_key(transfer_id)
    }

    pub(super) fn has_staged_transfer(&self, transfer_id: &str) -> bool {
        self.staged_transfers.read().contains_key(transfer_id)
    }

    pub(super) fn staged_probe_path(&self, transfer_id: &str, fallback_dest: &str) -> String {
        self.staged_transfers
            .read()
            .get(transfer_id)
            .cloned()
            .unwrap_or_else(|| fallback_dest.to_string())
    }

    pub(super) fn should_retry_staged(
        &self,
        transfer_id: &str,
        last_error: Option<&str>,
        checkpoint_bytes: u64,
        is_directory: bool,
        is_background: bool,
    ) -> bool {
        self.has_staged_transfer(transfer_id)
            || last_error.is_some_and(|err| {
                can_retry_from_checkpoint(err, checkpoint_bytes, is_directory, is_background)
            })
    }

    /// Feed every live transfer progress/lifecycle update into `BackgroundTransferIngestor`
    /// so monotonic `lifecycle_epoch` gating and real-time multi-window mirroring stay in sync.
    pub(super) fn ingest_live_progress(
        &self,
        handle: &ActiveTransferHandle,
        progress: &TransferProgress,
    ) {
        let kind = match progress.state {
            TransferState::Queued => BackgroundTransferEventKind::Queued,
            TransferState::Running => BackgroundTransferEventKind::Progress,
            TransferState::Paused => BackgroundTransferEventKind::Paused,
            TransferState::Completed => BackgroundTransferEventKind::Completed,
            TransferState::Failed => BackgroundTransferEventKind::Failed,
            TransferState::Cancelled => BackgroundTransferEventKind::Cancelled,
        };
        let origin = if handle.details.background {
            TransferOrigin::ExternalEdit
        } else {
            TransferOrigin::Panel
        };
        let epoch = self.control_epochs.current_epoch(&handle.transfer_id);
        let event = BackgroundTransferEvent {
            transfer_id: handle.transfer_id.clone(),
            parent_id: handle.details.parent_id.clone(),
            lifecycle_epoch: epoch,
            origin,
            kind,
            direction: SftpTransferDirection::from(handle.direction),
            source_path: progress.source_path.clone(),
            dest_path: progress.dest_path.clone(),
            bytes_transferred: progress.bytes_transferred,
            total_bytes: progress.total_bytes,
            bytes_per_sec: progress.bytes_per_sec,
            phase: handle.details.phase.clone(),
            error: progress.error.clone(),
            checkpoint_bytes: progress.checkpoint.as_ref().map(|c| c.offset),
        };
        self.background_ingestor.ingest(event);
    }

    /// Acquire isolated `TransferChannelPool` channel(s) when a file exceeds the
    /// 2 MiB threshold (`10d2-040`, `11c2-088`, `11c2-105`), falling back cleanly
    /// to the shared browse session if the remote server declines extra channels.
    async fn maybe_acquire_isolated_channel(
        &self,
        fs_key: &str,
        browse: &Arc<dyn SftpSession>,
        direction: TransferDirection,
        file_size: Option<u64>,
    ) -> (Arc<dyn SftpSession>, bool) {
        if fs_key == LOCAL_FS_KEY {
            return (Arc::clone(browse), false);
        }
        let sudo = browse.pipelined_writer().is_some_and(|w| w.is_sudo());
        let ssh_conn = browse.ssh_connection();
        let strategy = match direction {
            TransferDirection::Upload => {
                resolve_upload_channel_strategy(file_size, sudo, false, ssh_conn.is_some())
            }
            TransferDirection::Download => {
                resolve_download_channel_strategy(file_size, sudo, false, ssh_conn.is_some())
            }
            TransferDirection::RemoteToRemote | TransferDirection::LocalToLocal => {
                TransferChannelStrategy::SharedChannel
            }
        };
        if strategy != TransferChannelStrategy::IsolatedChannel {
            return (Arc::clone(browse), false);
        }
        let Some(conn) = ssh_conn else {
            return (Arc::clone(browse), false);
        };
        match self
            .channel_pool
            .acquire_isolated(fs_key, conn, SftpOpenOptions::default())
            .await
        {
            Ok(isolated) => (isolated, true),
            Err(_) => (Arc::clone(browse), false),
        }
    }

    pub(super) async fn dispatch_file_stream(
        &self,
        ctx: StreamDispatchContext<'_>,
    ) -> Result<TransferProgress, TransportError> {
        // 1. Two-stage Server-to-Server (S2S) temp staging (`11c2-131`, `11c2-161`).
        let use_s2s = ctx.allow_s2s_staging
            && ctx.direction == TransferDirection::RemoteToRemote
            && ctx.source_fs_key != ctx.dest_fs_key
            && (ctx.checkpoint.is_none() || self.has_s2s_resume(&ctx.transfer_id));
        if use_s2s {
            if let Ok(stage_dir) = netcatty_transport::local_pty::safe_netcatty_temp_dir() {
                let prior: Option<S2sTransferResume> =
                    self.s2s_resumes.write().remove(&ctx.transfer_id);
                let src_fp = self.endpoint_identity(ctx.source_fs_key);
                let dst_fp = self.endpoint_identity(ctx.dest_fs_key);
                let tid = ctx.transfer_id.clone();
                let res = run_two_stage_s2s_transfer(
                    ctx.transfer_id,
                    ctx.source,
                    ctx.dest,
                    ctx.source_path,
                    ctx.dest_path,
                    &src_fp,
                    &dst_fp,
                    &stage_dir,
                    prior,
                    ctx.controller,
                    Some(ctx.progress_tx),
                )
                .await;
                return match res {
                    Ok(done) => Ok(done),
                    Err(failure) => {
                        if !matches!(failure.error, TransportError::Cancelled) {
                            self.s2s_resumes.write().insert(tid, failure.resume);
                        }
                        Err(failure.error)
                    }
                };
            }
        }

        // Probe source size once for `> 2 MiB` isolated transfer channel routing.
        let file_size = ctx
            .checkpoint
            .as_ref()
            .and_then(|c| c.expected_size)
            .or_else(|| None);
        let probed_size = match file_size {
            Some(sz) => Some(sz),
            None if ctx.source.ssh_connection().is_some() || ctx.dest.ssh_connection().is_some() => {
                ctx.source.stat(ctx.source_path).await.ok().map(|e| e.size)
            }
            None => None,
        };

        let (active_source, isolated_src) = if ctx.direction == TransferDirection::Download {
            self.maybe_acquire_isolated_channel(
                ctx.source_fs_key,
                &ctx.source,
                TransferDirection::Download,
                probed_size,
            )
            .await
        } else {
            (Arc::clone(&ctx.source), false)
        };
        let (active_dest, isolated_dst) = if ctx.direction == TransferDirection::Upload {
            self.maybe_acquire_isolated_channel(
                ctx.dest_fs_key,
                &ctx.dest,
                TransferDirection::Upload,
                probed_size,
            )
            .await
        } else {
            (Arc::clone(&ctx.dest), false)
        };

        let result = if ctx.use_staged_part
            && ctx.direction == TransferDirection::Upload
            && ctx.dest_fs_key != LOCAL_FS_KEY
        {
            let stage_path = build_remote_transfer_stage_path(ctx.dest_path, &ctx.transfer_id);
            let proto = self.active_protocol(ctx.dest_fs_key);
            let res = run_staged_remote_upload(
                ctx.transfer_id.clone(),
                active_source.clone(),
                active_dest.clone(),
                ctx.source_path,
                ctx.dest_path,
                ctx.endpoint_fp,
                proto,
                ctx.checkpoint.as_ref(),
                ctx.controller,
                Some(ctx.progress_tx),
                |_phase| {},
            )
            .await;
            match &res {
                Ok(_) | Err(TransportError::Cancelled) => {
                    self.staged_transfers.write().remove(&ctx.transfer_id);
                }
                Err(_) => {
                    self.staged_transfers
                        .write()
                        .insert(ctx.transfer_id.clone(), stage_path);
                }
            }
            res
        } else if ctx.use_staged_part
            && ctx.direction == TransferDirection::Download
            && ctx.dest_fs_key == LOCAL_FS_KEY
            && !ctx.has_prepared_download
        {
            let final_local = Path::new(ctx.dest_path);
            let stage_path = build_local_transfer_stage_path(final_local, &ctx.transfer_id);
            let stage_str = stage_path.to_string_lossy().into_owned();
            let res = run_staged_local_download(
                ctx.transfer_id.clone(),
                active_source.clone(),
                active_dest.clone(),
                ctx.source_path,
                final_local,
                ctx.endpoint_fp,
                ctx.checkpoint.as_ref(),
                ctx.controller,
                Some(ctx.progress_tx),
                |_phase| {},
            )
            .await;
            match &res {
                Ok(_) | Err(TransportError::Cancelled) => {
                    self.staged_transfers.write().remove(&ctx.transfer_id);
                }
                Err(_) => {
                    self.staged_transfers
                        .write()
                        .insert(ctx.transfer_id.clone(), stage_str);
                }
            }
            res
        } else {
            let first = transfer_file_with_progress(
                ctx.transfer_id.clone(),
                ctx.direction,
                active_source.clone(),
                active_dest.clone(),
                ctx.source_path,
                ctx.dest_path,
                ctx.endpoint_fp,
                ctx.checkpoint.as_ref(),
                ctx.controller.clone(),
                Some(ctx.progress_tx.clone()),
            )
            .await;
            // 1-shot fresh-channel retry on stale `<= 2 MiB` shared-channel download (`11c2-105`).
            match first {
                Err(ref err)
                    if ctx.direction == TransferDirection::Download
                        && !isolated_src
                        && is_retryable_small_download_error(err)
                        && ctx.source.ssh_connection().is_some()
                        && !ctx.controller.cancel_token().is_cancelled() =>
                {
                    if let Some(conn) = ctx.source.ssh_connection() {
                        if let Ok(fresh) = self
                            .channel_pool
                            .acquire_isolated(ctx.source_fs_key, conn, SftpOpenOptions::default())
                            .await
                        {
                            let retry_res = transfer_file_with_progress(
                                ctx.transfer_id,
                                ctx.direction,
                                fresh.clone(),
                                active_dest.clone(),
                                ctx.source_path,
                                ctx.dest_path,
                                ctx.endpoint_fp,
                                ctx.checkpoint.as_ref(),
                                ctx.controller,
                                Some(ctx.progress_tx),
                            )
                            .await;
                            self.channel_pool
                                .release_isolated(ctx.source_fs_key, fresh, retry_res.is_ok())
                                .await;
                            retry_res
                        } else {
                            first
                        }
                    } else {
                        first
                    }
                }
                other => other,
            }
        };

        let healthy = result.is_ok();
        if isolated_src {
            self.channel_pool
                .release_isolated(ctx.source_fs_key, active_source, healthy)
                .await;
        }
        if isolated_dst {
            self.channel_pool
                .release_isolated(ctx.dest_fs_key, active_dest, healthy)
                .await;
        }
        result
    }
}
