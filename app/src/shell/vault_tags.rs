use super::*;
use crate::chrome::vault::tag_filter::TagFields;
use gpui_kit::component::input::{InputEvent, InputState};

impl NetcattyShell {
    pub(super) fn open_tag_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search tags"));
        let search_events = cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        self.vault_tag_fields = Some(TagFields {
            search,
            _search_events: search_events,
            edit: None,
            edit_events: None,
        });
    }

    pub(super) fn begin_tag_edit(
        &mut self,
        tag: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(fields) = self.vault_tag_fields.as_mut() else {
            return;
        };
        let input = cx.new(|cx| {
            let mut field = InputState::new(window, cx);
            field.set_value(tag.clone(), window, cx);
            field
        });
        fields.edit = Some((tag, input.clone()));
        fields.edit_events = Some(
            cx.subscribe_in(&input, window, |shell, input, event, _, cx| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. })
                    && shell
                        .vault_tag_fields
                        .as_ref()
                        .and_then(|f| f.edit.as_ref())
                        .is_some_and(|(_, active)| active == input)
                {
                    shell.commit_tag_edit(cx);
                    cx.notify();
                }
            }),
        );
        input.update(cx, |field, cx| field.focus(window, cx));
    }

    pub(super) fn change_host_tag(&mut self, old: &str, new: Option<&str>) {
        let Some(vault) = self.vault_runtime.as_mut() else {
            return;
        };
        if let Err(error) = vault.change_host_tag(old, new) {
            toast_error(error.to_string(), None);
            return;
        }
        if self.vault_selected_tags.remove(old) {
            if let Some(value) = new {
                self.vault_selected_tags.insert(value.to_owned());
            }
        }
        self.refresh_named_rows();
    }

    fn commit_tag_edit(&mut self, cx: &App) {
        let Some((old, input)) = self.vault_tag_fields.as_mut().and_then(|f| f.edit.take()) else {
            return;
        };
        let value = input.read(cx).value().to_string();
        let next = crate::chrome::vault::tag_filter::trim_tag_input(&value);
        if !next.is_empty() && next != old {
            self.change_host_tag(&old, Some(next));
        }
    }

    pub(super) fn cancel_tag_edit(&mut self) {
        if let Some(fields) = self.vault_tag_fields.as_mut() {
            fields.edit = None;
            fields.edit_events = None;
        }
    }

    pub(super) fn close_vault_menu(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.commit_tag_edit(cx);
        self.vault_tag_fields = None;
        self.vault_dropdown = None;
    }
}
