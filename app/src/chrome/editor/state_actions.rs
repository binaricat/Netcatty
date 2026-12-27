use super::*;

#[cfg(test)]
mod tests;

impl CodeEditorState {
    pub fn has_unsaved_prompt(&self) -> bool {
        self.unsaved_prompt.is_open() || self.detached_unsaved_prompt.is_open()
    }

    // GPUI keeps the pending continuation on the editor itself. Replacing
    // a modal prompt must release its close guard just like resolving Cancel.
    pub(super) fn open_unsaved_prompt(&mut self, file_name: String, target: PendingCloseTarget) {
        if target.current_tab_id().is_some_and(|id| {
            self.tabs.iter().any(|t| t.id == id && t.placement == EditorTabPlacement::Window)
        }) {
            self.detached_unsaved_prompt.open(file_name, target);
            return;
        }
        let (_, prior) = self.unsaved_prompt.open(file_name, target);
        if matches!(prior.map(|p| p.target), Some(PendingCloseTarget::Modal)) {
            if let Some(modal) = self.modal.as_mut() {
                modal.close_prompt_in_flight = false;
            }
        }
    }

    pub(super) fn unmount_modal_prompt(&mut self) {
        if self.unsaved_prompt.pending.as_ref().is_some_and(|p| p.target == PendingCloseTarget::Modal) {
            self.unsaved_prompt.cancel_on_unmount();
        }
    }


    /// Resolve the active `UnsavedChangesDialog` prompt (`sftp-117..sftp-125`).
    pub fn resolve_unsaved_prompt(&mut self, choice: UnsavedChoice) -> UnsavedPromptResolution {
        self.resolve_window_prompt(false, choice)
    }

    pub fn resolve_detached_unsaved_prompt(&mut self, choice: UnsavedChoice) -> UnsavedPromptResolution {
        self.resolve_window_prompt(true, choice)
    }

