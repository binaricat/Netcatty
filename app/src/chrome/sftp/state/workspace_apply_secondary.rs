use super::*;

impl SftpWorkspaceState {
    pub(super) fn apply_secondary_action(&mut self, action: SftpAction) -> Option<OpenEditorRequest> {
        match action {
            SftpAction::TransferSelectedToOpposite(side) => {
                for path in self.shortcut_paths(side) {
                    self.enqueue_transfer(side, &path);
                }
            }
            SftpAction::TransferEntryToOpposite { side, name } => {
                self.active_popover = None;
                self.enqueue_transfer(side, &name);
            }
            SftpAction::DeleteEntry { side, name } => {
                self.active_popover = None;
                let targets = self.pane(side).active_tab()
                    .map(|tab| get_selected_transfer_sources(tab, &name))
                    .unwrap_or_default();
                return self.apply(SftpAction::OpenDeleteConfirm { side, targets });
            }
            SftpAction::OpenNewEntryModal { side, is_folder, tree_directory } => {
                self.open_entry_dialog(side, is_folder, tree_directory);
            }
            SftpAction::OpenRenameModal { side, name } => {
                self.focused_side = side;
                self.active_popover = None;
                if let Some(tab) = self.pane(side).active_tab() {
                    let path = if absolute_entry(&tab.current_path, &name) { name } else { join_posix_path(&tab.current_path,&name) };
                    let name = path_leaf(&path).unwrap_or_default().to_owned();
                    self.active_modal = Some(SftpModalState::Rename {
                        tab_id: tab.id.clone(),
                        session: None,
                        mutation: EntryMutation::new(&tab.fs_key),
                        side,
                        directory: parent_posix_path(&path),
                        original_name: name.clone(),
                        new_name: name,
                        error: None,
                    });
                }
            }
            SftpAction::OpenChmodModal { side, name } => {
                self.focused_side = side;
                self.active_popover = None;
                let info = self.pane(side).active_tab().and_then(|tab| {
                    if tab.is_local {return None}
                    let path = if absolute_entry(&tab.current_path, &name) { name.clone() } else { join_posix_path(&tab.current_path,&name) };
                    let directory = parent_posix_path(&path);
                    self.raw_entries(&tab.fs_key, &directory)
                        .iter()
                        .find(|e| path_leaf(&path) == Some(e.name.as_str()))
                        .map(|e| (directory, e.name.clone(), e.mode,tab.id.clone(),EntryMutation::new(&tab.fs_key)))
                });
                if let Some((directory, name, mode,tab_id,mutation)) = info {
                    self.chmod_octal_input = format!("0{}", chmod_mode_to_octal(mode));
                    self.active_modal = Some(SftpModalState::Chmod {
                        side,
                        directory,
                        file_name: name,
                        tab_id, mutation, loaded:false, error:None,
                        mode,
                    });
                }
            }
            SftpAction::OpenArchiveCreateModal { side, names } => {
                if matches!(&self.active_modal,Some(SftpModalState::ArchiveCreate{mutation,..}) if mutation.busy)
                {
                    return None;
                }
                let tab = self.pane(side).active_tab()?;
                if tab.is_local || tab.fs_key.is_empty() {
                    return None;
                }
                let mutation = EntryMutation::new(&tab.fs_key);
                let tab_id = tab.id.clone();
                let paths = names
                    .into_iter()
                    .map(|name| {
                        if absolute_entry(&tab.current_path, &name) || name.is_empty() {
                            name
                        } else {
                            format!("{}/{}", tab.current_path.trim_end_matches('/'), name)
                        }
                    })
                    .collect::<Vec<_>>();
                let format = SftpArchiveFormat::TarGz;
                let (directory, source_names, archive_name, error) =
                    match super::super::interactions::prepare_sftp_archive_selection(&paths) {
                        Ok(selection) => (
                            selection.directory,
                            selection.paths,
                            format!("{}{}", selection.default_name, format.extension()),
                            None,
                        ),
                        Err(msg) => (
                            String::new(),
                            Vec::new(),
                            String::new(),
                            Some(msg.to_owned()),
                        ),
                    };
                self.focused_side = side;
                self.active_popover = None;
                self.active_modal = Some(SftpModalState::ArchiveCreate {
                    side,
                    directory,
                    source_names,
                    archive_name,
                    format,
                    mutation,
                    tab_id,
                    format_open: false,
                    highlighted_format: format,
                    format_search: None,
                    error,
                });
            }
            SftpAction::ExtractArchive { .. } => {
                self.active_popover = None;
            }

            SftpAction::OpenMoveCopyModal {
                side,
                names,
                is_copy,
            } => {
                self.focused_side = side;
                self.active_popover = None;
                if let Some(tab) = self.pane(side).active_tab() {
                    let paths: Vec<_> = names.into_iter()
                        .filter(|name| !name.is_empty() && !name.split(path_separator(name)).any(|part| matches!(part, "." | "..")))
                        .map(|name| if absolute_entry(&tab.current_path, &name) { name } else { join_posix_path(&tab.current_path, &name) })
                        .collect();
                    let paths = super::super::interactions::filter_tree_download_roots(&paths);
                    if paths.is_empty() { return None; }
                    let source_dir = if paths.iter().all(|path| parent_posix_path(path) == parent_posix_path(&paths[0])) {
                        parent_posix_path(&paths[0])
                    } else { tab.current_path.clone() };
                    self.active_modal = Some(SftpModalState::MoveCopy {
                        side,
                        mutation: EntryMutation::new(&tab.fs_key),
                        source_dir,
                        source_paths: paths,
                        target_dir: String::new(),
                        lookup: None,
                        suggestions: Vec::new(),
                        selected: None,
                        is_copy,
                        error: None,
                    });
                }
            }
            SftpAction::OpenDeleteConfirm { side, targets } => {
                self.focused_side = side;
                self.active_popover = None;
                if let Some(tab) = self.pane(side).active_tab() {
                    let mut displayed_paths = None;
                    let full_targets: Vec<String> = targets.into_iter().filter_map(|target| {
                        if matches!(path_leaf(&target), None | Some("" | "." | "..")) {
                            return None;
                        }
                        let path = if absolute_entry(&tab.current_path, &target) {
                            absolute_sftp_path(&target)
                        } else {
                            join_posix_path(&tab.current_path, &target)
                        };
                        if path.split(path_separator(&path)).any(|part| part == "..") {
                            // A confirmed directory may reach this row through a symlink and
                            // a parent component. Accept only real rows displayed in this tab.
                            let displayed = displayed_paths.get_or_insert_with(|| {
                                self.visible_rows(tab).into_iter()
                                    .filter(|(entry, _, _)| !matches!(entry.name.as_str(), "" | "." | "..") && !entry.name.contains('/'))
                                    .map(|(entry, _, directory)| join_posix_path(&directory, &entry.name))
                                    .collect::<HashSet<_>>()
                            });
                            if !displayed.contains(&path) {
                                return None;
                            }
                        }
                        Some(path)
                    }).collect();
                    if full_targets.is_empty() {
                        return None;
                    }
                    self.active_modal = Some(SftpModalState::DeleteConfirm {
                        request: uuid::Uuid::new_v4(),
                        session: None,
                        side,
                        tab_id: tab.id.clone(),
                        fs_key: tab.fs_key.clone(),
                        directory: tab.current_path.clone(),
                        host_label: tab.label.clone(),
                        targets: full_targets,
                        is_deleting: false,
                        error: None,
                    });
                }
            }
            SftpAction::ConfirmDelete => {
                if let Some(SftpModalState::DeleteConfirm {
                    targets,
                    is_deleting,
                    error,
                    ..
                }) = &mut self.active_modal
                {
                    if *is_deleting || targets.is_empty() {
                        return None;
                    }
                    *is_deleting = true;
                    *error = None;
                }
            }
            SftpAction::SetDeleteProgress { is_deleting, error } => {
                if let Some(SftpModalState::DeleteConfirm {
                    is_deleting: cur_del,
                    error: cur_err,
                    ..
                }) = &mut self.active_modal
                {
                    *cur_del = is_deleting;
                    *cur_err = error;
                }
            }
            SftpAction::EnqueueConflict(item) => {
                self.active_popover = None;
                match &mut self.active_modal {
                    Some(SftpModalState::Conflict { items, .. }) => {
                        if !items.iter().any(|c| c.transfer_id == item.transfer_id) {
                            items.push(item);
                        }
                    }
                    _ => {
                        self.active_modal = Some(SftpModalState::Conflict {
                            items: vec![item],
                            apply_to_all: false,
                        });
                    }
                }
            }
            SftpAction::CloseModal => {
                match &self.active_modal {
                    // Closing Move To dismisses its UI only. A submitted move
                    // owns its paths and can update only its own mutation ID.
                    Some(SftpModalState::MoveCopy { is_copy: true, mutation, .. } | SftpModalState::ArchiveCreate{mutation,..}) if mutation.busy => return None,
                    Some(SftpModalState::NewEntry { mutation, .. }) if mutation.confirm_overwrite => return self.apply(SftpAction::CancelFileOverwrite),
                    _ => {}
                }
                if matches!(self.active_modal, Some(SftpModalState::DeleteConfirm { is_deleting: true, .. })) {
                    return None;
                }
                // Closing ConflictDialog via backdrop/X/Esc resolves current item as Skip (`SftpConflictDialog.tsx:160`)
                if matches!(self.active_modal, Some(SftpModalState::Conflict { .. })) {
                    return self.apply(SftpAction::ResolveConflict(SftpConflictResolution::Skip));
                }
                self.remember_cancelled_entry();
                self.active_modal = None;
            }
            SftpAction::ToggleChmodBit(bit) => {
                if let Some(SftpModalState::Chmod { mode, mutation, .. }) = &mut self.active_modal {
                    if mutation.busy {return None}
                    *mode = toggle_chmod_bit(*mode, bit);
                    self.chmod_octal_input = format!("0{}", chmod_mode_to_octal(*mode));
                }
            }
            SftpAction::SetChmodMode(next_mode) => {
                if let Some(SftpModalState::Chmod { mode, .. }) = &mut self.active_modal {
                    *mode = next_mode & 0o777;
                    self.chmod_octal_input = format!("0{}", chmod_mode_to_octal(*mode));
                }
            }
            SftpAction::SetChmodOctalInput(raw) => {
                self.chmod_octal_input = raw.clone();
                if let Some(parsed) = parse_chmod_octal(&raw) {
                    if let Some(SftpModalState::Chmod { mode, .. }) = &mut self.active_modal {
                        *mode = parsed & 0o777;
                    }
                }
            }
            // The owning shell updates listings only after a fresh stat confirms chmod.
            SftpAction::ApplyChmod | SftpAction::ReadChmod => {}
            SftpAction::SetArchiveName(name) => {
                if let Some(SftpModalState::ArchiveCreate {
                    mutation,
                    archive_name,
                    error,
                    ..
                }) = &mut self.active_modal
                {
                    if !mutation.busy && *archive_name != name {
                        *archive_name = name;
                        mutation.confirm_overwrite = false;
                        *error = None;
                    }
                }
            }
            SftpAction::TypeArchiveFormat(_) | SftpAction::SetArchiveFormat(_) => {
                let Some(SftpModalState::ArchiveCreate {
                    mutation, format_open, format_search, format, highlighted_format,
                    archive_name, error, ..
                }) = &mut self.active_modal else { return None };
                if mutation.busy {
                    return None;
                }
                let next = match action {
                    SftpAction::TypeArchiveFormat(key) => {
                        let found = SftpArchiveFormat::search(format_search, key, std::time::Instant::now())?;
                        if *format_open {
                            *highlighted_format = found;
                            return None;
                        }
                        found
                    }
                    SftpAction::SetArchiveFormat(next) => {
                        *format_open = false;
                        *format_search = None;
                        next
                    }
                    _ => unreachable!(),
                };
                if *format != next {
                    *format = next;
                    next.update_extension(archive_name);
                    mutation.confirm_overwrite = false;
                    *error = None;
                }
            }
            SftpAction::HighlightArchiveFormat(next) => {
                if let Some(SftpModalState::ArchiveCreate {
                    mutation,
                    format_open: true,
                    highlighted_format,
                    ..
                }) = &mut self.active_modal
                {
                    if !mutation.busy {
                        *highlighted_format = next;
                    }
                }
            }
            SftpAction::ToggleArchiveFormat | SftpAction::CloseArchiveFormat => {
                if let Some(SftpModalState::ArchiveCreate {
                    mutation,
                    format_open,
                    highlighted_format,
                    format_search,
                    format,
                    ..
                }) = &mut self.active_modal
                {
                    if !mutation.busy {
                        *format_open =
                            matches!(action, SftpAction::ToggleArchiveFormat) && !*format_open;
                        *format_search = None;
                        *highlighted_format = *format;
                    }
                }
            }
            SftpAction::SubmitArchive | SftpAction::ConfirmArchiveOverwrite => {}
            SftpAction::ToggleConflictApplyAll => {
                if let Some(SftpModalState::Conflict { apply_to_all, .. }) = &mut self.active_modal
                {
                    *apply_to_all = !*apply_to_all;
                }
            }
            SftpAction::ResolveConflict(resolution) => {
                if let Some(SftpModalState::Conflict {
                    mut items,
                    apply_to_all,
                }) = self.active_modal.take()
                {
                    if items.is_empty() {
                        return None;
                    }
                    if resolution == SftpConflictResolution::Stop {
                        for item in items {
                            self.apply_conflict_resolution(item, SftpConflictResolution::Stop);
                        }
                        return None;
                    }
                    let first = items.remove(0);
                    let first_type_key =
                        get_sftp_conflict_type_key(first.is_directory, first.existing_type);
                    self.apply_conflict_resolution(first, resolution);
                    if apply_to_all {
                        let mut remaining = Vec::new();
                        for item in items {
                            if get_sftp_conflict_type_key(item.is_directory, item.existing_type)
                                == first_type_key
                            {
                                self.apply_conflict_resolution(item, resolution);
                            } else {
                                remaining.push(item);
                            }
                        }
                        if !remaining.is_empty() {
                            self.active_modal = Some(SftpModalState::Conflict {
                                items: remaining,
                                apply_to_all: false,
                            });
                        }
                    } else if !items.is_empty() {
                        self.active_modal = Some(SftpModalState::Conflict {
                            items,
                            apply_to_all: false,
                        });
                    }
                }
            }
            SftpAction::CycleMoveDirectory { reverse } => {
                if let Some(SftpModalState::MoveCopy { suggestions, selected, mutation, .. }) = &mut self.active_modal {
                    let len = suggestions.len();
                    if !mutation.busy && len > 0 {
                        *selected = Some(if reverse {
                            selected.map_or(len - 1, |i| (i + len - 1) % len)
                        } else {
                            selected.map_or(0, |i| (i + 1) % len)
                        });
                    }
                }
            }
            SftpAction::CompleteMoveInput => {
                if let Some(SftpModalState::MoveCopy {
                    target_dir, suggestions, selected: Some(index), lookup, error, mutation, ..
                }) = &mut self.active_modal {
                    if !mutation.busy {
                        if let Some(path) = suggestions.get(*index) {
                            // Tab fills the input but leaves the candidate active for Enter.
                            target_dir.clone_from(path);
                            *lookup = Some(uuid::Uuid::new_v4());
                            *error = None;
                        }
                    }
                }
            }
            SftpAction::DismissMoveSuggestions => {
                if let Some(SftpModalState::MoveCopy { suggestions, selected, lookup, .. }) = &mut self.active_modal {
                    *selected = None;
                    *lookup = None;
                    suggestions.clear();
                }
            }
            SftpAction::SetMoveCopyTarget(ref target) | SftpAction::ChooseMoveDirectory(ref target) => {
                let completing = matches!(action, SftpAction::ChooseMoveDirectory(_));
                if let Some(SftpModalState::MoveCopy {
                    target_dir, error, mutation, selected, suggestions, lookup, ..
                }) = &mut self.active_modal
                {
                    if mutation.busy || (!completing && target_dir == target) { return None; }
                    *lookup = (!completing && !trim_path_input(target).is_empty()).then(uuid::Uuid::new_v4);
                    *selected = None;
                    suggestions.clear();
                    target_dir.clone_from(target);
                    *error = None;
                }
            }
            SftpAction::SubmitMoveCopy => {} // Executed by the shell against the original file session.
            SftpAction::SetEntryNameInput(value) => match &mut self.active_modal {
                Some(SftpModalState::NewEntry { mutation, name, error, .. }) if !mutation.busy && !mutation.confirm_overwrite => {
                    // Enter can emit a second Change carrying the submitted value.
                    // Keep the validation message until the user edits the name.
                    if *name != value {
                        *name = value;
                        *error = None;
                    }
                }
                Some(SftpModalState::Rename { mutation, new_name, error, .. }) if !mutation.busy => {
                    if *new_name != value {
                        *new_name = value;
                        *error = None;
                    }
                }
                _ => {}
            },
            SftpAction::CancelFileOverwrite => {
                if let Some(SftpModalState::NewEntry { mutation, .. }) = &mut self.active_modal {
                    if !mutation.busy { mutation.confirm_overwrite = false; }
                }
            }
            SftpAction::SubmitNewEntry | SftpAction::ConfirmFileOverwrite => {
                self.submit_entry_draft(matches!(action, SftpAction::ConfirmFileOverwrite));
            }
            SftpAction::SubmitRename => {
                if let Some(SftpModalState::Rename { mutation, directory, original_name, new_name, error, .. }) = &mut self.active_modal {
                    if mutation.busy { return None; }
                    let trimmed = trim_path_input(new_name);
                    if trimmed.is_empty() { return None; }
                    if trimmed == original_name {
                        self.active_modal = None;
                    } else {
                        // The cached target may already be gone. rename_no_replace checks
                        // the live destination and preserves the draft on a real collision.
                        match validate_name_in_directory(directory, trimmed) {
                            Ok(()) => { mutation.busy = true; *error = None; }
                            Err(message) => *error = Some(message),
                        }
                    }
                }
            }
            SftpAction::SetTransferQueueHeight(height) => {
                if height.is_finite() {
                    self.transfer_queue_height = height.clamp(
                        SFTP_TRANSFER_QUEUE_MIN_HEIGHT,
                        SFTP_TRANSFER_QUEUE_MAX_HEIGHT,
                    );
                    self.transfer_queue_collapsed = false;
                }
            }
            SftpAction::ToggleTransferQueueCollapsed => {
                self.transfer_queue_collapsed = !self.transfer_queue_collapsed;
            }
            SftpAction::SetTransferFilter(filter) => {
                self.transfer_filter = filter;
            }
            SftpAction::PauseTransfer(id) => {
                self.user_paused.insert(id.clone());
                let confirming = self.transfers.iter().any(|t| t.id == id && t.details.confirm_pause);
                for tx in self
                    .transfers
                    .iter_mut()
                    .filter(|t| t.id == id || t.details.parent_id.as_deref() == Some(&id))
                {
                    tx.details.pause_failure = None;
                    if matches!(
                        tx.status,
                        SftpTransferStatus::Active | SftpTransferStatus::Queued
                    ) {
                        tx.status = if confirming { SftpTransferStatus::Pausing } else { SftpTransferStatus::Paused };
                        tx.speed_bytes_per_sec = 0;
                        self.transfer_center.update(&tx.id, |task| {
                            task.status = tx.status.to_task_status();
                            task.speed = 0;
                        });
                    }
                }
            }
            SftpAction::ResumeTransfer(id) => {
                if self.transfers.iter().any(|t| t.id == id && t.publication_unknown()) { return None; }
                self.user_paused.remove(&id);
                // Releasing a child's own pause does not release its parent.
                if self.transfers.iter().any(|t| t.id == id
                    && t.details.parent_id.as_ref().is_some_and(|parent| self.user_paused.contains(parent))) {
                    return None;
                }
                self.transfer_center.resume(&id);
                for tx in self
                    .transfers
                    .iter_mut()
                    .filter(|t| t.id == id || t.details.parent_id.as_deref() == Some(&id))
                {
                    if tx.publication_unknown() || (tx.id != id && tx.status.is_clearable()) {
                        continue;
                    }
                    self.user_paused.remove(&tx.id);
                    if matches!(
                        tx.status,
                        SftpTransferStatus::Pausing | SftpTransferStatus::Paused
                            | SftpTransferStatus::Interrupted
                            | SftpTransferStatus::Attention
                            | SftpTransferStatus::Failed
                    ) {
                        tx.details.pause_failure = None;
                        tx.status = SftpTransferStatus::Queued;
                        self.transfer_center.update(&tx.id, |task| task.status = TransferTaskStatus::Queued);
                        tx.speed_bytes_per_sec = 0;
                        tx.error = None;
                    }
                }
            }
            SftpAction::PrioritizeTransfer(id) => {
                self.transfer_center.prioritize(&id);
                let next_priority = self
                    .transfer_center
                    .get_task(&id)
                    .and_then(|t| t.priority)
                    .unwrap_or_else(|| {
                        self.transfers
                            .iter()
                            .map(|t| t.details.priority)
                            .max()
                            .unwrap_or(0)
                            + 1
                    });
                if let Some(tx) = self.transfers.iter_mut().find(|t| t.id == id) {
                    tx.details.priority = next_priority;
                }
            }
            SftpAction::CancelTransfer(id) | SftpAction::CancelTransferBatch(id) => {
                self.user_paused.remove(&id);
                for tx in self.transfers.iter_mut().filter(|t|t.id==id || t.details.parent_id.as_ref()==Some(&id)) {
                    if !tx.status.is_clearable() {
                        tx.status = SftpTransferStatus::Cancelled;
                        tx.details.pause_failure = None;
                        tx.error = None;
                        tx.speed_bytes_per_sec = 0;
                        tx.details.phase=None;
                        tx.details.reconnect_required=false;
                    }
                }
            }
            SftpAction::RetryTransfer(id) => self.queue_retry(&id, false),
            SftpAction::RestartFailedFile(id) => self.queue_retry(&id, true),
            SftpAction::DismissTransfer(id) => {
                let ids = removable_transfer_ids(&self.transfers, |row| row.id == id);
                if ids.is_empty() {
                    // Explicitly dismissing a child differs from clearing history:
                    // keep its checkpoint for the unfinished parent, but hide the row.
                    if let Some(row) = self.transfers.iter_mut().find(|row| {
                        row.id == id && row.details.parent_id.is_some() && row.can_dismiss()
                    }) {
                        row.details.dismissed_child = true;
                    }
                } else {
                    self.forget_transfers(&ids.into_iter().collect());
                }
            }
            SftpAction::CopyTransferPath(_) | SftpAction::RevealTransferFolder { .. } => {}
            SftpAction::ClearCompletedTransfers => {
                self.clear_failed_folder_children(None);
                let ids = self.completed_transfer_ids();
                self.forget_transfers(&ids);
            }
            SftpAction::ClearSidebarCompleted(key) => {
                self.clear_failed_folder_children(Some(&key));
                let ids = self.sidebar_completed_ids(&key);
                self.forget_transfers(&ids);
            }
            SftpAction::ToggleTransferChildren(id) => {
                let collapsed = self.collapsed_transfer_parents.get_mut();
                if !collapsed.remove(&id) {
                    collapsed.insert(id);
                }
            }
            SftpAction::SetTransferChildNameWidth(width) => {
                if width.is_finite() {
                    self.transfer_child_name_width = width.clamp(
                        SFTP_TRANSFER_CHILD_NAME_MIN_W,
                        SFTP_TRANSFER_CHILD_NAME_MAX_W,
                    );
                }
            }
            _ => {}
        }
        None
    }

