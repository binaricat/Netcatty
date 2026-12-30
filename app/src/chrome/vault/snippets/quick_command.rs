use super::super::known_hosts::{get_code_editor_entity, remove_vault_editor_prefix};
use super::*;

/// A separate draft for the terminal's quick-add dialog. A fresh ID prevents
/// delayed editor callbacks from updating another draft of the same snippet.
pub(crate) struct QuickCommand {
    id: String,
    state: Box<SnippetsState>,
}

impl QuickCommand {
    pub(crate) fn new(code: &str, height: Option<f32>) -> Self {
        let id = format!("quick-{}", uuid::Uuid::new_v4());
        let mut state = Box::<SnippetsState>::default();
        state.begin_draft(
            SnippetItem {
                id: id.clone(),
                code: code.into(),
                name: String::new(),
                package_path: String::new(),
                kind: SnippetKind::Snippet,
                variables: Vec::new(),
                trigger: ScriptTrigger::Manual,
            },
            true,
        );
        state.command_height = state.editor_height(height);
        Self { id, state }
    }

    fn key(&self) -> String {
        format!(
            "{SNIPPETS_EDIT_PREFIX}{}.{}.code",
            self.id, self.state.editor_rev
        )
    }

    pub(crate) fn dispose(self, owner: WindowId, cx: &mut App) {
        remove_vault_editor_prefix(owner, &self.key(), cx);
    }

    pub(crate) fn value(&self, owner: WindowId, cx: &App) -> String {
        get_code_editor_entity(owner, &self.key(), cx)
            .map(|editor| editor.read(cx).value().to_string())
            .unwrap_or_else(|| self.state.draft_for(&self.id).unwrap().item.code.clone())
    }

    pub(crate) fn apply(&mut self, action: SnippetsAction) -> Option<f32> {
        let persist = matches!(action, SnippetsAction::FinishResize);
        self.state.apply(action);
        persist.then_some(self.state.command_height)
    }

    pub(crate) fn collapse(&mut self) -> bool {
        std::mem::take(&mut self.state.command_expanded)
    }

    pub(crate) fn expanded<V: 'static>(
        &self,
        width: f32,
        ui: &UiTokens,
        action: impl Fn(&mut V, SnippetsAction, &mut Window, &mut Context<V>) + Clone + 'static,
        cx: &mut Context<V>,
    ) -> Option<NcDialog> {
        command_editor::expanded_command(&self.state, width, ui, action, cx)
    }

    pub(crate) fn field<V: 'static>(
        &self,
        ui: &UiTokens,
        action: impl Fn(&mut V, SnippetsAction, &mut Window, &mut Context<V>) + Clone + 'static,
        cx: &mut Context<V>,
    ) -> impl IntoElement {
        let item = &self.state.draft_for(&self.id).unwrap().item;
        let open =
            command_editor::expand_button(item, self.state.editor_rev, ui, action.clone(), cx);
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ui.muted_foreground)
                    .child(Messages::current(cx).text("snippets.field.scriptRequired"))
                    .child(open),
            )
            .child(if self.state.command_expanded {
                command_editor::inline_preview(item, self.state.command_height, ui)
                    .into_any_element()
            } else {
                command_editor::command_editor(&self.state, item, ui, action, cx).into_any_element()
            })
    }
}
