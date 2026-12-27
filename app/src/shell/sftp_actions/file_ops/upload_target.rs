//! An OS picker or paste confirmation can outlive its initiating tab.
//! Resolve the original tab across both panes, never the currently active one.
use super::*;
use crate::chrome::sftp::state::{ConnectionStatus, SftpTabState, UploadTarget};

impl NetcattyShell {
    pub(in crate::shell) fn upload_picker_options(folders: bool, cx: &App) -> PathPromptOptions {
        let key = if folders { "sftp.context.uploadFolder" } else { "sftp.upload" };
        PathPromptOptions {
            files: !folders,
            directories: folders,
            multiple: !folders,
            prompt: Some(netcatty_ui::i18n::Messages::current(cx).text(key).into()),
        }
    }

    pub(in crate::shell) fn picked_upload_paths(
        &mut self,
        paths: &[std::path::PathBuf],
        folders: bool,
        cx: &mut Context<Self>,
    ) -> Vec<String> {
        // Match selectDirectory even if the native picker returns extra paths.
        let paths = if folders { &paths[..paths.len().min(1)] } else { paths };
        self.native_upload_paths(paths, cx)
    }

    pub(super) fn capture_upload_target(&self, tab: &SftpTabState) -> UploadTarget {
        UploadTarget {
            tab_id: tab.id.clone(),
            fs_key: tab.fs_key.clone(),
            local: tab.is_local,
            host_id: tab.host_id.clone(),
            endpoint: self.sftp_controller.endpoint_identity(&tab.fs_key),
        }
    }

    pub(super) fn resolve_upload_target(
        &mut self,
        side: SftpPaneSide,
        target: &UploadTarget,
        cx: &mut Context<Self>,
    ) -> Option<SftpPaneSide> {
        let candidates = if side == SftpPaneSide::Sidebar {
            &[SftpPaneSide::Sidebar][..]
        } else {
            &[SftpPaneSide::Left, SftpPaneSide::Right][..]
        };
        // Same-endpoint reconnect is allowed. Even a surviving tab with an
        // unchanged alias must not inherit an upload intended for another host.
        let found = candidates.iter().copied().find(|s| {
            self.sftp_state.pane(*s).tabs.iter().any(|tab| {
                tab.id == target.tab_id
                    && tab.connection_status == ConnectionStatus::Connected
                    && tab.fs_key == target.fs_key
                    && tab.is_local == target.local
                    && tab.host_id == target.host_id
                    && self.sftp_controller.endpoint_identity(&tab.fs_key) == target.endpoint
                    && self.sftp_controller.session(&tab.fs_key).is_ok()
            })
        });
        if found.is_none() {
            let message = "Upload target changed before the transfer started";
            self.sftp_state.status_banner = Some(message.into());
            toast_error(message, Some("SFTP".into()));
            cx.notify();
        }
        found
    }
}

impl NetcattyShell {
    /// Only native files with an exact, usable path can enter the path-based
    /// transfer API. A replacement character could name a different file.
    pub(in crate::shell) fn native_upload_paths(
        &mut self,
        paths: &[std::path::PathBuf],
        cx: &mut Context<Self>,
    ) -> Vec<String> {
        let safe: Vec<_> = paths
            .iter()
            .filter(|path| path.is_absolute())
            .filter_map(|path| path.to_str().map(str::to_owned))
            .collect();
        if paths.is_empty() || safe.len() != paths.len() {
            let message = if paths.iter().any(|p| p.to_str().is_none()) {
                "Skipped files whose local path cannot be represented as UTF-8."
            } else {
                "No usable local path for one or more files. If dragged from an archive, extract it first."
            };
            self.sftp_state.status_banner = Some(message.into());
            toast_error(message, Some("SFTP".into()));
            cx.notify();
        }
        safe
    }
}
