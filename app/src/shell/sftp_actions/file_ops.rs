use super::*;
mod clipboard;
mod move_directory;
mod upload_target;
mod tree_listing;

impl NetcattyShell {
    pub(in crate::shell) fn unavailable_sftp_copy_target(&mut self, cx: &mut Context<Self>) {
        self.sftp_state.active_popover = None;
        crate::chrome::overlays::toast_info(
            crate::chrome::i18n::Messages::current(cx).text("sftp.copyToOtherPane.unavailable"),
            Some("SFTP".into()),
        );
        cx.notify();
    }

    pub(in crate::shell) fn handle_sftp_file_action(
        &mut self,
        action: &SftpAction,
        cx: &mut Context<Self>,
    ) -> bool {
        match action {
            SftpAction::SetEncoding { side, encoding } => {
                let side = *side;
                self.sftp_state.active_popover = None;
                let Some(tab) = self.sftp_state.pane(side).active_tab() else { return true };
                let key = tab.fs_key.clone();
                let shared_with_other_tab = self
                    .sftp_state
                    .left
                    .tabs
                    .iter()
                    .chain(&self.sftp_state.right.tabs)
                    .any(|other| other.id != tab.id && other.fs_key == key);
                let sidebar = side == SftpPaneSide::Sidebar;
                if tab.is_local || key == LOCAL_FS_KEY {
                    self.sftp_state.apply(action.clone());
                } else if tab.connect_request.is_some()
                    || (sidebar && (shared_with_other_tab || self.sidebar_encoding_busy(tab, cx)))
                    || self.sftp_owner_has_editors(&tab.id)
                    || (!shared_with_other_tab
                        && self
                            .sftp_controller
                            .has_browse_dependents(&key, &self.sftp_state.transfer_center))
                {
                    let message = "Finish using this connection before changing filename encoding.";
                    if sidebar {
                        toast_error(message, Some("SFTP".into()));
                    } else {
                        self.sftp_state.status_banner = Some(message.into());
                    }
                } else {
                    let tab = self.sftp_state.pane_mut(side).active_tab_mut().unwrap();
                    match self
                        .sftp_controller
                        .change_filename_encoding(tab, *encoding, shared_with_other_tab)
                    {
                        Ok(target_key) => {
                            let dir = tab.current_path.clone();
                            self.sftp_state.apply(action.clone());
                            if sidebar {
                                self.sidebar_encoding_changed();
                            }
                            self.refresh_sftp_dir(side, target_key, dir, cx);
                        }
                        Err(error) if sidebar => {
                            toast_error(error.to_string(), Some("SFTP".into()));
                        }
                        Err(error) => self.sftp_state.status_banner = Some(error.to_string()),
                    }
                }
            }
            SftpAction::DropFileRows {
                source,
                source_tab,
                source_key,
                source_connection,
                side,
                tab,
                key,
                directory,
                paths,
            } => {
                let valid_source = self.sftp_state.pane(*source).active_tab().is_some_and(|t| {
                    t.matches_file_drag_source(source_tab, source_key, *source_connection)
                });
                let valid_target = self.sftp_state.pane(*side).active_tab().is_some_and(|t| {
                    t.id == *tab && t.fs_key == *key && !t.reconnecting
                        && t.connection_status == crate::chrome::sftp::SftpConnectionStatus::Connected
                });
                if valid_source && valid_target {
                    let moving = source == side;
                    if !moving || source_key == key {
                        let mut roots = filter_tree_download_roots(paths);
                        if moving {
                            roots = move_directory::movable(roots, directory);
                            if roots.is_empty() {
                                return true;
                            }
                        }
                        self.transfer_sftp_paths(
                            source_key.clone(),
                            key.clone(),
                            directory.clone(),
                            roots,
                            FileTransferOrigin::Drag {
                                target: *side,
                                moving,
                            },
                            cx,
                        );
                    }
                }
            }
            SftpAction::DropLocalPaths {
                side,
                directory,
                paths,
            } => {
                if let Some(key) = self
                    .sftp_state
                    .pane(*side)
                    .active_tab()
                    .map(|t| t.fs_key.clone())
                {
                    let paths = self.native_upload_paths(paths, cx);
                    if paths.is_empty() {
                        return true;
                    }
                    self.transfer_sftp_paths(
                        LOCAL_FS_KEY.into(),
                        key,
                        directory.clone(),
                        paths,
                        FileTransferOrigin::ExternalUpload(*side, UploadSource::Files),
                        cx,
                    );
                }
            }

            SftpAction::FileMenu {
                side,
                command,
                target,
            } => {
                use crate::chrome::sftp::state::FileMenuCommand::*;
                self.sftp_state.active_popover = None;
                let Some(tab) = self.sftp_state.pane(*side).active_tab().cloned() else {
                    return true;
                };
                let parent = parent_posix_path(target);
                let Some(entry) = self
                    .sftp_state
                    .raw_entries(&tab.fs_key, &parent)
                    .iter()
                    .find(|e| Some(e.name.as_str()) == netcatty_sftp_core::path::path_leaf(target))
                    .cloned()
                else {
                    return true;
                };
                let key = tab.fs_key.clone();
                let is_dir = entry.is_navigable_dir();
                let selected = || {
                    let paths = self.sftp_state.shortcut_paths(*side);
                    if paths.contains(target) { paths } else { vec![target.clone()] }
                };
                match command {
                    CopyPath => cx.write_to_clipboard(ClipboardItem::new_string(target.clone())),
                    MoveToParent => {
                        let dest = parent_posix_path(&parent);
                        let paths = move_directory::movable(filter_tree_download_roots(&selected()), &dest);
                        if dest != parent && !paths.is_empty() {
                            self.transfer_sftp_paths(
                                key.clone(),
                                key,
                                dest,
                                paths,
                                FileTransferOrigin::MoveToParent,
                                cx,
                            );
                        }
                    }
                    Duplicate => {
                        let mut by_parent = indexmap::IndexMap::<String, Vec<String>>::new();
                        // Duplicate each selection beside its original, even inside a selected folder.
                        for path in crate::chrome::sftp::interactions::download_entries(&selected()) {
                            by_parent
                                .entry(parent_posix_path(&path))
                                .or_default()
                                .push(path);
                        }
                        for (dir, group_paths) in by_parent {
                            self.transfer_sftp_paths(
                                key.clone(),
                                key.clone(),
                                dir,
                                group_paths,
                                FileTransferOrigin::Duplicate,
                                cx,
                            );
                        }
                    }
                    // A refreshed listing may now point at a folder. Only the
                    // remote editor accepts directories from the file menu.
                    Edit | OpenWith | OpenDefault if is_dir => {}
                    Edit | OpenWith | OpenDefault | ExternalEditor => {
                        let req = crate::chrome::sftp::state::OpenEditorRequest {
                            title: entry.name.clone(),
                            path: target.clone(),
                            host_label: tab.label.clone(),
                            fs_key: key,
                            owner_tab_id: tab.id.clone(),
                            host_id: tab.host_id.clone().unwrap_or_else(|| tab.fs_key.clone()),
                            size: entry.size,
                            encoding: tab.text_encoding.into(),
                        };
                        match command {
                            Edit => {
                                if !crate::chrome::editor::is_known_binary_file(&entry.name) {
                                    self.open_sftp_editor(req, false, cx);
                                }
                            }
                            OpenWith => {
                                self.editor_state.open_file_opener_dialog(
                                    req.title.clone(),
                                    req.path.clone(),
                                    req.fs_key.clone(),
                                    req.host_label.clone(),
                                );
                                self.editor_open_request = Some(req);
                            }
                            OpenDefault => self.launch_file_application(req, None, cx),
                            _ if !tab.is_local => {
                                self.open_remote_editor_for_entry(&req.fs_key, &req.path, is_dir, cx);
                            }
                            _ => {}
                        }
                    }
                    InsertPath | ChangeTerminalDir => {}
                }
                cx.notify();
            }

            SftpAction::ActivateEntry { side, name: raw }
            | SftpAction::ActivateTreePath { side, entry_path: raw } => {
                // A settings window can save while this tree stays mounted, before the next poll.
                if matches!(action, SftpAction::ActivateTreePath { .. }) {
                    self.sync_settings_from_disk(cx);
                }
                let Some(tab) = self.sftp_state.pane(*side).active_tab() else {
                    return false;
                };
                let path = if netcatty_sftp_core::path::absolute_entry(&tab.current_path, raw) {
                    raw.clone()
                } else {
                    join_posix_path(&tab.current_path, raw)
                };
                let directory = parent_posix_path(&path);
                let name = netcatty_sftp_core::path::path_leaf(&path).unwrap_or_default();
                let Some(entry) = self.sftp_state.raw_entries(&tab.fs_key, &directory)
                    .iter().find(|entry| entry.name == name)
                else {
                    return false;
                };
                let Some(settings) = self.settings_runtime.as_ref().map(|runtime| runtime.settings()) else {
                    return false;
                };
                let action = if entry.is_navigable_dir() {
                    if !matches!(action, SftpAction::ActivateTreePath { .. })
                        || settings.sftp_tree_double_click_behavior != "expand"
                    {
                        return false;
                    }
                    SftpAction::ToggleTreeDir { side: *side, dir_path: path }
                } else if settings.sftp_double_click_behavior == "transfer" {
                    SftpAction::TransferEntryToOpposite { side: *side, name: path }
                } else {
                    return false;
                };
                self.sftp_state.active_popover = None;
                return self.handle_sftp_file_action(&action, cx);
            }
            SftpAction::CopySelected(side) | SftpAction::CutSelected(side) => {
                let op = if matches!(action, SftpAction::CutSelected(_)) {
                    SftpClipboardOp::Cut
                } else {
                    SftpClipboardOp::Copy
                };
                match self.sftp_state.copy_selection(*side, op) {
                    Ok(Some(clip)) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            clip.entries.iter().map(|e| e.full_path.as_str()).collect::<Vec<_>>().join("\n"),
                        ));
                    }
                    Ok(None) => {}
                    Err(message) => {
                        crate::chrome::overlays::toast_info(message, Some("SFTP".into()));
                    }
                }
            }
            SftpAction::TransferSelectedToOpposite(side)
            | SftpAction::TransferEntryToOpposite { side, .. } => {
                self.sftp_state.active_popover = None;
                let Some(tab) = self.sftp_state.pane(*side).active_tab() else {
                    return true;
                };
                let Some(target) = self.sftp_state.pane(side.opposite()).active_tab().filter(|target| {
                    *side != SftpPaneSide::Sidebar
                        && target.connection_status == crate::chrome::sftp::SftpConnectionStatus::Connected
                        && !target.reconnecting
                }) else {
                    self.unavailable_sftp_copy_target(cx);
                    return true;
                };
                let paths = match action {
                    SftpAction::TransferEntryToOpposite { name, .. } => {
                        vec![if netcatty_sftp_core::path::absolute_entry(&tab.current_path, name) {
                            name.clone()
                        } else {
                            crate::chrome::sftp::state::join_posix_path(&tab.current_path, name)
                        }]
                    }
                    _ => self.sftp_state.shortcut_paths(*side),
                };
                self.transfer_sftp_paths(
                    tab.fs_key.clone(),
                    target.fs_key.clone(),
                    target.current_path.clone(),
                    // A selected child is also a separate destination root. Keep
                    // one batch so equal leaf names from different parents are
                    // checked for collisions before any parallel writes.
                    crate::chrome::sftp::interactions::download_entries(&paths)
                        .into_iter()
                        .collect(),
                    FileTransferOrigin::Selection,
                    cx,
                );
            }
            SftpAction::RefreshPane(side) => {
                self.refresh_expanded_tree(*side, cx);
                return false; // Continue with the normal root listing.
            }
            SftpAction::ToggleTreeDir { side, dir_path } => {
                self.toggle_tree_directory(*side, dir_path, cx);
            }
            SftpAction::SetMoveCopyTarget(target) => {
                if matches!(&self.sftp_state.active_modal,
                    Some(SftpModalState::MoveCopy { target_dir, mutation, .. })
                        if !mutation.busy && target_dir != target)
                {
                    self.sftp_state.apply(action.clone());
                    self.suggest_move_directories(cx);
                }
            }
            SftpAction::CompleteMoveInput => {
                if !matches!(&self.sftp_state.active_modal,
                    Some(SftpModalState::MoveCopy { suggestions, selected: Some(i), mutation, .. })
                        if !mutation.busy && *i < suggestions.len())
                {
                    cx.propagate();
                    return true;
                }
                self.sftp_state.apply(action.clone());
                self.suggest_move_directories(cx);
            }
            SftpAction::ConfirmMoveInput(value) => {
                // Key events can arrive between frames. Consult the current highlight
                // before deciding whether Enter accepts a completion or moves files.
                if let Some(SftpModalState::MoveCopy { selected: Some(index), suggestions, target_dir, .. }) = &self.sftp_state.active_modal {
                    if let Some(path) = suggestions.get(*index) {
                        // Immediately after Tab the input widget may still contain the prefix.
                        if target_dir == value || target_dir == path {
                            self.sftp_state.apply(SftpAction::ChooseMoveDirectory(path.clone()));
                            cx.notify();
                            return true;
                        }
                    }
                }
                if crate::chrome::sftp::state::trim_path_input(value).is_empty() { return true; }
                self.sftp_state.apply(SftpAction::SetMoveCopyTarget(value.clone()));
                return self.handle_sftp_file_action(&SftpAction::SubmitMoveCopy, cx);
            }
            SftpAction::SubmitMoveCopy => {
                let Some(SftpModalState::MoveCopy {
                    mutation,
                    source_dir,
                    source_paths,
                    target_dir,
                    is_copy,
                    suggestions,
                    selected,
                    lookup,
                    error,
                    ..
                }) = self.sftp_state.active_modal.as_mut()
                else {
                    return true;
                };
                if mutation.busy {
                    return true;
                }
                let target = crate::chrome::sftp::state::trim_path_input(target_dir);
                if target.is_empty() {
                    *error = Some(netcatty_ui::i18n::Messages::current(cx).text("sftp.moveTo.placeholder").into());
                    cx.notify();
                    return true;
                }
                let relative = !*is_copy && move_directory::relative(target);
                let target = if relative { target.to_owned() } else { move_directory::resolve(source_dir, target) };
                let paths = if *is_copy || relative {
                    source_paths.clone()
                } else {
                    move_directory::movable(source_paths.clone(), &target)
                };
                if paths.is_empty() {
                    self.sftp_state.active_modal = None;
                    cx.notify();
                    return true;
                }
                let fs = mutation.fs_key.clone();
                let request = mutation.id;
                let is_copy = *is_copy;
                // Invalidate the debounced lookup even if preflight fails before it fires.
                *lookup = None;
                *selected = None;
                suggestions.clear();
                mutation.busy = true;
                *error = None;
                if relative {
                    self.move_to_relative_directory(fs, target, paths, request, cx);
                } else {
                    let origin = FileTransferOrigin::MoveCopyDialog { request, is_copy };
                    self.transfer_sftp_paths(fs.clone(), fs, target, paths, origin, cx);
                }
            }
            SftpAction::ConfirmClipboardUpload(request) => {
                if !matches!(&self.sftp_state.active_modal, Some(SftpModalState::ClipboardUpload { request: pending, .. }) if pending == request)
                {
                    return true;
                }
                if let Some(SftpModalState::ClipboardUpload {
                    side, target, directory, paths, images, ..
                }) = self.sftp_state.active_modal.take()
                {
                    if let Some(side) = self.resolve_upload_target(side, &target, cx) {
                        if !images.is_empty() {
                            let task = TokioRuntime::handle(cx)
                                .spawn_blocking(move || stage_clipboard_images(paths, images));
                            cx.spawn(async move |this, cx| {
                                let result = task.await
                                    .map_err(std::io::Error::other)
                                    .and_then(|result| result);
                                let _ = this.update(cx, |shell, cx| {
                                    let (paths, sources) = match result {
                                        Ok(batch) => batch,
                                        Err(err) => {
                                            toast_error(format!("Failed to stage pasted image: {err}"), Some("SFTP".into()));
                                            return;
                                        }
                                    };
                                    if let Some(side) = shell.resolve_upload_target(side, &target, cx) {
                                        // Hand off ownership to the path-based queue, including retries.
                                        shell.transfer_sftp_paths(
                                            LOCAL_FS_KEY.into(),
                                            target.fs_key,
                                            directory,
                                            paths,
                                            FileTransferOrigin::ClipboardUpload(side, Some(std::sync::Arc::new(sources))),
                                            cx,
                                        );
                                    }
                                });
                            }).detach();
                            cx.notify();
                            return true;
                        }
                        self.transfer_sftp_paths(
                            LOCAL_FS_KEY.into(),
                            target.fs_key,
                            directory,
                            paths,
                            FileTransferOrigin::ClipboardUpload(side, None),
                            cx,
                        );
                    }
                }
            }
            SftpAction::PasteNativeClipboard(side) | SftpAction::PasteClipboard(side) => {
                if self.sftp_state.visible_modal().is_some() {
                    return true;
                }
                if matches!(action, SftpAction::PasteNativeClipboard(_)) {
                    let mut paths = Vec::new();
                    let mut images = Vec::new();
                    let mut external_files = false;
                    if let Some(item) = netcatty_ui::clipboard::read_with_files(cx) {
                        for entry in item.into_entries() {
                            match entry {
                                ClipboardEntry::ExternalPaths(ext) => {
                                    external_files = true;
                                    paths.extend(self.native_upload_paths(&ext.0, cx));
                                }
                                ClipboardEntry::Image(image) => images.push(image),
                                ClipboardEntry::String(_) => {}
                            }
                        }
                    }
                    // Never fall through to an unrelated internal cut after
                    // rejecting every path in an external file paste.
                    if external_files && paths.is_empty() {
                        return true;
                    }
                    // The same clipboard may carry a file and its thumbnail.
                    // Path-backed files always win, and must never be written to.
                    if !paths.is_empty() {
                        images.clear();
                        // Native providers can repeat the same source across clipboard entries.
                        // Keep the first exact path, including distinct files with the same name.
                        let mut seen = std::collections::HashSet::new();
                        paths.retain(|path| seen.insert(path.clone()));
                    } else {
                        for image in &images {
                            match clipboard_image_path(image) {
                                Ok(path) => paths.push(path),
                                Err(err) => {
                                    toast_error(format!("Cannot prepare clipboard image path: {err}"), Some("SFTP".into()));
                                    return true;
                                }
                            }
                        }
                    }
                    if !paths.is_empty() {
                        if let Some(tab) = self.sftp_state.pane(*side).active_tab() {
                            use crate::chrome::sftp::state::SftpViewMode;
                            // Filtering hides list rows without changing the selection.
                            // A mixed selection must not become a single upload target.
                            let folder = match tab.view_mode {
                                SftpViewMode::List if tab.selected_names.len() == 1 => self
                                    .sftp_state
                                    .raw_entries(&tab.fs_key, &tab.current_path)
                                    .iter()
                                    .find(|entry| {
                                        entry.name != ".."
                                            && tab.selected_names.contains(&entry.name)
                                            && entry.is_navigable_dir()
                                    })
                                    .map(|entry| join_posix_path(&tab.current_path, &entry.name)),
                                SftpViewMode::List => None,
                                SftpViewMode::Tree => {
                                    let mut folders = self.sftp_state.visible_rows(tab)
                                        .into_iter()
                                        .filter(|(entry, _, _)| {
                                            entry.is_navigable_dir() && entry.name != ".."
                                        })
                                        .map(|(entry, _, parent)| join_posix_path(&parent, &entry.name))
                                        .filter(|path| tab.selected_tree_paths.contains(path));
                                    folders.next().filter(|_| folders.next().is_none())
                                }
                            };
                            self.sftp_state.active_modal = Some(SftpModalState::ClipboardUpload {
                                images: images.into_iter().map(std::sync::Arc::new).collect(),
                                request: uuid::Uuid::new_v4(),
                                side: *side,
                                target: self.capture_upload_target(tab),
                                directory: folder.unwrap_or_else(|| tab.current_path.clone()),
                                paths,
                            });
                            self.sftp_state.active_popover = None;
                            cx.notify();
                        }
                        return true;
                    }
                }
                self.paste_internal_clipboard(*side, cx);
            }
            SftpAction::RequestUploadFiles { side, target_dir }
            | SftpAction::RequestUploadFolder { side, target_dir } => {
                let Some(tab) = self.sftp_state.pane(*side).active_tab() else {
                    return true;
                };
                let target = self.capture_upload_target(tab);
                let side = *side;
                let dest = target_dir.clone();
                let folders = matches!(action, SftpAction::RequestUploadFolder { .. });
                let options = Self::upload_picker_options(folders, cx);
                let picker = cx.prompt_for_paths(options);
                self.sftp_state.active_popover = None;
                cx.spawn(async move |this, cx| match picker.await {
                    Ok(Ok(Some(paths))) => {
                        let _ = this.update(cx, |shell, cx| {
                            if shell.resolve_upload_target(side, &target, cx).is_none() {
                                return;
                            }
                            let paths = shell.picked_upload_paths(&paths, folders, cx);
                            if paths.is_empty() {
                                return;
                            }
                            shell.transfer_sftp_paths(
                                LOCAL_FS_KEY.into(),
                                target.fs_key,
                                dest,
                                paths,
                                FileTransferOrigin::ExternalUpload(side, if folders { UploadSource::Folder } else { UploadSource::Files }),
                                cx,
                            )
                        });
                    }
                    Ok(Err(err)) => {
                        toast_error(err.to_string(), Some("SFTP".into()));
                    }
                    _ => {}
                })
                .detach();
            }
            SftpAction::RequestDownloadToLocal { side, paths } => {
                let Some(tab) = self.sftp_state.pane(*side).active_tab() else {
                    return true;
                };
                self.request_sftp_download(
                    *side, tab.fs_key.clone(), tab.label.clone(), paths,
                    FileTransferOrigin::Selection, cx,
                );
            }
            _ => return false,
        }
        cx.notify();
        true
    }

}
