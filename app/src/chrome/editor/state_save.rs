use super::*;

impl CodeEditorState {
    pub fn has_detached_tabs(&self) -> bool {
        self.tabs
            .iter()
            .any(|t| t.placement == EditorTabPlacement::Window)
    }

    pub fn in_app_tabs(&self) -> Vec<&EditorTab> {
        self.tabs
            .iter()
            .filter(|t| t.placement == EditorTabPlacement::Tab)
            .collect()
    }

    pub fn active_tab(&self) -> Option<&EditorTab> {
        if self.dispatch_to_detached {return self.active_detached_tab();}
        let active_id = self.active_tab_id.as_deref();
        active_id
            .and_then(|id| {
                self.tabs
                    .iter()
                    .find(|t| t.id == id && t.placement == EditorTabPlacement::Tab)
            })
            .or_else(|| {
                self.tabs
                    .iter()
                    .find(|t| t.placement == EditorTabPlacement::Tab)
            })
    }

    pub fn active_detached_tab(&self) -> Option<&EditorTab> {
        let active_id = self.active_detached_tab_id.as_deref();
        active_id
            .and_then(|id| {
                self.tabs
                    .iter()
                    .find(|t| t.id == id && t.placement == EditorTabPlacement::Window)
            })
            .or_else(|| {
                self.tabs
                    .iter()
                    .rev()
                    .find(|t| t.placement == EditorTabPlacement::Window)
            })
    }

    pub(crate) fn active_tab_mut(&mut self) -> Option<&mut EditorTab> {
        if self.dispatch_to_detached {
            let id=self.active_detached_tab_id.as_deref()?;
            return self.tabs.iter_mut().find(|tab|tab.id==id && tab.placement==EditorTabPlacement::Window);
        }
        let active_id = self.active_tab_id.clone();
        if let Some(id) = active_id {
            if let Some(pos) = self
                .tabs
                .iter()
                .position(|t| t.id == id && t.placement == EditorTabPlacement::Tab)
            {
                return self.tabs.get_mut(pos);
            }
        }
        self.tabs
            .iter_mut()
            .find(|t| t.placement == EditorTabPlacement::Tab)
    }

    /// Update editor tabs after browse reconnect replaces an SFTP connection id (`editorTabStore.ts:76-85`, `sftp-113`).
    pub fn remap_session_id(&mut self, from_session_id: &str, to_session_id: &str) -> usize {
        self.remap_editor_sessions(from_session_id, to_session_id, None)
    }

    // A shared filesystem key can back multiple panes. A write that reconnects
    // one owner must not move another owner's documents to that private route.
    pub(crate) fn remap_editor_sessions(
        &mut self,
        from_session_id: &str,
        to_session_id: &str,
        owner: Option<&str>,
    ) -> usize {
        if from_session_id.is_empty()
            || to_session_id.is_empty()
            || from_session_id == to_session_id
        {
            return 0;
        }
        let mut count = 0;
        for tab in &mut self.tabs {
            if tab.session_id == from_session_id && owner.is_none_or(|id| id == tab.sftp_tab_id) {
                tab.session_id = to_session_id.to_string();
                count += 1;
            }
        }
        if let Some(modal) = self.modal.as_mut() {
            if modal.session_id == from_session_id && owner.is_none_or(|id| id == modal.sftp_tab_id) {
                modal.session_id = to_session_id.to_string();
                count += 1;
            }
        }
        count
    }

    /// List tabs owned by an SFTP session id and/or stable SFTP pane tab id (`editorTabStore.ts:91-92`).
    pub fn tabs_by_owner(
        &self,
        session_id: Option<&str>,
        sftp_tab_id: Option<&str>,
    ) -> Vec<String> {
        self.tabs
            .iter()
            .filter(|t| {
                session_id.is_some_and(|sid| !sid.is_empty() && t.session_id == sid)
                    || sftp_tab_id.is_some_and(|tid| !tid.is_empty() && t.sftp_tab_id == tid)
            })
            .map(|t| t.id.clone())
            .collect()
    }

