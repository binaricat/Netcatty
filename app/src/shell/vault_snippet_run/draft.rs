use super::*;
use crate::chrome::vault::snippets::clear_editor_inputs;

const COMMAND_HEIGHT_KEY: &str = "netcatty_snippet_script_editor_height_v1";
const SCRIPT_HEIGHT_KEY: &str = "netcatty_script_editor_height_v1";

fn height_key(script: bool) -> &'static str {
    if script {
        SCRIPT_HEIGHT_KEY
    } else {
        COMMAND_HEIGHT_KEY
    }
}

impl NetcattyShell {
    pub(in crate::shell) fn can_save_snippet_shortcut(&self, key: &Keystroke) -> bool {
        let state = &self.vault_subpages.snippets;
        self.active_tab_id == VAULT_TAB_ID
            && self.vault_nav_section == VaultNavSection::Scripts
            && (key.modifiers.platform || key.modifiers.control)
            && key.key.eq_ignore_ascii_case("s")
            && !self.app_locked
            && !self.quick_switcher_open
            && self.vault_modal.is_none()
            && self.vault_aside.is_none()
            && state.draft.is_some()
            && !state.recording_shortkey
            && state.target_picker.is_none()
            && state.run_modal_item_id.is_none()
            && !state.import_dialog_open
            && !state.new_package_dialog_open
            && state.delete_target.is_none()
            && state.rename_package_path.is_none()
            && self
                .quick_script_editor
                .as_ref()
                .is_none_or(|editor| editor.from_vault)
    }

    pub(in crate::shell) fn handle_snippet_save_shortcut(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.quick_script_editor.is_some() {
            self.persist_quick_script_editor(false, w, cx);
        } else {
            self.dispatch_snippet_draft(&SnippetsAction::SaveEditor, w, cx);
        }
    }

