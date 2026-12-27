use super::*;

impl SnippetsState {
    pub fn close_transient_on_leave(&mut self) {
        self.library_menu = None;
        self.clear_draft();
        self.discard_shortkey_draft();
        self.target_picker = None;
        self.editing_id = None;
        self.command_expanded = false;
        self.show_history_panel = false;
        self.new_menu_open = false;
        self.new_package_dialog_open = false;
        self.import_dialog_open = false;
        self.pending_import = None;
        self.rename_package_path = None;
        self.rename_package_name.clear();
        self.rename_package_error = None;
        self.delete_target = None;
        self.delete_focus = None;
        self.context_menu = None;
        self.run_modal_item_id = None;
        self.run_var_values.clear();
        self.is_recording_script = false;
    }

    pub fn package_snippet_count(&self, path: &str) -> usize {
        self.items
            .iter()
            .filter(|item| {
                !item.package_path.is_empty()
                    && is_snippet_package_at_or_below(&item.package_path, path)
            })
            .count()
    }

    pub(crate) fn cancel_shortkey_recording(&mut self) {
        self.recording_shortkey = false;
        self.shortkey_error = None;
    }

    pub(crate) fn take_recorded_shortkey(&mut self, chord: String) {
        self.shortkey_draft = ShortkeyDraft::Assign(chord);
        self.cancel_shortkey_recording();
    }

    pub(super) fn discard_shortkey_draft(&mut self) {
        self.shortkey_draft = ShortkeyDraft::Unchanged;
        self.cancel_shortkey_recording();
    }

    pub(super) fn visible_shortkey<'a>(&'a self, saved: Option<&'a str>) -> Option<&'a str> {
        match &self.shortkey_draft {
            ShortkeyDraft::Unchanged => saved,
            ShortkeyDraft::Assign(chord) => Some(chord),
            ShortkeyDraft::Clear => None,
        }
    }

