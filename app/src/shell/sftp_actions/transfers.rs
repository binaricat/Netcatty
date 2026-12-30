use super::*;
use std::collections::HashSet;

/// Only remove paths actually moved from this cut. A second cut can overlap
/// the first, and a replacement copy or another tab's cut must stay intact.
fn update_cut_clipboard(
    live: &mut Option<SftpClipboardState>,
    source: &SftpClipboardState,
    moved: &HashSet<String>,
) -> bool {
    let Some(current) = live.as_mut() else { return false };
    if current.op != SftpClipboardOp::Cut
        || current.source_connection != source.source_connection
        || current.source_side != source.source_side
        || current.source_fs_key != source.source_fs_key
        || current.source_dir != source.source_dir
    {
        return false;
    }
    current.entries.retain(|entry| !moved.contains(&entry.full_path));
    if current.entries.is_empty() {
        *live = None;
    }
    true
}

impl NetcattyShell {
    fn show_upload_scan(&mut self, cx: &mut Context<Self>) {
        if self.app_locked || self.is_quitting || self.top_bar_popover == Some(TopBarPopover::TransferCenter) {
            return;
        }
        self.transfer_expanded.clear();
        self.quick_controls.on_close();
        self.top_bar_popover = Some(TopBarPopover::TransferCenter);
        cx.notify();
    }

