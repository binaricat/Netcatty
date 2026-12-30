use super::*;
use crate::chrome::side_panel::ai_chat::{global_manager as manager, global_rows::Target};
use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;

pub(crate) enum WorkspaceChatUpdate {
    Displayed {
        workspace: String,
        chat: String,
    },
    Rebound {
        workspace: Option<String>,
        chat: String,
    },
}

impl NetcattyShell {
    pub(crate) fn save_workspace_chat(
        &mut self,
        update: WorkspaceChatUpdate,
        cx: &mut Context<Self>,
    ) {
        let (destination, chat, clear_other_anchors) = match &update {
            WorkspaceChatUpdate::Displayed { workspace, chat } => (Some(workspace), chat, false),
            WorkspaceChatUpdate::Rebound { workspace, chat } => (workspace.as_ref(), chat, true),
        };
        let mut changed = false;
        for tab in &self.tabs {
            let keep = destination == Some(&tab.id);
            if !(keep || clear_other_anchors) || !self.is_workspace_add_target(&tab.id, cx) {
                continue;
            }
            let next = keep.then_some(chat);
            let should_change =
                |current: Option<&String>| current != next && (keep || current == Some(chat));
            if let Some(view) = self.workspace_controller.get_workspace(&tab.id) {
                if should_change(view.read(cx).anchor_chat_id.as_ref()) {
                    view.update(cx, |workspace, _| workspace.anchor_chat_id = next.cloned());
                    changed = true;
                }
            } else if let Some(saved) = self.restored_workspaces.get_mut(&tab.id) {
                if should_change(saved.anchor_chat_id.as_ref()) {
                    saved.anchor_chat_id = next.cloned();
                    changed = true;
                }
            }
        }
        if changed {
            self.persist_session_tabs(cx);
            cx.notify();
        }
    }

    // An active conversation belongs to its original tab. Reveal it without
    // moving the chat or leaving a magnified sibling in front of the composer.
    fn reveal_chat_tab(&mut self, tab: String, window: &mut Window, cx: &mut Context<Self>) {
        self.side_panel_state.ai.history_drawer_open = false;
        self.select_tab(tab.clone(), window, cx);
        if let Some(ws) = self.workspace_controller.get_workspace(&tab) {
            if ws.read(cx).magnified_session_id.is_some() {
                ws.update(cx, |ws, cx| ws.toggle_magnify_focused(cx));
            }
        }
        let panel = &mut self.side_panel_state;
        if panel.tab_magnified_pane.get(&tab).is_some_and(|p| p.tool != SidePanelTool::AiCatty.into()) {
            panel.apply(SidePanelAction::RestoreMagnifiedPane);
        }
        panel.open_tool(SidePanelTool::AiCatty);
        panel.ai.history_drawer_open = false;
    }

    pub(super) fn manage_chat(
        &mut self,
        action: manager::Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.side_panel_state.ai.clone();
        let Some(store) = state.vault_dir.clone().map(ChatSessionStore::new) else {
            return;
        };
        let locations = self.chat_locations(cx);
        let result = (|| -> Result<(), netcatty_domain::DomainError> {
            match action {
                manager::Action::ReplaceBackup => self.replace_chat_history_file(window, cx),
                manager::Action::Export(id) => self.choose_chat_history_file(false, Some(id), window, cx),
                manager::Action::RemoveScoped(id) => {
                    if manager::remove_scoped(self.input_owner, &store, &state, &id, cx)? {
                        self.side_panel_state.ai.history_drawer_open = false;
                    }
                }
                manager::Action::Remove(ids) => {
                    store.remove_chats(&ids)?;
                    manager::forget(&state, &ids, cx);
                }
                manager::Action::Titles(ids) => manager::regenerate(self.input_owner, &state, ids, cx),
                manager::Action::Move(id, wanted) => {
                    let Some(target) = locations
                        .targets
                        .iter()
                        .find(|t| t.id == wanted.id && t.workspace == wanted.workspace)
                    else {
                        return Err(netcatty_domain::DomainError::Storage(
                            "The destination was closed.".into(),
                        ));
                    };
                    self.move_chat(&store, &state, &id, target, cx)?;
                }
                manager::Action::Focus(id, tab)
                    if !self.terminal_popups.is_moved_tab(&tab)
                        && locations.targets.iter().any(|t| t.tab == tab)
                        && manager::is_active_in(&state, &id, &tab, cx) =>
                {
                    self.reveal_chat_tab(tab, window, cx);
                }
                manager::Action::Focus(id, _) | manager::Action::Open(id) => {
                    let Some(chat) = store.read_one(&id)? else {
                        return Err(netcatty_domain::DomainError::Storage(
                            "Chat was deleted.".into(),
                        ));
                    };
                    let scope = &state.chat_scope;
                    if let Some(target) = locations.targets.iter().find(|t| {
                        scope.target.as_ref() == Some(&t.id)
                            && t.workspace == (scope.kind() == "workspace")
                    }) {
                        if chat["scope"]["type"] != target.kind()
                            || chat["scope"]["targetId"] != target.id
                            || chat["scopeDangling"] == true
                        {
                            drop(chat);
                            self.move_chat(&store, &state, &id, target, cx)?;
                        }
                    }
                    manager::open(self.input_owner, &state, &id, cx);
                    self.side_panel_state.ai.history_drawer_open = false;
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            toast_error(error.to_string(), Some("Catty".into()));
        }
        cx.notify();
    }
    fn move_chat(
        &self,
        store: &ChatSessionStore,
        state: &crate::chrome::side_panel::state::AiChatPanelState,
        id: &str,
        target: &Target,
        cx: &mut Context<Self>,
    ) -> Result<(), netcatty_domain::DomainError> {
        manager::stop_by_id(state, id, cx);
        store.rebind_chat(id, target.record(), Some(&target.label))?;
        manager::forget(state, &[id.to_owned()], cx);
        let mut dest = state.clone();
        dest.terminal_scope = target.tab.clone();
        dest.chat_scope = self.chat_history_scope(&target.tab, None, cx);
        manager::move_to(self.input_owner, &dest, target, id, cx);
        Ok(())
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn chat_jump_restores_workspace_but_keeps_magnified_ai() {
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::ui_test_support::offline_window(dir.path());
    app.background_executor.allow_parking();
    ui.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.start_local_tab(None, cx);
            s.on_split_action(true, cx);
            let tab = s.active_tab_id.clone();
            let ws = s.workspace_controller.get_workspace(&tab).unwrap();
            ws.update(cx, |ws, cx| ws.toggle_magnify_focused(cx));
            assert!(ws.read(cx).magnified_session_id.is_some());
            s.select_tab(VAULT_TAB_ID.into(), window, cx);
            s.reveal_chat_tab(tab.clone(), window, cx);
            assert!(ws.read(cx).magnified_session_id.is_none());
            assert_eq!(ws.read(cx).panes.len(), 2);
            let panel = &mut s.side_panel_state;
            assert_eq!(panel.focused_tool(), Some(SidePanelTool::AiCatty));
            let id = panel.panes[0].id.clone();
            panel.apply(SidePanelAction::MagnifyPane(id.clone()));
            s.select_tab(VAULT_TAB_ID.into(), window, cx);
            s.reveal_chat_tab(tab, window, cx);
            assert_eq!(s.side_panel_state.magnified_pane_for_active_tab().unwrap().pane_id, id);
            s.workspace_controller.close_all(cx);
        });
    });
    app.quit();
}