    pub fn apply(&mut self, action: SnippetsAction) {
        if matches!(action, SnippetsAction::CreateNew(_) | SnippetsAction::OpenEditor(_)
            | SnippetsAction::CloseEditor | SnippetsAction::SaveEditor | SnippetsAction::ToggleHistoryPanel) {
            self.command_expanded = false;
        }
        self.library_menu = None;
        match action {
            SnippetsAction::SetCommandExpanded(open) => {
                self.command_expanded = open && self.draft.as_ref().is_some_and(|d| !d.item.kind.is_automation_script());
            }
            SnippetsAction::Target(action) => self.apply_target_action(action),
            SnippetsAction::SelectPackage(pkg) => {
                self.selected_package = pkg;
                self.new_menu_open = false;
                self.context_menu = None;
            }
            SnippetsAction::OpenEditor(id) => {
                if let Some(item) = self.items.iter().find(|item| item.id == id).cloned() {
                    self.begin_draft(item, false);
                }
            }
            SnippetsAction::SaveEditor | SnippetsAction::SaveAndRun => self.commit_draft(),
            SnippetsAction::ResizeCommand(height) => self.command_height = self.editor_height(Some(height)),
            SnippetsAction::MoveEntry(_) | SnippetsAction::FinishResize | SnippetsAction::RunScriptDraft => {}
            SnippetsAction::CloseEditor => self.clear_draft(),
            SnippetsAction::CreateNew(kind) => {
                self.begin_draft(SnippetItem {
                    id: uuid::Uuid::new_v4().to_string(),
                    package_path: self.selected_package.clone().unwrap_or_default(),
                    name: String::new(),
                    kind,
                    trigger: ScriptTrigger::Manual,
                    code: if kind.is_automation_script() {
                        include_str!("../../../../assets/default-script.js").into()
                    } else {
                        String::new()
                    },
                    variables: Vec::new(),
                }, true);
            }
            SnippetsAction::CycleItemTrigger(id) => {
                if let Some(draft) = self.draft_for_mut(&id) {
                    let item = &mut draft.item;
                    item.trigger = match item.trigger {
                        ScriptTrigger::Manual => ScriptTrigger::OnConnect,
                        ScriptTrigger::OnConnect => ScriptTrigger::OnOutput,
                        ScriptTrigger::OnOutput => ScriptTrigger::Manual,
                    };
                }
            }
            SnippetsAction::SetItemDescription(id, description) => {
                if let Some(draft) = self.draft_for_mut(&id) {
                    draft.description = Some(description);
                }
            }
            SnippetsAction::SetItemName(id, name) => {
                if let Some(draft) = self.draft_for_mut(&id) {
                    let item = &mut draft.item;
                    item.name = name;
                }
            }
            SnippetsAction::SetItemCode(id, code) => {
                if let Some(draft) = self.draft_for_mut(&id) {
                    let item = &mut draft.item;
                    item.variables = extract_template_vars(&code)
                        .into_iter()
                        .map(|(n, _)| n)
                        .collect();
                    item.code = code;
                }
            }
            SnippetsAction::TriggerMenu(open) => {
                if let Some(draft) = &mut self.draft {
                    draft.trigger_menu = open;
                }
            }
            SnippetsAction::SetItemTrigger(id, trigger) => {
                if let Some(draft) = self.draft_for_mut(&id) {
                    draft.trigger_menu = false;
                    let item = &mut draft.item;
                    item.trigger = trigger;
                }
            }
            SnippetsAction::SetItemKind(id, kind) => {
                if let Some(draft) = self.draft_for_mut(&id) {
                    let item = &mut draft.item;
                    item.kind = kind;
                }
            }
            SnippetsAction::SetItemPackage(id, package_path) => {
                if let Some(draft) = self.draft_for_mut(&id) {
                    let item = &mut draft.item;
                    item.package_path = package_path;
                }
            }
            SnippetsAction::SetItemTriggerPattern(id, pattern) => {
                let Some(opts) = self.draft_for_mut(&id).map(|d| &mut d.options) else { return };
                opts.trigger_pattern = pattern;
            }
            SnippetsAction::RecordShortkey => {
                self.recording_shortkey = self.editing_id.is_some();
                self.shortkey_error = None;
            }
            SnippetsAction::ClearShortkey => {
                self.shortkey_draft = ShortkeyDraft::Clear;
                self.cancel_shortkey_recording();
            }
            SnippetsAction::OpenRunModal(id) => {
                self.run_var_values.clear();
                if let Some(item) = self.items.iter().find(|i| i.id == id && !i.kind.is_automation_script()) {
                    for (name, default_val) in extract_template_vars(&item.code) {
                        self.run_var_values.insert(name, default_val);
                    }
                }
                self.run_modal_item_id = Some(id);
                self.new_menu_open = false;
                self.run_modal_rev = self.run_modal_rev.wrapping_add(1);
            }
            SnippetsAction::CloseRunModal => {
                self.run_modal_item_id = None;
                self.run_var_values.clear();
            }
            SnippetsAction::SetRunVarValue { name, value } => {
                self.run_var_values.insert(name, value);
            }
            SnippetsAction::ConfirmMultiHostRun(id) => {
                let (name, resolved_preview) = self
                    .items
                    .iter()
                    .find(|i| i.id == id)
                    .map(|i| {
                        let resolved = substitute_template_vars(&i.code, &self.run_var_values);
                        (i.name.clone(), flatten_command_preview(&resolved))
                    })
                    .unwrap_or_else(|| (id.clone(), String::new()));
                self.last_run_notice = Some(if resolved_preview.is_empty() {
                    format!("Dispatched `{name}` to selected hosts.")
                } else {
                    format!("Dispatched `{name}`: {resolved_preview}")
                });
                self.run_modal_item_id = None;
                self.run_var_values.clear();
            }
            SnippetsAction::DeleteItem(id) => {
                self.items.retain(|i| i.id != id);
                self.selected_item_ids.remove(&id);
                self.item_options.remove(&id);
                if self.editing_id.as_deref() == Some(id.as_str()) {
                    self.discard_shortkey_draft();
                    self.clear_draft();
                }
            }
            SnippetsAction::ToggleNewMenu => {
                self.new_menu_open = !self.new_menu_open;
                self.context_menu = None;
            }
            SnippetsAction::ClosePopovers => {
                self.new_menu_open = false;
                self.context_menu = None;
            }
            SnippetsAction::OpenNewPackageDialog => {
                self.new_menu_open = false;
                self.context_menu = None;
                self.new_package_dialog_open = true;
                self.new_package_rev = self.new_package_rev.wrapping_add(1);
            }
            SnippetsAction::CloseNewPackageDialog => {
                self.new_package_dialog_open = false;
            }
            SnippetsAction::CreatePackage => {
                let next_idx = self.packages.len() + 1;
                let pkg_path = match self.selected_package.as_deref() {
                    Some(parent) => format!("{parent}/Pack-{next_idx}"),
                    None => format!("Package-{next_idx}"),
                };
                if !self.packages.iter().any(|p| p == &pkg_path) {
                    self.packages.push(pkg_path.clone());
                }
                self.new_menu_open = false;
                self.new_package_dialog_open = false;
                self.last_run_notice = Some(format!("Created script package `{pkg_path}`."));
            }
            SnippetsAction::CreatePackageWithName(raw_name) => {
                let Some(pkg_path) = self.new_package_path(&raw_name) else { return };
                self.packages.push(pkg_path.clone());
                self.new_package_dialog_open = false;
                self.new_menu_open = false;
                self.last_run_notice = Some(format!("Created script package `{pkg_path}`."));
            }
            SnippetsAction::TriggerImport => {
                self.new_menu_open = false;
                self.context_menu = None;
                self.import_dialog_open = true;
                self.pending_import = None;
            }
            SnippetsAction::CloseImportDialog => {
                self.import_dialog_open = false;
                self.pending_import = None;
            }
            SnippetsAction::ChooseImportFiles
            | SnippetsAction::DownloadImportExamples
            | SnippetsAction::ConfirmImport { .. }
            | SnippetsAction::ExportSnippet(_)
            | SnippetsAction::ExportPackage(_)
            | SnippetsAction::ExportSelected
            | SnippetsAction::CopyItemCommand(_)
            | SnippetsAction::RunItem(_)
            | SnippetsAction::ExpandScriptEditor(_) => {
                self.context_menu = None;
            }
            SnippetsAction::OpenRenamePackageDialog(path) => {
                let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
                self.rename_package_path = Some(path);
                self.rename_package_name = name;
                self.rename_package_error = None;
                self.rename_package_rev = self.rename_package_rev.wrapping_add(1);
                self.context_menu = None;
                self.new_menu_open = false;
            }
            SnippetsAction::SetRenamePackageName(name) => {
                self.rename_package_name = name;
                self.rename_package_error = None;
            }
            SnippetsAction::ConfirmRenamePackage(raw_name) => {
                let Some(path) = self.rename_package_path.clone() else {
                    return;
                };
                match rename_snippet_package(&self.packages, &self.items, &path, &raw_name) {
                    Err(err) => {
                        self.rename_package_error = Some(err);
                    }
                    Ok((new_path, next_packages, next_items)) => {
                        self.packages = next_packages;
                        self.items = next_items;
                        if let Some(d) = self.draft.as_mut() {
                            d.item.package_path = rewrite_snippet_package_path(&d.item.package_path, &path, &new_path);
                        }
                        if let Some(selected) = self.selected_package.as_mut() {
                            *selected = rewrite_snippet_package_path(selected, &path, &new_path);
                        }
                        if self.editing_id.is_some() {
                            self.editor_rev = self.editor_rev.wrapping_add(1);
                        }
                        self.rename_package_path = None;
                        self.rename_package_name.clear();
                        self.rename_package_error = None;
                    }
                }
            }
            SnippetsAction::CloseRenamePackageDialog => {
                self.rename_package_path = None;
                self.rename_package_name.clear();
                self.rename_package_error = None;
            }
            SnippetsAction::OpenContextMenu(target, position) => {
                self.context_menu = Some(SnippetsContextMenuState { target, position });
                self.new_menu_open = false;
            }
            SnippetsAction::CloseContextMenu => {
                self.context_menu = None;
            }
            SnippetsAction::RequestDeleteItem(id) => {
                self.context_menu = None;
                if let Some(item) = self.items.iter().find(|i| i.id == id) {
                    self.delete_target = Some(SnippetDeleteTarget::Snippet {
                        id,
                        name: item.name.clone(),
                    });
                }
            }
            SnippetsAction::RequestDeletePackage(path) => {
                self.context_menu = None;
                self.delete_target = Some(SnippetDeleteTarget::Package { path });
            }
            SnippetsAction::RequestDeleteSelected => {
                self.context_menu = None;
                let ids: Vec<String> = self
                    .items
                    .iter()
                    .filter(|item| self.selected_item_ids.contains(&item.id))
                    .map(|item| item.id.clone())
                    .collect();
                if !ids.is_empty() {
                    self.delete_target = Some(SnippetDeleteTarget::Selection { ids });
                }
            }
            SnippetsAction::CancelDelete => {
                self.delete_target = None;
            }
            SnippetsAction::ConfirmDelete => {
                let Some(target) = self.delete_target.take() else {
                    return;
                };
                match target {
                    SnippetDeleteTarget::Package { path } => {
                        let (next_packages, next_items) =
                            delete_snippet_package(&self.packages, &self.items, &path);
                        self.packages = next_packages;
                        self.items = next_items;
                        if let Some(d) = self.draft.as_mut() {
                            if is_snippet_package_at_or_below(&d.item.package_path, &path) {
                                d.item.package_path.clear();
                            }
                        }
                        if self
                            .selected_package
                            .as_deref()
                            .is_some_and(|sel| is_snippet_package_at_or_below(sel, &path))
                        {
                            self.selected_package = None;
                        }
                        if self.editing_id.is_some() {
                            self.editor_rev = self.editor_rev.wrapping_add(1);
                        }
                    }
                    SnippetDeleteTarget::Selection { ids } => {
                        let removed_set: HashSet<String> = ids.into_iter().collect();
                        let before = self.items.len();
                        self.items.retain(|item| !removed_set.contains(&item.id));
                        let deleted_count = before.saturating_sub(self.items.len());
                        for id in &removed_set {
                            self.item_options.remove(id);
                            self.selected_item_ids.remove(id);
                        }
                        if self
                            .editing_id
                            .as_deref()
                            .is_some_and(|ed| removed_set.contains(ed))
                        {
                            self.discard_shortkey_draft();
                            self.clear_draft();
                        }
                        self.selected_item_ids.clear();
                        self.multi_select_mode = false;
                        if deleted_count > 0 {
                            self.last_run_notice =
                                Some(format!("Deleted {deleted_count} selected item(s)."));
                        }
                    }
                    SnippetDeleteTarget::Snippet { id, .. } => {
                        self.items.retain(|i| i.id != id);
                        self.selected_item_ids.remove(&id);
                        self.item_options.remove(&id);
                        if self.editing_id.as_deref() == Some(id.as_str()) {
                            self.discard_shortkey_draft();
                            self.clear_draft();
                        }
                    }
                }
            }
            SnippetsAction::ToggleHistoryPanel => {
                self.show_history_panel = !self.show_history_panel;
                self.history_limit = 30;
                self.history_loading = None;
                self.history_labels.clear();
                self.history_scroll = Default::default();
                self.history_copied = None;
                if self.show_history_panel {
                    self.discard_shortkey_draft();
                    self.clear_draft();
                }
                self.new_menu_open = false;
            }
            SnippetsAction::LabelHistory(id, active) => {
                if active { self.history_labels.insert(id); } else { self.history_labels.remove(&id); }
            }
            SnippetsAction::MoreHistory => {
                self.history_limit = (self.history_limit + 30).min(self.shell_history.len());
            }
            SnippetsAction::CopyHistory(_) | SnippetsAction::SaveHistoryAsSnippet(_) => {}
            SnippetsAction::ToggleViewMode => self.view_mode = match self.view_mode {
                SnippetsViewMode::List => SnippetsViewMode::Grid,
                SnippetsViewMode::Grid => SnippetsViewMode::List,
            },
            SnippetsAction::OpenLibraryMenu(menu) => {
                self.new_menu_open = false;
                self.context_menu = None;
                self.library_menu = Some(menu);
            }
            SnippetsAction::SelectView(mode) => self.view_mode = mode,
            SnippetsAction::SelectSort(mode) => self.sort_mode = mode,
            SnippetsAction::CycleKindFilter => {
                self.kind_filter = self.kind_filter.next();
            }
            SnippetsAction::SetSearchQuery(q) => {
                self.search_query = q;
            }
            SnippetsAction::ClearSearch => {
                self.search_query.clear();
                self.search_rev = self.search_rev.wrapping_add(1);
            }
            SnippetsAction::ToggleMultiSelect => {
                self.multi_select_mode = !self.multi_select_mode;
                if !self.multi_select_mode {
                    self.selected_item_ids.clear();
                }
            }
            SnippetsAction::ToggleSelectItem(id) => {
                if !self.selected_item_ids.remove(&id) {
                    self.selected_item_ids.insert(id);
                }
            }
            SnippetsAction::SelectAllVisible => {
                self.selected_item_ids = self
                    .visible_items()
                    .into_iter()
                    .map(|i| i.id.clone())
                    .collect();
            }
            SnippetsAction::ClearSelection => {
                self.selected_item_ids.clear();
                self.multi_select_mode = false;
            }
            SnippetsAction::DeleteSelected => {
                let removed = self.selected_item_ids.len();
                self.items
                    .retain(|item| !self.selected_item_ids.contains(&item.id));
                if let Some(ed) = self.editing_id.as_ref() {
                    if self.selected_item_ids.contains(ed) {
                        self.discard_shortkey_draft();
                        self.clear_draft();
                    }
                }
                self.selected_item_ids.clear();
                self.multi_select_mode = false;
                if removed > 0 {
                    self.last_run_notice = Some(format!("Deleted {removed} selected item(s)."));
                }
            }
            SnippetsAction::ToggleNoAutoRun(id) => {
                let Some(opts) = self.draft_for_mut(&id).map(|d| &mut d.options) else { return };
                opts.no_auto_run = !opts.no_auto_run;
            }
            SnippetsAction::ToggleMultiLineDelay(id) => {
                let Some(opts) = self.draft_for_mut(&id).map(|d| &mut d.options) else { return };
                opts.line_by_line = !opts.line_by_line;
            }
            SnippetsAction::ToggleTargetsAllHosts(id) => {
                let opts = if let Some(d) = self.draft.as_mut().filter(|d| d.item.id == id) {
                    &mut d.options
                } else {
                    self.item_options.entry(id).or_default()
                };
                opts.targets_all_hosts = !opts.targets_all_hosts;
                if opts.targets_all_hosts { opts.target_ids.clear(); opts.target_ids_explicit=true; opts.target_groups=None; self.target_picker=None; }
            }
            SnippetsAction::ToggleRecordScript => {
                self.is_recording_script = !self.is_recording_script;
                self.editor_rev = self.editor_rev.wrapping_add(1);
                self.last_run_notice = Some(if self.is_recording_script {
                    "Recording terminal actions into script buffer...".into()
                } else {
                    "Stopped script recording.".into()
                });
            }
            SnippetsAction::DismissNotice => {
                self.last_run_notice = None;
            }
        }
    }

