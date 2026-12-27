use super::*;
use crate::chrome::vault::snippets::{LibraryEntry, LibraryMove, Placement, SnippetsSortMode};

impl NetcattyShell {
    pub(super) fn apply_snippet_move(&mut self, movement: &LibraryMove, cx: &mut Context<Self>) {
        let state = &self.vault_subpages.snippets;
        if self.app_locked
            || self.app_lock_runtime.read(cx).is_locked()
            || self.active_tab_id != VAULT_TAB_ID
            || self.vault_nav_section != VaultNavSection::Scripts
            || !state.search_query.trim_matches(netcatty_domain::collation::js_whitespace).is_empty()
            || (state.multi_select_mode && matches!(movement.source, LibraryEntry::Item(_)))
        {
            return;
        }
        let packages = state.displayed_packages();
        let visible = |entry: &LibraryEntry| match entry {
            LibraryEntry::Package(path) => packages.iter().any(|(_, p, _)| p == path),
            LibraryEntry::Item(id) => state.visible_items().iter().any(|s| &s.id == id),
        };
        if !visible(&movement.source) || !visible(&movement.target) {
            return;
        }
        let Some(vault) = self.vault_runtime.as_mut() else {
            return;
        };
        let mut payload = vault.payload().clone();
        if !movement.apply(&mut payload.snippets, &mut payload.snippet_packages) {
            return;
        }
        if let Err(error) = vault.replace_payload(payload) {
            toast_error(error.to_string(), None);
            return;
        }
        let next = vault.to_ui_subpages().snippets;
        let state = &mut self.vault_subpages.snippets;
        if let Some(draft) = &mut state.draft {
            if let Some(saved) = next.items.iter().find(|i| i.id == draft.item.id) {
                if state
                    .items
                    .iter()
                    .any(|i| i.id == draft.item.id && i.package_path == draft.item.package_path)
                {
                    draft.item.package_path.clone_from(&saved.package_path);
                }
            }
        }
        state.items = next.items;
        state.item_options = next.item_options;
        state.packages = next.packages;
        if movement.placement != Placement::Inside {
            state.sort_mode = SnippetsSortMode::Manual;
        }
        Self::refresh_compose_snippets(state, cx);
        cx.notify();
    }
}