    /// Force-close every tab bound to any given SFTP session/tab owner with no dirty prompt
    /// (`editorTabStore.ts:224-248`, `sftp-113`). Returns the closed tab ids.
    pub fn force_close_by_owners(
        &mut self,
        session_ids: &[&str],
        sftp_tab_ids: &[&str],
    ) -> Vec<String> {
        if session_ids.is_empty() && sftp_tab_ids.is_empty() {
            return Vec::new();
        }
        let removed: Vec<String> = self
            .tabs
            .iter()
            .filter(|t| {
                session_ids.contains(&t.session_id.as_str())
                    || sftp_tab_ids.contains(&t.sftp_tab_id.as_str())
            })
            .map(|t| t.id.clone())
            .collect();
        for id in &removed {
            self.force_close_tab(id);
        }
        removed
    }

    /// Begin closing all tabs owned by an SFTP session/tab (`editorTabStore.ts:316-350`, `sftp-113`):
    /// closes clean tabs immediately; stops and opens `UnsavedChangesDialog` on the first dirty tab.
    pub fn begin_confirm_close_by_owner(
        &mut self,
        session_id: Option<&str>,
        sftp_tab_id: Option<&str>,
    ) -> CloseRequestOutcome {
        let owned = self.tabs_by_owner(session_id, sftp_tab_id);
        let mut remaining_dirty = Vec::new();
        for id in owned {
            let is_dirty = self.tabs.iter().find(|t| t.id == id).is_some_and(EditorTab::is_dirty);
            if is_dirty {
                remaining_dirty.push(id);
            } else {
                self.force_close_tab(&id);
            }
        }
        if let Some(first_dirty_id) = remaining_dirty.first().cloned() {
            let file_name = self
                .tabs
                .iter()
                .find(|t| t.id == first_dirty_id)
                .map(|t| t.title.clone())
                .unwrap_or_default();
            self.open_unsaved_prompt(
                file_name.clone(),
                PendingCloseTarget::OwnedBySftp {
                    session_id: session_id.map(str::to_string),
                    sftp_tab_id: sftp_tab_id.map(str::to_string),
                    remaining_tab_ids: remaining_dirty,
                },
            );
            CloseRequestOutcome::PromptOpened { file_name }
        } else {
            CloseRequestOutcome::Closed
        }
    }

    /// Close a tab unconditionally and release its save coordinator (`sftp-115`).
    pub fn force_close_tab(&mut self, tab_id: &str) -> bool {
        let Some(pos) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return false;
        };
        let placement = self.tabs[pos].placement;
        let prompts = if placement == EditorTabPlacement::Window {
            &mut self.detached_unsaved_prompt
        } else {
            &mut self.unsaved_prompt
        };
        if prompts.pending.as_ref().and_then(|p| p.target.current_tab_id()) == Some(tab_id) {
            prompts.cancel_on_unmount();
        }
        self.tabs.remove(pos);
        self.save_registry.release_tab(tab_id);
        self.pending_close_after_save.retain(|id| id != tab_id);
        self.dock_restore_states.remove(tab_id);

