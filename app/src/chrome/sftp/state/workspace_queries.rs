use super::*;

impl SftpWorkspaceState {
    pub fn with_hidden_files(default_show_hidden: bool) -> Self {
        let mut state = Self::unmounted(default_show_hidden);
        state.connect_initial_local_if_empty();
        state
    }

    // useSftpConnections only runs its default local connection once, when the
    // standalone view is mounted and its left side is empty. A Vault host
    // request can supply a local tab before that first empty state.
    pub(crate) fn connect_initial_local_if_empty(&mut self) {
        if self.initial_local_connected || !self.left.tabs.is_empty() {
            return;
        }
        self.initial_local_connected = true;
        let tab = make_tab("sftp-left-local", "Local", true, None, LOCAL_FS_KEY,
                           &default_local_home_path(), self.default_show_hidden);
        self.left.active_tab_id = tab.id.clone();
        self.left.tabs.push(self.display.initialize(tab));
        self.refresh_bookmarks();
    }

    pub(crate) fn unmounted(default_show_hidden: bool) -> Self {
        Self {
            default_show_hidden,
            display: Default::default(),
            column_visibility: super::super::column_layout::DEFAULT_SFTP_COLUMN_VISIBILITY,
            focused_side: SftpPaneSide::Left,
            split_ratio: 0.5,
            magnified_side: None,
            left: SftpPaneState {
                strip: Default::default(), column_press: Default::default(),
                side: SftpPaneSide::Left,
                active_tab_id: String::new(),
                tabs: Vec::new(),
                bookmarks: Vec::new(),
            },
            sidebar: SftpPaneState { strip: Default::default(), column_press: Default::default(), side:SftpPaneSide::Sidebar, active_tab_id:String::new(), tabs:vec![], bookmarks:vec![] },
            right: SftpPaneState {
                strip: Default::default(), column_press: Default::default(),
                side: SftpPaneSide::Right,
                active_tab_id: String::new(),
                tabs: Vec::new(),
                bookmarks: Vec::new(),
            },
            transfers: Vec::new(),
            transfer_center: SftpTransferCenter::new(6),
            transfer_queue_height: SFTP_TRANSFER_QUEUE_DEFAULT_HEIGHT,
            transfer_queue_collapsed: false,
            transfer_filter: SftpTransferFilter::All,
            close_pause: None,
            user_paused: Default::default(),
            collapsed_transfer_parents: Default::default(),
            transfer_scroll: gpui_kit::ScrollHandle::new(),
            sidebar_transfer_scroll: gpui_kit::ScrollHandle::new(),
            transfer_child_name_width: SFTP_TRANSFER_CHILD_NAME_DEFAULT_W,
            active_popover: None,
            file_menu_focus: None,
            file_menu_scroll: gpui_kit::ScrollHandle::new(),
            file_menu_position: Default::default(),
            active_modal: None,
            host_picker_queries: Default::default(),
            host_picker_selected_index: Cell::new(0),
            host_picker_scroll: gpui_kit::ScrollHandle::new(),
            host_picker_scrolled_to: Cell::new(usize::MAX),
            host_picker_keyboard_nav: Cell::new(true),
            bookmark_menu: Default::default(),
            directories_first: true,
            local_bookmarks: Vec::new(),
            global_bookmarks: Vec::new(),
            host_bookmarks: BTreeMap::new(),
            clipboard: None,
            credential_prompts: Default::default(),
            host_key_prompts: Default::default(),
            live_conflicts: Default::default(),
            chmod_octal_input: String::new(),
            pending_chmod_save: None,
            status_banner: None,
            transfer_refreshes: HashMap::new(),
            typeahead: None,
            initial_local_connected: false,
            next_seq: 1,
            browse_reconnect: Default::default(),
            fs_dirs: Default::default(),
            fs_contents: BTreeMap::new(),
        }
    }
}


impl SftpWorkspaceState {
    pub fn pane(&self, side: SftpPaneSide) -> &SftpPaneState {
        match side {
            SftpPaneSide::Left => &self.left,
            SftpPaneSide::Right => &self.right,
            SftpPaneSide::Sidebar => &self.sidebar,
        }
    }

    pub(super) fn reset_host_picker_cursor(&self) {
        self.host_picker_selected_index.set(0);
        self.host_picker_scrolled_to.set(usize::MAX);
        self.host_picker_keyboard_nav.set(true);
    }

    pub(in crate::chrome::sftp) fn host_picker_query(&self, side: SftpPaneSide, entry: HostPickerEntry) -> &str {
        self.host_picker_queries
            .get(&(side, entry))
            .map_or("", String::as_str)
    }

    pub fn visible_modal(&self) -> Option<&SftpModalState> {
        let host_key = self.host_key_prompts.iter().find(|p| !p.reply.is_closed()).map(|p| &p.modal);
        let credential=self.credential_prompts.iter().find(|p|!super::super::credentials::closed(&p.reply)).map(|p|&p.modal);
        let host_key=host_key.or(credential);
        let conflict = self.foreground_transfer_conflict().map(|(_, conflict)| &conflict.modal);
        if self.move_dialog_busy() { host_key.or(conflict).or(self.active_modal.as_ref()) }
        else { host_key.or(self.active_modal.as_ref()).or(conflict) }
    }

