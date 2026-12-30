use super::*;
use crate::chrome::side_panel::state::NoteTreeNavigation;
use crate::chrome::vault::notes::{NotesAction, NotesState};

// GPUI renders one live notes tree. Swap its navigation, never the catalog
// or drafts, to model Electron's retained NotesManager instances.
fn swap_tree(page: &mut NotesState, mut other: NoteTreeNavigation) -> NoteTreeNavigation {
    use std::mem::swap;
    swap(&mut page.selected_note_id, &mut other.selected);
    swap(&mut page.selected_group, &mut other.group);
    swap(&mut page.expanded_groups, &mut other.expanded);
    swap(&mut page.search_open, &mut other.search_open);
    swap(&mut page.search_query, &mut other.query);
    swap(&mut page.pinned_only, &mut other.pinned_only);
    swap(&mut page.active_heading_id, &mut other.heading);
    // Search fields cache their live text under a revision key.
    if page.search_open || other.search_open || page.search_query != other.query {
        page.search_rev = page.search_rev.wrapping_add(1);
    }
    page.apply(NotesAction::ClosePopovers);
    page.editing_note_id = None;
    page.editing_group_path = None;
    page.new_folder_open = false;
    page.creating_group_parent = None;
    page.add_tag_open = false;
    if page.selected_group.as_ref().is_some_and(|g| !page.all_group_names().contains(g)) {
        page.selected_group = None;
    }
    other
}

impl NetcattyShell {
    pub(in crate::shell) fn restore_vault_note_tree(&mut self) {
        let panel = &mut self.side_panel_state;
        let Some((owner, saved)) = panel.notes.vault_tree.take() else { return };
        let page = &mut self.vault_subpages.notes;
        let tree = swap_tree(page, saved);
        if self.tabs.iter().any(|t| t.id == owner) || self.workspace_tab_ids.contains(&owner) {
            panel.notes.navigation.insert(owner, tree);
        }
        page.validate_selection_after_delete();
    }

    pub(in crate::shell) fn activate_sidebar_note_tree(&mut self) {
        let panel = &self.side_panel_state;
        if !panel.open || !panel.has_tool(SidePanelTool::Notes)
            || panel.active_tab_id != self.active_tab_id || self.active_tab_id == VAULT_TAB_ID
            || panel.notes.vault_tree.as_ref().is_some_and(|(id, _)| *id == self.active_tab_id)
        {
            return;
        }
        self.restore_vault_note_tree();
        let page = &mut self.vault_subpages.notes;
        let side = &mut self.side_panel_state.notes;
        let id = &self.active_tab_id;
        let tree = side.navigation.remove(id).unwrap_or_else(|| NoteTreeNavigation {
            expanded: page.notes.iter().flat_map(|note| {
                netcatty_domain::models::ancestor_note_group_paths(&note.group)
            }).collect(),
            ..Default::default()
        });
        side.vault_tree = Some((id.clone(), swap_tree(page, tree)));
        if let Some(open) = side.open_by_tab.get(id) {
            if page.notes.iter().any(|note| note.id == *open) {
                if *open != page.selected_note_id {
                    page.apply(NotesAction::SelectNote(open.clone()));
                }
            }
            // The catalog may still be loading during workspace conversion.
            // Explicit deletion and tab pruning own removal of the open ID.
        }
        if !page.notes.iter().any(|note| note.id == page.selected_note_id) {
            page.selected_note_id.clear();
        }
        side.selected_note_id.clone_from(&page.selected_note_id);
    }
}
