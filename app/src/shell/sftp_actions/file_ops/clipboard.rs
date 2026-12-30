//! Internal clipboard paste, matching samePanePaste.ts. The per-file runtime
//! guards still apply, but a bad directory must block its siblings up front.
use super::*;
use crate::chrome::sftp::SftpConnectionStatus;
use crate::chrome::sftp::interactions::SamePanePasteResolution as Resolution;
use netcatty_sftp_core::path::resolved_paste_key;
use netcatty_transport::sftp::transfer_paths::is_descendant;
use netcatty_transport::traits::SftpSession;

const SOURCE_GONE: &str = "Paste source is no longer available.";
const TARGET_CHANGED: &str = "Paste cancelled: the destination connection changed.";

async fn local_identity(key: &str, path: &str) -> Option<(u64, u64)> {
    #[cfg(unix)]
    if key == LOCAL_FS_KEY {
        use std::os::unix::fs::MetadataExt;
        let info = tokio::fs::metadata(path).await.ok()?;
        let id = (info.dev(), info.ino());
        return (id != (0, 0)).then_some(id);
    }
    #[cfg(not(unix))]
    let _ = (key, path);
    None
}

async fn check_batch(
    session: &dyn SftpSession,
    clip: &SftpClipboardState,
    target: &str,
) -> Resolution {
    // A regular-file copy has no recursion risk. As in Electron, even a
    // failed realpath lookup must not block it or bypass the live tab check.
    let files_only_copy =
        clip.op == SftpClipboardOp::Copy && clip.entries.iter().all(|e| !e.is_directory);
    let (source, dest) = tokio::join!(session.realpath(&clip.source_dir), session.realpath(target));
    if files_only_copy {
        return Resolution::Allow;
    }
    let (Ok(source), Ok(dest)) = (source, dest) else {
        return Resolution::BlockIntoSource;
    };
    if source.is_empty() || dest.is_empty() {
        return Resolution::BlockIntoSource;
    }
    let dest = resolved_paste_key(&dest);
    let identity = local_identity(&clip.source_fs_key, target).await;
    if clip.op == SftpClipboardOp::Cut
        && (resolved_paste_key(&source) == dest
            || (identity.is_some()
                && local_identity(&clip.source_fs_key, &clip.source_dir).await == identity))
    {
        return Resolution::BlockSameFolder;
    }
    for entry in clip.entries.iter().filter(|e| e.is_directory) {
        let Ok(path) = session.realpath(&entry.full_path).await else {
            return Resolution::BlockIntoSource;
        };
        let key = resolved_paste_key(&path);
        if path.is_empty()
            || key == dest
            || is_descendant(&dest, &key)
            || (identity.is_some()
                && local_identity(&clip.source_fs_key, &entry.full_path).await == identity)
        {
            return Resolution::BlockIntoSource;
        }
    }
    Resolution::Allow
}

impl NetcattyShell {
    fn clipboard_source_session(
        &self,
        clip: &SftpClipboardState,
    ) -> Option<std::sync::Arc<dyn SftpSession>> {
        // Background tabs are valid sources, but another tab on the same
        // filesystem cannot replace a closed or reconnected source.
        self.sftp_state
            .pane(clip.source_side)
            .tabs
            .iter()
            .find(|tab| {
                tab.clipboard_connection == clip.source_connection
                    && tab.fs_key == clip.source_fs_key
                    && tab.connection_status == SftpConnectionStatus::Connected
                    && !tab.reconnecting
            })?;
        self.sftp_controller.session(&clip.source_fs_key).ok()
    }

    fn reject_clipboard_paste(&mut self, message: String, cx: &mut Context<Self>) {
        self.sftp_state.status_banner = Some(message.clone());
        crate::chrome::overlays::toast_info(message, Some("SFTP".into()));
        cx.notify();
    }

    pub(super) fn paste_internal_clipboard(&mut self, side: SftpPaneSide, cx: &mut Context<Self>) {
        let Some(clip) = self.sftp_state.clipboard.clone() else {
            return;
        };
        self.sftp_state.active_popover = None;
        let Some(session) = self.clipboard_source_session(&clip) else {
            return self.reject_clipboard_paste(SOURCE_GONE.into(), cx);
        };
        let pane = self.sftp_state.pane(side);
        let Some(tab) = pane.active_tab().filter(|tab| {
            tab.id == pane.active_tab_id
                && tab.connection_status == SftpConnectionStatus::Connected
                && !tab.reconnecting
                && self.sftp_controller.session(&tab.fs_key).is_ok()
        }) else {
            return self.reject_clipboard_paste(TARGET_CHANGED.into(), cx);
        };
        if clip.source_side == side
            && clip.source_connection == tab.clipboard_connection
            && clip.source_fs_key == tab.fs_key
        {
            self.check_same_tab_paste(session, clip, tab.current_path.clone(), cx);
            return;
        }
        let paths = clip.entries.iter().map(|e| e.full_path.clone()).collect();
        self.transfer_sftp_paths(
            clip.source_fs_key.clone(),
            tab.fs_key.clone(),
            tab.current_path.clone(),
            paths,
            FileTransferOrigin::Clipboard(clip),
            cx,
        );
    }

    fn check_same_tab_paste(
        &mut self,
        session: std::sync::Arc<dyn SftpSession>,
        clip: SftpClipboardState,
        directory: String,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        let task = TokioRuntime::handle(cx).spawn(async move {
            let result = check_batch(session.as_ref(), &clip, &directory).await;
            (session, clip, directory, result)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |shell, cx| {
                let message = match result {
                    Err(error) => error.to_string(),
                    Ok((session, clip, directory, resolution)) => {
                        // Resolve the source independently from the active target.
                        // Navigation on the same connection keeps the checked directory.
                        let pane = shell.sftp_state.pane(clip.source_side);
                        let current = pane.active_tab().is_some_and(|tab| {
                            tab.id == pane.active_tab_id && tab.clipboard_connection == clip.source_connection
                        });
                        match resolution {
                            Resolution::BlockSameFolder => "The cut items are already in this folder.",
                            Resolution::BlockIntoSource if clip.op == SftpClipboardOp::Cut =>
                                "A folder can't be moved into itself. Choose a different folder.",
                            Resolution::BlockIntoSource =>
                                "A folder can't be copied into itself or one of its subfolders. Choose a different folder.",
                            Resolution::Allow if !shell.clipboard_source_session(&clip)
                                .is_some_and(|live| std::sync::Arc::ptr_eq(&live, &session)) => SOURCE_GONE,
                            Resolution::Allow if !current => TARGET_CHANGED,
                            Resolution::Allow => {
                                let paths = clip.entries.iter().map(|e| e.full_path.clone()).collect();
                                shell.transfer_sftp_paths(
                                    clip.source_fs_key.clone(), clip.source_fs_key.clone(), directory,
                                    paths, FileTransferOrigin::Clipboard(clip), cx,
                                );
                                return;
                            }
                        }.to_owned()
                    }
                };
                shell.reject_clipboard_paste(message, cx);
            });
        }).detach();
    }
}