    fn resolve_window_prompt(&mut self, detached: bool, choice: UnsavedChoice) -> UnsavedPromptResolution {
        let prompts = if detached { &mut self.detached_unsaved_prompt } else { &mut self.unsaved_prompt };
        let Some((prompt, choice)) = prompts.resolve(choice) else {
            return UnsavedPromptResolution::NoOp;
        };
        match prompt.target {
            PendingCloseTarget::ReloadTab(id) => {
                if choice == UnsavedChoice::Discard {
                    if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
                        tab.loading = true;
                        tab.save_error = None;
                        self.active_tab_id = Some(id);
                    }
                    UnsavedPromptResolution::Reloading
                } else {
                    UnsavedPromptResolution::Cancelled
                }
            }
            PendingCloseTarget::Modal => {
                match choice {
                    UnsavedChoice::Cancel => {
                        if let Some(m) = self.modal.as_mut() {
                            m.close_prompt_in_flight = false;
                            m.pending_close_after_save = false;
                        }
                        UnsavedPromptResolution::Cancelled
                    }
                    UnsavedChoice::Discard => {
                        if let Some(m) = self.modal.as_mut() {
                            m.save_coordinator.reset();
                        }
                        self.modal = None;
                        UnsavedPromptResolution::Discarded {
                            closed_ids: vec!["__modal__".to_string()],
                        }
                    }
                    UnsavedChoice::Save => {
                        if let Some(m) = self.modal.as_mut() {
                            m.pending_close_after_save = true;
                        }
                        if let Some(ticket) = self.begin_save_modal() {
                            UnsavedPromptResolution::SavingBeforeClose { ticket }
                        } else {
                            if let Some(m) = self.modal.as_mut() {
                                m.close_prompt_in_flight = false;
                                m.pending_close_after_save = false;
                            }
                            UnsavedPromptResolution::Cancelled
                        }
                    }
                }
            }
            PendingCloseTarget::Tab(tab_id) | PendingCloseTarget::DetachedTab(tab_id) => {
                match choice {
                    UnsavedChoice::Cancel => UnsavedPromptResolution::Cancelled,
                    UnsavedChoice::Discard => {
                        self.force_close_tab(&tab_id);
                        UnsavedPromptResolution::Discarded {
                            closed_ids: vec![tab_id],
                        }
                    }
                    UnsavedChoice::Save => {
                        if !self.pending_close_after_save.contains(&tab_id) {
                            self.pending_close_after_save.push(tab_id.clone());
                        }
                        if let Some(ticket) = self.begin_save_tab(&tab_id) {
                            UnsavedPromptResolution::SavingBeforeClose { ticket }
                        } else {
                            UnsavedPromptResolution::Cancelled
                        }
                    }
                }
            }
            PendingCloseTarget::AllTabs {
                mut remaining_tab_ids,
            } => match choice {
                UnsavedChoice::Cancel => UnsavedPromptResolution::Cancelled,
                UnsavedChoice::Discard => {
                    let mut closed_ids = Vec::new();
                    if let Some(first) = remaining_tab_ids.first().cloned() {
                        self.force_close_tab(&first);
                        closed_ids.push(first);
                        remaining_tab_ids.remove(0);
                    }
                    // Continue through remaining tabs
                    let mut next_dirty = Vec::new();
                    for id in remaining_tab_ids {
                        let dirty = self
                            .tabs
                            .iter()
                            .find(|t| t.id == id)
                            .is_some_and(EditorTab::is_dirty);
                        if dirty {
                            next_dirty.push(id);
                        } else if self.force_close_tab(&id) {
                            closed_ids.push(id);
                        }
                    }
                    if let Some(first_id) = next_dirty.first().cloned() {
                        if let Some(t) = self.tabs.iter().find(|t| t.id == first_id) {
                            self.open_unsaved_prompt(
                                t.title.clone(),
                                PendingCloseTarget::AllTabs {
                                    remaining_tab_ids: next_dirty,
                                },
                            );
                        }
                    }
                    UnsavedPromptResolution::Discarded { closed_ids }
                }
                UnsavedChoice::Save => {
                    if let Some(first) = remaining_tab_ids.first().cloned() {
                        if !self.pending_close_after_save.contains(&first) {
                            self.pending_close_after_save.push(first.clone());
                        }
                        if let Some(ticket) = self.begin_save_tab(&first) {
                            return UnsavedPromptResolution::SavingBeforeClose { ticket };
                        }
                    }
                    UnsavedPromptResolution::Cancelled
                }
            },
            PendingCloseTarget::OwnedBySftp {
                session_id,
                sftp_tab_id,
                mut remaining_tab_ids,
            } => match choice {
                UnsavedChoice::Cancel => UnsavedPromptResolution::Cancelled,
                UnsavedChoice::Discard => {
                    let mut closed_ids = Vec::new();
                    if let Some(first) = remaining_tab_ids.first().cloned() {
                        self.force_close_tab(&first);
                        closed_ids.push(first);
                        remaining_tab_ids.remove(0);
                    }
                    if let Some(next_id) = remaining_tab_ids.first().cloned() {
                        if let Some(t) = self.tabs.iter().find(|t| t.id == next_id) {
                            self.open_unsaved_prompt(
                                t.title.clone(),
                                PendingCloseTarget::OwnedBySftp {
                                    session_id,
                                    sftp_tab_id,
                                    remaining_tab_ids,
                                },
                            );
                        }
                    }
                    UnsavedPromptResolution::Discarded { closed_ids }
                }
                UnsavedChoice::Save => {
                    if let Some(first) = remaining_tab_ids.first().cloned() {
                        if !self.pending_close_after_save.contains(&first) {
                            self.pending_close_after_save.push(first.clone());
                        }
                        if let Some(ticket) = self.begin_save_tab(&first) {
                            return UnsavedPromptResolution::SavingBeforeClose { ticket };
                        }
                    }
                    UnsavedPromptResolution::Cancelled
                }
            },
        }
    }

    /// Take all queued `SaveTicket`s for the shell/runtime to execute asynchronously.
    pub fn drain_save_tickets(&mut self) -> Vec<SaveTicket> {
        std::mem::take(&mut self.pending_save_tickets)
    }

    /// Take all queued `EditorToast`s for the shell toast host to display.
    pub fn drain_toasts(&mut self) -> Vec<EditorToast> {
        std::mem::take(&mut self.pending_toasts)
    }

    // A detached window and the main editor can both render a toolbar.
    // A picker only belongs to the document that opened it in that window.
    pub(super) fn picker_for(&self, chrome: EditorChromeMode, document: &str) -> Option<EditorPicker> {
        let slot = if chrome == EditorChromeMode::Window { &self.detached_picker } else { &self.picker };
        slot.as_ref().filter(|(id, _)| id == document).map(|(_, kind)| *kind)
    }

    #[cfg(all(test, feature = "ui-tests"))]
    pub(crate) fn language_picker_open(&self) -> bool {
        matches!(self.picker, Some((_, EditorPicker::Language)))
    }

    fn active_picker_mut(&mut self) -> &mut Option<(String, EditorPicker)> {
        if self.dispatch_to_detached { &mut self.detached_picker } else { &mut self.picker }
    }

    fn toggle_picker(&mut self, kind: EditorPicker) {
        let document = if let Some(modal) = self.modal.as_ref().filter(|_| !self.dispatch_to_detached) {
            format!("modal-{}", modal.instance_id)
        } else if let Some(tab) = self.active_tab() {
            tab.id.clone()
        } else {
            return;
        };
        let slot = self.active_picker_mut();
        let next = (document, kind);
        *slot = (slot.as_ref() != Some(&next)).then_some(next);
    }

    pub fn apply(&mut self, action: EditorAction) {
        self.apply_with_edits(action, &[]);
    }

    pub(super) fn apply_with_edits(&mut self, action: EditorAction, edits: &[netcatty_editor_core::scope_edits::Edit]) {
        match action {
            EditorAction::SelectTab(tab_id) => {
                if self
                    .tabs
                    .iter()
                    .any(|t| t.id == tab_id && t.placement == EditorTabPlacement::Tab)
                {
                    self.active_tab_id = Some(tab_id);
                    self.picker = None;
                }
            }
            EditorAction::SelectDetachedTab(tab_id) => {
                if self
                    .tabs
                    .iter()
                    .any(|t| t.id == tab_id && t.placement == EditorTabPlacement::Window)
                {
                    self.active_detached_tab_id = Some(tab_id);
                    self.detached_picker = None;
                }
            }
            EditorAction::CloseTab(tab_id) | EditorAction::RequestCloseTab(tab_id) => {
                self.request_close_tab(&tab_id);
            }
            EditorAction::RequestCloseDetachedTab(tab_id) => {
                self.request_close_tab(&tab_id);
            }
            EditorAction::CloseAllTabs | EditorAction::RequestCloseAllTabs => {
                let in_app_ids: Vec<String> = self
                    .tabs
                    .iter()
                    .filter(|t| t.placement == EditorTabPlacement::Tab)
                    .map(|t| t.id.clone())
                    .collect();
                let mut dirty_ids = Vec::new();
                for id in in_app_ids {
                    let dirty = self
                        .tabs
                        .iter()
                        .find(|t| t.id == id)
                        .is_some_and(EditorTab::is_dirty);
                    if dirty {
                        dirty_ids.push(id);
                    } else {
                        self.force_close_tab(&id);
                    }
                }
                if let Some(first_id) = dirty_ids.first().cloned() {
                    if let Some(tab) = self.tabs.iter().find(|t| t.id == first_id) {
                        self.open_unsaved_prompt(
                            tab.title.clone(),
                            PendingCloseTarget::AllTabs {
                                remaining_tab_ids: dirty_ids,
                            },
                        );
                    }
                }
            }
            EditorAction::UpdateContent { tab_id, content } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    if tab.is_read_only() {
                        return;
                    }
                    tab.find.track_scope(&mut tab.find_scope,&tab.content,&content, edits);
                    tab.content = content;
                    tab.refresh_dirty();
                    let max_line = tab.line_count();
                    tab.cursor_line = tab.cursor_line.clamp(1, max_line);
                }
            }
            EditorAction::UpdateViewState { tab_id, view_state } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    tab.cursor_line = view_state.cursor_line.clamp(1, tab.line_count());
                    tab.cursor_col = view_state.cursor_col.max(1);
                    tab.view_state = Some(view_state);
                }
            }
            EditorAction::SaveContent { tab_id, content } => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    tab.content = content.clone();
                    tab.saved_content = content;
                    tab.saved_format = SavedFormat::loaded(&tab.encoding, tab.has_bom, &tab.content);
                    tab.dirty = false;
                    tab.window_dirty = false;
                    tab.saving_state = EditorSavingState::Idle;
                    tab.save_error = None;
                    let max_line = tab.line_count();
                    tab.cursor_line = tab.cursor_line.clamp(1, max_line);
                }
            }
            EditorAction::SetCursor { line, col } => {
                if let Some(tab) = self.active_tab_mut() {
                    let max_line = tab.line_count();
                    tab.cursor_line = line.clamp(1, max_line);
                    tab.cursor_col = col.max(1);
                }
            }
            EditorAction::AppendLine(line) => {
                if let Some(tab) = self.active_tab_mut() {
                    if tab.is_read_only() {
                        return;
                    }
                    if !tab.content.is_empty() && !tab.content.ends_with('\n') {
                        tab.content.push('\n');
                    }
                    tab.content.push_str(&line);
                    tab.refresh_dirty();
                    tab.cursor_line = tab.line_count();
                    tab.cursor_col = line.chars().count() + 1;
                }
            }
            EditorAction::SaveCopy { .. } => {} // Copies do not advance the save coordinator.
            EditorAction::ToggleCopyPath { modal } => {
                let status = if modal {
                    self.modal.as_mut().map(|m| &mut m.copy_status)
                } else {
                    self.active_tab_mut().map(|t| &mut t.copy_status)
                };
                if let Some(status) = status {
                    status.show_path = !status.show_path;
                }
            }
            EditorAction::SaveActive => {
                // Coordinated async save — does NOT clear `dirty` until `CompleteSaveSuccess`!
                let _ = self.begin_save_active();
            }
            EditorAction::CompleteSaveSuccess {
                tab_id,
                generation,
                saved_content: _,
                session_remap,
            } => {
                self.complete_save_success(&tab_id, generation, session_remap);
            }
            EditorAction::CompleteSaveError {
                tab_id,
                generation,
                error,
            } => {
                self.complete_save_error(&tab_id, generation, error);
            }
            EditorAction::RevertActive => {
                if let Some(tab) = self.active_tab_mut() {
                    if tab.is_read_only() {
                        return;
                    }
                    tab.content = tab.saved_content.clone();
                    tab.encoding = tab.saved_format.encoding.clone();
                    tab.has_bom = tab.saved_format.bom;
                    tab.line_ending = tab.saved_format.ending;
                    tab.dirty = false;
                    tab.window_dirty = false;
                    tab.save_error = None;
                    let max_line = tab.line_count();
                    tab.cursor_line = tab.cursor_line.clamp(1, max_line);
                    tab.cursor_col = 1;
                }
            }
            EditorAction::ReloadActive => {
                if let Some(tab) = self.active_tab_mut() {
                    tab.loading = true;
                    tab.save_error = None;
                }
            }
            EditorAction::ToggleWordWrap => {
                // Only TextEditorModal changes the default for future documents.
                if let Some(tab) = self.active_tab_mut() {
                    tab.word_wrap = !tab.word_wrap;
                }
            }
            EditorAction::ToggleLineNumbers => {
                self.show_line_numbers = !self.show_line_numbers;
            }
            EditorAction::ToggleShowWhitespace => {
                self.show_whitespace = !self.show_whitespace;
            }
            EditorAction::FindWithSelection { seed, start } => {
                if let Some(find) = self.find_mut() {
                    find.open_query(None, false);
                    find.keep_document_focus = true;
                    find.origin = start;
                    if let Some(seed) = seed {
                        // Monaco's multiline seed keeps regular expressions intact.
                        find.find_query = seed;
                    }
                    self.select_nearest_match(start);
                }
            }
            EditorAction::OpenFind {seed, start, caret} => {
                let target = if seed.is_some() { start } else { caret };
                if let Some(find) = self.find_mut() {
                    find.origin = caret;
                    find.open_query(seed,false);
                    self.select_nearest_match(target);
                }
            }
            EditorAction::ResumeFind { seed, selection, backwards, prefer_selection } => {
                // Plain F3 reuses a previous query. Ctrl/Cmd+F3 explicitly searches
                // the selected text, even with focus inside the find widget.
                let seed = seed.filter(|_| prefer_selection
                    || self.find_mut().is_some_and(|find| find.find_query.is_empty()));
                self.resume_find(seed, selection, backwards);
            }
            EditorAction::OpenReplace { seed, focus_replace, start } => {
                if let Some(find) = self.find_mut() {
                    let seeded = seed.is_some();
                    find.open_query(seed, focus_replace);
                    find.replace_open = true;
                    if seeded {
                        find.origin = start;
                        self.select_nearest_match(start);
                    }
                }
            }
            EditorAction::ToggleFind => {
                let Some(find) = self.find_mut() else { return };
                find.find_open = !find.find_open;
                if !find.find_open {
                    find.replace_open = false;
                    find.keep_document_focus = false;
                    self.set_find_scope(None);
                }
            }
            EditorAction::ToggleReplace => {
                let Some(find) = self.find_mut() else { return };
                if !find.find_open {
                    find.find_open = true;
                    find.replace_open = true;
                } else {
                    find.replace_open = !find.replace_open;
                }
            }
            EditorAction::SetFindScope(scope) => self.set_find_scope(scope),
            EditorAction::SetFindQuery(query) => {
                let Some(find) = self.find_mut() else { return };
                find.find_query = query;
                find.find_match_index = 0;
                if !find.find_query.is_empty() {
                    find.find_open = true;
                }
                let origin=find.origin;
                self.select_nearest_match(origin);
            }
            EditorAction::SetReplaceQuery(query) => {
                let Some(find) = self.find_mut() else { return };
                find.replace_query = query;
            }
            EditorAction::ToggleFindCaseSensitive => {
                let Some(find) = self.find_mut() else { return };
                find.find_case_sensitive = !find.find_case_sensitive;
                find.find_match_index = 0;
            }
            EditorAction::ToggleFindRegex => {
                let Some(find) = self.find_mut() else { return };
                find.find_regex = !find.find_regex;
                find.find_match_index = 0;
            }
            EditorAction::ToggleFindWholeWord => {
                let Some(find) = self.find_mut() else { return };
                find.find_whole_word = !find.find_whole_word;
                find.find_match_index = 0;
            }
            EditorAction::ResizeFind(width) => {
                if let Some(find)=self.find_mut() {
                    find.width = Some(width);
                }
            }
            EditorAction::ToggleReplacePreserveCase => {
                if let Some(find) = self.find_mut() {
                    find.preserve_case = !find.preserve_case;
                }
            }
            EditorAction::FindNext => self.move_match(1),
            EditorAction::FindPrev => self.move_match(-1),
            EditorAction::ReplaceCurrent => self.replace_found(false),
            EditorAction::ReplaceAll => self.replace_found(true),
            EditorAction::IncreaseFontSize => {
                self.font_size =
                    (self.font_size + 1).clamp(EDITOR_MIN_FONT_SIZE, EDITOR_MAX_FONT_SIZE);
            }
            EditorAction::DecreaseFontSize => {
                self.font_size = self
                    .font_size
                    .saturating_sub(1)
                    .clamp(EDITOR_MIN_FONT_SIZE, EDITOR_MAX_FONT_SIZE);
            }
            EditorAction::ResetFontSize => {
                self.font_size = EDITOR_DEFAULT_FONT_SIZE;
            }
            EditorAction::SetEncoding(encoding) => {
                *self.active_picker_mut() = None;
                if let Some(tab) = self.active_tab_mut().filter(|t| !t.is_read_only()) {
                    if tab.encoding != encoding {
                        tab.has_bom = encoding.eq_ignore_ascii_case("UTF-8") && tab.saved_format.bom;
                        tab.encoding = encoding;
                        tab.refresh_dirty();
                    }
                }
            }
            EditorAction::CycleEncoding => {
                *self.active_picker_mut() = None;
                if let Some(tab) = self.active_tab().filter(|t| !t.is_read_only()) {
                    let pos = SUPPORTED_ENCODINGS
                        .iter()
                        .position(|e| *e == tab.encoding.as_str())
                        .unwrap_or(0);
                    self.apply(EditorAction::SetEncoding(
                        SUPPORTED_ENCODINGS[(pos + 1) % SUPPORTED_ENCODINGS.len()].to_string(),
                    ));
                }
            }
            EditorAction::SetLineEnding(target) => {
                if let Some(tab) = self.active_tab_mut() {
                    if tab.is_read_only() {
                        return;
                    }
                    if tab.line_ending != target {
                        tab.content = LineEnding::convert(&tab.content, target);
                        tab.line_ending = target;
                        tab.refresh_dirty();
                    }
                }
            }
            EditorAction::ToggleBom => {
                if let Some(tab) = self.active_tab_mut() {
                    if !tab.is_read_only() && tab.encoding.eq_ignore_ascii_case("UTF-8") {
                        tab.has_bom = !tab.has_bom;
                        tab.refresh_dirty();
                    }
                }
            }
            EditorAction::SetLanguage { language, badge } => {
                *self.active_picker_mut() = None;
                let lang_id = resolve_language_id(&language).to_string();
                if let Some(tab) = self.active_tab_mut() {
                    tab.language_id = lang_id;
                    tab.language = language;
                    tab.language_badge = badge;
                }
            }
            EditorAction::SetLanguageId(lang_id) => {
                *self.active_picker_mut() = None;
                let id = resolve_language_id(&lang_id);
                let name = get_language_name(id);
                let badge = language_badge_for_id(id).to_string();
                if let Some(tab) = self.active_tab_mut() {
                    tab.language_id = id.to_string();
                    tab.language = name;
                    tab.language_badge = badge;
                }
            }
            EditorAction::CycleLanguage => {
                *self.active_picker_mut() = None;
                if let Some(tab) = self.active_tab_mut() {
                    let pos = SUPPORTED_LANGUAGE_TABLE
                        .iter()
                        .position(|entry| entry.id == tab.language_id.as_str())
                        .unwrap_or(0);
                    let next = &SUPPORTED_LANGUAGE_TABLE[(pos + 1) % SUPPORTED_LANGUAGE_TABLE.len()];
                    tab.language_id = next.id.to_string();
                    tab.language = next.name.to_string();
                    tab.language_badge = next.badge.to_string();
                }
            }
            EditorAction::ToggleLanguagePicker => self.toggle_picker(EditorPicker::Language),
            EditorAction::ToggleEncodingPicker => self.toggle_picker(EditorPicker::Encoding),
            EditorAction::ClosePickers => *self.active_picker_mut() = None,
            EditorAction::SelectLine(line_1based) => {
                if let Some(tab) = self.active_tab_mut() {
                    let max_line = tab.line_count();
                    tab.cursor_line = line_1based.clamp(1, max_line);
                    tab.cursor_col = 1;
                }
            }
            // Modal actions (`TextEditorModal`)
            EditorAction::UpdateModalContent {
                content,
                view_state,
            } => {
                if let Some(modal) = self.modal.as_mut() {
                    if !modal.is_read_only() {
                        modal.find.track_scope(&mut modal.find_scope,&modal.content,&content, edits);
                        modal.content = content;
                        if view_state.is_some() {
                            modal.view_state = view_state;
                        }
                    }
                }
            }
            EditorAction::SetModalEncoding(encoding) => {
                *self.active_picker_mut() = None;
                if let Some(modal) = self.modal.as_mut().filter(|m| !m.is_read_only()) {
                    if modal.encoding != encoding {
                        modal.has_bom = encoding.eq_ignore_ascii_case("UTF-8") && modal.saved_format.bom;
                        modal.encoding = encoding;
                    }
                }
            }
            EditorAction::SetModalLineEnding(target) => {
                if let Some(modal) = self
                    .modal
                    .as_mut()
                    .filter(|m| !m.is_read_only() && m.line_ending != target)
                {
                    let text = LineEnding::convert(&modal.content, target);
                    modal.find.track_scope(&mut modal.find_scope, &modal.content, &text, &[]);
                    modal.content = text;
                    modal.line_ending = target;
                }
            }
            EditorAction::SetModalLanguageId(lang_id) => {
                *self.active_picker_mut() = None;
                if let Some(modal) = self.modal.as_mut() {
                    modal.language_id = resolve_language_id(&lang_id).to_string();
                }
            }
            EditorAction::ToggleModalWordWrap => {
                if let Some(modal) = self.modal.as_mut() {
                    modal.word_wrap = !modal.word_wrap;
                    self.word_wrap = modal.word_wrap;
                }
            }
            EditorAction::SaveModal => {
                let _ = self.begin_save_modal();
            }
            EditorAction::CompleteModalSaveSuccess {
                generation,
                saved_content: _,
            } => {
                self.complete_modal_save_success(generation);
            }
            EditorAction::CompleteModalSaveError { generation, error } => {
                self.complete_modal_save_error(generation, error);
            }
            EditorAction::RequestCloseModal => {
                self.request_close_modal();
            }
            EditorAction::PromoteModalToTab => {
                if let Err(err) = self.promote_modal_to_tab() {
                    self.pending_toasts.push(EditorToast::Error {
                        title: "SFTP".to_string(),
                        message: err,
                    });
                }
            }
            EditorAction::PopOutModal => {
                if let Err(err) = self.pop_out_modal() {
                    self.pending_toasts.push(EditorToast::Error {
                        title: "SFTP".to_string(),
                        message: err,
                    });
                }
            }
            EditorAction::PopOutTab(tab_id) => {
                let _ = self.pop_out_tab(&tab_id);
            }
            EditorAction::PopOutTabFromMenu(tab_id) => {
                // The top tab's menu can transfer its draft while the source write is pending.
                // The new window can edit immediately. The original write retains its coordinator.
                if self.save_registry.is_saving(&tab_id) {
                    if let Some(tab) = self.tabs.iter_mut().find(|tab| {
                        tab.id == tab_id && tab.placement == EditorTabPlacement::Tab && !tab.loading
                    }) {
                        tab.saving_state = EditorSavingState::Idle;
                    }
                }
                let _ = self.pop_out_tab(&tab_id);
            }
            EditorAction::DockDetachedTab(tab_id) => {
                let _ = self.dock_detached_tab(&tab_id);
            }
            EditorAction::ResolveDetachedUnsavedPrompt(choice) => {
                self.resolve_detached_unsaved_prompt(choice);
            }
            EditorAction::ResolveUnsavedPrompt(choice) => {
                self.resolve_unsaved_prompt(choice);
            }
            EditorAction::FileOpener(opener_action) => {
                self.apply_file_opener_action(opener_action);
            }
            EditorAction::RemapSessionId {
                from_session_id,
                to_session_id,
            } => {
                self.remap_session_id(&from_session_id, &to_session_id);
            }
        }
    }

    pub(super) fn apply_file_opener_action(&mut self, action: FileOpenerAction) {
        let Some(dialog) = self.file_opener.as_ref() else { return };
        // A late native response must never apply to a different file or retry.
        match &action {
            FileOpenerAction::CompleteSystemAppSelection(ticket, _) => {
                if dialog.pending_picker != Some(*ticket) {
                    return;
                }
            }
            _ if !dialog.can_dismiss() => return,
            FileOpenerAction::SelectBuiltinEditor if !dialog.can_edit() => return,
            _ => {}
        }
        match action {
            FileOpenerAction::ToggleRememberChoice => {
                if let Some(dlg) = self.file_opener.as_mut() {
                    dlg.remember_choice = !dlg.remember_choice;
                }
            }
            FileOpenerAction::SelectBuiltinEditor => {
                if let Some(dlg) = self.file_opener.take() {
                    let sel = dlg.build_selection(FileOpenerType::BuiltinEditor, None);
                    if sel.remember_choice {
                        self.file_associations.set_opener_for_extension(
                            sel.extension.clone(),
                            FileOpenerType::BuiltinEditor,
                            None,
                        );
                    }
                    self.last_file_opener_selection = Some(sel);
                }
            }
            FileOpenerAction::RequestSelectSystemApp => {
                if let Some(dlg) = self.file_opener.as_mut() {
                    use std::sync::atomic::{AtomicU64, Ordering};
                    static NEXT_PICKER: AtomicU64 = AtomicU64::new(1);
                    dlg.pending_picker = Some(NEXT_PICKER.fetch_add(1, Ordering::Relaxed));
                }
            }
            FileOpenerAction::CompleteSystemAppSelection(_, app_info) => {
                if let Some(mut dlg) = self.file_opener.take() {
                    dlg.pending_picker = None;
                    if let Some(info) = app_info {
                        let sel = dlg.build_selection(FileOpenerType::SystemApp, Some(info.clone()));
                        if sel.remember_choice {
                            self.file_associations.set_opener_for_extension(
                                sel.extension.clone(),
                                FileOpenerType::SystemApp,
                                Some(info),
                            );
                        }
                        self.last_file_opener_selection = Some(sel);
                    } else {
                        // User cancelled OS app picker: keep dialog open (`FileOpenerDialog.tsx:50-58`)
                        self.file_opener = Some(dlg);
                    }
                }
            }
            FileOpenerAction::Close => {
                self.file_opener = None;
            }
        }
    }
}

