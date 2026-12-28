use super::*;

impl CodeEditorState {
    // Editor surfaces share one application-wide registry across independent
    // shells. A renderer-local sequence can replace another document's input.
    fn next_tab_id() -> String {
        format!("edt_{}", uuid::Uuid::new_v4())
    }

    /// Open a file into the multi-tab editor (backward-compatible signature).
    /// - Uses POSIX path normalization for dedup (`sftp-113`).
    /// - Detects language from full `path` so path-contextual Nginx rules work (`sftp-026`, `sftp-744`).
    /// - If the tab already exists and is clean (`!dirty`) and `content` differs (e.g. async read resolved),
    ///   updates its content instead of silently dropping real file content (`sftp-016`).
    #[cfg(test)]
    pub fn open_file(&mut self, title: String, path: String, host_label: String, content: String) {
        self.open_file_scoped(
            host_label.clone(),
            String::new(),
            host_label.clone(),
            host_label,
            title,
            path,
            content,
        );
    }

    /// Open or focus a file tab with full SFTP ownership metadata (`session_id`, `sftp_tab_id`, `host_id`).
    #[allow(clippy::too_many_arguments)]
    pub fn open_file_scoped(
        &mut self,
        session_id: String,
        sftp_tab_id: String,
        host_id: String,
        host_label: String,
        title: String,
        path: String,
        raw_content: String,
    ) -> String {
        let norm_path = normalize_posix_path(&path);
        let (has_bom, content) = split_utf8_bom(&raw_content);
        let line_ending = LineEnding::detect(&content);

        if let Some(existing) = self.tabs.iter_mut().find(|t| {
            normalize_posix_path(&t.path) == norm_path
                && ((t.session_id == session_id && !session_id.is_empty())
                    || (session_id.is_empty() && t.session_id.is_empty() && t.host_label == host_label))
        }) {
            let id = existing.id.clone();
            if existing.loading || (!existing.is_dirty() && !content.is_empty() && existing.content != content) {
                existing.saved_format = SavedFormat::loaded(&existing.encoding, has_bom, &content);
                existing.content = content.clone();
                existing.saved_content = content;
                existing.dirty = false;
                existing.loading = false;
                existing.has_bom = has_bom;
                existing.line_ending = line_ending;
            }
            if existing.placement == EditorTabPlacement::Window {
                self.active_detached_tab_id = Some(id.clone());
            } else {
                self.active_tab_id = Some(id.clone());
            }
            return id;
        }

        let detect_target = if path.is_empty() { title.as_str() } else { path.as_str() };
        let language_id = get_language_id(detect_target).to_string();
        let language = get_language_name(&language_id);
        let badge = language_badge_for_id(&language_id).to_string();
        let id = Self::next_tab_id();
        let tab = EditorTab {
            editor_endpoint: None,
            find_edit_revision: 0,
            find: Default::default(),
            find_scope: None,
            id: id.clone(),
            title,
            path,
            host_id,
            host_label,
            session_id,
            sftp_tab_id,
            saved_format: SavedFormat::loaded("UTF-8", has_bom, &content),
            saved_content: content.clone(),
            content,
            dirty: false,
            language_id,
            language,
            language_badge: badge,
            encoding: "UTF-8".to_string(),
            line_ending,
            has_bom,
            word_wrap: self.word_wrap,
            loading: false,
            saving_state: EditorSavingState::Idle,
            save_error: None,
            can_copy_remote: false,
            copy_status: EditorCopyStatus::default(),
            placement: EditorTabPlacement::Tab,
            window_dirty: false,
            view_state: None,
            cursor_line: 1,
            cursor_col: 1,
        };
        self.tabs.push(tab);
        self.active_tab_id = Some(id.clone());
        id
    }

