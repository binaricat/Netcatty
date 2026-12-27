use super::*;
use crate::chrome::editor::EditorTabPlacement;

/// A sidebar is owned by the terminal session, even when reconnect replaced
/// its file channel. Never use a shared filesystem key (notably local) here.
pub(in crate::shell) struct SidebarClose {
    tab: String,
    pane: Option<String>,
    owners: Vec<String>,
    waiting: Option<Document>,
    detached_focus: Option<String>,
}

enum Document {
    Modal(uuid::Uuid),
    Tab(String),
}

impl NetcattyShell {
    fn sidebar_owners(&self, tab: &str, pane: Option<&str>, cx: &App) -> Vec<String> {
        let Some(workspace) = self.workspace_controller.get_workspace(tab) else {
            return Vec::new();
        };
        let mut ids = workspace.read(cx).root.collect_session_ids();
        if let Some(sid) = pane {
            ids.retain(|id| id == sid);
        }
        ids.sort();
        ids
    }

    pub(in crate::shell) fn close_with_sidebar_editors(
        &mut self,
        tab: String,
        pane: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let owners = self.sidebar_owners(&tab, pane.as_deref(), cx);
        if pane.is_some() && owners.is_empty() {
            return;
        }
        if !owners.iter().any(|id| self.sftp_owner_has_editors(id)) {
            match pane {
                Some(sid) => self.close_terminal_pane_now(&tab, &sid, cx),
                None => self.close_tab(&tab, cx),
            }
            return;
        }
        if self.editor_state.has_unsaved_prompt()
            || self.editor_close_owner.is_some()
            || self.closing_editor_window
            || self.tab_close_batch.is_some()
        {
            return;
        }
        self.tab_close_batch = Some(CloseBatch::Sidebar(SidebarClose {
            tab,
            pane,
            owners,
            waiting: None,
            detached_focus: self.editor_state.active_detached_tab_id.clone(),
        }));
        self.flush_editor_actions(cx);
    }

    pub(super) fn advance_sidebar_close(
        &mut self,
        mut target: SidebarClose,
        cx: &mut Context<Self>,
    ) {
        // A split may have moved while a confirmation was outstanding.
        if self.sidebar_owners(&target.tab, target.pane.as_deref(), cx) != target.owners {
            return;
        }
        self.restore_detached_owner_focus(target.detached_focus.clone());
        let state = &mut self.editor_state;
        let retained = match target.waiting.as_ref() {
            Some(Document::Modal(id)) => state
                .modal
                .as_ref()
                .filter(|m| m.instance_id == *id)
                .map(|m| m.is_saving()),
            Some(Document::Tab(id)) => state
                .tabs
                .iter()
                .find(|t| &t.id == id)
                .map(|t| t.is_saving()),
            None => None,
        };
        if state.has_unsaved_prompt() || retained == Some(true) {
            self.tab_close_batch = Some(CloseBatch::Sidebar(target));
            return;
        }
        // Cancel, failed save, or a newer edit keeps both the file and its terminal.
        if retained.is_some() {
            return;
        }
        let owned = |id: &String| target.owners.contains(id);
        if state
            .tabs
            .iter()
            .any(|t| owned(&t.sftp_tab_id) && (t.is_read_only() || t.copy_status.pending.is_some()))
            || state.modal.as_ref().is_some_and(|m| {
                owned(&m.sftp_tab_id) && (m.is_read_only() || m.copy_status.pending.is_some())
            })
        {
            return;
        }
        if let Some(tab) = state
            .tabs
            .iter()
            .filter(|t| owned(&t.sftp_tab_id) && t.is_dirty())
            .min_by_key(|t| t.placement != EditorTabPlacement::Window)
        {
            let id = tab.id.clone();
            let detached = tab.placement == EditorTabPlacement::Window;
            state.request_close_tab(&id);
            target.waiting = Some(Document::Tab(id.clone()));
            self.tab_close_batch = Some(CloseBatch::Sidebar(target));
            if detached {
                self.show_editor_window(cx);
            } else {
                state.active_tab_id = Some(id.clone());
                self.set_active_tab_id(format!("{EDITOR_TAB_ID_PREFIX}{id}"));
            }
            cx.notify();
            return;
        }
        if let Some(modal) = state.modal.as_ref().filter(|m| owned(&m.sftp_tab_id)) {
            let dirty = modal.is_dirty();
            let instance = modal.instance_id;
            state.request_close_modal();
            if dirty {
                target.waiting = Some(Document::Modal(instance));
                self.tab_close_batch = Some(CloseBatch::Sidebar(target));
                cx.notify();
                return;
            }
        }
        // Electron SftpSidePanel.tsx:530 detaches every owned editor on unmount.
        // Only clean documents remain at this point. Release their coordinators
        // before dropping the terminal and its save channel.
        let owners: Vec<_> = target.owners.iter().map(String::as_str).collect();
        state.force_close_by_owners(&[], &owners);
        self.restore_detached_owner_focus(target.detached_focus);
        self.recover_closed_editor_focus();
        match target.pane {
            Some(sid) => self.close_terminal_pane_now(&target.tab, &sid, cx),
            None => self.close_tab(&target.tab, cx),
        }
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests;