    pub(super) fn move_dialog_busy(&self) -> bool {
        matches!(self.active_modal.as_ref(), Some(SftpModalState::MoveCopy { mutation, .. }) if mutation.busy)
    }

    pub(super) fn foreground_transfer_conflict(&self) -> Option<(usize, &PendingTransferConflict)> {
        self.live_conflicts.iter().enumerate().find(|(_, conflict)| !conflict.reply.is_closed())
    }

    pub(super) fn resolve_pending_transfer_conflict(
        &mut self,
        index: usize,
        resolution: SftpConflictResolution,
        apply_to_all: bool,
    ) {
        let Some(pending) = self.live_conflicts.remove(index) else { return };
        let row_id = pending.inline_item().map(|item| item.transfer_id.as_str());
        let next = row_id.and_then(|id| self.live_conflicts.iter()
            .filter_map(PendingTransferConflict::inline_item)
            .find(|item| item.transfer_id == id).cloned()).map(std::sync::Arc::new);
        if pending.reply.try_send((resolution, apply_to_all)).is_ok() {
            if let Some(row) = row_id.and_then(|id| self.transfers.iter_mut().find(|row| row.id == id)) {
                row.details.prompt = next;
                if row.details.prompt.is_some() { return; }
                row.status = match resolution {
                    SftpConflictResolution::Stop | SftpConflictResolution::Skip => SftpTransferStatus::Cancelled,
                    _ => SftpTransferStatus::Queued,
                };
            }
        }
    }

    pub fn request_transfer_conflict(&mut self, item: SftpConflictItem, reply: async_channel::Sender<(SftpConflictResolution,bool)>) {
        if reply.is_closed() { return; }
        self.live_conflicts.retain(|conflict| !conflict.reply.is_closed());
        match self.transfers.iter_mut().find(|row| row.id == item.transfer_id) {
            Some(row) => {
                row.status = SftpTransferStatus::Attention;
                row.details.is_directory = item.is_directory;
                row.speed_bytes_per_sec = 0;
                row.error = None;
            }
            None => self.transfers.insert(
                0,
                SftpTransferItem {
                    id: item.transfer_id.clone(),
                    file_name: item.file_name.clone(),
                    source_path: item.source_path.clone(),
                    target_path: item.target_path.clone(),
                    source_label: String::new(),
                    target_label: String::new(),
                    direction: match (item.source_fs_key == LOCAL_FS_KEY, item.target_fs_key == LOCAL_FS_KEY) {
                        (true, true) => SftpTransferDirection::LocalCopy,
                        (true, false) => SftpTransferDirection::Upload,
                        (false, true) => SftpTransferDirection::Download,
                        (false, false) => SftpTransferDirection::RemoteToRemote,
                    },
                    status: SftpTransferStatus::Attention,
                    total_bytes: item.new_size,
                    transferred_bytes: 0,
                    speed_bytes_per_sec: 0,
                    details: TransferDetails { is_directory: item.is_directory, ..Default::default() },
                    error: None,
                },
            ),
        }
        if !self.live_conflicts.iter().any(|pending| {
            pending.inline_item().is_some_and(|i| i.transfer_id == item.transfer_id)
        }) {
            if let Some(row) = self.transfers.iter_mut().find(|r| r.id == item.transfer_id) {
                row.details.prompt = Some(std::sync::Arc::new(item.clone()));
            }
        }
        self.live_conflicts.push_back(PendingTransferConflict {
            modal: SftpModalState::Conflict { items: vec![item], apply_to_all: false },
            reply,
            inline: true,
        });
    }

    pub(in crate::chrome::sftp) fn inline_conflicts(&self) -> impl Iterator<Item = &SftpConflictItem> {
        self.live_conflicts.iter().filter_map(PendingTransferConflict::inline_item)
            .chain(self.transfers.iter().filter(|row| row.details.peer_window.is_some())
                .filter_map(|row| row.details.prompt.as_deref()))
    }

    pub fn conflict_prompt(&self, id: &str) -> Option<&std::sync::Arc<SftpConflictItem>> {
        self.transfers.iter().find(|row| row.id == id)?.details.prompt.as_ref()
    }

    pub fn current_conflict_action(&self, action: SftpAction) -> Option<SftpAction> {
        let SftpAction::ForConflict(prompt, inner) = action else { return Some(action) };
        let id = &prompt.transfer_id;
        if !std::sync::Arc::ptr_eq(self.conflict_prompt(id)?, &prompt) || self.inline_conflict(id).is_none() {
            return None;
        }
        match inner.as_ref() {
            SftpAction::ResolveTransferConflict { id: target, .. } if target == id => Some(*inner),
            SftpAction::ToggleConflictApplyAll | SftpAction::ResolveConflict(_) | SftpAction::CloseModal
                if matches!(self.visible_modal(), Some(SftpModalState::Conflict { items, .. })
                    if items.first() == Some(prompt.as_ref())) => Some(*inner),
            _ => None,
        }
    }

    // Match inline_conflict's first pending prompt, even for repeated transfer ids.
    pub(in crate::chrome::sftp) fn conflict_index(&self) -> HashMap<&str, &SftpConflictItem> {
        let mut index = HashMap::new();
        for item in self.inline_conflicts() {
            index.entry(item.transfer_id.as_str()).or_insert(item);
        }
        index
    }