    /// Open a tab in `loading = true` state with NO fake placeholder content (`sftp-016`, `sftp-090`).
    #[allow(clippy::too_many_arguments)]
    #[cfg(test)]
    pub fn open_tab_loading(
        &mut self,
        session_id: String,
        sftp_tab_id: String,
        host_id: String,
        host_label: String,
        title: String,
        path: String,
        file_size: Option<u64>,
    ) -> Result<String, String> {
        assert_sftp_file_fits_builtin_editor(file_size)?;
        let norm_path = normalize_posix_path(&path);
        if let Some(existing) = self.tabs.iter().find(|t| {
            normalize_posix_path(&t.path) == norm_path
                && ((t.session_id == session_id && !session_id.is_empty())
                    || (session_id.is_empty() && t.session_id.is_empty() && t.host_label == host_label))
        }) {
            let id = existing.id.clone();
            if existing.placement == EditorTabPlacement::Window {
                self.active_detached_tab_id = Some(id.clone());
            } else {
                self.active_tab_id = Some(id.clone());
            }
            return Ok(id);
        }

        let detect_target = if path.is_empty() { title.as_str() } else { path.as_str() };
        let language_id = get_language_id(detect_target).to_string();
        let language = get_language_name(&language_id);
        let badge = language_badge_for_id(&language_id).to_string();
        let id = Self::next_tab_id();
        self.tabs.push(EditorTab {
            editor_endpoint: None,
            find_edit_revision: 0,
            find: Default::default(),
            find_scope: None,
            id: id.clone(),
            title,
            path,
            host_id,
            host_label,
            session_id,
            sftp_tab_id,
            content: String::new(),
            saved_format: SavedFormat::loaded("UTF-8", false, ""),
            saved_content: String::new(),
            dirty: false,
            language_id,
            language,
            language_badge: badge,
            encoding: "UTF-8".to_string(),
            line_ending: LineEnding::Lf,
            has_bom: false,
            word_wrap: self.word_wrap,
            loading: true,
            saving_state: EditorSavingState::Idle,
            save_error: None,
            can_copy_remote: false,
            copy_status: EditorCopyStatus::default(),
            placement: EditorTabPlacement::Tab,
            window_dirty: false,
            view_state: None,
            cursor_line: 1,
            cursor_col: 1,
        });
        self.active_tab_id = Some(id.clone());
        Ok(id)
    }