    pub(super) fn ensure_dir_exists(&mut self, fs_key: &str, dir_path: &str) {
        let key = (fs_key.to_string(), absolute_sftp_path(dir_path));
        if !self.fs_dirs.contains_key(&key) {
            self.fs_dirs.insert(key, Arc::default());
            self.trim_directory_history(true);
        }
    }

    pub(super) fn enqueue_transfer(&mut self, source_side: SftpPaneSide, entry_name: &str) {
        let target_side = source_side.opposite();
        let src_info = self.pane(source_side).active_tab().and_then(|tab| {
            let (dir, name) = if absolute_entry(&tab.current_path, entry_name) {
                (parent_posix_path(entry_name), path_leaf(entry_name)?)
            } else {
                (tab.current_path.clone(), entry_name)
            };
            self.raw_entries(&tab.fs_key, &dir)
                .iter()
                .find(|e| e.name == name)
                .cloned()
                .map(|entry| {
                    (
                        tab.is_local,
                        tab.fs_key.clone(),
                        tab.label.clone(),
                        dir,
                        entry,
                    )
                })
        });
        let dst_info = self.pane(target_side).active_tab().map(|tab| {
            (
                tab.is_local,
                tab.fs_key.clone(),
                tab.host_id.clone(),
                tab.label.clone(),
                tab.current_path.clone(),
            )
        });
        let (
            Some((src_local, src_fs, src_label, src_dir, entry)),
            Some((dst_local, dst_fs, dst_host_id, dst_label, dst_dir)),
        ) = (src_info, dst_info)
        else {
            return;
        };

        let source_path = join_posix_path(&src_dir, &entry.name);
        let target_path = join_posix_path(&dst_dir, &entry.name);
        let incoming_is_dir = entry.kind == SftpEntryKind::Directory;

        // Guard against active concurrent writers to the same destination path
        let active_tasks: Vec<PersistedTransferTask> = self
            .transfers
            .iter()
            .map(|t| PersistedTransferTask {
                id: t.id.clone(),
                file_name: t.file_name.clone(),
                source_path: t.source_path.clone(),
                target_path: t.target_path.clone(),
                directory_checkpoint: None,
                directory_entry_index: None,
                directory_entry_identity: None,
                packed_target_paths: None,
                source_connection_id: t.source_label.clone(),
                target_connection_id: t
                    .details
                    .target_connection_id
                    .clone()
                    .unwrap_or_else(|| {
                        if t.target_label == "Local" {
                            LOCAL_FS_KEY.to_string()
                        } else {
                            t.target_label.clone()
                        }
                    }),
                target_host_id: t.details.target_host_id.clone(),
                target_connection_key: t.details.target_connection_key.clone(),
                target_is_local: Some(matches!(t.direction, SftpTransferDirection::LocalCopy | SftpTransferDirection::Download)),
                direction: t.direction.stored().into(),
                status: t.status.to_task_status(),
                total_bytes: t.total_bytes,
                transferred_bytes: t.transferred_bytes,
                speed: t.speed_bytes_per_sec,
                error: t.error.clone(),
                warning: t.details.warning.clone(),
                background: t.details.background.then_some(true),
                progress_mode: t.details.progress_mode.clone(),
                start_time: t.details.start_time,
                end_time: None,
                is_directory: t.details.is_directory,
                parent_task_id: t.details.parent_id.clone(),
                source_last_modified: None,
                preflight_stat_skipped: None,
                retryable: None,
                owner_id: t.details.owner_id.clone(),
                source_host_id: None,
                source_host_label: Some(t.source_label.clone()),
                target_host_label: Some(t.target_label.clone()),
                phase: None,
                control_kind: None,
                resumable: None,
                checkpoint_bytes: None,
                priority: (t.details.priority > 0).then_some(t.details.priority),
                updated_at: None,
                conflict: None,
                reconnect_required: None,
                lifecycle_epoch: None,
                dismissed_child: t.details.dismissed_child,
                save_as_receipt: None,
            })
            .collect();
        let candidate_conn_id = if dst_local { LOCAL_FS_KEY } else { dst_fs.as_str() };
        let candidate_conn_key = if dst_local {
            Some(LOCAL_FS_KEY)
        } else {
            Some(dst_fs.as_str())
        };
        if let Some(conflict_task) = find_active_path_conflict(
            &active_tasks,
            &TransferDestinationRef {
                id: "",
                target_path: &target_path,
                target_connection_id: candidate_conn_id,
                target_host_id: dst_host_id.as_deref(),
                target_connection_key: candidate_conn_key,
                target_host_label: Some(dst_label.as_str()),
                is_directory: incoming_is_dir,
            },
        ) {
            self.status_banner = Some(path_conflict_message(
                &conflict_task.file_name,
                conflict_task.status,
            ));
            return;
        }

        // If target already has an entry with the same name, pop the Conflict modal.
        if let Some(existing) = self
            .raw_entries(&dst_fs, &dst_dir)
            .iter()
            .find(|e| e.name == entry.name)
            .cloned()
        {
            let tx_id = self.next_id("tx");
            let conflict = SftpConflictItem {
                transfer_id: tx_id,
                source_fs_key: src_fs,
                target_fs_key: dst_fs,
                target_side,
                target_dir: dst_dir,
                file_name: entry.name,
                source_path,
                target_path,
                is_directory: incoming_is_dir,
                existing_type: Some(entry_to_conflict_existing_type(&existing)),
                apply_to_all_count: None,
                existing_size: existing.size,
                new_size: entry.size,
                existing_modified: existing.modified_label,
                new_modified: entry.modified_label,
            };
            match &mut self.active_modal {
                Some(SftpModalState::Conflict { items, .. }) => items.push(conflict),
                _ => {
                    self.active_modal = Some(SftpModalState::Conflict {
                        items: vec![conflict],
                        apply_to_all: false,
                    });
                }
            }
            return;
        }

        // Real transfers are tracked under their unified runtime transfer ID from
        // `LiveSftpController::apply_transfer_progress_to_workspace`; never fabricate
        // fake speeds or duplicate `tx-*` rows.
        self.transfer_queue_collapsed = false;
        let _ = (src_local, dst_local, src_label, dst_label, src_fs, dst_fs);
    }

