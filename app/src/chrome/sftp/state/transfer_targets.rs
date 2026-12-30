use super::*;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum QueueTarget {
    Local,
    Connected(SftpPaneSide, String),
}

impl SftpTransferItem {
    pub(crate) fn target_directory(&self) -> String {
        if self.details.is_directory {
            return self.target_path.clone();
        }
        // Remote SFTP paths are POSIX even on a Windows client.
        if matches!(
            self.direction,
            SftpTransferDirection::LocalCopy | SftpTransferDirection::Download
        ) {
            if let Some(dir) = std::path::Path::new(&self.target_path)
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
            {
                return dir.to_string_lossy().into_owned();
            }
        }
        parent_posix_path(&self.target_path)
    }
}

impl SftpWorkspaceState {
    /// Resolve again at click time. Unlike the global transfer center the
    /// embedded queue never starts a connection or picks a host by label.
    pub(crate) fn queue_target(
        &self,
        item: &SftpTransferItem,
        sidebar: bool,
    ) -> Option<QueueTarget> {
        if !item.can_copy_target_path() || item.details.parent_id.is_some() {
            return None;
        }
        let key = item.details.target_connection_id.as_deref();
        if matches!(
            item.direction,
            SftpTransferDirection::Download | SftpTransferDirection::LocalCopy
        ) {
            return (item.details.target_host_id.is_none()
                && key.is_none_or(|k| k == LOCAL_FS_KEY)
                && std::path::Path::new(&item.target_path).is_absolute())
            .then_some(QueueTarget::Local);
        }
        let key = key.filter(|key| !key.is_empty() && *key != LOCAL_FS_KEY)?;
        let connected = |tab: &SftpTabState| {
            !tab.is_local
                && tab.connection_status == ConnectionStatus::Connected
                && item
                    .details
                    .target_host_id
                    .as_ref()
                    .is_none_or(|host| tab.host_id.as_ref() == Some(host))
        };
        if sidebar {
            let tab = self.sidebar.active_tab()?;
            let endpoint = key.split_once("#drop=").map_or(key, |(k, _)| k);
            let base_endpoint = endpoint.split_once("#sidebar=").map_or(endpoint, |(k, _)| k);
            let base_tab = tab
                .fs_key
                .split_once("#sidebar=")
                .map_or(tab.fs_key.as_str(), |(k, _)| k);
            return (connected(tab) && (tab.fs_key == endpoint || base_tab == base_endpoint))
                .then(|| QueueTarget::Connected(SftpPaneSide::Sidebar, tab.id.clone()));
        }
        [SftpPaneSide::Left, SftpPaneSide::Right]
            .into_iter()
            .find_map(|side| {
                self.pane(side)
                    .tabs
                    .iter()
                    .find(|tab| connected(tab) && tab.fs_key == key)
                    .map(|tab| QueueTarget::Connected(side, tab.id.clone()))
            })
    }
}
