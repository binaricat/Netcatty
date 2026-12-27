//! Shared download chooser for the two-pane browser and terminal file sidebar.
use super::*;
use crate::runtime::sftp_runtime::download_location::DownloadLocation;
use crate::runtime::sftp_runtime::PackedDownloadOutcome;
use gpui_kit::{PromptButton, PromptLevel};
use netcatty_transport::{traits::SftpSession, types::SftpEntryKind as Kind, TransportError};
use std::{path::PathBuf, sync::Arc};

fn download_success(title: &str, name: &str) {
    crate::chrome::overlays::toast_success(format!("{title}: {name}"), Some("SFTP".into()));
}

// Concurrent jobs can finish out of order. Announce settled roots in selection
// order, leaving skipped conflicts, cancelled jobs and unstarted roots silent.
pub(super) struct DownloadResults(indexmap::IndexMap<String, Option<DownloadNotice>>);

enum DownloadNotice {
    Completed,
    Failed,
    Rejected(String),
}

fn cancelled(error: &TransportError) -> bool {
    matches!(error, TransportError::Cancelled)
        || matches!(error, TransportError::Io(reason)
            if matches!(reason.trim().to_ascii_lowercase().as_str(),
                "canceled" | "cancelled" | "transfer canceled" | "transfer cancelled"))
}

impl DownloadResults {
    pub(super) fn new(paths: &[String]) -> Self {
        Self(paths.iter().cloned().map(|path| (path, None)).collect())
    }

    pub(super) fn record(&mut self, path: &str, outcome: &Result<bool, TransportError>) {
        match outcome {
            Ok(true) => self.0[path] = Some(DownloadNotice::Completed),
            Ok(false) => self.0[path] = None,
            Err(error) => self.reject(path, error),
        }
    }

    pub(super) fn reject(&mut self, path: &str, error: &TransportError) {
        self.0[path] = match error {
            e if cancelled(e) => None,
            // Admission and connection errors carry instructions, e.g. resume a
            // paused transfer. A generic failure would hide the way to recover.
            TransportError::Io(reason) if !reason.trim().is_empty() => {
                Some(DownloadNotice::Rejected(reason.clone()))
            }
            _ => Some(DownloadNotice::Failed),
        };
    }

    pub(super) fn notify(self, messages: netcatty_ui::i18n::Messages) {
        for (path, result) in self.0 {
            let name = netcatty_sftp_core::path::path_leaf(&path).unwrap_or(&path);
            match result {
                Some(DownloadNotice::Completed) => download_success(messages.text("sftp.context.download"), name),
                Some(DownloadNotice::Rejected(reason)) => {
                    toast_error(format!("{name}: {reason}"), Some("SFTP".into()));
                }
                Some(DownloadNotice::Failed) => {
                    let failed = messages.text("sftp.error.downloadFailed");
                    toast_error(format!("{failed}: {name}"), Some("SFTP".into()));
                }
                None => {}
            }
        }
    }
}

async fn snapshot(session: Arc<dyn SftpSession>, path: String) -> anyhow::Result<Kind> {
    let current = session.stat(&path).await?;
    if current.kind != Kind::Symlink {
        return Ok(current.kind);
    }
    resolve_link_target(session.as_ref(), &path).await
}

async fn resolve_link_target(session: &dyn SftpSession, path: &str) -> anyhow::Result<Kind> {
    // Legacy SCP stat describes the link node. Re-list its parent before and
    // after the dialog rather than reusing a possibly stale pane entry.
    let name = netcatty_sftp_core::path::path_leaf(path).unwrap_or_default();
    session
        .list(&parent_posix_path(path))
        .await?
        .into_iter()
        .find(|entry| entry.name == name && entry.kind == Kind::Symlink)
        .and_then(|entry| entry.link_target)
        .filter(|kind| matches!(kind, Kind::File | Kind::Directory))
        .ok_or_else(|| anyhow::anyhow!("Cannot verify the current remote source before download"))
}

