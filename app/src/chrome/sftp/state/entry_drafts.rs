use super::*;

impl SftpWorkspaceState {
    pub(super) fn submit_entry_draft(&mut self, overwrite: bool) {
        // Electron only preflights the current directory. Cached children can
        // be stale, so rely on exclusive creation to detect nested collisions.
        let preflight = matches!(&self.active_modal,
            Some(SftpModalState::NewEntry { side, directory, tab_id, is_folder: false, .. })
                if !overwrite && self.pane(*side).active_tab().is_some_and(|tab|
                    &tab.id == tab_id && &tab.current_path == directory));
        let Some(SftpModalState::NewEntry {
            mutation, directory, name, is_folder, error, ..
        }) = &mut self.active_modal else {
            return;
        };
        let trimmed = trim_path_input(name);
        if mutation.busy || mutation.confirm_overwrite != overwrite || trimmed.is_empty() {
            return;
        }
        if let Err(message) = validate_name_in_directory(directory, trimmed)
            .and_then(|_| validate_new_file_name(trimmed, *is_folder))
        {
            *error = Some(message);
            return;
        }
        if preflight {
            let folded = trimmed.to_lowercase();
            let key = (mutation.fs_key.clone(), directory.clone());
            if self.fs_dirs.get(&key).is_some_and(|rows| rows.iter().any(|entry| {
                entry.kind == SftpEntryKind::File && entry.name.to_lowercase() == folded
            })) {
                mutation.confirm_overwrite = true;
                return;
            }
        }
        mutation.busy = true;
        *error = None;
    }

    pub(super) fn open_entry_dialog(
        &mut self,
        side: SftpPaneSide,
        is_folder: bool,
        tree_directory: Option<String>,
    ) {
        self.focused_side = side;
        // SftpPaneFileList opens the row dialog without replacing the draft.
        // The background menu generates a name only for files, as does the toolbar.
        let reuse = matches!(self.active_popover.take(),
            Some(SftpPopover::ContextMenu { side: owner, entry_name, .. })
                if owner == side && (is_folder || !entry_name.is_empty()));
        let Some(tab) = self.pane_mut(side).active_tab_mut() else {
            return;
        };
        let list = side != SftpPaneSide::Sidebar && tab.view_mode == SftpViewMode::List;
        let draft = if is_folder {
            std::mem::take(&mut tab.list_folder_draft)
        } else {
            std::mem::take(&mut tab.list_file_draft)
        };
        let tab_id = tab.id.clone();
        let mutation = EntryMutation::new(&tab.fs_key);
        let suggest = !is_folder && tree_directory.is_none();
        let directory = tree_directory.unwrap_or_else(|| tab.current_path.clone());
        let name = if list && reuse {
            draft
        } else if suggest {
            next_untitled_file_name(self.raw_entries(&mutation.fs_key, &directory))
        } else {
            String::new()
        };
        self.active_modal = Some(SftpModalState::NewEntry {
            tab_id,
            session: None,
            mutation,
            side,
            directory,
            is_folder,
            name,
            error: None,
        });
    }

    pub(super) fn remember_cancelled_entry(&mut self) {
        let Some(SftpModalState::NewEntry {
            side,
            tab_id,
            mutation,
            directory,
            is_folder,
            name,
            ..
        }) = &self.active_modal
        else {
            return;
        };
        if *side == SftpPaneSide::Sidebar {
            return;
        }
        let pane = if *side == SftpPaneSide::Left {
            &mut self.left
        } else {
            &mut self.right
        };
        let Some(tab) = pane.active_tab_mut() else {
            return;
        };
        if tab.view_mode != SftpViewMode::List
            || tab.id != *tab_id
            || tab.fs_key != mutation.fs_key
            || tab.current_path != *directory
        {
            return;
        }
        if *is_folder {
            tab.list_folder_draft.clone_from(name);
        } else {
            tab.list_file_draft.clone_from(name);
        }
    }
}