        if placement == EditorTabPlacement::Window {
            if self.active_detached_tab_id.as_deref() == Some(tab_id) {
                self.active_detached_tab_id = self
                    .tabs
                    .iter()
                    .rev()
                    .find(|t| t.placement == EditorTabPlacement::Window)
                    .map(|t| t.id.clone());
            }
        } else if self.active_tab_id.as_deref() == Some(tab_id) {
            let in_app: Vec<&EditorTab> = self
                .tabs
                .iter()
                .filter(|t| t.placement == EditorTabPlacement::Tab)
                .collect();
            if in_app.is_empty() {
                self.active_tab_id = None;
            } else {
                let next_idx = pos.min(in_app.len() - 1);
                self.active_tab_id = Some(in_app[next_idx].id.clone());
            }
        }
        true
    }

    pub fn request_reload_active(&mut self) {
        if let Some(tab) = self.active_tab() {
            self.open_unsaved_prompt(tab.title.clone(), PendingCloseTarget::ReloadTab(tab.id.clone()));
        }
    }

    /// Request closing a tab with dirty-guard check (`sftp-019`, `sftp-117`, `sftp-125`).
    pub fn request_close_tab(&mut self, tab_id: &str) -> CloseRequestOutcome {
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id) else {
            return CloseRequestOutcome::NoOp;
        };
        if !tab.is_dirty() {
            self.force_close_tab(tab_id);
            return CloseRequestOutcome::Closed;
        }
        let file_name = tab.title.clone();
        let target = if tab.placement == EditorTabPlacement::Window {
            PendingCloseTarget::DetachedTab(tab_id.to_string())
        } else {
            PendingCloseTarget::Tab(tab_id.to_string())
        };
        self.open_unsaved_prompt(file_name.clone(), target);
        CloseRequestOutcome::PromptOpened { file_name }
    }

    /// Request closing `TextEditorModal` with re-entrance guard + dirty prompt (`TextEditorModal.tsx:171-191`, `sftp-019`).
    pub fn request_close_modal(&mut self) -> CloseRequestOutcome {
        let Some(modal) = self.modal.as_mut() else {
            return CloseRequestOutcome::NoOp;
        };
        if modal.close_prompt_in_flight {
            return CloseRequestOutcome::NoOp;
        }
        if !modal.is_dirty() {
            modal.save_coordinator.reset();
            self.modal = None;
            return CloseRequestOutcome::Closed;
        }
        modal.close_prompt_in_flight = true;
        let file_name = modal.file_name.clone();
        self.open_unsaved_prompt(file_name.clone(), PendingCloseTarget::Modal);
        CloseRequestOutcome::PromptOpened { file_name }
    }

    /// Begin coordinated save on a specific tab (`sftp-017`, `sftp-027`, `sftp-103`, `sftp-108`).
    /// Does NOT clear `dirty` until `complete_save_success` is called!
    pub fn begin_save_tab(&mut self, tab_id: &str) -> Option<SaveTicket> {
        let tab = self.tabs.iter_mut().find(|t| t.id == tab_id)?;
        if tab.loading {
            return None;
        }
        tab.saving_state = EditorSavingState::Saving;
        tab.save_error = None;
        // Compare raw editor snapshots. Convert EOL and BOM only for the write ticket.
        let content_to_save = tab.content.clone();
        let session_id = tab.session_id.clone();
        let sftp_tab_id = tab.sftp_tab_id.clone();
        let host_id = tab.host_id.clone();
        let host_label = tab.host_label.clone();
        let path = tab.path.clone();
        let encoding = tab.encoding.clone();

        match self
            .save_registry
            .coordinator_mut(tab_id)
            .request_save(content_to_save)
        {
            SaveRequestDecision::Start {
                generation,
                content,
            } => {
                let ticket = SaveTicket {
                    is_modal: false,
                    tab_id: tab_id.to_string(),
                    generation,
                    session_id,
                    sftp_tab_id,
                    host_id,
                    host_label,
                    path,
                    encoding,
                    content: tab.saved_format.serialize(&content, tab.line_ending, tab.has_bom),
                };
                self.pending_save_tickets.push(ticket.clone());
                Some(ticket)
            }
            SaveRequestDecision::CoalescedInFlight | SaveRequestDecision::QueuedFollowUp => None,
        }
    }

    pub fn begin_save_active(&mut self) -> Option<SaveTicket> {
        let id = self.active_tab()?.id.clone();
        self.begin_save_tab(&id)
    }

    /// Complete a tab save successfully (`sftp-017`, `sftp-028`, `sftp-108`).
    pub fn complete_save_success(
        &mut self,
        tab_id: &str,
        generation: u64,
        session_remap: Option<(String, String)>,
    ) -> SaveCompletionOutcome {
        if !self.tabs.iter().any(|tab| tab.id == tab_id) {
            return SaveCompletionOutcome::StaleDropped;
        }
        let decision = self
            .save_registry
            .coordinator_mut(tab_id)
            .complete_success(generation);
        // A reconnect belongs to the session captured by the write, never to
        // a newer session installed while the write was in flight. Apply it
        // before constructing a queued write so that it uses the live route.
        if matches!(decision, SaveFinishDecision::SucceededIdle { .. }
            | SaveFinishDecision::SucceededStartFollowUp { .. })
        {
            if let Some((original, live)) = session_remap {
                if let Some(tab) = self.tabs.iter().find(|tab| tab.id == tab_id && tab.session_id == original) {
                    let owner = tab.sftp_tab_id.clone();
                    self.remap_editor_sessions(&original, &live, Some(&owner));
                }
            }
        }
        match decision {
            SaveFinishDecision::StaleDropped => SaveCompletionOutcome::StaleDropped,
            SaveFinishDecision::SucceededIdle { saved_content } => {
                let mut still_dirty = false;
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    tab.saved_content = saved_content;
                    tab.saved_format.commit(&tab.encoding, tab.has_bom, tab.line_ending);
                    tab.refresh_dirty();
                    tab.saving_state = EditorSavingState::Idle;
                    tab.save_error = None;
                    still_dirty = tab.dirty;
                }
                self.pending_toasts.push(EditorToast::Saved);
                let wanted_close = self.pending_close_after_save.iter().any(|id| id == tab_id);
                let mut closed_after_save = false;
                if wanted_close {
                    self.pending_close_after_save.retain(|id| id != tab_id);
                    // Only close if content wasn't re-dirtied while save was in flight (`TextEditorModal.tsx:181`)
                    if !still_dirty {
                        self.force_close_tab(tab_id);
                        closed_after_save = true;
                    }
                }
                SaveCompletionOutcome::SavedIdle { closed_after_save }
            }
            SaveFinishDecision::SucceededStartFollowUp {
                saved_content,
                next_generation,
                next_content,
            } => {
                let mut ticket_meta = None;
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    tab.saved_content = saved_content;
                    tab.saved_format.commit(&tab.encoding, tab.has_bom, tab.line_ending);
                    tab.refresh_dirty();
                    tab.saving_state = EditorSavingState::Saving;
                    tab.save_error = None;
                    ticket_meta = Some((
                        tab.session_id.clone(),
                        tab.sftp_tab_id.clone(),
                        tab.host_id.clone(),
                        tab.host_label.clone(),
                        tab.path.clone(),
                        tab.encoding.clone(),
                        tab.saved_format.serialize(&next_content, tab.line_ending, tab.has_bom),
                    ));
                }
                if let Some((session_id, sftp_tab_id, host_id, host_label, path, encoding, content)) =
                    ticket_meta
                {
                    let ticket = SaveTicket {
                        is_modal: false,
                        tab_id: tab_id.to_string(),
                        generation: next_generation,
                        session_id,
                        sftp_tab_id,
                        host_id,
                        host_label,
                        path,
                        encoding,
                        content,
                    };
                    self.pending_save_tickets.push(ticket.clone());
                    SaveCompletionOutcome::DispatchFollowUp { ticket }
                } else {
                    SaveCompletionOutcome::StaleDropped
                }
            }
            SaveFinishDecision::Failed { error } => SaveCompletionOutcome::Failed { error },
        }
    }

    /// Complete a tab save with an error (`sftp-017`, `sftp-028`, `sftp-080`, `sftp-108`).
    pub fn complete_save_error(
        &mut self,
        tab_id: &str,
        generation: u64,
        error: String,
    ) -> SaveCompletionOutcome {
        if !self.tabs.iter().any(|tab| tab.id == tab_id) {
            return SaveCompletionOutcome::StaleDropped;
        }
        let decision = self
            .save_registry
            .coordinator_mut(tab_id)
            .complete_error(generation, error);
        match decision {
            SaveFinishDecision::Failed { error } => {
                self.pending_close_after_save.retain(|id| id != tab_id);
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    tab.saving_state = EditorSavingState::Error;
                    tab.save_error = Some(error.clone());
                    tab.refresh_dirty();
                }
                self.pending_toasts.push(EditorToast::Error {
                    title: "SFTP".to_string(),
                    message: error.clone(),
                });
                SaveCompletionOutcome::Failed { error }
            }
            _ => SaveCompletionOutcome::StaleDropped,
        }
    }

    /// Begin coordinated save for `TextEditorModal` (`TextEditorModal.tsx:115-169`).
    pub fn begin_save_modal(&mut self) -> Option<SaveTicket> {
        let modal = self.modal.as_mut()?;
        if modal.loading {
            return None;
        }
        let content_to_save = modal.content.clone();
        match modal.save_coordinator.request_save(content_to_save) {
            SaveRequestDecision::Start {
                generation,
                content,
            } => {
                modal.saving_state = EditorSavingState::Saving;
                modal.save_error = None;
                let ticket = SaveTicket {
                    is_modal: true,
                    tab_id: "__modal__".to_string(),
                    generation,
                    session_id: modal.session_id.clone(),
                    sftp_tab_id: modal.sftp_tab_id.clone(),
                    host_id: modal.host_id.clone(),
                    host_label: modal.host_label.clone(),
                    path: modal.file_path.clone(),
                    encoding: modal.encoding.clone(),
                    content: modal.saved_format.serialize(&content, modal.line_ending, modal.has_bom),
                };
                self.pending_save_tickets.push(ticket.clone());
                Some(ticket)
            }
            SaveRequestDecision::CoalescedInFlight | SaveRequestDecision::QueuedFollowUp => None,
        }
    }

    pub fn complete_modal_save_success(&mut self, generation: u64) -> SaveCompletionOutcome {
        let Some(modal) = self.modal.as_mut() else {
            return SaveCompletionOutcome::StaleDropped;
        };
        match modal.save_coordinator.complete_success(generation) {
            SaveFinishDecision::StaleDropped => SaveCompletionOutcome::StaleDropped,
            SaveFinishDecision::SucceededIdle { saved_content } => {
                modal.baseline_content = saved_content;
                modal.saved_format.commit(&modal.encoding, modal.has_bom, modal.line_ending);
                modal.saving_state = EditorSavingState::Idle;
                modal.save_error = None;
                let should_close = modal.pending_close_after_save && !modal.is_dirty();
                modal.pending_close_after_save = false;
                modal.close_prompt_in_flight = false;
                self.pending_toasts.push(EditorToast::Saved);
                if should_close {
                    self.modal = None;
                }
                SaveCompletionOutcome::SavedIdle {
                    closed_after_save: should_close,
                }
            }
            SaveFinishDecision::SucceededStartFollowUp {
                saved_content,
                next_generation,
                next_content,
            } => {
                modal.baseline_content = saved_content;
                modal.saved_format.commit(&modal.encoding, modal.has_bom, modal.line_ending);
                modal.saving_state = EditorSavingState::Saving;
                modal.save_error = None;
                let ticket = SaveTicket {
                    is_modal: true,
                    tab_id: "__modal__".to_string(),
                    generation: next_generation,
                    session_id: modal.session_id.clone(),
                    sftp_tab_id: modal.sftp_tab_id.clone(),
                    host_id: modal.host_id.clone(),
                    host_label: modal.host_label.clone(),
                    path: modal.file_path.clone(),
                    encoding: modal.encoding.clone(),
                    content: modal.saved_format.serialize(&next_content, modal.line_ending, modal.has_bom),
                };
                self.pending_save_tickets.push(ticket.clone());
                SaveCompletionOutcome::DispatchFollowUp { ticket }
            }
            SaveFinishDecision::Failed { error } => SaveCompletionOutcome::Failed { error },
        }
    }

    pub fn complete_modal_save_error(
        &mut self,
        generation: u64,
        error: String,
    ) -> SaveCompletionOutcome {
        let Some(modal) = self.modal.as_mut() else {
            return SaveCompletionOutcome::StaleDropped;
        };
        match modal.save_coordinator.complete_error(generation, error) {
            SaveFinishDecision::Failed { error } => {
                modal.saving_state = EditorSavingState::Error;
                modal.save_error = Some(error.clone());
                modal.pending_close_after_save = false;
                modal.close_prompt_in_flight = false;
                self.pending_toasts.push(EditorToast::Error {
                    title: "SFTP".to_string(),
                    message: error.clone(),
                });
                SaveCompletionOutcome::Failed { error }
            }
            _ => SaveCompletionOutcome::StaleDropped,
        }
    }

}