fn is_current(
    shell: &NetcattyShell,
    source: &str,
    original: &Arc<dyn SftpSession>,
    origin: &FileTransferOrigin,
    cx: &App,
) -> bool {
    if !shell
        .sftp_controller
        .session(source)
        .is_ok_and(|s| Arc::ptr_eq(original, &s))
    {
        return false;
    }
    if let FileTransferOrigin::Sidebar(id, attempt, _) = origin {
        let sessions = &shell.workspace_controller.sessions;
        return sessions
            .get_script_output_buffer(id)
            .is_some_and(|live| std::sync::Weak::ptr_eq(attempt, &Arc::downgrade(&live)))
            && sessions.get_session(id).is_some_and(|session| {
                session.read(cx).status == netcatty_terminal::SessionStatus::Connected
            });
    }
    true
}

struct PackedRequest {
    controller: Arc<LiveSftpController>,
    original: Arc<dyn SftpSession>,
    key: String,
    parent: String,
    names: Vec<String>,
    destination: PathBuf,
}

impl PackedRequest {
    async fn run(self) -> Result<PackedDownloadOutcome, TransportError> {
        let task = self.controller.download_packed_selection(
            &self.key, &self.parent, &self.names, &self.destination, None,
        );
        self.controller.with_download_source(&self.key, &self.original, task).await
    }
}

impl NetcattyShell {
    pub(in crate::shell) fn request_sftp_download(
        &mut self,
        side: SftpPaneSide,
        source: String,
        label: String,
        paths: &[String],
        origin: FileTransferOrigin,
        cx: &mut Context<Self>,
    ) {
        self.download_with_picker(side, source, label, paths, origin, PackedRequest::run, cx);
    }