    pub fn displayed_packages(&self) -> Vec<(String, String, usize)> {
        let mut child_paths: Vec<(String, String)> = Vec::new();
        let mut seen = BTreeSet::new();

        let all_paths: Vec<&str> = self
            .packages
            .iter()
            .map(String::as_str)
            .chain(
                self.items
                    .iter()
                    .map(|i| i.package_path.as_str())
                    .filter(|p| !p.is_empty()),
            )
            .collect();

        match self.selected_package.as_deref() {
            None => {
                for raw in all_paths {
                    let root = raw.strip_prefix('/').unwrap_or(raw).split('/').next().unwrap_or("");
                    if !root.is_empty() {
                        let path = if raw.starts_with('/') { format!("/{root}") } else { root.to_owned() };
                        if seen.insert(path.clone()) {
                            child_paths.push((path.clone(), path));
                        }
                    }
                }
            }
            Some(parent) => {
                let prefix = format!("{parent}/");
                for raw in all_paths {
                    if let Some(rest) = raw.strip_prefix(&prefix) {
                        if let Some(seg) = rest.split('/').find(|s| !s.is_empty()) {
                            let full = format!("{parent}/{seg}");
                            if seen.insert(full.clone()) {
                                child_paths.push((seg.to_string(), full));
                            }
                        }
                    }
                }
            }
        }

        // Explicit package ranks override the first implicitly listed descendant.
        let ranks: HashMap<_, _> = self.packages.iter().enumerate().map(|(i,p)| (p, i)).collect();
        child_paths.sort_by_cached_key(|(_, path)| {
            ranks.get(path).copied().or_else(|| {
                let prefix = format!("{path}/");
                self.packages.iter().position(|p| p.starts_with(&prefix))
            }).unwrap_or(usize::MAX)
        });
        child_paths
            .into_iter()
            .map(|(name, path)| {
                let prefix = format!("{path}/");
                let count = self
                    .items
                    .iter()
                    .filter(|item| {
                        item.package_path == path || item.package_path.starts_with(&prefix)
                    })
                    .count();
                (name, path, count)
            })
            .collect()
    }

