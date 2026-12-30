//! A terminal can replace its visible file browser while promoted editors
//! still own the old writer. Keep only the route needed for those documents.
use super::*;
use crate::chrome::sftp::state::{SftpBrowseSource, SftpEncoding};
use netcatty_transport::traits::SftpSession;

pub(super) struct EditorChannel {
    owner: String,
    mount: u64,
    host: String,
    key: String,
    channel: Option<Weak<dyn SftpSession>>,
    source: Option<Arc<SftpBrowseSource>>,
    encoding: SftpEncoding,
    operations: Arc<()>,
}

impl EditorChannel {
    fn matches(&self, id: &str, key: &str) -> bool {
        self.owner == id && self.key == key
    }
}

fn has_editor(editors: &crate::chrome::editor::CodeEditorState, id: &str, key: &str) -> bool {
    editors
        .modal
        .as_ref()
        .is_some_and(|m| m.sftp_tab_id == id && m.session_id == key)
        || editors
            .tabs
            .iter()
            .any(|t| t.sftp_tab_id == id && t.session_id == key)
}

impl SidebarFiles {
    pub(super) fn editor_key_reserved(&self, key: &str) -> bool {
        self.editors.iter().any(|entry| entry.key == key)
    }

    pub(super) fn hold_editor_operation(&self, key: &str) -> Option<Arc<()>> {
        self.editors
            .iter()
            .find(|entry| entry.key == key && key != LOCAL_FS_KEY)
            .map(|entry| entry.operations.clone())
    }

    pub(in crate::shell) fn editor_owner(&self, id: &str, key: &str) -> Option<(&str, &str)> {
        if let Some(entry) = self.editors.iter().find(|entry| entry.matches(id, key)) {
            return Some((&entry.host, &entry.key));
        }
        let listing = self.tabs.get(id).filter(|listing| listing.attached)?;
        Some((&listing.host_id, &listing.key))
    }

    pub(in crate::shell) fn retained_editor_source(
        &self,
        id: &str,
        key: &str,
    ) -> Option<(&Arc<SftpBrowseSource>, SftpEncoding)> {
        let entry = self.editors.iter().find(|entry| entry.matches(id, key))?;
        Some((entry.source.as_ref()?, entry.encoding))
    }

    pub(in crate::shell) fn retained_editor_channel_matches(
        &self,
        id: &str,
        key: &str,
        ctrl: &LiveSftpController,
    ) -> bool {
        let Some(entry) = self.editors.iter().find(|entry| entry.matches(id, key)) else {
            return true;
        };
        if key == LOCAL_FS_KEY {
            return true;
        }
        // A missing channel can be reopened using the captured source. A
        // different registered channel under the same name is never a fallback.
        let Ok(current) = ctrl.session(key) else {
            return true;
        };
        entry
            .channel
            .as_ref()
            .is_some_and(|old| old.ptr_eq(&Arc::downgrade(&current)))
    }

    pub(in crate::shell) fn editor_reconnected(
        &mut self,
        id: &str,
        key: &str,
        files: &Arc<dyn SftpSession>,
    ) {
        if let Some(entry) = self.editors.iter_mut().find(|entry| entry.matches(id, key)) {
            entry.channel = Some(Arc::downgrade(files));
        } else if let Some(tab) = self
            .tabs
            .get_mut(id)
            .filter(|tab| tab.attached && tab.key == key)
        {
            tab.standalone = None;
            tab.split_transport = None;
            tab.remote_channel = Some(Arc::downgrade(files));
        }
    }
}

impl NetcattyShell {
    pub(super) fn retain_sidebar_editor(&mut self, id: &str) -> bool {
        let Some(tab) = self.sidebar_files.tabs.get(id) else {
            return false;
        };
        if !has_editor(&self.editor_state, id, &tab.key) {
            return false;
        }
        if self
            .sidebar_files
            .editors
            .iter()
            .any(|entry| entry.matches(id, &tab.key))
        {
            return true;
        }
        let Some(mount) = self.workspace_controller.sessions.mount_sequence(id) else {
            return false;
        };
        let browser = self
            .sftp_state
            .sidebar
            .tabs
            .iter()
            .find(|browser| browser.id == id && browser.fs_key == tab.key);
        self.sidebar_files.editors.push(EditorChannel {
            owner: id.to_owned(),
            mount,
            host: tab.host_id.clone(),
            key: tab.key.clone(),
            channel: tab.remote_channel.clone(),
            source: browser
                .and_then(|t| t.browse_source.clone())
                .filter(|s| s.key == tab.key),
            encoding: browser.map_or(SftpEncoding::Auto, |t| t.encoding),
            operations: tab.operations.clone(),
        });
        true
    }

    pub(super) fn prune_editor_channels(&mut self, valid: Option<&HashSet<String>>, cx: &App) {
        if self.sidebar_files.editors.is_empty() {
            return;
        }
        let sessions = &self.workspace_controller.sessions;
        let mut retired = Vec::new();
        self.sidebar_files.editors.retain_mut(|entry| {
            let keep = valid.is_none_or(|ids| ids.contains(&entry.owner))
                && sessions.mount_sequence(&entry.owner) == Some(entry.mount)
                && (has_editor(&self.editor_state, &entry.owner, &entry.key)
                    || Arc::strong_count(&entry.operations) > 1);
            // Hidden browsers no longer perform health checks. Retire a dead
            // SSH channel, retaining its original login for save-time recovery.
            if !keep
                || entry
                    .channel
                    .as_ref()
                    .and_then(Weak::upgrade)
                    .and_then(|files| files.ssh_connection())
                    .is_some_and(|ssh| ssh.is_disconnected())
            {
                if let Some(channel) = entry.channel.take() {
                    retired.push((entry.key.clone(), channel));
                }
            }
            keep
        });
        for (key, channel) in retired {
            self.retire_sidebar_endpoint(&key, Some(channel), cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use netcatty_transport::sftp::LocalFsSession;

    #[::core::prelude::v1::test]
    fn retained_writer_rejects_a_different_channel_even_when_key_and_fingerprint_match() {
        let tmp = tempfile::tempdir().unwrap();
        let ctrl = LiveSftpController::with_local_home(tmp.path().into());
        let key = "host:a#sidebar=terminal";
        let original: Arc<dyn SftpSession> = Arc::new(LocalFsSession::new(Some(tmp.path().into())));
        ctrl.register_session(key, "same", original.clone());
        let mut files = SidebarFiles::default();
        files.editors.push(EditorChannel {
            owner: "terminal".into(),
            mount: 1,
            host: "a".into(),
            key: key.into(),
            channel: Some(Arc::downgrade(&original)),
            source: None,
            encoding: SftpEncoding::Auto,
            operations: Arc::default(),
        });
        assert_eq!(files.editor_owner("terminal", key), Some(("a", key)));
        assert!(files.editor_owner("other", key).is_none());
        assert!(files.editor_owner("terminal", "other").is_none());
        assert!(files.editor_key_reserved(key));
        assert!(files.retained_editor_channel_matches("terminal", key, &ctrl));
        let new: Arc<dyn SftpSession> = Arc::new(LocalFsSession::new(Some(tmp.path().into())));
        ctrl.register_session(key, "same", new.clone());
        assert!(!files.retained_editor_channel_matches("terminal", key, &ctrl));
        files.editor_reconnected("other", key, &new);
        assert!(!files.retained_editor_channel_matches("terminal", key, &ctrl));
        files.editor_reconnected("terminal", key, &new);
        assert!(files.retained_editor_channel_matches("terminal", key, &ctrl));
    }
}