    pub(super) fn apply_conflict_resolution(
        &mut self,
        item: SftpConflictItem,
        resolution: SftpConflictResolution,
    ) {
        let Some(dst_fs) = self
            .pane(item.target_side)
            .active_tab()
            .map(|t| t.fs_key.clone())
        else {
            return;
        };
        let target_label = self
            .pane(item.target_side)
            .active_tab()
            .map(|t| t.label.clone())
            .unwrap_or_else(|| "Target".into());
        let source_label = self
            .pane(item.target_side.opposite())
            .active_tab()
            .map(|t| t.label.clone())
            .unwrap_or_else(|| "Source".into());

        match resolution {
            SftpConflictResolution::Skip | SftpConflictResolution::Stop => {
                if let Some(existing) = self
                    .transfers
                    .iter_mut()
                    .find(|t| t.id == item.transfer_id)
                {
                    existing.status = SftpTransferStatus::Cancelled;
                    existing.speed_bytes_per_sec = 0;
                    existing.error = Some(if resolution == SftpConflictResolution::Stop {
                        "Stopped by user".into()
                    } else {
                        "Skipped by user".into()
                    });
                } else {
                    self.transfers.insert(
                        0,
                        SftpTransferItem {
                            id: item.transfer_id,
                            file_name: item.file_name,
                            source_path: item.source_path,
                            target_path: item.target_path,
                            source_label,
                            target_label,
                            direction: SftpTransferDirection::Upload,
                            status: SftpTransferStatus::Cancelled,
                            total_bytes: item.new_size,
                            transferred_bytes: 0,
                            speed_bytes_per_sec: 0,
                            details: Default::default(),
                            error: Some(if resolution == SftpConflictResolution::Stop {
                                "Stopped by user".into()
                            } else {
                                "Skipped by user".into()
                            }),
                        },
                    );
                }
            }
            SftpConflictResolution::Overwrite => {
                if !can_replace_sftp_conflict(item.is_directory, item.existing_type) {
                    self.status_banner = Some(crate::chrome::sftp::transfer_center::sftp_replace_type_mismatch(
                        item.is_directory, item.existing_type, &item.target_path,
                    ));
                    return;
                }
                if let Some(entries) = self.fs_dirs.get_mut(&(dst_fs, item.target_dir.clone())) {
                    if let Some(existing) = Arc::make_mut(entries).iter_mut().find(|e| e.name == item.file_name) {
                        existing.size = item.new_size;
                        existing.modified_label = item.new_modified;
                    }
                }
                self.transfers.insert(
                    0,
                    SftpTransferItem {
                        id: item.transfer_id,
                        file_name: item.file_name,
                        source_path: item.source_path,
                        target_path: item.target_path,
                        source_label,
                        target_label,
                        direction: SftpTransferDirection::Upload,
                        status: SftpTransferStatus::Queued,
                        total_bytes: item.new_size,
                        transferred_bytes: 0,
                        speed_bytes_per_sec: 0,
                        details: Default::default(),
                        error: None,
                    },
                );
            }
            SftpConflictResolution::Merge => {
                if !(item.is_directory
                    && item.existing_type == Some(SftpConflictExistingType::Directory))
                {
                    self.status_banner = Some(format!(
                        "Cannot merge '{}' because target is not a folder.",
                        item.file_name
                    ));
                    return;
                }
                self.transfers.insert(
                    0,
                    SftpTransferItem {
                        id: item.transfer_id,
                        file_name: item.file_name,
                        source_path: item.source_path,
                        target_path: item.target_path,
                        source_label,
                        target_label,
                        direction: SftpTransferDirection::Upload,
                        status: SftpTransferStatus::Queued,
                        total_bytes: item.new_size,
                        transferred_bytes: 0,
                        speed_bytes_per_sec: 0,
                        details: Default::default(),
                        error: None,
                    },
                );
            }
            SftpConflictResolution::Rename => {
                let existing_names: Vec<String> = self
                    .raw_entries(&dst_fs, &item.target_dir)
                    .iter()
                    .map(|e| e.name.clone())
                    .collect();
                let renamed = duplicate_transfer_name(&item.file_name, item.is_directory, &existing_names);
                let new_target_path = join_posix_path(&item.target_dir, &renamed);
                self.transfers.insert(
                    0,
                    SftpTransferItem {
                        id: item.transfer_id,
                        file_name: renamed,
                        source_path: item.source_path,
                        target_path: new_target_path,
                        source_label,
                        target_label,
                        direction: SftpTransferDirection::Upload,
                        status: SftpTransferStatus::Queued,
                        total_bytes: item.new_size,
                        transferred_bytes: 0,
                        speed_bytes_per_sec: 0,
                        details: Default::default(),
                        error: None,
                    },
                );
            }
        }
    }
}