    pub fn visible_items(&self) -> Vec<&SnippetItem> {
        self.visible_items_for_query(&self.search_query)
    }

    pub(super) fn visible_items_for_query(&self, raw_query: &str) -> Vec<&SnippetItem> {
        // Browsing shows direct children. Searching spans the entire vault.
        let query = (!raw_query.trim_matches(netcatty_domain::collation::js_whitespace).is_empty()).then(|| raw_query.to_lowercase());
        let mut items: Vec<&SnippetItem> = self
            .items
            .iter()
            .filter(|item| {
                let kind_ok = match self.kind_filter {
                    SnippetsKindFilter::All => true,
                    SnippetsKindFilter::SnippetsOnly => !item.kind.is_automation_script(),
                    SnippetsKindFilter::ScriptsOnly => item.kind.is_automation_script(),
                };
                if !kind_ok {
                    return false;
                }
                match query.as_ref() {
                    Some(query) => item.name.to_lowercase().contains(query)
                        || item.code.to_lowercase().contains(query),
                    None => item.package_path == self.selected_package.as_deref().unwrap_or(""),
                }
            })
            .collect();

        match self.sort_mode {
            SnippetsSortMode::Manual => netcatty_domain::host_tree::order::sort_hosts_by_saved_order(
                &mut items,
                |item| self.item_options.get(&item.id).and_then(|o| o.order),
                |item| (&item.name, &item.id),
            ),
            SnippetsSortMode::Az => items.sort_by(|a,b| netcatty_domain::collation::compare(&a.name, &b.name)),
            SnippetsSortMode::Za => items.sort_by(|a,b| netcatty_domain::collation::compare(&b.name, &a.name)),
            // SnippetsManager exposes these options but leaves the input order unchanged.
            SnippetsSortMode::Newest | SnippetsSortMode::Oldest | SnippetsSortMode::Group => {}
        }
        items
    }
}