    fn download_with_picker<F>(
        &mut self,
        side: SftpPaneSide,
        source: String,
        label: String,
        paths: &[String],
        origin: FileTransferOrigin,
        pack: impl Fn(PackedRequest) -> F + 'static,
        cx: &mut Context<Self>,
    ) where F: std::future::Future<Output = Result<PackedDownloadOutcome, TransportError>> + Send + 'static {
        // An incomplete tree selection must not become a different, smaller batch.
        if paths.iter().any(String::is_empty) {
            return;
        }
        let remote = source != LOCAL_FS_KEY;
        let paths = if remote {
            filter_tree_download_roots(paths)
        } else {
            crate::chrome::sftp::interactions::download_entries(paths).into_iter().collect()
        };
        if paths.is_empty() {
            return;
        }
        self.sftp_state.active_popover = None;
        let session = match self.sftp_controller.session(&source) {
            Ok(session) => session,
            Err(e) => {
                toast_error(e.to_string(), Some("SFTP".into()));
                return;
            }
        };
        let owner = cx
            .windows()
            .into_iter()
            .find(|handle| handle.window_id() == self.input_owner);
        let messages = netcatty_ui::i18n::Messages::current(cx);
        let title = messages.text("sftp.context.download");
        let mut recent: Option<PathBuf> = None;
        let packed = remote
            && self
                .settings_runtime
                .as_ref()
                .is_none_or(|r| r.settings().sftp_use_packed_download);
        let ctrl = self.sftp_controller.clone();
        if let Some(runtime) = &self.settings_runtime {
            ctrl.set_transfer_concurrency(runtime.settings().folder_transfer_concurrency() as usize);
        }
        let runtime = TokioRuntime::handle(cx);
        let hold = self.sidebar_files.hold_for_operation(&source);
        cx.spawn(async move |this, cx| {
            let _hold = hold;
            // Electron creates one native Save As panel per local blob.
            // Cancelling that panel skips only this item. Remote selections
            // share a folder unless their names collide.
            let separate = paths.len() > 1
                && (!remote || netcatty_sftp_core::path::download_names_collide(&paths));
            let mut remaining = paths.into_iter();
            while remaining.len() != 0 {
                if separate {
                    let live = this.update(cx, |s, cx| {
                        is_current(s, &source, &session, &origin, cx)
                            && match &origin {
                                FileTransferOrigin::Sidebar(id, ..) => {
                                    s.sidebar_terminal_id(cx).as_ref() == Some(id)
                                }
                                _ => s
                                    .sftp_state
                                    .pane(side)
                                    .active_tab()
                                    .is_some_and(|tab| tab.fs_key == source),
                            }
                    });
                    if !matches!(live, Ok(true)) {
                        toast_error(
                            "The SFTP connection changed while choosing the download target",
                            Some("SFTP".into()),
                        );
                        break;
                    }
                }
                let count = if separate { 1 } else { remaining.len() };
                let paths: Vec<_> = remaining.by_ref().take(count).collect();
                let (source, label, ctrl, origin) =
                    (source.clone(), label.clone(), ctrl.clone(), origin.clone());
                let result: anyhow::Result<()> = async {
                    let single = paths.len() == 1;
                    let file = single
                        && runtime
                            .spawn(snapshot(session.clone(), paths[0].clone()))
                            .await??
                            == Kind::File;
                    // Recheck the live type, including directory links and
                    // files replaced since selection. Never recurse locally.
                    anyhow::ensure!(remote || file, "{}", messages.text("sftp.error.downloadFailed"));
                    let parent = parent_posix_path(&paths[0]);
                    let names: Vec<_> = paths
                        .iter()
                        .map(|p| netcatty_sftp_core::path::path_leaf(p).unwrap_or("").to_owned())
                        .collect();
                    loop {
                        let location = this.read_with(cx, |shell, _| {
                            // Electron's local blob downloads never read or update
                            // the SFTP download directory.
                            let settings = shell.settings_runtime.as_ref().filter(|_| remote);
                            DownloadLocation::capture(settings, recent.as_deref())
                        })?;
                        let directory = runtime.spawn_blocking(move || location.resolve()).await?;
                        let live =
                            this.update(cx, |s, cx| is_current(s, &source, &session, &origin, cx))?;
                        anyhow::ensure!(
                            live,
                            "The SFTP connection changed while choosing the download target"
                        );
                        let destination = if file {
                            let picker =
                                cx.update(|cx| cx.prompt_for_new_path(&directory, Some(&names[0])));
                            picker.await??
                        } else if cx.update(|cx| cx.is_test()) {
                            let picker = cx.update(|cx| {
                                cx.prompt_for_paths(PathPromptOptions {
                                    files: false,
                                    directories: true,
                                    multiple: false,
                                    prompt: Some(title.into()),
                                })
                            });
                            picker.await??.and_then(|paths| paths.into_iter().next())
                        } else {
                            let make = || {
                                rfd::AsyncFileDialog::new()
                                    .set_directory(&directory)
                                    .set_title(title)
                            };
                            let dialog = owner
                                .and_then(|handle| {
                                    handle
                                        .update(cx, |_, window, _| make().set_parent(window))
                                        .ok()
                                })
                                .unwrap_or_else(make);
                            dialog
                                .pick_folder()
                                .await
                                .map(|selected| selected.path().to_owned())
                        };
                        let Some(dest) = destination else {
                            return Ok(());
                        };
                        let confirmed = if file {
                            dest.parent().unwrap_or(&dest).to_owned()
                        } else {
                            dest.clone()
                        };
                        // The chooser has committed a directory even if the source
                        // changes before the second stat. Cancel never reaches here.
                        this.update(cx, |shell, _| {
                            if let Some(settings) = shell.settings_runtime.as_mut().filter(|_| remote) {
                                let _ = settings.update_settings(|v| {
                                    v.extras.insert(
                                        "lastDownloadDir".into(),
                                        serde_json::json!(confirmed.to_string_lossy().trim()),
                                    );
                                });
                            }
                        })?;
                        recent = Some(confirmed);
                        if single {
                            let fresh = runtime
                                .spawn(snapshot(session.clone(), paths[0].clone()))
                                .await??;
                            anyhow::ensure!(
                                (fresh == Kind::File) == file,
                                "Remote source changed while choosing the download target"
                            );
                        }
                        let mut try_packed = packed
                            && !file
                            && paths.iter().all(|path| parent_posix_path(path) == parent);
                        if try_packed {
                            let fs = session.clone();
                            let candidates = paths.clone();
                            try_packed = runtime
                                .spawn(async move {
                                    for path in candidates {
                                        if !fs
                                            .lstat(&path)
                                            .await
                                            .is_ok_and(|item| item.kind != Kind::Symlink)
                                        {
                                            return false;
                                        }
                                    }
                                    true
                                })
                                .await?;
                        }
                        let live =
                            this.update(cx, |s, cx| is_current(s, &source, &session, &origin, cx))?;
                        anyhow::ensure!(
                            live,
                            "The SFTP connection changed while choosing the download target"
                        );
                        if file {
                            let original = session.clone();
                            let saved = runtime
                                .spawn(async move {
                                    let target = dest.to_string_lossy();
                                    let save = ctrl.save_as_download(
                                        &source, &paths[0], &target, &label, None,
                                    );
                                    ctrl.with_download_source(&source, &original, save).await
                                })
                                .await??;
                            if saved.state == netcatty_transport::types::TransferState::Completed {
                                download_success(title, &names[0]);
                            }
                            return Ok(());
                        }
                        if try_packed {
                            let outcome = runtime.spawn(pack(PackedRequest {
                                controller: ctrl.clone(),
                                original: session.clone(),
                                key: source.clone(),
                                parent: parent.clone(),
                                names: names.clone(),
                                destination: dest.clone(),
                            })).await??;
                            match outcome {
                                PackedDownloadOutcome::Completed { .. } => {
                                    if single {
                                        download_success(title, &names[0]);
                                    } else {
                                        let selection = messages.format(
                                            "sftp.packedDownload.selection",
                                            &[("count", &names.len().to_string())],
                                        );
                                        download_success(title, &selection);
                                    }
                                    return Ok(());
                                }
                                PackedDownloadOutcome::Cancelled => return Ok(()),
                                PackedDownloadOutcome::Unsupported => {
                                    crate::chrome::overlays::toast_info(
                                        messages.text("sftp.packedDownload.fallback").to_owned(),
                                        Some("SFTP".into()),
                                    );
                                }
                                PackedDownloadOutcome::Conflict => {
                                    let Some(owner) = owner else { return Ok(()) };
                                    let answer = owner.update(cx, |_, window, cx| {
                                        window.prompt(
                                            PromptLevel::Warning,
                                            messages.text("sftp.packedDownload.conflict"),
                                            None,
                                            &[
                                                PromptButton::cancel(
                                                    messages.text("common.cancel"),
                                                ),
                                                PromptButton::ok(title),
                                            ],
                                            cx,
                                        )
                                    })?;
                                    if matches!(answer.await, Ok(1)) {
                                        continue;
                                    }
                                    return Ok(());
                                }
                            }
                        }
                        this.update(cx, |shell, cx| {
                            if is_current(shell, &source, &session, &origin, cx) {
                                let origin = match origin {
                                    FileTransferOrigin::Selection => FileTransferOrigin::Download,
                                    other => other,
                                };
                                shell.transfer_sftp_paths(
                                    source,
                                    LOCAL_FS_KEY.into(),
                                    dest.to_string_lossy().into_owned(),
                                    paths,
                                    origin,
                                    cx,
                                );
                            } else {
                                toast_error(
                                    "The SFTP connection changed before download.".to_string(),
                                    Some("SFTP".into()),
                                );
                            }
                        })?;
                        return Ok(());
                    }
                }
                .await;
                if let Err(e) = result {
                    if !e.downcast_ref::<TransportError>().is_some_and(cancelled) {
                        toast_error(e.to_string(), Some("SFTP".into()));
                    }
                }
            }
        })
        .detach();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use crate::runtime::sftp_runtime::download_location::initial_directory;
    #[test]
    fn download_folder_prefers_last_then_configured_directory() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let last = root.join("last");
        std::fs::create_dir_all(&last).unwrap();
        assert_eq!(initial_directory(last.to_str(), root.to_str()), last);
        std::fs::remove_dir(&last).unwrap();
        assert_eq!(initial_directory(last.to_str(), root.to_str()), root);
        assert_eq!(initial_directory(Some("."), root.to_str()), root);
        std::fs::remove_dir(root).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn download_link_target_is_refreshed_after_the_dialog() {
        use super::{resolve_link_target, Kind};
        use std::fs;
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let link = root.path().join("name");
        let path = link.to_str().unwrap();
        let target = root.path().join("target");
        let fs = netcatty_transport::sftp::LocalFsSession::new(None);
        symlink(&target, &link).unwrap();
        assert!(resolve_link_target(&fs, path).await.is_err());
        fs::write(&target, b"file").unwrap();
        assert_eq!(resolve_link_target(&fs, path).await.unwrap(), Kind::File);
        fs::remove_file(&target).unwrap();
        fs::create_dir(&target).unwrap();
        assert_eq!(
            resolve_link_target(&fs, path).await.unwrap(),
            Kind::Directory
        );
        fs::remove_file(&link).unwrap();
        fs::write(&link, b"replaced").unwrap();
        assert!(resolve_link_target(&fs, path).await.is_err());
    }
}


#[cfg(all(test, feature = "ui-tests"))]
mod feedback_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod packed_picker_tests;