    // Draft activities must not reach the general subpage save path.
    pub(super) fn dispatch_snippet_draft(
        &mut self,
        action: &SnippetsAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use SnippetsAction as A;
        let owner = window.window_handle().window_id();
        match action {
            A::MoreHistory => {
                let state = &mut self.vault_subpages.snippets;
                if !state.show_history_panel || state.history_loading.is_some()
                    || state.history_limit >= state.shell_history.len()
                {
                    return true;
                }
                // Scroll and button requests share one page. A dismissed panel
                // invalidates its pending callback, even if immediately reopened.
                let started = std::time::Instant::now();
                state.history_loading = Some(started);
                cx.spawn(async move |view, cx| {
                    cx.background_executor().timer(Duration::from_millis(200)).await;
                    let _ = view.update(cx, |s, cx| {
                        let state = &mut s.vault_subpages.snippets;
                        if state.history_loading == Some(started) {
                            state.history_loading = None;
                            if state.show_history_panel {
                                state.apply(A::MoreHistory);
                                cx.notify();
                            }
                        }
                    });
                }).detach();
            }
            A::LabelHistory(id, edit) => {
                let key = crate::chrome::vault::snippets::history_label_key(id);
                self.vault_subpages.snippets.apply(action.clone());
                if *edit {
                    window.on_next_frame(move |w, cx| UiInputRegistry::focus(&key, w, cx));
                } else {
                    UiInputRegistry::remove_inputs(owner, [key], cx);
                }
            }
            A::CopyHistory(id) => {
                let state = &mut self.vault_subpages.snippets;
                if let Some(entry) = state.shell_history.iter().find(|row| row.id == *id) {
                    cx.write_to_clipboard(ClipboardItem::new_string(entry.command.clone()));
                    let copied = (id.clone(), std::time::Instant::now());
                    state.history_copied = Some(copied.clone());
                    cx.spawn(async move |view, cx| {
                        cx.background_executor().timer(Duration::from_millis(1500)).await;
                        let _ = view.update(cx, |s, cx| {
                            let state = &mut s.vault_subpages.snippets;
                            if state.history_copied.as_ref() == Some(&copied) {
                                state.history_copied = None;
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                }
            }
            A::SaveHistoryAsSnippet(id) => {
                let key = crate::chrome::vault::snippets::history_label_key(id);
                let label = UiInputRegistry::value(owner, &key, cx);
                let state = &mut self.vault_subpages.snippets;
                let label = label.trim_matches(netcatty_domain::collation::js_whitespace);
                if !state.history_labels.contains(id) || label.is_empty() {
                    return true;
                }
                let Some(entry) = state.shell_history.iter().find(|row| row.id == *id) else {
                    return true;
                };
                let Some(vault) = &mut self.vault_runtime else {
                    return true;
                };
                let snippet = serde_json::from_value::<Snippet>(serde_json::json!({
                    "id": uuid::Uuid::new_v4().to_string(), "label": label,
                    "command": entry.command, "package": state.selected_package.as_deref().unwrap_or(""),
                    "targets": []
                }));
                match snippet
                    .map_err(|e| e.to_string())
                    .and_then(|s| vault.save_quick_script(s, true).map_err(|e| e.to_string()))
                {
                    Ok(()) => {
                        let saved = vault.to_ui_subpages().snippets;
                        state.items = saved.items;
                        state.packages = saved.packages;
                        state.item_options = saved.item_options;
                        state.history_labels.remove(id);
                        UiInputRegistry::remove_inputs(owner, [key], cx);
                        Self::refresh_compose_snippets(state, cx);
                    }
                    Err(error) => {
                        toast_error(error, None);
                    }
                }
            }
            A::RunScriptDraft => {
                if let Some((snippet, _, _)) = self
                    .vault_subpages
                    .snippets
                    .editing_id
                    .as_deref()
                    .and_then(|id| self.build_live_domain_snippet_from_vault_draft(id, owner, cx))
                    .filter(|(s, _, _)| {
                        s.kind == Some(SavedKind::Script) && !s.command.trim().is_empty()
                    })
                {
                    if let Err(error) = self.run_snippet_snapshot(snippet, cx) {
                        toast_error(error, None);
                    }
                }
            }
            A::SaveEditor | A::SaveAndRun => {
                let run = matches!(action, A::SaveAndRun);
                if let Err(error) = self.commit_snippet_editor(run, window, cx) {
                    toast_error(error, None);
                }
            }
            A::OpenEditor(_) | A::CreateNew(_) | A::ToggleHistoryPanel | A::CloseEditor => {
                clear_editor_inputs(owner, cx);
                let state = &mut self.vault_subpages.snippets;
                UiInputRegistry::remove_inputs(
                    owner,
                    state
                        .history_labels
                        .drain()
                        .map(|id| crate::chrome::vault::snippets::history_label_key(&id)),
                    cx,
                );
                state.apply(action.clone());
                if let Some(draft) = state
                    .draft
                    .as_mut()
                    .filter(|d| d.item.kind.is_automation_script())
                {
                    draft.description = self
                        .vault_runtime
                        .as_ref()
                        .and_then(|v| v.payload().snippets.iter().find(|s| s.id == draft.item.id))
                        .and_then(|s| s.description.clone());
                }
                let key = height_key(state.script_draft());
                let stored = self.settings_runtime.as_ref().and_then(|rt| {
                    // Older GPUI builds kept the command height in synced extras.
                    rt.local_ui::<f32>(key)
                        .or_else(|| rt.settings().extras.get(key)?.as_f64().map(|n| n as f32))
                });
                state.command_height = state.editor_height(stored);
            }
            A::FinishResize => {
                let state = &self.vault_subpages.snippets;
                self.save_vault_list_value(height_key(state.script_draft()), state.command_height);
            }
            A::SetItemCode(_, _)
            | A::SetItemName(_, _)
            | A::SetItemDescription(_, _)
            | A::SetItemPackage(_, _)
            | A::SetItemKind(_, _)
            | A::TriggerMenu(_)
            | A::SetItemTrigger(_, _)
            | A::SetItemTriggerPattern(_, _)
            | A::CycleItemTrigger(_)
            | A::ToggleNoAutoRun(_)
            | A::ToggleMultiLineDelay(_)
            | A::ResizeCommand(_) => self.vault_subpages.snippets.apply(action.clone()),
            _ => return false,
        }
        cx.notify();
        true
    }

    fn commit_snippet_editor(
        &mut self,
        run: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let owner = window.window_handle().window_id();
        let Some(id) = self.vault_subpages.snippets.editing_id.clone() else {
            return Ok(());
        };
        let Some((snippet, _, is_new)) =
            self.build_live_domain_snippet_from_vault_draft(&id, owner, cx)
        else {
            return Ok(());
        };
        if snippet.label.trim().is_empty() || snippet.command.trim().is_empty() {
            return Ok(());
        }
        let vault = self.vault_runtime.as_mut().ok_or("Vault unavailable")?;
        // The transaction rejects removed rows and synchronizes on-connect host bindings.
        // Leave the editor and all of its inputs intact on failure.
        vault
            .save_quick_script(snippet, is_new)
            .map_err(|e| e.to_string())?;
        let saved = vault.to_ui_subpages().snippets;
        let state = &mut self.vault_subpages.snippets;
        state.clear_draft();
        state.items = saved.items;
        state.packages = saved.packages;
        state.item_options = saved.item_options;
        clear_editor_inputs(owner, cx);
        Self::refresh_compose_snippets(state, cx);
        if run
            && crate::chrome::vault::snippets::target_count(
                state.item_options.get(&id),
                &self.groups,
                &self.ungrouped_hosts,
            ) > 0
        {
            self.handle_vault_snippets_action(&SnippetsAction::RunItem(id), window, cx);
        }
        Ok(())
    }
}