    pub(in crate::shell) fn transfer_sftp_paths(
        &mut self,
        source: String,
        dest: String,
        directory: String,
        paths: Vec<String>,
        origin: FileTransferOrigin,
        cx: &mut Context<Self>,
    ) {
        if let Some(settings) = self.settings_runtime.as_ref() {
            self.sftp_controller
                .set_transfer_concurrency(settings.settings().folder_transfer_concurrency() as usize);
        }
        let ctrl = self.sftp_controller.clone();
        let concurrency = ctrl.transfer_concurrency();
        let tokio = TokioRuntime::handle(cx);
        let cut = match &origin {
            FileTransferOrigin::Selection
            | FileTransferOrigin::Download
            | FileTransferOrigin::ExternalUpload(..)
            | FileTransferOrigin::ClipboardUpload(..)
            | FileTransferOrigin::Duplicate
            | FileTransferOrigin::Sidebar(..) => false,
            FileTransferOrigin::MoveToParent => true,
            FileTransferOrigin::Drag { moving, .. } => *moving,
            FileTransferOrigin::Clipboard(clip) => clip.op == SftpClipboardOp::Cut,
            FileTransferOrigin::MoveCopyDialog { is_copy, .. } => !is_copy,
        };
        let images = match &origin {
            FileTransferOrigin::ClipboardUpload(_, images) => images.clone(),
            _ => None,
        };
        let clipboard_upload = matches!(origin, FileTransferOrigin::ClipboardUpload(..));
        let external = match &origin {
            FileTransferOrigin::ExternalUpload(_, via) | FileTransferOrigin::Sidebar(_, _, Some(via)) =>
                Some(UploadNotice::new(*via, &directory, &paths)),
            _ => None,
        };
        let reporting = clipboard_upload || external.is_some();
        let downloading = matches!(&origin, FileTransferOrigin::Download | FileTransferOrigin::Sidebar(_, _, None));
        // Electron opens the center before scanning native folders. A terminal
        // drop already supplies materialized entries and has no scan event.
        let detect_folder = match &origin {
            FileTransferOrigin::ExternalUpload(_, UploadSource::Folder)
            | FileTransferOrigin::Sidebar(_, _, Some(UploadSource::Folder)) => {
                if !paths.is_empty() {
                    self.show_upload_scan(cx);
                }
                false
            }
            FileTransferOrigin::ExternalUpload(_, UploadSource::Files)
            | FileTransferOrigin::Sidebar(_, _, Some(UploadSource::Files))
            | FileTransferOrigin::ClipboardUpload(..) => true,
            _ => false,
        };
        let check_local_input = source == LOCAL_FS_KEY && dest != LOCAL_FS_KEY
            && (reporting || matches!(origin, FileTransferOrigin::Drag { .. }));
        let dialog = matches!(origin, FileTransferOrigin::MoveCopyDialog { .. });
        let duplicate = matches!(origin, FileTransferOrigin::Duplicate);
        let binding = ctrl.bind_batch(&source, &dest, duplicate);
        let target_side = match &origin {
            FileTransferOrigin::Drag { target, .. } | FileTransferOrigin::ExternalUpload(target, _) | FileTransferOrigin::ClipboardUpload(target, _) => *target,
            FileTransferOrigin::Sidebar(..) => SftpPaneSide::Sidebar,
            _ => [SftpPaneSide::Left, SftpPaneSide::Right]
                .into_iter()
                .find(|s| {
                    self.sftp_state
                        .pane(*s)
                        .active_tab()
                        .is_some_and(|t| t.fs_key == dest && t.current_path == directory)
                })
                .unwrap_or(self.sftp_state.focused_side),
        };
        let source_hold = self.sidebar_files.hold_for_operation(&source);
        let dest_hold = self.sidebar_files.hold_for_operation(&dest);
        cx.spawn(async move |this, cx| {
            let (progress, updates) = if cut && matches!(&origin, FileTransferOrigin::Clipboard(_)) {
                let (tx, rx) = async_channel::unbounded::<String>();
                (Some(tx), Some(rx))
            } else {
                (None, None)
            };
            let (mut scan, opening) = if detect_folder {
                let (tx, rx) = tokio::sync::oneshot::channel::<()>();
                (Some(tx), Some(rx))
            } else {
                (None, None)
            };
            let task = tokio
                .spawn(async move {
                    let mut moved = HashSet::new();
                    let mut errors = Vec::new();
                    let mut uploaded = UploadSummary::default();
                    let mut downloads = downloading.then(|| downloads::DownloadResults::new(&paths));
                    let mut refresh =
                        std::collections::BTreeSet::from([(dest.clone(), directory.clone())]);
                    // GPUI's native drop payload only has filesystem paths. Reject
                    // virtual/archive entries before scheduling any remote writes.
                    let mut paths = paths;
                    if check_local_input {
                        if paths.is_empty() {
                            errors.push(("Upload".into(), ARCHIVE_HINT.into()));
                        }
                        let mut readable = Vec::with_capacity(paths.len());
                        for path in paths {
                            match check_dropped_source(&path).await {
                                Ok(is_dir) => {
                                    if is_dir {
                                        if let Some(tx) = scan.take() { let _ = tx.send(()); }
                                    }
                                    readable.push(path);
                                }
                                Err(error) => errors.push((path, format!("{error}. {ARCHIVE_HINT}"))),
                            }
                        }
                        paths = readable;
                        if paths.is_empty() { return Some((moved, errors, Vec::new(), uploaded, downloads)); }
                    } else if let Some(tx) = scan.take() {
                        // Local-to-local drops skip the remote readability probe.
                        for path in &paths {
                            if tokio::fs::metadata(path).await.is_ok_and(|info| info.is_dir()) {
                                let _ = tx.send(());
                                break;
                            }
                        }
                    }
                    drop(scan);
                    let mut batch = match binding {
                        Ok(batch) if duplicate => batch,
                        Ok(batch) => ctrl.probe_bound_batch(batch, &directory, &paths, cut, dialog).await.ok()?,
                        Err(error) => {
                            for path in paths {
                                if let Some(roots) = &mut downloads {
                                    roots.reject(&path, &error);
                                }
                                errors.push((path, error.to_string()));
                            }
                            return Some((moved, errors, Vec::new(), uploaded, downloads));
                        }
                    };
                    // A rejected or ineligible packed selection must stay on the
                    // regular walker, even when its roots run in parallel.
                    batch.ordinary_download = downloading;
                    if reporting {
                        let results = batch.upload_results.get_or_insert_with(Default::default);
                        if let Some(images) = &images {
                            results.lock().images = std::sync::Arc::downgrade(images);
                        }
                    }
                    if paths.len() > 1 && concurrency > 1 && !batch.has_pending_conflicts() {
                        // SFTP-03: Dispatch non-conflicting multi-file selections concurrently,
                        // bounded by the controller's global TransferConcurrencyGate.
                        use futures::stream::{self, StreamExt};
                        let mut outcomes = stream::iter(paths.into_iter().map(|path| {
                                let ctrl = ctrl.clone();
                                let source = source.clone();
                                let dest = dest.clone();
                                let directory = directory.clone();
                                let mut local_batch = batch.parallel_member();
                                async move {
                                    let res = ctrl
                                        .copy_or_move_to_directory(
                                            &source,
                                            &dest,
                                            &path,
                                            &directory,
                                            cut,
                                            target_side,
                                            &mut local_batch,
                                        )
                                        .await;
                                    (path, res)
                                }
                            }))
                            .buffer_unordered(concurrency);
                        while let Some((path, outcome)) = outcomes.next().await {
                            if let Some(roots) = &mut downloads {
                                roots.record(&path, &outcome);
                            }
                            match outcome {
                                Ok(true) if cut => {
                                    refresh.insert((source.clone(), parent_posix_path(&path)));
                                    if let Some(tx) = &progress {
                                        let _ = tx.try_send(path.clone());
                                        moved.insert(path);
                                    }
                                }
                                Ok(true) => uploaded.complete(&path),
                                Ok(false) => uploaded.cancelled = true,
                                Err(netcatty_transport::TransportError::Cancelled) => uploaded.cancelled = true,
                                Err(err) => errors.push((path, err.to_string())),
                            }
                        }
                    } else {
                        for path in paths {
                            let outcome = ctrl
                                .copy_or_move_to_directory(
                                    &source,
                                    &dest,
                                    &path,
                                    &directory,
                                    cut,
                                    target_side,
                                    &mut batch,
                                )
                                .await;
                            if let Some(roots) = &mut downloads {
                                roots.record(&path, &outcome);
                            }
                            match outcome {
                                Ok(true) if cut => {
                                    refresh.insert((source.clone(), parent_posix_path(&path)));
                                    if let Some(tx) = &progress {
                                        let _ = tx.try_send(path.clone());
                                        moved.insert(path);
                                    }
                                }
                                Ok(true) => uploaded.complete(&path),
                                Ok(false) => uploaded.cancelled = true,
                                Err(netcatty_transport::TransportError::Cancelled) => {
                                    uploaded.cancelled = true;
                                    break;
                                }
                                Err(err) => errors.push((path, err.to_string())),
                            }
                        }
                    }
                    if let Some(folders) = &batch.upload_results {
                        let mut stats = folders.lock();
                        uploaded.warnings = std::mem::take(&mut stats.warnings);
                        uploaded.completed = uploaded.completed.saturating_sub(stats.completed_roots) + stats.files;
                        if uploaded.completed == 1 {
                            uploaded.name = stats.file_name.take().or(uploaded.name);
                        }
                        uploaded.cancelled |= stats.cancelled;
                    }
                    let mut listings = Vec::new();
                    for (key, dir) in refresh {
                        if let Ok(entries) = ctrl.list_batch_dir(&batch, &key, &dir).await {
                            listings.push((key, dir, entries));
                        }
                    }
                    Some((moved, errors, listings, uploaded, downloads))
                });
            if let Some(opening) = opening {
                if opening.await.is_ok() {
                    let _ = this.update(cx, |shell, cx| shell.show_upload_scan(cx));
                }
            }
            if let (Some(updates), FileTransferOrigin::Clipboard(source)) = (updates, &origin) {
                // Don't wait for the next conflict or a slow directory refresh.
                // Coalesce ready completions into a single pass over the selection.
                while let Ok(path) = updates.recv().await {
                    let mut paths = HashSet::from([path]);
                    while let Ok(next) = updates.try_recv() {
                        paths.insert(next);
                    }
                    let _ = this.update(cx, |shell, cx| {
                        if update_cut_clipboard(&mut shell.sftp_state.clipboard, source, &paths) {
                            cx.notify();
                        }
                    });
                }
            }
            let result = task.await;
            drop((source_hold, dest_hold));
            let _ = this.update(cx, |shell, cx| {
                let completed_sidebar_transfer = matches!(&origin, FileTransferOrigin::Sidebar(..));
                match result {
                    Err(err) => {
                        if downloading && !err.is_cancelled() {
                            toast_error(netcatty_ui::i18n::Messages::current(cx).text("sftp.error.downloadFailed"), Some("SFTP".into()));
                        }
                        if reporting { toast_error(netcatty_ui::i18n::Messages::current(cx).text("sftp.error.uploadFailed"), Some("SFTP".into())); }
                        if let (
                            FileTransferOrigin::MoveCopyDialog { request, .. },
                            Some(SftpModalState::MoveCopy {
                                mutation, error, ..
                            }),
                        ) = (&origin, shell.sftp_state.active_modal.as_mut())
                        {
                            if mutation.id == *request {
                                mutation.busy = false;
                                *error = Some(err.to_string());
                            }
                        }
                        if let FileTransferOrigin::Sidebar(id, attempt, _) = &origin {
                            shell.sidebar_transfer_failed(id, attempt, err.to_string());
                        }
                        shell.sftp_state.status_banner = Some(err.to_string());
                    }
                    Ok(None) => {
                        if let (
                            FileTransferOrigin::MoveCopyDialog { request, .. },
                            Some(SftpModalState::MoveCopy { mutation, error, .. }),
                        ) = (&origin, shell.sftp_state.active_modal.as_mut())
                        {
                            if mutation.id == *request {
                                mutation.busy = false;
                                *error = Some(netcatty_ui::i18n::Messages::current(cx)
                                    .text("sftp.moveTo.pathNotFound").into());
                            }
                        }
                    }
                    Ok(Some((moved, mut errors, listings, uploaded, downloads))) => {
                        if let Some(roots) = downloads {
                            roots.notify(netcatty_ui::i18n::Messages::current(cx));
                        } else if let Some(notice) = external {
                            notice.notify(uploaded, &mut errors, netcatty_ui::i18n::Messages::current(cx));
                        } else if clipboard_upload {
                            uploaded.notify(&errors);
                        }
                        for (key, dir, entries) in listings {
                            if !shell.sftp_controller.listing_is_current(&key, &dir, &entries) { continue; }
                            shell.sidebar_listing_changed(&key, &dir, &entries);
                            shell.sftp_state.set_directory_entries(&key, &dir, entries);
                        }
                        if let FileTransferOrigin::Clipboard(clipboard) = &origin {
                            if cut && moved.len() < clipboard.entries.len()
                                && update_cut_clipboard(&mut shell.sftp_state.clipboard, clipboard, &moved)
                            {
                                crate::chrome::overlays::toast_info(
                                    "Some items could not be transferred and were kept in the clipboard.",
                                    Some("SFTP".into()),
                                );
                            }
                        }
                        let message = errors
                            .iter()
                            .map(|(path, err)| format!("{path}: {err}"))
                            .collect::<Vec<_>>()
                            .join("\n");
                        if !message.is_empty() {
                            if matches!(origin, FileTransferOrigin::Duplicate) {
                                toast_error(message.clone(), Some("SFTP".into()));
                            }
                            if let FileTransferOrigin::Sidebar(id, attempt, _) = &origin {
                                shell.sidebar_transfer_failed(id, attempt, message.clone());
                            }
                        }
                        if let FileTransferOrigin::MoveCopyDialog { request, .. } = origin {
                            if let Some(SftpModalState::MoveCopy {
                                mutation,
                                source_paths,
                                error,
                                ..
                            }) = shell.sftp_state.active_modal.as_mut()
                            {
                                if mutation.id == request {
                                    if errors.is_empty() {
                                        shell.sftp_state.active_modal = None;
                                    } else {
                                        mutation.busy = false;
                                        *source_paths =
                                            errors.into_iter().map(|(path, _)| path).collect();
                                        *error = Some(message);
                                    }
                                    cx.notify();
                                    return;
                                }
                            }
                        }
                        if !message.is_empty() {
                            shell.sftp_state.status_banner = Some(message);
                        }
                    }
                }
                if completed_sidebar_transfer {
                    shell.resume_pending_terminal_drops(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}


const ARCHIVE_HINT: &str = "If dragged directly out of an archive, extract it first and upload the extracted file.";

async fn check_dropped_source(path: &str) -> std::io::Result<bool> {
    use tokio::io::AsyncReadExt;
    if !std::path::Path::new(path).is_absolute() {
        return Err(std::io::Error::other("Cannot read a file without a local path"));
    }
    let info = tokio::fs::metadata(path).await?;
    if info.is_dir() { return Ok(true); }
    if !info.is_file() { return Err(std::io::Error::other("Not a regular file")); }
    let mut file = tokio::fs::File::open(path).await?;
    // A legitimate zero-byte file is valid, a non-empty file returning EOF is not.
    if info.len() > 0 { file.read_exact(&mut [0u8; 1]).await?; }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn drop_requires_real_source_but_allows_empty_files() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("empty");
        assert!(check_dropped_source("").await.is_err());
        assert!(check_dropped_source(path.to_str().unwrap()).await.is_err());
        std::fs::write(&path, []).unwrap();
        check_dropped_source(path.to_str().unwrap()).await.unwrap();
        check_dropped_source(tmp.path().to_str().unwrap()).await.unwrap();
    }
}

#[cfg(test)]
mod cut_tests {
    use super::*;
    use crate::chrome::sftp::interactions::SftpClipboardEntry;

    #[::core::prelude::v1::test]
    fn cut_progress_matches_overlapping_selection_but_not_replacement_copy_or_session() {
        let mut clip = SftpClipboardState {
            op: SftpClipboardOp::Cut,
            source_connection: uuid::Uuid::new_v4(),
            source_side: SftpPaneSide::Left,
            source_fs_key: LOCAL_FS_KEY.into(),
            source_dir: "/source".into(),
            entries: ["a", "b"].map(|name| SftpClipboardEntry {
                name: name.into(),
                full_path: format!("/source/{name}"),
                is_directory: false,
            }).into(),
        };
        let mut source = clip.clone();
        source.entries.pop();
        let moved = HashSet::from(["/source/a".to_owned()]);
        let mut current = Some(clip.clone());
        assert!(update_cut_clipboard(&mut current, &source, &moved));
        assert_eq!(current.unwrap().entries, clip.entries[1..]);
        clip.op = SftpClipboardOp::Copy;
        let mut current = Some(clip.clone());
        assert!(!update_cut_clipboard(&mut current, &source, &moved));
        assert_eq!(current, Some(clip.clone()));
        clip.op = SftpClipboardOp::Cut;
        clip.source_connection = uuid::Uuid::new_v4();
        let mut current = Some(clip.clone());
        assert!(!update_cut_clipboard(&mut current, &source, &moved));
        assert_eq!(current, Some(clip));
    }
}

// Only confirmed native clipboard uploads use useSftpKeyboardShortcuts.showUploadResults.
// An internal cut, ordinary drop or picker upload has its own feedback.
#[derive(Default)]
struct UploadSummary {
    name: Option<String>,
    warnings: Vec<String>,
    completed: usize,
    cancelled: bool,
}

impl UploadSummary {
    fn complete(&mut self, path: &str) {
        if self.completed == 0 {
            self.name = netcatty_sftp_core::path::path_leaf(path).map(str::to_owned);
        }
        self.completed += 1;
    }

    fn notify(self, errors: &[(String, String)]) {
        use crate::chrome::overlays::{toast_info, toast_success};
        let title = || Some("SFTP".to_owned());
        if self.cancelled {
            toast_info("Upload cancelled.", title());
            return;
        }
        if self.completed > 0 {
            let plural = if self.completed == 1 { "" } else { "s" };
            toast_success(format!("Uploaded {} item{plural}.", self.completed), title());
        }
        for (path, error) in errors {
            let name = netcatty_sftp_core::path::path_leaf(path).unwrap_or(path);
            let separator = if error.is_empty() { "" } else { " - " };
            toast_error(format!("Upload failed: {name}{separator}{error}"), title());
        }
    }
}

mod notice;
use notice::UploadNotice;