    pub fn inline_conflict(&self, id: &str) -> Option<&SftpConflictItem> {
        self.inline_conflicts().find(|item| item.transfer_id == id)
    }

    pub fn load_host_bookmarks(&mut self, hosts: &[netcatty_domain::models::Host]) {
        self.host_bookmarks = hosts.iter().filter_map(|host| {
            Some((host.id.clone(), host.sftp_bookmarks.as_ref()?.iter().map(|b| SftpBookmark {
                id: b.id.clone(), label: b.label.clone(), path: b.path.clone(), global: false,
            }).collect()))
        }).collect();
        self.refresh_bookmarks();
    }

    pub fn global_bookmarks_to_domain(&self) -> Vec<netcatty_domain::models::SftpBookmark> {
        self.global_bookmarks
            .iter()
            .map(|b| netcatty_domain::models::SftpBookmark {
                id: b.id.clone(),
                path: b.path.clone(),
                label: b.label.clone(),
                global: Some(true),
            })
            .collect()
    }

    pub fn sync_global_bookmarks_from_domain(
        &mut self,
        bookmarks: &[netcatty_domain::models::SftpBookmark],
    ) {
        let next: Vec<SftpBookmark> = bookmarks
            .iter()
            .map(|b| SftpBookmark {
                id: b.id.clone(),
                label: b.label.clone(),
                path: b.path.clone(),
                global: true,
            })
            .collect();
        if self.global_bookmarks == next {
            return;
        }
        self.global_bookmarks = next;
        self.refresh_bookmarks();
    }

    pub(crate) fn refresh_bookmarks(&mut self) {
        for pane in [&mut self.left, &mut self.right, &mut self.sidebar] {
            pane.load_bookmarks(&self.global_bookmarks, &self.local_bookmarks, &self.host_bookmarks);
        }
    }

    // Terminal browsers switch outside the dual-pane reducer. A replacement
    // browser can reuse the terminal ID and even the old host's bookmark IDs.
    pub(crate) fn refresh_sidebar_bookmarks(&mut self) {
        if self.active_popover == Some(SftpPopover::Bookmarks(SftpPaneSide::Sidebar)) {
            self.active_popover = None;
            self.bookmark_menu = BookmarkMenu::Browse;
        }
        if matches!(self.active_modal, Some(SftpModalState::BookmarkRemoval {
            side: SftpPaneSide::Sidebar, ..
        })) {
            self.active_modal = None;
        }
        self.sidebar.load_bookmarks(&self.global_bookmarks, &self.local_bookmarks, &self.host_bookmarks);
    }

    /// Tabs retain their ID when dragged to the opposite pane while a listing
    /// or connection is pending. Never route such callbacks to a sidebar tab.
    pub(crate) fn request_tab_mut(&mut self, side: SftpPaneSide, id: &str) -> Option<&mut SftpTabState> {
        if side == SftpPaneSide::Sidebar {
            self.sidebar.tabs.iter_mut().find(|tab| tab.id == id)
        } else {
            self.left.tabs.iter_mut().chain(&mut self.right.tabs).find(|tab| tab.id == id)
        }
    }

    pub fn pane_mut(&mut self, side: SftpPaneSide) -> &mut SftpPaneState {
        match side {
            SftpPaneSide::Left => &mut self.left,
            SftpPaneSide::Right => &mut self.right,
            SftpPaneSide::Sidebar => &mut self.sidebar,
        }
    }

    /// Return all entries in `(fs_key, dir_path)` (empty slice if unseeded).
    pub fn raw_entries(&self, fs_key: &str, dir_path: &str) -> &[SftpFileEntry] {
        let key = (fs_key.to_string(), absolute_sftp_path(dir_path));
        self.fs_dirs.get(&key).map(|rows| rows.as_slice()).unwrap_or(&[])
    }

    pub fn set_verified_permissions(&mut self, fs_key: &str, directory: &str, name: &str, mode: u16) {
        let key = (fs_key.to_owned(), absolute_sftp_path(directory));
        if let Some(row) = self.fs_dirs.get_mut(&key).and_then(|rows| Arc::make_mut(rows).iter_mut().find(|row| row.name == name)) {
            row.mode = mode;
        }
    }

