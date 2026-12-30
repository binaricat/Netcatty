use super::*;

impl SftpWorkspaceState {
    /// Workbench list shortcuts and transfers use the pane selection in
    /// click order, even after filtering. Tree selections are scoped to
    /// visible rows and never fall back to the other view's selection.
    pub(crate) fn shortcut_paths(&self, side: SftpPaneSide) -> Vec<String> {
        let Some(tab) = self.pane(side).active_tab() else { return Vec::new() };
        if side == SftpPaneSide::Sidebar || tab.view_mode == SftpViewMode::Tree {
            return self.action_paths_for_tab(tab);
        }
        if tab.selected_names.is_empty() {
            return Vec::new();
        }
        let listed: std::collections::HashSet<_> = self.raw_entries(&tab.fs_key, &tab.current_path)
            .iter()
            .filter(|entry| tab.selected_names.contains(&entry.name))
            .map(|entry| entry.name.as_str())
            .collect();
        tab.selected_names.iter()
            .filter(|name| listed.contains(name.as_str()))
            .filter(|name| netcatty_transport::sftp::transfer_paths::check_entry_name(name).is_ok())
            .map(|name| join_posix_path(&tab.current_path, name))
            .collect()
    }

    /// Return only a newly captured selection. A rejected shortcut must not
    /// write the previous internal clipboard to the system clipboard.
    pub(crate) fn copy_selection(
        &mut self,
        side: SftpPaneSide,
        op: SftpClipboardOp,
    ) -> Result<Option<&SftpClipboardState>, &'static str> {
        let Some(tab) = self.pane(side).active_tab() else {
            return Ok(None);
        };
        let paths = self.shortcut_paths(side);
        let Some(first) = paths.first() else {
            return Ok(None);
        };
        let source_dir = parent_posix_path(first);
        if paths
            .iter()
            .skip(1)
            .any(|p| parent_posix_path(p) != source_dir)
        {
            return Err(match op {
                SftpClipboardOp::Copy => {
                    "Tree selection across multiple folders can't be copied with shortcuts yet."
                }
                SftpClipboardOp::Cut => {
                    "Tree selection across multiple folders can't be cut with shortcuts yet."
                }
            });
        }

        // Index once instead of scanning the same listing for every selected row.
        let listing: HashMap<_, _> = self
            .raw_entries(&tab.fs_key, &source_dir)
            .iter()
            .map(|e| (e.name.as_str(), e.is_navigable_dir()))
            .collect();
        let mut entries = Vec::with_capacity(paths.len());
        for full_path in paths {
            let Some(name) = path_leaf(&full_path) else {
                return Ok(None);
            };
            let Some(&is_directory) = listing.get(name) else {
                return Ok(None);
            };
            entries.push(SftpClipboardEntry {
                name: name.to_owned(),
                full_path,
                is_directory,
            });
        }
        self.clipboard = Some(SftpClipboardState {
            op,
            source_side: side,
            source_connection: tab.clipboard_connection,
            source_fs_key: tab.fs_key.clone(),
            source_dir,
            entries,
        });
        self.active_popover = None;
        Ok(self.clipboard.as_ref())
    }
}