    /// Populate a loading tab once async `read_text_file` resolves (`sftp-016`, `sftp-018`).
    pub fn finish_open_tab_loaded(&mut self, tab_id: &str, raw_content: String) {
        if !self.tabs.iter().any(|tab|tab.id==tab_id && tab.loading) {return;}
        let (has_bom, content) = split_utf8_bom(&raw_content);
        let line_ending = LineEnding::detect(&content);
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.saved_format = SavedFormat::loaded(&tab.encoding, has_bom, &content);
            tab.window_dirty = false;
            tab.content = content.clone();
            tab.saved_content = content;
            tab.dirty = false;
            tab.loading = false;
            tab.has_bom = has_bom;
            tab.line_ending = line_ending;
            tab.save_error = None;
            tab.saving_state = EditorSavingState::Idle;
        }
        self.save_registry.coordinator_mut(tab_id).reset();
    }

    /// Handle async `read_text_file` failure cleanly (closes empty loading tab + emits error toast).
    pub fn finish_open_tab_error(&mut self, tab_id: &str, error: String) {
        if self.tabs.iter().any(|t| t.id == tab_id && t.loading) {
            self.force_close_tab(tab_id);
        }
        self.pending_toasts.push(EditorToast::Error {
            title: "SFTP".to_string(),
            message: error,
        });
    }

    /// Open `TextEditorModal` with real loaded content (checks 10 MB limit, resets coordinator,
    /// infers language from `file_path`, `sftp-015..sftp-018`).
    #[allow(clippy::too_many_arguments)]
    #[cfg(test)]
    pub fn open_modal(
        &mut self,
        session_id: impl Into<String>,
        sftp_tab_id: impl Into<String>,
        host_id: impl Into<String>,
        host_label: impl Into<String>,
        file_name: impl Into<String>,
        file_path: impl Into<String>,
        initial_content: impl Into<String>,
        file_size: Option<u64>,
    ) -> Result<(), String> {
        assert_sftp_file_fits_builtin_editor(file_size)?;
        if let Some(prev) = self.modal.as_mut() {
            prev.save_coordinator.reset();
        }
        self.picker = None;
        self.status_notice = None;
        self.unmount_modal_prompt();
        self.modal = Some(TextEditorModalState::open(
            session_id,
            sftp_tab_id,
            host_id,
            host_label,
            file_name,
            file_path,
            initial_content,
            self.word_wrap,
        ));
        Ok(())
    }

    /// Open `TextEditorModal` in loading state before async `read_text_file` completes.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_open_modal_loading(
        &mut self,
        session_id: impl Into<String>,
        sftp_tab_id: impl Into<String>,
        host_id: impl Into<String>,
        host_label: impl Into<String>,
        file_name: impl Into<String>,
        file_path: impl Into<String>,
        file_size: Option<u64>,
    ) -> Result<(), String> {
        assert_sftp_file_fits_builtin_editor(file_size)?;
        if let Some(prev) = self.modal.as_mut() {
            prev.save_coordinator.reset();
        }
        self.status_notice = None;
        self.unmount_modal_prompt();
        self.modal = Some(TextEditorModalState::open_loading(
            session_id,
            sftp_tab_id,
            host_id,
            host_label,
            file_name,
            file_path,
            self.word_wrap,
        ));
        Ok(())
    }

    pub fn finish_open_modal_loaded(&mut self, raw_content: String) {
        if let Some(modal) = self.modal.as_mut() {
            let (has_bom, content) = split_utf8_bom(&raw_content);
            modal.save_coordinator.reset();
            modal.line_ending = LineEnding::detect(&content);
            modal.has_bom = has_bom;
            modal.saved_format = SavedFormat::loaded(&modal.encoding, has_bom, &content);
            modal.baseline_content = content.clone();
            modal.content = content;
            modal.loading = false;
            modal.saving_state = EditorSavingState::Idle;
            modal.save_error = None;
            modal.view_state = None;
        }
    }

    pub fn finish_open_modal_error(&mut self, error: String) {
        self.unmount_modal_prompt();
        self.modal = None;
        self.pending_toasts.push(EditorToast::Error {
            title: "SFTP".to_string(),
            message: error,
        });
    }

    /// Open `FileOpenerDialog` for an SFTP file (`sftp-001..sftp-014`).
    pub fn open_file_opener_dialog(
        &mut self,
        file_name: impl Into<String>,
        full_path: impl Into<String>,
        session_id: impl Into<String>,
        host_label: impl Into<String>,
    ) {
        self.file_opener = Some(FileOpenerDialogState::open(
            file_name, full_path, session_id, host_label,
        ));
    }

    /// Promote the open `TextEditorModal` into a top-level `EditorTab`
    /// (`TextEditorModal.tsx:224-236`, `editorTabStore.ts:253-309`, `sftp-021`, `sftp-114`, `sftp-746`).
    pub fn promote_modal_to_tab(&mut self) -> Result<Option<String>, String> {
        let Some(modal) = self.modal.as_ref() else {
            return Ok(None);
        };
        let Some(snapshot) = modal.snapshot() else {
            // Blocked while saving (`TextEditorModal.test.tsx:33-45`)
            return Ok(None);
        };
        let session_id = modal.session_id.clone();
        let sftp_tab_id = modal.sftp_tab_id.clone();
        let host_id = modal.host_id.clone();
        let host_label = modal.host_label.clone();
        let remote_path = modal.file_path.clone();
        let encoding = modal.encoding.clone();
        let line_ending = modal.line_ending;
        let has_bom = modal.has_bom;

        let tab_id = self.promote_snapshot_to_tab(
            session_id,
            sftp_tab_id,
            host_id,
            host_label,
            remote_path,
            encoding,
            line_ending,
            has_bom,
            snapshot,
            EditorTabPlacement::Tab,
        )?;
        self.unmount_modal_prompt();
        self.modal = None;
        self.active_tab_id = Some(tab_id.clone());
        Ok(Some(tab_id))
    }

    /// Promote an explicit `TextEditorModalSnapshot` into `tabs` (`editorTabStore.ts:253-309`).
    /// Fallback language inference inspects full `remote_path` when `snapshot.language_id` is empty (`sftp-746`).
    #[allow(clippy::too_many_arguments)]
    pub fn promote_snapshot_to_tab(
        &mut self,
        session_id: String,
        sftp_tab_id: String,
        host_id: String,
        host_label: String,
        remote_path: String,
        encoding: String,
        line_ending: LineEnding,
        has_bom: bool,
        snapshot: TextEditorModalSnapshot,
        placement: EditorTabPlacement,
    ) -> Result<String, String> {
        let norm_path = normalize_posix_path(&remote_path);
        let source = self.modal.as_ref()
            .filter(|m| m.file_path == remote_path && m.session_id == session_id);
        let editor_endpoint = source.and_then(|m| m.editor_endpoint.clone());
        let saved_format = source
            .map(|m| m.saved_format.clone())
            .unwrap_or_else(|| SavedFormat::loaded(&encoding, has_bom, &snapshot.baseline_content));
        let dirty = snapshot.content != snapshot.baseline_content || saved_format.changed(&encoding, has_bom, line_ending, &snapshot.content);
        let resolved_lang_id = if snapshot.language_id.trim().is_empty() {
            let target = if remote_path.is_empty() {
                snapshot.file_name.as_str()
            } else {
                remote_path.as_str()
            };
            get_language_id(target).to_string()
        } else {
            resolve_language_id(&snapshot.language_id).to_string()
        };

        if let Some(existing) = self
            .tabs
            .iter_mut()
            .find(|t| t.session_id == session_id && normalize_posix_path(&t.path) == norm_path)
        {
            if existing.placement == EditorTabPlacement::Window {
                if dirty {
                    return Err(
                        "This file is already open in the editor window. Your changes are still in this dialog. Dock or close the existing editor before transferring these changes."
                            .to_string(),
                    );
                }
                return Ok(existing.id.clone());
            }
            if existing.editor_endpoint.is_some() && existing.editor_endpoint != editor_endpoint {
                return Err("SFTP connection changed while editing".into());
            }
            existing.editor_endpoint = editor_endpoint;
            existing.content = snapshot.content.clone();
            existing.saved_content = snapshot.baseline_content.clone();
            existing.saved_format = saved_format;
            existing.encoding = encoding;
            existing.has_bom = has_bom;
            existing.line_ending = line_ending;
            existing.dirty = dirty;
            existing.word_wrap = snapshot.word_wrap;
            existing.view_state = snapshot.view_state;
            existing.placement = placement;
            existing.window_dirty = false;
            return Ok(existing.id.clone());
        }

        let id = Self::next_tab_id();
        let language = get_language_name(&resolved_lang_id);
        let badge = language_badge_for_id(&resolved_lang_id).to_string();
        let cursor_line = snapshot.view_state.as_ref().map_or(1, |v| v.cursor_line);
        let cursor_col = snapshot.view_state.as_ref().map_or(1, |v| v.cursor_col);
        self.tabs.push(EditorTab {
            find_edit_revision: 0,
            find: Default::default(),
            find_scope: None,
            id: id.clone(),
            editor_endpoint,
            title: snapshot.file_name,
            path: remote_path,
            host_id,
            host_label,
            session_id,
            sftp_tab_id,
            content: snapshot.content,
            saved_format,
            saved_content: snapshot.baseline_content,
            dirty,
            language_id: resolved_lang_id,
            language,
            language_badge: badge,
            encoding,
            line_ending,
            has_bom,
            word_wrap: snapshot.word_wrap,
            loading: false,
            saving_state: EditorSavingState::Idle,
            save_error: None,
            can_copy_remote: false,
            copy_status: EditorCopyStatus::default(),
            placement,
            window_dirty: placement == EditorTabPlacement::Window && dirty,
            view_state: snapshot.view_state,
            cursor_line,
            cursor_col,
        });
        if placement == EditorTabPlacement::Window {
            self.active_detached_tab_id = Some(id.clone());
        } else {
            self.active_tab_id = Some(id.clone());
        }
        Ok(id)
    }

    /// Pop out `TextEditorModal` directly to detached `EditorWindowPage` (`sftp-022`, `sftp-746`).
    pub fn pop_out_modal(&mut self) -> Result<Option<EditorWindowTabSnapshot>, String> {
        let Some(modal) = self.modal.as_ref() else {
            return Ok(None);
        };
        let Some(snapshot) = modal.snapshot() else {
            return Ok(None);
        };
        let session_id = modal.session_id.clone();
        let sftp_tab_id = modal.sftp_tab_id.clone();
        let host_id = modal.host_id.clone();
        let host_label = modal.host_label.clone();
        let remote_path = modal.file_path.clone();
        let encoding = modal.encoding.clone();
        let line_ending = modal.line_ending;
        let has_bom = modal.has_bom;

        let tab_id = self.promote_snapshot_to_tab(
            session_id,
            sftp_tab_id,
            host_id,
            host_label,
            remote_path,
            encoding,
            line_ending,
            has_bom,
            snapshot,
            EditorTabPlacement::Window,
        )?;
        self.unmount_modal_prompt();
        self.modal = None;
        self.active_detached_tab_id = Some(tab_id.clone());
        Ok(self.tabs.iter().find(|t| t.id == tab_id).map(EditorTab::to_window_snapshot))
    }

    /// Pop out an existing in-app `EditorTab` into detached `EditorWindowPage`
    /// (`editorWindowClient.ts:44-69`, `sftp-049`, `sftp-086`).
    pub fn pop_out_tab(&mut self, tab_id: &str) -> Option<EditorWindowTabSnapshot> {
        if self.unsaved_prompt.pending.as_ref().and_then(|p| p.target.current_tab_id()) == Some(tab_id) {
            return None;
        }
        let tab = self.tabs.iter_mut().find(|t| t.id == tab_id)?;
        if tab.is_saving() || tab.loading {
            return None;
        }
        let dirty = tab.is_dirty();
        tab.placement = EditorTabPlacement::Window;
        tab.window_dirty = dirty;
        let snapshot = tab.to_window_snapshot();
        self.active_detached_tab_id = Some(tab_id.to_string());
        if self.active_tab_id.as_deref() == Some(tab_id) {
            self.active_tab_id = self
                .tabs
                .iter()
                .rev()
                .find(|t| t.placement == EditorTabPlacement::Tab)
                .map(|t| t.id.clone());
        }
        Some(snapshot)
    }

    /// Begin docking a detached tab back to main window (`editorWindowClient.ts:155-177`, `sftp-041`):
    /// locks tab as `Saving` while transfer ack is pending so edits cannot race transfer.
    pub fn begin_dock_detached_tab(&mut self, tab_id: &str) -> Result<EditorWindowTabSnapshot, String> {
        let Some(tab) = self.tabs.iter_mut()
            .find(|t| t.id == tab_id && t.placement == EditorTabPlacement::Window)
        else {
            return Err("Editor tab closed".to_string());
        };
        if tab.is_saving() || tab.loading || tab.copy_status.pending.is_some()
            || self.detached_unsaved_prompt.pending.as_ref().and_then(|p| p.target.current_tab_id()) == Some(tab_id)
            || self.dock_restore_states.contains_key(tab_id)
        {
            return Err("Editor tab is busy".to_string());
        }
        self.dock_restore_states
            .insert(tab_id.to_string(), (tab.saving_state, tab.save_error.clone()));
        tab.saving_state = EditorSavingState::Saving;
        Ok(tab.to_window_snapshot())
    }

    /// Complete dock transfer (`EditorWindowPage.tsx:251-266`, `EditorWindowPage.performance.test.ts:128-139`):
    /// - On success: moves placement back to `Tab`, focuses it in main window, updates
    ///   `active_detached_tab_id` ONLY if `tab_id` was still the active detached tab (never steals focus!).
    /// - On failure: restores prior `saving_state` and `save_error`, emits `toast.error`.
    pub fn finish_dock_detached_tab(&mut self, tab_id: &str, success: bool, error: Option<String>) {
        let Some((previous_state, previous_error)) = self.dock_restore_states.remove(tab_id) else {
            return;
        };
        let Some(tab) = self.tabs.iter_mut()
            .find(|t| t.id == tab_id && t.placement == EditorTabPlacement::Window)
        else {
            return;
        };
        if success {
            tab.placement = EditorTabPlacement::Tab;
            tab.window_dirty = false;
            tab.saving_state = EditorSavingState::Idle;
            tab.save_error = None;
            self.active_tab_id = Some(tab_id.to_string());
            // Do NOT steal detached window focus if user switched to another tab while ack was pending!
            if self.active_detached_tab_id.as_deref() == Some(tab_id) {
                self.active_detached_tab_id = self
                    .tabs
                    .iter()
                    .rev()
                    .find(|t| t.placement == EditorTabPlacement::Window)
                    .map(|t| t.id.clone());
            }
        } else {
            tab.saving_state = previous_state;
            tab.save_error = previous_error;
            self.pending_toasts.push(EditorToast::Error {
                title: "SFTP".to_string(),
                message: error.unwrap_or_else(|| "Failed to dock editor tab".to_string()),
            });
        }
    }

    /// Convenience synchronous dock when both main & detached state live in the same GPUI process.
    pub fn dock_detached_tab(&mut self, tab_id: &str) -> bool {
        match self.begin_dock_detached_tab(tab_id) {
            Ok(_) => {
                self.finish_dock_detached_tab(tab_id, true, None);
                true
            }
            Err(err) => {
                // A rejected request never acquired the save or transfer in progress.
                self.pending_toasts.push(EditorToast::Error {
                    title: "SFTP".to_string(),
                    message: err,
                });
                false
            }
        }
    }

    /// App-quit dirty check (`EditorWindowPage.tsx:284-290`, `sftp-044`).
    /// Returns `true` to block quit when any modal, in-app tab, or detached tab is dirty.
    pub fn has_unsaved_editors(&self) -> bool {
        self.modal.as_ref().is_some_and(TextEditorModalState::is_dirty)
            || self.tabs.iter().any(EditorTab::is_dirty)
    }

    pub fn check_dirty_editors_for_quit(&mut self, messages: netcatty_ui::i18n::Messages) -> bool {
        if !self.has_unsaved_editors() {
            return false;
        }
        self.pending_toasts.push(EditorToast::Warning {
            title: "SFTP".to_string(),
            message: messages.text("sftp.editor.quitBlockedByDirty").into(),
        });
        true
    }

    /// Returns `true` when at least one in-app `EditorTab` (`placement == Tab`) is open.
    pub fn is_open(&self) -> bool {
        self.tabs
            .iter()
            .any(|t| t.placement == EditorTabPlacement::Tab)
    }

}
