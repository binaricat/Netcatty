use super::*;

impl NetcattyShell {
    fn open_snippet_parameters(&mut self, id: &str, cx: &App) {
        let state = &mut self.vault_subpages.snippets;
        state.apply(SnippetsAction::OpenRunModal(id.to_owned()));
        if let Some(cache) = cx.try_global::<netcatty_terminal::compose_snippets::Library>()
            .and_then(|lib| lib.variables.get(id))
        {
            for (name, value) in &mut state.run_var_values {
                if let Some(cached) = cache.get(name) {
                    value.clone_from(cached);
                }
            }
        }
    }

    pub(in crate::shell) fn handle_vault_snippets_action(
        &mut self,
        action: &SnippetsAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let input_owner = window.window_handle().window_id();
        if self.dispatch_snippet_draft(action, window, cx) {
            return true;
        }
        match action {
            SnippetsAction::OpenRunModal(id) => {
                self.open_snippet_parameters(id, cx);
                cx.notify();
                true
            }
            SnippetsAction::OpenRenamePackageDialog(_) => {
                self.vault_subpages.snippets.apply(action.clone());
                let rev = self.vault_subpages.snippets.rename_package_rev;
                let focus_key = format!("vault.snippets.renamepkg.{rev}.name");
                window.on_next_frame(move |w, cx| UiInputRegistry::focus(&focus_key, w, cx));
                cx.notify();
                true
            }
            SnippetsAction::CreatePackageWithName(_) => {
                self.vault_subpages.snippets.apply(action.clone());
                if !self.vault_subpages.snippets.new_package_dialog_open {
                    UiInputRegistry::remove_prefix(input_owner, "vault.snippets.newpkg.", cx);
                    self.persist_vault();
                }
                cx.notify();
                true
            }
            SnippetsAction::MoveEntry(movement) => {
                self.apply_snippet_move(movement, cx);
                true
            }
            SnippetsAction::OpenNewPackageDialog
            | SnippetsAction::OpenLibraryMenu(_)
            | SnippetsAction::SelectSort(_)
            | SnippetsAction::SetCommandExpanded(_)
            | SnippetsAction::SetSearchQuery(_)
            | SnippetsAction::ClearSearch
            | SnippetsAction::SelectPackage(_)
            | SnippetsAction::SetRunVarValue { .. }
            | SnippetsAction::CloseRunModal
            | SnippetsAction::TriggerImport
            | SnippetsAction::CloseImportDialog
            | SnippetsAction::SetRenamePackageName(_)
            | SnippetsAction::CloseRenamePackageDialog
            | SnippetsAction::OpenContextMenu(_, _)
            | SnippetsAction::CloseContextMenu
            | SnippetsAction::ClosePopovers => {
                self.vault_subpages.snippets.apply(action.clone());
                cx.notify();
                true
            }
            SnippetsAction::RequestDeleteItem(_)
            | SnippetsAction::RequestDeletePackage(_)
            | SnippetsAction::RequestDeleteSelected => {
                self.vault_subpages.snippets.apply(action.clone());
                if self.vault_subpages.snippets.delete_target.is_some() {
                    let previous = window.focused(cx);
                    let controls = std::array::from_fn(|_| cx.focus_handle());
                    window.focus(&controls[0], cx);
                    self.vault_subpages.snippets.delete_focus = Some((controls, previous));
                }
                cx.notify();
                true
            }
            SnippetsAction::CancelDelete => {
                if let Some((_, Some(previous))) =
                    self.vault_subpages.snippets.delete_focus.take()
                {
                    window.focus(&previous, cx);
                }
                self.vault_subpages.snippets.apply(SnippetsAction::CancelDelete);
                cx.notify();
                true
            }
            SnippetsAction::ConfirmDelete => {
                let selection_count = match self.vault_subpages.snippets.delete_target.as_ref() {
                    Some(SnippetDeleteTarget::Selection { ids }) => ids
                        .iter()
                        .filter(|id| {
                            self.vault_subpages
                                .snippets
                                .items
                                .iter()
                                .any(|item| &item.id == *id)
                        })
                        .count(),
                    _ => 0,
                };
                self.vault_subpages.snippets.apply(SnippetsAction::ConfirmDelete);
                if let Some((_, Some(previous))) =
                    self.vault_subpages.snippets.delete_focus.take()
                {
                    window.focus(&previous, cx);
                }
                if self.vault_subpages.snippets.editing_id.is_none() {
                    UiInputRegistry::remove_prefix(input_owner, "vault.snippets.edit.", cx);
                }
                self.persist_vault();
                Self::refresh_compose_snippets(&self.vault_subpages.snippets, cx);
                if let Some(vault) = &self.vault_runtime {
                    let mut groups = vault.to_ui_host_groups();
                    self.ungrouped_hosts = groups
                        .iter()
                        .find(|g| g.path.is_empty())
                        .map(|g| g.hosts.clone())
                        .unwrap_or_default();
                    groups.retain(|g| !g.path.is_empty());
                    self.groups = groups;
                }
                if selection_count > 0 {
                    let messages = crate::chrome::i18n::Messages::current(cx);
                    toast_success(
                        messages.format(
                            "snippets.selection.deleteSuccess",
                            &[("count", &selection_count.to_string())],
                        ),
                        None,
                    );
                }
                cx.notify();
                true
            }
            SnippetsAction::ConfirmRenamePackage(raw_name) => {
                self.vault_subpages
                    .snippets
                    .apply(SnippetsAction::ConfirmRenamePackage(raw_name.clone()));
                if self.vault_subpages.snippets.rename_package_path.is_none() {
                    UiInputRegistry::remove_prefix(input_owner, "vault.snippets.renamepkg.", cx);
                    self.persist_vault();
                    Self::refresh_compose_snippets(&self.vault_subpages.snippets, cx);
                }
                cx.notify();
                true
            }
            SnippetsAction::ChooseImportFiles => {
                self.vault_subpages.snippets.context_menu = None;
                self.choose_snippet_import_files(window, cx);
                true
            }
            SnippetsAction::DownloadImportExamples => {
                self.vault_subpages.snippets.context_menu = None;
                self.download_snippet_import_samples_zip(cx);
                true
            }
            SnippetsAction::ConfirmImport { overwrite } => {
                self.confirm_snippet_import(*overwrite, window, cx);
                true
            }
            SnippetsAction::ExportSnippet(id) => {
                self.vault_subpages.snippets.context_menu = None;
                self.export_single_snippet_by_id(id, cx);
                true
            }
            SnippetsAction::ExportPackage(path) => {
                self.vault_subpages.snippets.context_menu = None;
                self.export_package_snippets(path, cx);
                true
            }
            SnippetsAction::ExportSelected => {
                self.vault_subpages.snippets.context_menu = None;
                self.export_selected_snippets(cx);
                true
            }
            SnippetsAction::CopyItemCommand(id) => {
                self.vault_subpages.snippets.context_menu = None;
                if let Some(item) = self
                    .vault_subpages
                    .snippets
                    .items
                    .iter()
                    .find(|i| i.id == *id)
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(item.code.clone()));
                    let messages = crate::chrome::i18n::Messages::current(cx);
                    toast_success(messages.text("action.copy"), None);
                }
                cx.notify();
                true
            }
            SnippetsAction::RunItem(id) => {
                self.vault_subpages.snippets.context_menu = None;
                let has_vars = self
                    .vault_subpages
                    .snippets
                    .items
                    .iter()
                    .find(|i| i.id == *id)
                    .is_some_and(|item| {
                        !item.kind.is_automation_script() && !extract_template_vars(&item.code).is_empty()
                    });
                if has_vars {
                    self.open_snippet_parameters(id, cx);
                } else if let Err(error) = self.run_vault_snippet(id, cx) {
                    toast_error(error, None);
                }
                cx.notify();
                true
            }
            SnippetsAction::ExpandScriptEditor(id) => {
                self.vault_subpages.snippets.context_menu = None;
                if let Some((snippet, targets, is_new)) =
                    self.build_live_domain_snippet_from_vault_draft(id, input_owner, cx)
                {
                    self.open_vault_script_editor_modal(snippet, targets, is_new);
                    cx.notify();
                }
                true
            }
            _ => false,
        }
    }

    pub(super) fn build_live_domain_snippet_from_vault_draft(
        &self,
        id: &str,
        input_owner: gpui_kit::WindowId,
        cx: &App,
    ) -> Option<(Snippet, crate::chrome::vault::snippets::SnippetsState, bool)> {
        let state = &self.vault_subpages.snippets;
        let draft = state.draft_for(id)?;
        let item = &draft.item;
        let rev = state.editor_rev;
        let live_or = |suffix: &str, fallback: &str| {
            let key = format!("vault.snippets.edit.{id}.{rev}.{suffix}");
            crate::chrome::vault::snippets::live_editor_field(input_owner, &key, fallback, cx)
        };
        let opts = &draft.options;
        let label = live_or("name", &item.name);
        let package = item.package_path.clone();
        let code = live_or("code", &item.code);
        let pattern = live_or("pat", &opts.trigger_pattern);

        let existing = self
            .vault_runtime
            .as_ref()
            .and_then(|v| v.payload().snippets.iter().find(|s| s.id == id).cloned());
        let is_new = draft.is_new;

        let mut snippet = existing.unwrap_or_else(|| Snippet {
            id: item.id.clone(),
            label: label.clone(),
            command: code.clone(),
            tags: Some(Vec::new()),
            package: Some(package.clone()),
            targets: Some(Vec::new()),
            target_groups: None,
            targets_all_hosts: None,
            shortkey: None,
            no_auto_run: None,
            multi_line_run_mode: None,
            order: None,
            kind: Some(SavedKind::Script),
            language: Some(netcatty_domain::models::ScriptLanguage::Javascript),
            description: None,
            trigger: Some(netcatty_domain::models::ScriptTrigger::Manual),
            trigger_pattern: None,
            extras: Default::default(),
        });
        snippet.label = label.clone();
        snippet.command = code.clone();
        snippet.package = Some(package.clone());
        let script = item.kind.is_automation_script();
        snippet.kind = Some(if script { SavedKind::Script } else { SavedKind::Snippet });
        snippet.language = match item.kind {
            crate::chrome::vault::snippets::SnippetKind::ScriptJs => Some(netcatty_domain::models::ScriptLanguage::Javascript),
            crate::chrome::vault::snippets::SnippetKind::ScriptPy => Some(netcatty_domain::models::ScriptLanguage::Python),
            _ => None,
        };
        snippet.shortkey = state.draft_shortkey();
        if script {
            let fallback = draft.description.as_deref().or(snippet.description.as_deref()).unwrap_or("");
            snippet.description = Some(live_or("description", fallback)).filter(|v| !v.is_empty());
        }
        if !script {
            snippet.no_auto_run = opts.no_auto_run.then_some(true);
            snippet.multi_line_run_mode = Some(if opts.line_by_line { MultiLineRunMode::LineDelay } else { MultiLineRunMode::Paste });
        }
        snippet.trigger = Some(match item.trigger {
            crate::chrome::vault::snippets::ScriptTrigger::Manual => {
                netcatty_domain::models::ScriptTrigger::Manual
            }
            crate::chrome::vault::snippets::ScriptTrigger::OnConnect => {
                netcatty_domain::models::ScriptTrigger::OnConnect
            }
            crate::chrome::vault::snippets::ScriptTrigger::OnOutput => {
                netcatty_domain::models::ScriptTrigger::OnOutput
            }
        });
        // The trigger controls activation. Switching away from output matching
        // hides its input but keeps the user's expression for later editing.
        snippet.trigger_pattern = Some(pattern).filter(|p| !p.is_empty());
        snippet.targets_all_hosts = opts.targets_all_hosts.then_some(true);
        snippet.targets = Some(if opts.targets_all_hosts {
            Vec::new()
        } else {
            opts.target_ids.clone()
        });
        snippet.target_groups = if opts.targets_all_hosts {
            None
        } else {
            opts.target_groups.clone()
        };

        let mut targets = crate::chrome::vault::snippets::SnippetsState::default();
        let mut edited = item.clone();
        edited.name = label;
        edited.package_path = package;
        edited.code = code;
        targets.items.push(edited);
        targets.item_options.insert(id.to_owned(), opts.clone());
        Some((snippet, targets, is_new))
    }

    pub(super) fn choose_snippet_import_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let messages = crate::chrome::i18n::Messages::current(cx);
        let chooser = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(messages.text("snippets.import.modal.chooseFile").into()),
        });
        cx.spawn_in(window, async move |shell, cx| {
            let paths = match chooser.await {
                Ok(Ok(Some(paths))) if !paths.is_empty() => paths,
                Ok(Ok(_)) => return,
                Ok(Err(error)) => {
                    let _ = shell.update(cx, |_, _| toast_error(error.to_string(), None));
                    return;
                }
                Err(error) => {
                    let _ = shell.update(cx, |_, _| toast_error(error.to_string(), None));
                    return;
                }
            };
            let parsed_files = cx
                .background_executor()
                .spawn(async move {
                    let mut names = Vec::with_capacity(paths.len());
                    let mut payloads = Vec::with_capacity(paths.len());
                    for path in paths {
                        let name = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("snippets.json")
                            .to_owned();
                        let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
                        let payload = parse_snippet_import_payload(&text)?;
                        names.push(name);
                        payloads.push(payload);
                    }
                    Ok::<_, String>((names, combine_snippet_import_payloads(payloads)))
                })
                .await;

            let _ = shell.update_in(cx, |shell, _, cx| {
                let messages = crate::chrome::i18n::Messages::current(cx);
                match parsed_files {
                    Ok((names, payload)) => {
                        if payload.snippets.is_empty() {
                            shell.vault_subpages.snippets.pending_import = None;
                            toast_warning(messages.text("snippets.import.toast.empty"), None);
                        } else {
                            let existing_commands: std::collections::HashSet<&str> = shell
                                .vault_subpages
                                .snippets
                                .items
                                .iter()
                                .map(|s| s.code.as_str())
                                .collect();
                            let conflicts = payload
                                .snippets
                                .iter()
                                .filter(|s| existing_commands.contains(s.command.as_str()))
                                .count();
                            let file_count = names.len();
                            let file_name = if file_count == 1 {
                                names.into_iter().next().unwrap_or_default()
                            } else {
                                messages.format(
                                    "snippets.import.modal.multipleFiles",
                                    &[("count", &file_count.to_string())],
                                )
                            };
                            shell.vault_subpages.snippets.pending_import =
                                Some(PendingSnippetImport {
                                    file_name,
                                    file_count,
                                    payload,
                                    conflicts,
                                });
                        }
                    }
                    Err(_) => {
                        shell.vault_subpages.snippets.pending_import = None;
                        toast_error(
                            messages.text("snippets.import.toast.invalidDesc"),
                            Some(messages.text("snippets.import.toast.failedTitle").into()),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn download_snippet_import_samples_zip(&self, cx: &mut Context<Self>) {
        let dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        let chooser = cx.prompt_for_new_path(&dir, Some("netcatty-snippet-import-samples.zip"));
        cx.spawn(async move |shell, cx| {
            let result: Result<(), String> = async {
                let Some(path) = chooser
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?
                else {
                    return Ok(());
                };
                let bytes = build_snippet_import_samples_zip()?;
                cx.background_executor()
                    .spawn(async move { write_atomic_bytes(&path, &bytes) })
                    .await
            }
            .await;
            if let Err(error) = result {
                let _ = shell.update(cx, |_, _| toast_error(error, None));
            }
        })
        .detach();
    }

    pub(super) fn confirm_snippet_import(
        &mut self,
        overwrite: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pending) = self.vault_subpages.snippets.pending_import.take() else {
            return;
        };
        let conflict_action = if overwrite {
            SnippetImportConflictAction::Overwrite
        } else {
            SnippetImportConflictAction::Skip
        };
        let Some(vault) = self.vault_runtime.as_mut() else {
            toast_error("Vault unavailable", None);
            return;
        };
        let merged = merge_snippet_import_payload(
            &vault.payload().snippets,
            &vault.payload().snippet_packages,
            &pending.payload,
            conflict_action,
            || uuid::Uuid::new_v4().to_string(),
        );
        let mut payload = vault.payload().clone();
        payload.snippets = merged.snippets;
        payload.snippet_packages = merged.snippet_packages;
        if let Err(error) = vault.replace_payload(payload) {
            self.vault_subpages.snippets.pending_import = Some(pending);
            toast_error(error.to_string(), None);
            return;
        }

        let preserved_pkg = self.vault_subpages.snippets.selected_package.clone();
        let preserved_view = self.vault_subpages.snippets.view_mode;
        let preserved_sort = self.vault_subpages.snippets.sort_mode;
        let preserved_kind = self.vault_subpages.snippets.kind_filter;
        let preserved_query = self.vault_subpages.snippets.search_query.clone();
        let preserved_search_rev = self.vault_subpages.snippets.search_rev;
        self.vault_subpages.snippets = vault.to_ui_subpages().snippets;
        self.vault_subpages.snippets.selected_package = preserved_pkg;
        self.vault_subpages.snippets.view_mode = preserved_view;
        self.vault_subpages.snippets.sort_mode = preserved_sort;
        self.vault_subpages.snippets.kind_filter = preserved_kind;
        self.vault_subpages.snippets.search_query = preserved_query;
        self.vault_subpages.snippets.search_rev = preserved_search_rev;
        self.vault_subpages.snippets.import_dialog_open = false;
        self.vault_subpages.snippets.pending_import = None;

        UiInputRegistry::remove_prefix(
            window.window_handle().window_id(),
            "vault.snippets.edit.",
            cx,
        );
        Self::refresh_compose_snippets(&self.vault_subpages.snippets, cx);

        let messages = crate::chrome::i18n::Messages::current(cx);
        toast_success(
            messages.format(
                "snippets.import.toast.summary",
                &[
                    ("imported", &merged.stats.imported.to_string()),
                    ("overwritten", &merged.stats.overwritten.to_string()),
                    ("skipped", &merged.stats.skipped.to_string()),
                ],
            ),
            Some(messages.text("snippets.import.toast.successTitle").into()),
        );
        cx.notify();
    }

    pub(super) fn all_domain_snippets_snapshot(&self) -> (Vec<Snippet>, Vec<String>) {
        if let Some(vault) = &self.vault_runtime {
            let payload = vault.payload();
            (payload.snippets.clone(), payload.snippet_packages.clone())
        } else {
            (Vec::new(), self.vault_subpages.snippets.packages.clone())
        }
    }

    pub(super) fn export_single_snippet_by_id(&self, id: &str, cx: &mut Context<Self>) {
        let (all, packages) = self.all_domain_snippets_snapshot();
        let items: Vec<Snippet> = all.into_iter().filter(|s| s.id == id).collect();
        let name_part = items
            .first()
            .map(|s| s.label.clone())
            .unwrap_or_else(|| "snippet".to_owned());
        self.export_snippets_list(items, &packages, &name_part, cx);
    }

    pub(super) fn export_package_snippets(&self, path: &str, cx: &mut Context<Self>) {
        let (all, packages) = self.all_domain_snippets_snapshot();
        let prefix = format!("{path}/");
        let items: Vec<Snippet> = all
            .into_iter()
            .filter(|s| {
                let pkg = s.package.as_deref().unwrap_or("");
                pkg == path || pkg.starts_with(&prefix)
            })
            .collect();
        self.export_snippets_list(items, &packages, path, cx);
    }

    pub(super) fn export_selected_snippets(&self, cx: &mut Context<Self>) {
        let selected = &self.vault_subpages.snippets.selected_item_ids;
        let (all, packages) = self.all_domain_snippets_snapshot();
        let items: Vec<Snippet> = all
            .into_iter()
            .filter(|s| selected.contains(&s.id))
            .collect();
        let count = items.len();
        self.export_snippets_list(items, &packages, &format!("selected-{count}"), cx);
    }

    pub(super) fn export_snippets_list(
        &self,
        items: Vec<Snippet>,
        packages: &[String],
        file_name_part: &str,
        cx: &mut Context<Self>,
    ) {
        let messages = crate::chrome::i18n::Messages::current(cx);
        if items.is_empty() {
            toast_warning(messages.text("snippets.export.toast.empty"), None);
            return;
        }
        let count = items.len();
        let exported_at = chrono::Utc::now().to_rfc3339();
        let payload = build_snippet_export_payload(&items, packages, &exported_at);
        let json = match serde_json::to_string_pretty(&payload) {
            Ok(j) => j,
            Err(error) => {
                toast_error(error.to_string(), None);
                return;
            }
        };
        let filename = format!(
            "netcatty-snippets-{}.json",
            sanitize_transfer_file_name_part(file_name_part)
        );
        let dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        let chooser = cx.prompt_for_new_path(&dir, Some(&filename));
        cx.spawn(async move |shell, cx| {
            let result: Result<bool, String> = async {
                let Some(path) = chooser
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?
                else {
                    return Ok(false);
                };
                cx.background_executor()
                    .spawn(async move {
                        write_atomic_bytes(&path, json.as_bytes())?;
                        Ok(true)
                    })
                    .await
            }
            .await;
            let _ = shell.update(cx, |_, cx| {
                let messages = crate::chrome::i18n::Messages::current(cx);
                match result {
                    Ok(true) => {
                        toast_success(
                            messages.format(
                                "snippets.export.toast.success",
                                &[("count", &count.to_string())],
                            ),
                            Some(messages.text("snippets.export.toast.successTitle").into()),
                        );
                    }
                    Ok(false) => {}
                    Err(error) => {
                        toast_error(error, None);
                    }
                }
            });
        })
        .detach();
    }
}


pub(super) fn write_atomic_bytes(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "Missing destination folder".to_owned())?;
    let mut output = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    output
        .write_all(bytes)
        .and_then(|()| output.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    output.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

pub(super) fn parse_address_parts(address: &str) -> (Option<String>, Option<String>, Option<u16>) {
    let trimmed = address.trim();
    if trimmed.is_empty() {
        return (None, None, None);
    }
    let (user, host_port) = if let Some((u, rest)) = trimmed.split_once('@') {
        let u = u.trim();
        (if u.is_empty() { None } else { Some(u.to_owned()) }, rest.trim())
    } else {
        (None, trimmed)
    };
    if host_port.starts_with('[') {
        if let Some((h, rest)) = host_port.strip_prefix('[').and_then(|s| s.split_once(']')) {
            let port = rest.strip_prefix(':').and_then(|p| p.parse::<u16>().ok());
            return (user, (!h.is_empty()).then(|| h.to_owned()), port);
        }
    }
    if let Some((h, p)) = host_port.rsplit_once(':') {
        if let Ok(port) = p.parse::<u16>() {
            if !h.contains(':') {
                return (user, (!h.is_empty()).then(|| h.to_owned()), Some(port));
            }
        }
    }
    (user, Some(host_port.to_owned()), None)
}