    /// Replace cached entries for `(fs_key, dir_path)` from a live local/SFTP listing.
    pub fn set_directory_entries(
        &mut self,
        fs_key: &str,
        dir_path: &str,
        entries: impl Into<Arc<Vec<SftpFileEntry>>>,
    ) {
        let entries = entries.into();
        let key = (fs_key.to_string(), absolute_sftp_path(dir_path));
        let separator = path_separator(&key.1);
        // A refreshed listing can invalidate a Ctrl selection, including
        // descendants of a removed tree node. Keep the surviving click order.
        let mut listed = None;
        let mut filtered_trees = Vec::new();
        for pane in [&mut self.left, &mut self.right, &mut self.sidebar] {
            for (index, tab) in pane.tabs.iter_mut().enumerate() {
                if tab.fs_key != fs_key || (tab.selected_names.is_empty() && tab.selected_tree_paths.is_empty()) {
                    continue;
                }
                if tab.current_path != key.1 && (tab.selected_tree_paths.is_empty()
                    || !key.1.strip_prefix(tab.current_path.trim_end_matches(separator)).is_some_and(|tail| tail.starts_with(separator))) {
                    continue;
                }
                if tab.view_mode == SftpViewMode::Tree && !tab.filter_query.is_empty()
                    && !tab.selected_tree_paths.is_empty()
                    && (tab.current_path == key.1 || tab.expanded_tree_paths.contains(&key.1))
                {
                    filtered_trees.push((pane.side, index));
                }
                let names = listed.get_or_insert_with(|| entries.iter()
                    .map(|entry| entry.name.as_str()).collect::<HashSet<_>>());
                if tab.current_path == key.1 {
                    tab.selected_names.retain(|name| names.contains(name.as_str()));
                    if tab.selected_names.is_empty() { tab.list_mouse_anchor = None; }
                }
                tab.selected_tree_paths.retain(|path| {
                    path.strip_prefix(key.1.trim_end_matches(separator))
                        .and_then(|tail| tail.strip_prefix(separator))
                        .and_then(|tail| tail.split(separator).next())
                        .is_none_or(|child| names.contains(child))
                });
                if tab.selected_tree_paths.is_empty() { tab.tree_last_click = None; }
                let (selection, anchor) = if tab.view_mode == SftpViewMode::Tree {
                    (&tab.selected_tree_paths, &mut tab.last_selected_tree_path)
                } else {
                    (&tab.selected_names, &mut tab.last_selected_name)
                };
                if anchor.as_ref().is_some_and(|value| !selection.contains(value)) {
                    *anchor = selection.last().cloned();
                }
                if tab.keyboard_focus.as_ref().is_some_and(|value| !selection.contains(value)) {
                    tab.keyboard_focus = None;
                }
            }
        }
        // A list crossing the virtualization threshold switches scroll handles.
        // Repeated listings in the same mode must preserve the user's scroll.
        let switches_list = |side| {
            let Some(tab) = self.pane(side).active_tab() else { return false };
            if tab.view_mode != SftpViewMode::List || tab.selected_names.len() != 1
                || tab.fs_key != fs_key || tab.current_path != key.1 {
                return false;
            }
            let query = tab.name_filter_term();
            let virtualized = |rows: &[SftpFileEntry]| {
                // The parent is part of the displayed list even during a
                // refresh. Count it on both sides of the virtualization boundary.
                let parent = usize::from(tab.can_go_up());
                rows.iter().filter(|row| self.include_entry(tab, &key.1, row, &query))
                    .nth(50 - parent).is_some()
            };
            virtualized(self.raw_entries(fs_key, &key.1)) != virtualized(&entries)
        };
        let changed = [SftpPaneSide::Left, SftpPaneSide::Right]
            .map(|side| (side, switches_list(side)));
        self.fs_dirs.shift_remove(&key);
        self.fs_dirs.insert(key, entries);
        // A child update can hide a selected ancestor in another tab.
        for (side, index) in filtered_trees {
            let visible = self.selected_paths_for_tab(&self.pane(side).tabs[index]);
            self.pane_mut(side).tabs[index].retain_tree_paths(&visible.into_iter().collect());
        }
        self.clear_browse_reconnect_for_fs(fs_key);
        for (side, changed) in changed {
            if changed { self.reveal_single_selection(side); }
        }
        self.trim_directory_history(true);
    }

    // Only bound history. A live tab, expanded tree or rollback after a failed
    // navigation must never lose its listing. The latest reply may be installed
    // just before its tab switches to the new path.
    pub(super) fn trim_directory_history(&mut self, keep_latest: bool) {
        const MAX_DIRECTORIES: usize = 48;
        const MAX_ROWS: usize = 12_000;
        if self.fs_dirs.len() <= MAX_DIRECTORIES
            && self.fs_dirs.values().map(|rows| rows.len()).sum::<usize>() <= MAX_ROWS
        {
            return;
        }
        let mut pinned = HashSet::new();
        for tab in [&self.left, &self.right, &self.sidebar].into_iter().flat_map(|p| &p.tabs) {
            let key = tab.fs_key.as_str();
            pinned.insert((key, tab.current_path.as_str()));
            if let Some(origin) = &tab.before_navigation {
                pinned.insert((key, origin.path.as_str()));
            }
            for path in tab.expanded_tree_paths.iter().chain(&tab.loading_tree_paths) {
                pinned.insert((key, path.as_str()));
            }
        }
        let mut remaining = MAX_ROWS;
        let mut slots = MAX_DIRECTORIES;
        let mut keep = vec![true; self.fs_dirs.len()];
        for (index, ((key, path), rows)) in self.fs_dirs.iter().enumerate().rev() {
            if (keep_latest && index + 1 == keep.len()) || pinned.contains(&(key.as_str(), path.as_str())) {
                continue;
            }
            if slots == 0 || rows.len() > remaining {
                keep[index] = false;
            } else {
                slots -= 1;
                remaining -= rows.len();
            }
        }
        let mut keep = keep.into_iter();
        self.fs_dirs.retain(|_, _| keep.next().unwrap());
        for pane in [&mut self.left, &mut self.right, &mut self.sidebar] {
            for tab in &mut pane.tabs {
                tab.tree_cache.retain(|path, _| {
                    self.fs_dirs.contains_key(&(tab.fs_key.clone(), path.clone()))
                });
            }
        }
    }

