use super::*;
use crate::chrome::vault::notes::NotesAction;

impl NetcattyShell {
    pub(in crate::shell) fn begin_markdown_import(
        &mut self,
        action: &NotesAction,
        sidebar_tab: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let target_group = match action {
            NotesAction::ImportMarkdownInGroup(group) => {
                let clean = netcatty_domain::models::clean_note_group_path(group);
                (!clean.is_empty()).then_some(clean)
            }
            _ => self.vault_subpages.notes.action_target_group(),
        };
        self.vault_subpages.notes.apply(NotesAction::ClosePopovers);
        let messages = netcatty_ui::i18n::Messages::current(cx);
        if self.vault_subpages.notes.importing_markdown {
            crate::chrome::overlays::toast_info(
                messages.text("notes.import.toast.inProgress"),
                None,
            );
            return;
        }
        let Some(root) = self.vault_runtime.as_ref().map(|v| v.root_dir().to_owned()) else {
            return;
        };
        self.vault_subpages.notes.importing_markdown = true;
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(messages.text("notes.action.importMarkdown").into()),
        });
        cx.spawn(async move |shell, cx| {
            let batch = match picker.await {
                Ok(Ok(Some(paths))) if !paths.is_empty() => Some(
                    cx.background_executor()
                        .spawn(async move {
                            VaultRuntime::read_note_files(&paths)
                                .map(|files| {
                                    let skipped = paths.len() - files.len();
                                    (files, skipped)
                                })
                                .map_err(|_| ())
                        })
                        .await,
                ),
                Ok(Err(_)) => Some(Err(())),
                _ => None,
            };
            let _ = shell.update(cx, |s, cx| {
                s.vault_subpages.notes.importing_markdown = false;
                let Some(batch) = batch else { return };
                if !s
                    .vault_runtime
                    .as_ref()
                    .is_some_and(|v| v.root_dir() == root)
                {
                    return;
                }
                if batch.as_ref().is_ok_and(|(files, _)| !files.is_empty()) {
                    s.flush_sidebar_note_draft(cx);
                }
                if let Some(vr) = s.vault_runtime.as_mut() {
                    let result = batch.and_then(|(files, skipped)| {
                        vr.import_note_payloads(&files, target_group.as_deref())
                            .map(|(_, count)| (count, skipped))
                            .map_err(|_| ())
                    });
                    match result {
                        Ok((0, _)) => {
                            let msg = messages.text("notes.import.toast.noNotes");
                            s.vault_subpages.notes.status_notice = Some(msg.into());
                            toast_error(msg, None);
                        }
                        Ok((imported, skipped)) => {
                            let mut next = vr.to_ui_subpages().notes;
                            for note in &mut next.notes {
                                if let Some((_, body)) =
                                    s.side_panel_state.notes.drafts.get(&note.id)
                                {
                                    note.markdown.clone_from(body);
                                }
                            }
                            let page = &mut s.vault_subpages.notes;
                            page.notes = next.notes;
                            page.groups = next.groups;
                            if let Some(last) = page.notes.last() {
                                let id = last.id.clone();
                                let panel = &mut s.side_panel_state;
                                // The picker and file reads can outlive the originating tab.
                                // Do not steal a different tree's selection on completion.
                                let select_here = match sidebar_tab {
                                    Some(tab) => {
                                        let active = tab == panel.active_tab_id;
                                        if active || s.tabs.iter().any(|t| t.id == tab)
                                            || s.workspace_tab_ids.contains(&tab)
                                        {
                                            panel.notes.open_by_tab.insert(tab, id.clone());
                                        }
                                        if active {
                                            panel.notes.selected_note_id = id.clone();
                                            panel.notes.edit_mode = false;
                                        }
                                        active
                                    }
                                    None => {
                                        if let Some((_, saved)) = &mut panel.notes.vault_tree {
                                            saved.selected = id.clone();
                                            saved.group = None;
                                            saved.expanded.extend(
                                                netcatty_domain::models::ancestor_note_group_paths(&last.group),
                                            );
                                            false
                                        } else {
                                            true
                                        }
                                    }
                                };
                                if select_here {
                                    page.apply(NotesAction::SelectNote(id));
                                }
                            }
                            s.sync_side_panel_notes_from_vault();
                            let msg = messages.format(
                                "notes.import.toast.success",
                                &[("count", &imported.to_string())],
                            );
                            s.vault_subpages.notes.status_notice = Some(msg.clone());
                            toast_success(msg, None);
                            if skipped > 0 {
                                crate::chrome::overlays::toast_info(
                                    messages.format(
                                        "notes.import.toast.skipped",
                                        &[("count", &skipped.to_string())],
                                    ),
                                    None,
                                );
                            }
                        }
                        Err(_) => {
                            let msg = messages.text("notes.import.toast.failed");
                            s.vault_subpages.notes.status_notice = Some(msg.into());
                            toast_error(msg, None);
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
