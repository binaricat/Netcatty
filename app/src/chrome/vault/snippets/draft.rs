use super::*;

// Only committed items/options feed the library, persistence, shortcuts and execution.
#[derive(Debug, Clone)]
pub struct SnippetDraft {
    pub item: SnippetItem,
    pub options: SnippetItemOptions,
    pub is_new: bool,
    pub description: Option<String>,
    pub(super) trigger_menu: bool,
}

impl SnippetsState {
    pub(crate) fn script_draft(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| d.item.kind.is_automation_script())
    }

    pub(crate) fn editor_height(&self, stored: Option<f32>) -> f32 {
        let height = stored.filter(|n| n.is_finite());
        if self.script_draft() {
            height.unwrap_or(200.).clamp(120., 480.)
        } else {
            height.unwrap_or(120.).clamp(80., 520.)
        }
    }

    pub fn begin_draft(&mut self, item: SnippetItem, is_new: bool) {
        self.clear_draft();
        self.editing_id = Some(item.id.clone());
        self.draft = Some(SnippetDraft {
            options: self.item_options.get(&item.id).cloned().unwrap_or_default(),
            item,
            is_new,
            description: None,
            trigger_menu: false,
        });
        self.command_height = self.editor_height(None);
        self.show_history_panel = false;
        self.new_menu_open = false;
        self.context_menu = None;
        self.editor_rev = self.editor_rev.wrapping_add(1);
    }

    pub fn clear_draft(&mut self) {
        self.cancel_target_edits();
        self.discard_shortkey_draft();
        self.target_picker = None;
        self.editing_id = None;
        self.draft = None;
        self.command_expanded = false;
        self.command_resize_start.set(None);
        self.is_recording_script = false;
    }

    pub fn draft_for(&self, id: &str) -> Option<&SnippetDraft> {
        self.draft.as_ref().filter(|d| d.item.id == id)
    }

    pub fn draft_for_mut(&mut self, id: &str) -> Option<&mut SnippetDraft> {
        self.draft.as_mut().filter(|d| d.item.id == id)
    }

    pub fn editing_options(&self, id: &str) -> Option<&SnippetItemOptions> {
        self.draft_for(id)
            .map(|d| &d.options)
            .or_else(|| self.item_options.get(id))
    }

    pub fn draft_shortkey(&self) -> Option<String> {
        self.visible_shortkey(self.draft.as_ref()?.options.shortkey.as_deref())
            .map(str::to_owned)
    }

    pub(super) fn commit_draft(&mut self) {
        let Some(draft) = &self.draft else {
            return;
        };
        if draft.item.name.trim().is_empty() || draft.item.code.trim().is_empty() {
            return;
        }
        let id = draft.item.id.clone();
        let mut options = draft.options.clone();
        options.shortkey = self.draft_shortkey();
        if let Some(old) = self.items.iter_mut().find(|i| i.id == id) {
            *old = draft.item.clone();
        } else if draft.is_new {
            self.items.push(draft.item.clone());
        } else {
            return;
        }
        self.item_options.insert(id, options);
        self.clear_draft();
    }
}