    pub(crate) fn forget_directory_cache(&mut self,fs_key:&str) {
        self.fs_dirs.retain(|(key,_),_|key!=fs_key);
        self.fs_contents.retain(|(key,_),_|key!=fs_key);
    }

    /// Paths shown by the official breadcrumb editor, in listing order, before quick paths.
    pub fn path_suggestions(&self, tab: &SftpTabState) -> Vec<(String, bool)> {
        let query = trim_path_input(&tab.path_input).to_lowercase();
        let mut suggestions = Vec::new();
        // Navigation suggestions are independent of the file-list filter and sort.
        for entry in self.raw_entries(&tab.fs_key, &tab.current_path) {
            if entry.name == ".." || (!tab.show_hidden && entry.is_hidden()) || !entry.is_navigable_dir() {
                continue;
            }
            let path = join_posix_path(&tab.current_path, &entry.name);
            if query.is_empty() || path.to_lowercase().contains(&query) || entry.name.to_lowercase().contains(&query) {
                suggestions.push((path, true));
                if suggestions.len() == 8 { return suggestions; }
            }
        }
        for path in ["/home", "/var", "/etc", "/tmp", "/usr", "/opt", "/root"] {
            if path.contains(&query) && !suggestions.iter().any(|(folder, _)| folder == path) {
                suggestions.push((path.to_string(), false));
                if suggestions.len() == 8 { break; }
            }
        }
        suggestions
    }

