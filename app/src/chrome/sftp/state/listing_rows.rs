use super::*;

/// A sortable row holds the listing alive for a deferred paint. File names,
/// owners, labels and link targets stay in the original directory allocation.
#[derive(Clone)]
pub struct ListedEntry {
    listing: Arc<Vec<SftpFileEntry>>,
    index: usize,
}

impl ListedEntry {
    pub(super) fn parent(entry: SftpFileEntry) -> Self {
        Self {
            listing: Arc::new(vec![entry]),
            index: 0,
        }
    }
}

impl std::ops::Deref for ListedEntry {
    type Target = SftpFileEntry;
    fn deref(&self) -> &Self::Target {
        &self.listing[self.index]
    }
}

impl std::borrow::Borrow<SftpFileEntry> for ListedEntry {
    fn borrow(&self) -> &SftpFileEntry {
        self
    }
}

impl std::fmt::Debug for ListedEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.listing[self.index].fmt(f)
    }
}

impl PartialEq for ListedEntry {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}
impl Eq for ListedEntry {}

impl SftpTabState {
    pub(super) fn name_filter_term(&self) -> String {
        super::search_term(&self.filter_query)
    }
}

impl SftpWorkspaceState {
    pub(crate) fn can_reopen_tree_branch(
        &self,
        tab: &SftpTabState,
        path: &str,
        session: &Arc<dyn netcatty_transport::traits::SftpSession>,
    ) -> bool {
        let Some((owner, rows)) = tab.tree_cache.get(path) else { return false };
        owner.ptr_eq(&Arc::downgrade(session))
            && self.fs_dirs.get(&(tab.fs_key.clone(), path.to_owned()))
                .is_some_and(|current| rows.ptr_eq(&Arc::downgrade(current)))
    }

    pub fn visible_entries_for_tab(&self, tab: &SftpTabState, dir_path: &str) -> Vec<ListedEntry> {
        let key = (tab.fs_key.clone(), absolute_sftp_path(dir_path));
        let Some(listing) = self.fs_dirs.get(&key) else {
            return Vec::new();
        };
        let query = tab.name_filter_term();
        let mut rows: Vec<_> = listing
            .iter()
            .enumerate()
            .filter(|(_, entry)| self.include_entry(tab, dir_path, entry, &query))
            .map(|(index, _)| ListedEntry {
                listing: listing.clone(),
                index,
            })
            .collect();
        sort_entries(
            &mut rows,
            tab.sort_field,
            tab.sort_order,
            self.directories_first,
        );
        rows
    }

    pub(super) fn include_entry(
        &self,
        tab: &SftpTabState,
        dir: &str,
        entry: &SftpFileEntry,
        query: &str,
    ) -> bool {
        entry.name != ".."
            && (tab.show_hidden || !entry.is_hidden())
            && (query.is_empty() || self.entry_matches_filter(tab, entry, dir, query))
    }
}

impl SftpWorkspaceState {
    /// Like sftpTreeSelectionStore.setVisibleItems, permanently drop hidden
    /// selections. Re-expanding a directory must not silently select its children.
    pub(crate) fn retain_visible_tree_selection(&mut self, side: SftpPaneSide) {
        let Some(tab) = self.pane(side).active_tab() else { return };
        if tab.view_mode != SftpViewMode::Tree || tab.selected_tree_paths.is_empty() {
            return;
        }
        let visible: HashSet<_> = self.selected_paths(side).into_iter().collect();
        let Some(tab) = self.pane_mut(side).active_tab_mut() else { return };
        tab.retain_tree_paths(&visible);
    }

}

impl SftpTabState {
    pub(super) fn retain_tree_paths(&mut self, visible: &HashSet<String>) {
        self.selected_tree_paths.retain(|path| visible.contains(path));
        if self.tree_last_click.as_ref().is_some_and(|path| !visible.contains(path)) {
            self.tree_last_click = None;
        }
        if self.last_selected_tree_path.as_ref().is_some_and(|p| !visible.contains(p)) {
            self.last_selected_tree_path = self.selected_tree_paths.last().cloned();
        }
        if self.keyboard_focus.as_ref().is_some_and(|p| !visible.contains(p)) {
            self.keyboard_focus = None;
        }
    }
}