    pub(in crate::chrome::sftp) fn filtered_entries<'a>(
        &'a self,
        tab: &'a SftpTabState,
        dir_path: &'a str,
    ) -> impl Iterator<Item = &'a SftpFileEntry> {
        let query = tab.name_filter_term();
        self.raw_entries(&tab.fs_key, dir_path)
            .iter()
            .filter(move |entry| self.include_entry(tab, dir_path, entry, &query))
    }

    pub(super) fn entry_matches_filter(
        &self,
        tab: &SftpTabState,
        entry: &SftpFileEntry,
        parent: &str,
        query: &str,
    ) -> bool {
        if entry.name.to_lowercase().contains(query) {
            return true;
        }
        if tab.view_mode != SftpViewMode::Tree || !entry.is_navigable_dir() {
            return false;
        }
        let mut folders = vec![join_posix_path(parent, &entry.name)];
        while let Some(path) = folders.pop() {
            if !tab.expanded_tree_paths.contains(&path)
                || tab.loading_tree_paths.contains(&path)
                || tab.error_tree_paths.contains(&path)
            {
                continue;
            }
            for child in self.raw_entries(&tab.fs_key, &path) {
                if child.name == ".." || (!tab.show_hidden && child.is_hidden()) {
                    continue;
                }
                if child.name.to_lowercase().contains(query) {
                    return true;
                }
                if child.is_navigable_dir() {
                    folders.push(join_posix_path(&path, &child.name));
                }
            }
        }
        false
    }

    pub fn visible_rows(&self, tab: &SftpTabState) -> Vec<(ListedEntry, usize, Arc<str>)> {
        // A cached child hidden behind a loading or error row must not become
        // a keyboard, drag or bulk action target.
        self.visible_tree_rows(tab)
            .into_iter()
            .filter_map(|row| match row {
                SftpVisibleRow::Entry { entry, depth, parent_dir } => Some((entry, depth, parent_dir)),
                SftpVisibleRow::TreeLoading { .. } | SftpVisibleRow::TreeError { .. } => None,
            })
            .collect()
    }


    /// Build flat display rows for tree & list rendering, including inline
    /// `Loading...` and `Failed to load directory` rows under expanded tree folders
    /// (`useSftpPaneTreeRows.tsx:42-59`, `sftp-819`, `sftp-820`).
    pub fn visible_tree_rows(&self, tab: &SftpTabState) -> Vec<SftpVisibleRow> {
        let mut rows = Vec::new();
        // useSftpPaneFiles keeps ".." above a cached list. Dropping it during
        // refresh shifts every row and swaps scroll handles at 50 children.
        // Preserve the initial connection spinner and full-page error.
        let show_parent = tab.can_go_up() && ((!tab.loading && tab.error.is_none())
            || (tab.view_mode == SftpViewMode::List
                && !self.raw_entries(&tab.fs_key, &tab.current_path).is_empty()));
        if show_parent {
            let parent = SftpFileEntry {
                name: "..".into(),
                kind: SftpEntryKind::Directory,
                size: 0,
                modified_ts: 0,
                modified_label: "--".into(),
                mode: 0,
                owner: String::new(),
                group: String::new(),
                symlink_target: None,
                hidden: false,
                symlink_is_dir: false,
            };
            rows.push(SftpVisibleRow::Entry {
                entry: ListedEntry::parent(parent),
                depth: 0,
                parent_dir: Arc::from(tab.current_path.as_str()),
            });
        }
        let mut stack = vec![(
            self.visible_entries_for_tab(tab, &tab.current_path)
                .into_iter(),
            Arc::<str>::from(tab.current_path.as_str()),
        )];
        while !stack.is_empty() {
            let depth = stack.len() - 1;
            let (entries, dir) = stack.last_mut().unwrap();
            let Some(entry) = entries.next() else {
                stack.pop();
                continue;
            };
            let expanded_path = (tab.view_mode == SftpViewMode::Tree && entry.is_navigable_dir())
                .then(|| join_posix_path(dir, &entry.name))
                .filter(|path| tab.expanded_tree_paths.contains(path));
            rows.push(SftpVisibleRow::Entry {
                entry,
                depth,
                parent_dir: dir.clone(),
            });
            if let Some(path) = expanded_path {
                if tab.loading_tree_paths.contains(&path) {
                    rows.push(SftpVisibleRow::TreeLoading {
                        parent_path: path,
                        depth: depth + 1,
                    });
                } else if tab.error_tree_paths.contains(&path) {
                    rows.push(SftpVisibleRow::TreeError {
                        parent_path: path,
                        depth: depth + 1,
                    });
                } else {
                    stack.push((self.visible_entries_for_tab(tab, &path).into_iter(), Arc::from(path)));
                }
            }
        }
        rows
    }

    pub(super) fn reveal_single_selection(&self, side: SftpPaneSide) {
        let Some(tab) = self.pane(side).active_tab() else { return };
        let tree = tab.view_mode == SftpViewMode::Tree;
        let selected = if tree { &tab.selected_tree_paths } else { &tab.selected_names };
        if selected.len() != 1 { return; }

        // Match file_body's physical indices and virtualization threshold.
        // Loading and error rows occupy space but are never selectable.
        let rows = self.visible_tree_rows(tab);
        if let Some(index) = rows.iter().position(|row| {
            let SftpVisibleRow::Entry { entry, parent_dir, .. } = row else { return false };
            if tree {
                selected.contains(&join_posix_path(parent_dir, &entry.name))
            } else {
                selected.contains(&entry.name)
            }
        }) {
            tab.reveal_row(index, rows.len());
        }
    }

    /// Context actions and tree drags iterate the selection Set in insertion
    /// order. Only list drags intentionally scan the displayed rows in order.
    pub(crate) fn action_paths(&self, side: SftpPaneSide) -> Vec<String> {
        let Some(tab) = self.pane(side).active_tab() else { return Vec::new() };
        self.action_paths_for_tab(tab)
    }

    pub(in crate::chrome::sftp) fn action_paths_for_tab(&self, tab: &SftpTabState) -> Vec<String> {
        let mut paths = self.selected_paths_for_tab(tab);
        paths.sort_by_cached_key(|path| {
            if tab.view_mode == SftpViewMode::Tree {
                tab.selected_tree_paths.get_index_of(path)
            } else {
                path_leaf(path).and_then(|name| tab.selected_names.get_index_of(name))
            }
        });
        paths
    }

    /// A local tree's Download menu acts on the clicked file alone. Keep
    /// the entire list selection so the downloader can report skipped folders.
    pub(in crate::chrome::sftp) fn menu_download_paths(
        &self,
        side: SftpPaneSide,
        target: &str,
        paths: &[String],
    ) -> Vec<String> {
        if self.pane(side).active_tab().is_some_and(|tab| {
            tab.is_local && tab.view_mode == SftpViewMode::Tree
        }) {
            vec![target.to_owned()]
        } else {
            paths.to_vec()
        }
    }

    pub fn selected_paths(&self, side: SftpPaneSide) -> Vec<String> {
        let Some(tab) = self.pane(side).active_tab() else {
            return Vec::new();
        };
        self.selected_paths_for_tab(tab)
    }

    pub(in crate::chrome::sftp) fn selected_paths_for_tab(&self, tab: &SftpTabState) -> Vec<String> {
        let empty = if tab.view_mode == SftpViewMode::Tree {
            tab.selected_tree_paths.is_empty()
        } else {
            tab.selected_names.is_empty()
        };
        if empty {
            return Vec::new();
        }
        self.visible_rows(tab)
            .into_iter()
            .filter_map(|(entry, _, dir)| {
                let path = join_posix_path(&dir, &entry.name);
                let selected = if tab.view_mode == SftpViewMode::Tree {
                    tab.selected_tree_paths.contains(&path)
                } else {
                    tab.selected_names.contains(&entry.name)
                };
                (selected && entry.name != "..").then_some(path)
            })
            .collect()
    }

    pub(in crate::chrome::sftp) fn sidebar_transfers(&self, key: &str) -> Vec<&SftpTransferItem> {
        let key = key.split_once("#drop=").map_or(key, |(base, _)| base);
        let matches = |endpoint: &str| {
            endpoint == key || endpoint.strip_prefix(key).is_some_and(|suffix| suffix.starts_with("#drop="))
        };
        let conflicts = self.conflict_index();
        self.transfers.iter().filter(|row| {
            if row.details.parent_id.is_some() || row.details.peer_window.is_some() {
                return false;
            }
            let conflict = conflicts.get(row.id.as_str()).copied();
            let source = conflict.map_or(row.source_label.as_str(), |c| c.source_fs_key.as_str());
            let target = conflict.map_or_else(
                || row.details.target_connection_id.as_deref().unwrap_or(&row.target_label),
                |c| c.target_fs_key.as_str(),
            );
            if key == LOCAL_FS_KEY {
                return matches!(source, "Local" | LOCAL_FS_KEY) && matches(target);
            }
            matches(source) || matches(target)
        }).collect()
    }

    /// Electron removes completed/cancelled children of failed directories.
    /// Their GPUI journal entries are also the retry manifest, so dismiss the
    /// rows without discarding the evidence needed to skip completed files.
    pub(crate) fn failed_folder_settled_ids(&self, sidebar: Option<&str>) -> HashSet<String> {
        let failed = |row: &&SftpTransferItem| row.status == SftpTransferStatus::Failed;
        let parents: HashSet<String> = match sidebar {
            Some(key) => self.sidebar_transfers(key).into_iter()
                .filter(failed).map(|row| row.id.clone()).collect(),
            None => self.transfers.iter()
                .filter(|t| t.details.parent_id.is_none() && t.in_main_queue())
                .filter(failed).map(|row| row.id.clone()).collect(),
        };
        if parents.is_empty() { return parents; }
        self.transfers.iter()
            .filter(|row| !row.details.dismissed_child
                && matches!(row.status, SftpTransferStatus::Completed | SftpTransferStatus::Cancelled)
                && row.details.parent_id.as_ref().is_some_and(|id| parents.contains(id)))
            .map(|row| row.id.clone()).collect()
    }

    pub(super) fn clear_failed_folder_children(&mut self, sidebar: Option<&str>) {
        let ids = self.failed_folder_settled_ids(sidebar);
        if ids.is_empty() { return; }
        for row in &mut self.transfers {
            if ids.contains(&row.id) {
                row.details.dismissed_child = true;
            }
        }
    }

    pub fn sidebar_completed_ids(&self, key: &str) -> HashSet<String> {
        let parents: HashSet<_> = self.sidebar_transfers(key).into_iter()
            .filter(|row| matches!(row.status, SftpTransferStatus::Completed | SftpTransferStatus::Cancelled))
            .map(|row| row.id.as_str()).collect();
        self.transfers.iter()
            .filter(|row| parents.contains(row.details.parent_id.as_deref().unwrap_or(&row.id)))
            .map(|row| row.id.clone()).collect()
    }

    /// Header count of the bottom queue: top-level rows that are queued or transferring.
    /// Paused, interrupted and attention rows and every child row are excluded
    /// (`useSftpTransfers.ts:2279`, `SftpTransferQueue.tsx:218`).
    pub fn queue_active_count(&self) -> usize {
        self.transfers
            .iter()
            .filter(|t| t.details.parent_id.is_none() && t.in_main_queue())
            .filter(|t| t.status.counts_as_active())
            .count()
    }

    pub(in crate::chrome::sftp) fn transfer_children_expanded(&self, parent_id: &str) -> bool {
        !self.collapsed_transfer_parents.borrow().contains(parent_id)
    }

    pub(super) fn queue_retry(&mut self, id: &str, restart: bool) {
        let Some(row) = self.transfers.iter_mut().find(|row| row.id == id && row.can_retry()) else {
            return;
        };
        row.status = SftpTransferStatus::Queued;
        row.speed_bytes_per_sec = 0;
        row.error = None;
        row.details.dismissed_child = false;
        row.details.phase = None;
        if restart {
            row.transferred_bytes = 0;
            row.details.checkpoint_bytes = None;
            row.details.warning = None;
            row.details.reconnect_required |= row.details.restored;
        }
        self.transfer_center.update(id, |task| {
            task.status = TransferTaskStatus::Queued;
            task.speed = 0;
            task.error = None;
            task.end_time = None;
            task.phase = None;
            if restart {
                task.transferred_bytes = 0;
                task.checkpoint_bytes = None;
                task.source_last_modified = None;
                task.warning = None;
                task.reconnect_required = Some(row.details.reconnect_required);
            }
        });
    }

    pub(crate) fn forget_transfers(&mut self, ids: &HashSet<String>) {
        self.transfers.retain(|t| !ids.contains(&t.id));
        self.user_paused.retain(|id| !ids.contains(id));
        self.collapsed_transfer_parents.get_mut().retain(|id| !ids.contains(id));
        self.transfer_center.dismiss_many(ids);
    }

    pub fn completed_transfer_ids(&self) -> HashSet<String> {
        let completed: HashSet<_> = self.transfers.iter()
            .filter(|t| t.details.parent_id.is_none() && t.in_main_queue())
            .filter(|t| matches!(t.status, SftpTransferStatus::Completed | SftpTransferStatus::Cancelled))
            .map(|t| t.id.as_str()).collect();
        // Removing a terminal folder retires all its children, even if a
        // child failed before the remaining work was cancelled.
        self.transfers.iter()
            .filter(|t| completed.contains(t.details.parent_id.as_deref().unwrap_or(&t.id)))
            .map(|t| t.id.clone()).collect()
    }

    pub fn active_transfers_count(&self) -> usize {
        self.transfers
            .iter()
            .filter(|t| t.details.peer_window.is_none() && t.details.parent_id.is_none() && t.status.is_in_flight())
            .count()
    }

    pub fn file_content(&self, fs_key: &str, full_path: &str) -> String {
        let key = (fs_key.to_string(), absolute_sftp_path(full_path));
        self.fs_contents.get(&key).cloned().unwrap_or_default()
    }

    pub(super) fn next_id(&mut self, prefix: &str) -> String {
        self.next_seq += 1;
        format!("{prefix}-{}", self.next_seq)
    }

    pub(crate) fn reusable_left_local(&self) -> Option<&SftpTabState> {
        self.left.tabs.iter().find(|tab| tab.is_local && tab.connection_status.reusable())
    }

    /// Select a local-left / host-right pair while preserving other live tabs.
    /// Returns whether the right-hand tab needs an actual SSH connection.
    pub fn select_dual_pane_host(&mut self, host: &HostEntry, endpoint: &str) -> bool {
        self.active_popover = None;
        self.magnified_side = None;
        let local = self.reusable_left_local().map(|t| t.id.clone());
        if let Some(id) = local { self.left.active_tab_id = id; }
        else if let Some(tab) = self.left.tabs.iter_mut().find(|t|!t.connection_status.reusable()) {
            if let Some(cancel) = tab.connect_cancel.take() {
                cancel.cancel();
            }
            *tab = self.display.initialize(make_tab(&tab.id, "Local", true, None, LOCAL_FS_KEY, &default_local_home_path(), tab.show_hidden));
            self.left.active_tab_id = tab.id.clone();
        } else { self.apply(SftpAction::OpenLocalTab(SftpPaneSide::Left)); }
        self.focused_side = SftpPaneSide::Right;
        if let Some(tab) = self.right.tabs.iter().find(|t|t.host_id.as_deref() == Some(&host.id) && t.fs_key == endpoint && t.connection_status.reusable()) {
            self.right.active_tab_id = tab.id.clone();
            self.refresh_bookmarks();
            return false;
        }
        let idle = self.right.tabs.iter().position(|t|t.host_id.as_deref() == Some(&host.id) && !t.connection_status.reusable())
            .or_else(||self.right.tabs.iter().position(|t|!t.connection_status.reusable()));
        if let Some(index) = idle {
            if let Some(cancel) = self.right.tabs[index].connect_cancel.take() {
                cancel.cancel();
            }
            let id = self.right.tabs[index].id.clone();
            let tab = &mut self.right.tabs[index];
            // A failed reconnect still owns the last confirmed navigation stack.
            // Only keep it for the very same previously connected endpoint.
            if tab.host_id.as_deref() == Some(&host.id) && tab.fs_key == endpoint
                && tab.browse_source.as_ref().is_some_and(|source| source.key == endpoint)
            {
                tab.label.clone_from(&host.label);
            } else {
                *tab = self.display.initialize(make_tab(
                    &id, &host.label, false, Some(host.id.clone()), endpoint, "/", tab.show_hidden,
                ));
            }
            self.right.active_tab_id = id;
        } else {
            self.apply(SftpAction::OpenHostTab{side:SftpPaneSide::Right, host:host.clone()});
            if let Some(tab) = self.right.active_tab_mut() {
                tab.fs_key = endpoint.to_string();
            }
        }
        self.refresh_bookmarks();
        true
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn main_queue_clear_and_count_leave_other_transfer_owners_alone() {
    let mut state = SftpWorkspaceState::seeded_for_test();
    let mut main = state.transfers.remove(0);
    main.id = "main".into();
    main.details.owner_id = Some("main-sftp-view".into());
    main.status = SftpTransferStatus::Completed;
    let mut other = main.clone();
    other.id = "other".into();
    other.details.owner_id = Some("dedicated-resume".into());
    let mut child = other.clone();
    child.id = "child".into();
    child.details.parent_id = Some(other.id.clone());
    child.details.owner_id = None;
    let mut active = other.clone();
    active.id = "active".into();
    active.status = SftpTransferStatus::Active;
    active.details.owner_id = None;
    active.source_label = "host:alpha#sidebar=one".into();
    let mut failed_child = main.clone();
    failed_child.id = "failed-child".into();
    failed_child.status = SftpTransferStatus::Failed;
    failed_child.details.parent_id = Some(main.id.clone());
    main.status = SftpTransferStatus::Cancelled;
    state.user_paused.insert(main.id.clone());
    state.transfers = vec![main, other, child, active, failed_child];
    assert_eq!(state.queue_active_count(), 0);
    assert_eq!(state.completed_transfer_ids(), HashSet::from(["main".into(), "failed-child".into()]));
    state.apply(SftpAction::ClearCompletedTransfers);
    assert_eq!(state.transfers.len(), 3);
    assert!(!state.user_paused.contains("main"));
    assert!(state.transfers.iter().all(|t| t.id != "main" && t.id != "failed-child"));
}

impl SftpPaneState {
    fn load_bookmarks(
        &mut self,
        global: &[SftpBookmark],
        local: &[SftpBookmark],
        hosts: &BTreeMap<String, Vec<SftpBookmark>>,
    ) {
        // active_tab() falls back to the first tab while a new connection
        // has no browser yet. Do not expose another terminal's saved paths.
        let active = self.active_tab();
        if self.side == SftpPaneSide::Sidebar && active.is_none_or(|tab| tab.id != self.active_tab_id) {
            self.bookmarks.clear();
            return;
        }
        let scoped = active.and_then(|tab| {
            if tab.is_local {
                Some(local)
            } else {
                hosts.get(tab.host_id.as_ref()?).map(Vec::as_slice)
            }
        });
        self.bookmarks = global.iter().chain(scoped.unwrap_or_default()).cloned().collect();
    }
}
