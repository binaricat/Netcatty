use super::*;

// NotesManager uses String.trim() for tree queries, inline renames and tags.
// Preserve the body and live title exactly as typed.
pub(crate) fn trim_note_field(text: &str) -> &str {
    text.trim_matches(|c: char| c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}'))
}

impl NotesState {
    pub(crate) fn set_font_sizes(&mut self, body: Option<f32>, code: Option<f32>) {
        self.editor_font_size_px = body.filter(|size| size.is_finite()).unwrap_or(14.0).clamp(10.0, 32.0);
        self.set_code_font_size(code);
    }

    pub(crate) fn set_code_font_size(&mut self, size: Option<f32>) {
        self.code_font_size_px = size
            .filter(|value| value.is_finite())
            .unwrap_or(VaultLiveCodeEditor::DEFAULT_FONT_SIZE_PX)
            .clamp(10.0, 32.0);
    }

    pub fn action_target_group(&self) -> Option<String> {
        if let Some(note) = self.notes.iter().find(|n| n.id == self.selected_note_id) {
            let clean = netcatty_domain::models::clean_note_group_path(&note.group);
            if !clean.is_empty() {
                return Some(clean);
            }
        }
        self.selected_group
            .as_deref()
            .map(netcatty_domain::models::clean_note_group_path)
            .filter(|g| !g.is_empty())
    }

    fn reveal_selected_note(&mut self) {
        if let Some(note) = self.notes.iter().find(|n| n.id == self.selected_note_id) {
            self.expanded_groups
                .extend(netcatty_domain::models::ancestor_note_group_paths(&note.group));
        }
    }

    pub(crate) fn validate_selection_after_delete(&mut self) {
        if self.selected_group.is_some()
            || self.notes.iter().any(|note| note.id == self.selected_note_id)
        {
            return;
        }
        self.selected_note_id = self.notes.first().map(|note| note.id.clone()).unwrap_or_default();
        self.active_heading_id = None;
        self.reveal_selected_note();
    }

    fn create_note_in_group_internal(&mut self, target_group: &str) {
        let id = uuid::Uuid::new_v4().to_string();
        let clean_group = netcatty_domain::models::clean_note_group_path(target_group);
        self.expanded_groups
            .extend(netcatty_domain::models::ancestor_note_group_paths(&clean_group));
        self.notes.push(VaultNoteItem {
            id: id.clone(),
            title: String::new(),
            group: clean_group,
            tags: Vec::new(),
            pinned: false,
            linked_host_ids: vec![],
            markdown: String::new(),
            updated_label: "Just now".into(),
            reordered_at: None,
        });
        self.selected_note_id = id;
        self.selected_group = None;
        self.active_heading_id = None;
        self.editing_group_path = None;
        self.apply(NotesAction::ClosePopovers);
        self.editor_rev = self.editor_rev.wrapping_add(1);
    }

    fn create_group_internal(&mut self, parent: Option<&str>, raw_name: &str) {
        let next_path = join_note_group_path(parent, raw_name);
        if !next_path.is_empty() {
            for ancestor in netcatty_domain::models::ancestor_note_group_paths(&next_path) {
                if !self.groups.iter().any(|g| g == &ancestor) {
                    self.groups.push(ancestor.clone());
                }
                self.expanded_groups.insert(ancestor);
            }
            self.selected_note_id.clear();
            self.selected_group = Some(next_path);
            self.active_heading_id = None;
        }
        self.new_folder_open = false;
        self.creating_group_parent = None;
        self.folder_rev = self.folder_rev.wrapping_add(1);
    }

    fn rename_group_internal(&mut self, old_path: &str, new_name: &str) {
        self.editing_group_path = None;
        let clean_old = netcatty_domain::models::clean_note_group_path(old_path);
        if clean_old.is_empty() {
            return;
        }
        let parent = get_note_group_parent_path(&clean_old);
        let next_path = join_note_group_path(parent.as_deref(), new_name);
        if next_path.is_empty() || next_path == clean_old {
            return;
        }

        self.remap_folder(clean_old, next_path);
    }

    pub(super) fn remap_folder(&mut self, clean_old: String, next_path: String) {
        let mapped_groups = std::mem::take(&mut self.groups)
            .into_iter()
            .filter_map(|g| replace_note_group_prefix(Some(&g), &clean_old, &next_path));
        self.groups = normalize_note_groups(mapped_groups);

        for note in &mut self.notes {
            if netcatty_domain::models::is_note_group_inside(Some(&note.group), &clean_old) {
                note.group =
                    replace_note_group_prefix(Some(&note.group), &clean_old, &next_path)
                        .unwrap_or_default();
            }
        }

        self.expanded_groups =
            remap_expanded_note_group_paths(&self.expanded_groups, &clean_old, &next_path);
        if let Some(selected) = self.selected_group.as_deref() {
            if netcatty_domain::models::is_note_group_inside(Some(selected), &clean_old) {
                self.selected_group =
                    replace_note_group_prefix(Some(selected), &clean_old, &next_path);
            }
        }
        if let Some(parent_creating) = self
            .creating_group_parent
            .as_ref()
            .and_then(|inner| inner.as_deref())
        {
            if netcatty_domain::models::is_note_group_inside(Some(parent_creating), &clean_old) {
                self.creating_group_parent = Some(replace_note_group_prefix(
                    Some(parent_creating),
                    &clean_old,
                    &next_path,
                ));
            }
        }
        self.folder_remap = Some((clean_old, next_path));
        self.folder_rev = self.folder_rev.wrapping_add(1);
    }

    pub fn apply(&mut self, action: NotesAction) -> Option<String> {
        match action {
            NotesAction::MoveTreeItem(source, target, at) => {
                self.move_tree_item(source, target, at);
                None
            }
            NotesAction::SidebarBack => None,
            NotesAction::SelectNote(id) => {
                self.selected_note_id = id;
                // Repeated external requests can target the same note after Collapse All.
                self.reveal_selected_note();
                self.selected_group = None;
                self.active_heading_id = None;
                self.editing_group_path = None;
                self.mode_menu_open = false;
                self.export_menu_open = false;
                self.insert_dialog = None;
                self.format_menu_open = false;
                self.heading_menu_open = false;
                self.typography_menu_open = false;
                self.row_menu_note_id = None;
                self.group_menu = None;
                self.add_tag_open = false;
                self.editor_rev = self.editor_rev.wrapping_add(1);
                None
            }
            NotesAction::SelectGroup(group) => {
                let clean = netcatty_domain::models::clean_note_group_path(&group);
                self.selected_note_id.clear();
                self.selected_group = (!clean.is_empty()).then_some(clean);
                self.active_heading_id = None;
                self.apply(NotesAction::ClosePopovers);
                None
            }
            NotesAction::TogglePinnedOnly => {
                self.pinned_only = !self.pinned_only;
                None
            }
            NotesAction::TogglePin(id) => {
                if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
                    n.pinned = !n.pinned;
                }
                self.row_menu_note_id = None;
                None
            }
            NotesAction::TogglePreviewMode => {
                self.preview_mode = !self.preview_mode;
                self.editor_mode = if self.preview_mode {
                    NoteEditorMode::LivePreview
                } else {
                    NoteEditorMode::Source
                };
                self.mode_menu_open = false;
                self.insert_dialog = None;
                self.format_menu_open = false;
                self.heading_menu_open = false;
                self.typography_menu_open = false;
                self.editor_rev = self.editor_rev.wrapping_add(1);
                None
            }
            NotesAction::SetEditorMode(mode) => {
                self.editor_mode = mode;
                self.preview_mode = mode.is_preview_rendered();
                self.mode_menu_open = false;
                self.insert_dialog = None;
                self.format_menu_open = false;
                self.heading_menu_open = false;
                self.typography_menu_open = false;
                self.editor_rev = self.editor_rev.wrapping_add(1);
                None
            }
            NotesAction::ToggleModeMenu => {
                self.mode_menu_open = !self.mode_menu_open;
                self.export_menu_open = false;
                self.insert_dialog = None;
                self.format_menu_open = false;
                self.heading_menu_open = false;
                self.typography_menu_open = false;
                self.row_menu_note_id = None;
                self.group_menu = None;
                None
            }
            NotesAction::ToggleExportMenu => {
                self.export_menu_open = !self.export_menu_open;
                self.mode_menu_open = false;
                self.insert_dialog = None;
                self.format_menu_open = false;
                self.heading_menu_open = false;
                self.typography_menu_open = false;
                self.row_menu_note_id = None;
                self.group_menu = None;
                None
            }
            NotesAction::ToggleTree => {
                self.layout.tree_hidden = !self.layout.tree_hidden;
                None
            }
            NotesAction::ToggleWidth => {
                self.layout.centered = !self.layout.centered;
                None
            }
            NotesAction::ToggleOutline => {
                self.show_outline = !self.show_outline;
                self.active_heading_id = None;
                None
            }
            NotesAction::SelectOutlineHeading { id, .. } => {
                self.active_heading_id = Some(id);
                None
            }
            NotesAction::ToggleSearchPanel => {
                self.search_open = !self.search_open;
                None
            }
            NotesAction::SetSearchQuery(q) => {
                self.search_query = q;
                None
            }
            NotesAction::ClearSearch => {
                self.search_query.clear();
                self.search_rev = self.search_rev.wrapping_add(1);
                None
            }
            NotesAction::ToggleGroupExpanded(group) => {
                let clean = netcatty_domain::models::clean_note_group_path(&group);
                self.selected_note_id.clear();
                self.selected_group = (!clean.is_empty()).then_some(clean.clone());
                self.active_heading_id = None;
                self.apply(NotesAction::ClosePopovers);
                if !clean.is_empty() && !self.expanded_groups.remove(&clean) {
                    self.expanded_groups.insert(clean);
                }
                None
            }
            NotesAction::ExpandAllGroups => {
                for g in self.all_group_names() {
                    self.expanded_groups.insert(g);
                }
                None
            }
            NotesAction::CollapseAllGroups => {
                self.expanded_groups.clear();
                None
            }
            NotesAction::ToggleNewFolderInput => {
                let opening = !self.new_folder_open;
                self.new_folder_open = opening;
                if opening {
                    let parent = self.action_target_group();
                    if let Some(ref p) = parent {
                        self.expanded_groups
                            .extend(netcatty_domain::models::ancestor_note_group_paths(p));
                    }
                    self.creating_group_parent = Some(parent);
                    self.editing_group_path = None;
                    self.folder_rev = self.folder_rev.wrapping_add(1);
                } else {
                    self.creating_group_parent = None;
                }
                None
            }
            NotesAction::BeginNewSubfolder(parent) => {
                self.apply(NotesAction::ClosePopovers);
                self.editing_group_path = None;
                let clean_parent = parent
                    .as_deref()
                    .map(netcatty_domain::models::clean_note_group_path)
                    .filter(|p| !p.is_empty());
                if let Some(ref p) = clean_parent {
                    self.expanded_groups
                        .extend(netcatty_domain::models::ancestor_note_group_paths(p));
                }
                self.creating_group_parent = Some(clean_parent);
                self.new_folder_open = true;
                self.folder_rev = self.folder_rev.wrapping_add(1);
                None
            }
            NotesAction::CreateGroup => {
                let parent = self.action_target_group();
                self.apply(NotesAction::BeginNewSubfolder(parent));
                None
            }
            NotesAction::CreateGroupWithName(raw) => {
                let parent = self.creating_group_parent.clone().flatten();
                self.create_group_internal(parent.as_deref(), &raw);
                None
            }
            NotesAction::CreateGroupWithNameIn { parent, name } => {
                let clean_parent = parent
                    .as_deref()
                    .map(netcatty_domain::models::clean_note_group_path)
                    .filter(|p| !p.is_empty());
                self.create_group_internal(clean_parent.as_deref(), &name);
                None
            }
            NotesAction::BeginRenameGroup(path) => {
                self.editing_note_id = None;
                self.apply(NotesAction::ClosePopovers);
                self.new_folder_open = false;
                self.creating_group_parent = None;
                let clean = netcatty_domain::models::clean_note_group_path(&path);
                if !clean.is_empty() {
                    self.expanded_groups
                        .extend(netcatty_domain::models::ancestor_note_group_paths(&clean));
                    self.editing_group_path = Some(clean);
                    self.folder_rev = self.folder_rev.wrapping_add(1);
                }
                None
            }
            NotesAction::CancelRenameGroup => {
                self.editing_group_path = None;
                None
            }
            NotesAction::RenameGroup { old_path, new_name } => {
                self.rename_group_internal(&old_path, &new_name);
                None
            }
            NotesAction::ImportMarkdown | NotesAction::ImportMarkdownInGroup(_) => {
                self.apply(NotesAction::ClosePopovers);
                None
            }
            NotesAction::CreateNote => {
                let target_group = self.action_target_group().unwrap_or_default();
                self.create_note_in_group_internal(&target_group);
                None
            }
            NotesAction::CreateNoteInGroup(group) => {
                self.create_note_in_group_internal(&group);
                None
            }
            NotesAction::ExportNotes
            | NotesAction::ExportSingleNote(_)
            | NotesAction::ExportGroup(_)
            | NotesAction::CopyMarkdown(_)
            | NotesAction::OpenExternalLink(_)
            | NotesAction::ConnectSshLink { .. } => {
                self.apply(NotesAction::ClosePopovers);
                None
            }
            NotesAction::OpenGroupMenu(group, position) => {
                self.apply(NotesAction::ClosePopovers);
                self.group_menu = Some((group, position));
                None
            }
            NotesAction::BeginRenameNote(id) => {
                self.apply(NotesAction::ClosePopovers);
                if self.notes.iter().any(|note| note.id == id) {
                    self.editing_group_path = None;
                    self.new_folder_open = false;
                    self.creating_group_parent = None;
                    self.editing_note_id = Some(id);
                    self.folder_rev = self.folder_rev.wrapping_add(1);
                }
                None
            }
            NotesAction::CancelRenameNote => {
                self.editing_note_id = None;
                None
            }
            NotesAction::RenameNote { id, title, revision } => {
                if self.editing_note_id.as_ref() == Some(&id) && self.folder_rev == revision {
                    self.editing_note_id = None;
                    // Only refresh the header. The Markdown editor owns the live body and undo stack.
                    self.title_rev = self.title_rev.wrapping_add(1);
                    self.apply(NotesAction::UpdateNoteTitle(id, trim_note_field(&title).to_owned()));
                }
                None
            }
            NotesAction::DuplicateNote(id, suffix) => {
                self.row_menu_note_id = None;
                if let Some(src) = self.notes.iter().find(|n| n.id == id).cloned() {
                    let new_id = uuid::Uuid::new_v4().to_string();
                    self.expanded_groups
                        .extend(netcatty_domain::models::ancestor_note_group_paths(&src.group));
                    self.notes.push(VaultNoteItem {
                        id: new_id.clone(),
                        title: format!("{} ({suffix})", src.title),
                        updated_label: "Just now".into(),
                        reordered_at: None,
                        ..src
                    });
                    self.selected_note_id = new_id;
                    self.selected_group = None;
                    self.active_heading_id = None;
                    self.editor_rev = self.editor_rev.wrapping_add(1);
                }
                None
            }
            NotesAction::RequestDelete(target) => {
                self.apply(NotesAction::ClosePopovers);
                self.delete_target = Some(target);
                None
            }
            NotesAction::CancelDelete => {
                self.delete_target = None;
                None
            }
            NotesAction::ConfirmDelete => {
                match self.delete_target.take()? {
                    NoteDeleteTarget::Note(id) => {
                        self.notes.retain(|note| note.id != id);
                        self.undo_stacks.remove(&id);
                        self.redo_stacks.remove(&id);
                    }
                    NoteDeleteTarget::Group(path) => {
                        let inside =
                            |group: &str| netcatty_domain::models::is_note_group_inside(Some(group), &path);
                        self.folder_remap = Some((path.clone(), String::new()));
                        self.groups.retain(|group| !inside(group));
                        self.expanded_groups.retain(|group| !inside(group));
                        if self.selected_group.as_deref().is_some_and(inside) {
                            self.selected_group = None;
                        }
                        if self.editing_group_path.as_deref().is_some_and(inside) {
                            self.editing_group_path = None;
                        }
                        if self
                            .creating_group_parent
                            .as_ref()
                            .and_then(|p| p.as_deref())
                            .is_some_and(inside)
                        {
                            self.creating_group_parent = None;
                            self.new_folder_open = false;
                        }
                        for note in &mut self.notes {
                            if inside(&note.group) {
                                note.group.clear();
                            }
                        }
                    }
                }
                self.validate_selection_after_delete();
                None
            }
            NotesAction::ToggleRowMenu(id, position) => {
                self.row_menu_position = position;
                if self.row_menu_note_id.as_deref() == Some(id.as_str()) {
                    self.row_menu_note_id = None;
                } else {
                    self.row_menu_note_id = Some(id);
                }
                self.mode_menu_open = false;
                self.export_menu_open = false;
                self.group_menu = None;
                None
            }
            NotesAction::UpdateNoteTitle(note_id, title) => {
                if let Some(note) = self.notes.iter_mut().find(|n| n.id == note_id) {
                    note.title = title;
                    note.updated_label = "Just now".into();
                }
                None
            }
            NotesAction::UpdateNoteMarkdown(note_id, markdown) => {
                if let Some(note) = self.notes.iter_mut().find(|n| n.id == note_id) {
                    if note.markdown != markdown {
                        let stack = self.undo_stacks.entry(note_id.clone()).or_default();
                        let previous = std::mem::replace(&mut note.markdown, markdown);
                        if stack.latest() != Some(previous.as_str()) {
                            stack.push(previous);
                        }
                        self.redo_stacks.remove(&note_id);
                        note.updated_label = "Just now".into();
                        if self.selected_note_id == note_id {
                            self.active_heading_id = None;
                        }
                    }
                }
                None
            }
            NotesAction::ToggleAddTagInput => {
                self.add_tag_open = !self.add_tag_open;
                if self.add_tag_open {
                    self.tag_rev = self.tag_rev.wrapping_add(1);
                }
                None
            }
            NotesAction::AddTag(note_id, raw_tag) => {
                let tag = trim_note_field(&raw_tag).to_string();
                if !tag.is_empty() {
                    if let Some(note) = self.notes.iter_mut().find(|n| n.id == note_id) {
                        if !note.tags.contains(&tag) {
                            note.tags.push(tag);
                            note.updated_label = "Just now".into();
                        }
                    }
                }
                self.add_tag_open = false;
                self.tag_rev = self.tag_rev.wrapping_add(1);
                None
            }
            NotesAction::AddQuickTag(note_id) => {
                if let Some(note) = self.notes.iter_mut().find(|n| n.id == note_id) {
                    let candidates = ["ops", "runbook", "incident", "checklist", "infra"];
                    if let Some(next_tag) = candidates
                        .iter()
                        .find(|t| !note.tags.iter().any(|existing| existing == **t))
                    {
                        note.tags.push((*next_tag).to_string());
                    }
                }
                None
            }
            NotesAction::RemoveTag(note_id, tag) => {
                if let Some(note) = self.notes.iter_mut().find(|n| n.id == note_id) {
                    let previous = note.tags.len();
                    note.tags.retain(|t| t != &tag);
                    if previous != note.tags.len() {
                        note.updated_label = "Just now".into();
                    }
                }
                None
            }
            NotesAction::InsertMarkdownSnippet(note_id, snippet) => {
                if let Some(note) = self.notes.iter_mut().find(|n| n.id == note_id) {
                    let stack = self.undo_stacks.entry(note_id.clone()).or_default();
                    stack.push(note.markdown.clone());
                    self.redo_stacks.remove(&note_id);
                    if !note.markdown.ends_with('\n') && !note.markdown.is_empty() {
                        note.markdown.push('\n');
                    }
                    note.markdown.push_str(snippet);
                    note.updated_label = "Just now".into();
                    if self.selected_note_id == note_id {
                        self.active_heading_id = None;
                    }
                    self.editor_rev = self.editor_rev.wrapping_add(1);
                }
                None
            }
            NotesAction::ApplyMarkdownAction {
                note_id,
                action,
                selection,
            } => {
                self.insert_dialog = None;
                self.format_menu_open = false;
                self.heading_menu_open = false;
                self.typography_menu_open = false;
                match action {
                    MarkdownAction::Undo => {
                        if let Some(prev) = self
                            .undo_stacks
                            .get_mut(&note_id)
                            .and_then(|stack| stack.pop())
                        {
                            if let Some(note) = self.notes.iter_mut().find(|n| n.id == note_id) {
                                self.redo_stacks
                                    .entry(note_id.clone())
                                    .or_default()
                                    .push(std::mem::replace(&mut note.markdown, prev));
                                note.updated_label = "Just now".into();
                                if self.selected_note_id == note_id {
                                    self.active_heading_id = None;
                                }
                                self.editor_rev = self.editor_rev.wrapping_add(1);
                            }
                        }
                    }
                    MarkdownAction::Redo => {
                        if let Some(next) = self
                            .redo_stacks
                            .get_mut(&note_id)
                            .and_then(|stack| stack.pop())
                        {
                            if let Some(note) = self.notes.iter_mut().find(|n| n.id == note_id) {
                                self.undo_stacks
                                    .entry(note_id.clone())
                                    .or_default()
                                    .push(std::mem::replace(&mut note.markdown, next));
                                note.updated_label = "Just now".into();
                                if self.selected_note_id == note_id {
                                    self.active_heading_id = None;
                                }
                                self.editor_rev = self.editor_rev.wrapping_add(1);
                            }
                        }
                    }
                    other => {
                        if let Some(note) = self.notes.iter_mut().find(|n| n.id == note_id) {
                            let len = note.markdown.len();
                            let (start, end) = selection.unwrap_or((len, len));
                            let wrapped = wrap_markdown_syntax(&note.markdown, start, end, other);
                            if wrapped.text != note.markdown {
                                let stack = self.undo_stacks.entry(note_id.clone()).or_default();
                                stack.push(std::mem::replace(&mut note.markdown, wrapped.text));
                                self.redo_stacks.remove(&note_id);
                                note.updated_label = "Just now".into();
                                if self.selected_note_id == note_id {
                                    self.active_heading_id = None;
                                }
                                self.editor_rev = self.editor_rev.wrapping_add(1);
                            }
                        }
                    }
                }
                None
            }
            NotesAction::OpenInsertDialog(dialog) => {
                self.apply(NotesAction::ClosePopovers);
                self.insert_dialog = Some(dialog);
                None
            }
            NotesAction::ToggleFormatMenu => {
                let open = !self.format_menu_open;
                self.apply(NotesAction::ClosePopovers);
                self.format_menu_open = open;
                None
            }
            NotesAction::ToggleHeadingMenu => {
                self.heading_menu_open = !self.heading_menu_open;
                self.typography_menu_open = false;
                self.mode_menu_open = false;
                self.export_menu_open = false;
                None
            }
            NotesAction::ToggleTypographyMenu => {
                self.typography_menu_open = !self.typography_menu_open;
                self.heading_menu_open = false;
                self.mode_menu_open = false;
                self.export_menu_open = false;
                None
            }
            NotesAction::SetEditorFontSize(size) => {
                if self.format_menu_open {
                    self.apply(NotesAction::ClosePopovers);
                }
                self.editor_font_size_px = size.clamp(12.0, 20.0);
                None
            }
            NotesAction::SetCodeFontSize(size) => {
                if self.format_menu_open {
                    self.apply(NotesAction::ClosePopovers);
                }
                self.set_code_font_size(Some(size));
                None
            }
            NotesAction::SetCodeFontFamily(family) => {
                if self.format_menu_open {
                    self.apply(NotesAction::ClosePopovers);
                }
                self.code_font_family = family;
                None
            }
            NotesAction::ClosePopovers => {
                self.group_menu = None;
                self.mode_menu_open = false;
                self.export_menu_open = false;
                self.row_menu_note_id = None;
                self.insert_dialog = None;
                self.format_menu_open = false;
                self.heading_menu_open = false;
                self.typography_menu_open = false;
                None
            }
            NotesAction::DismissNotice => {
                self.status_notice = None;
                None
            }
            NotesAction::ConnectLinkedHost(host_id) => Some(host_id),
        }
    }

    pub fn all_group_names(&self) -> Vec<String> {
        // Explicit positions win over inferred ancestors, even if a child
        // appears earlier in storage. Sort only implicit siblings by name.
        let mut names = normalize_note_groups(self.groups.iter().cloned());
        let mut known: BTreeSet<_> = names.iter().cloned().collect();
        let explicit = names.len();
        for path in self.groups.iter().chain(self.notes.iter().map(|n| &n.group)) {
            for group in netcatty_domain::models::ancestor_note_group_paths(path) {
                if known.insert(group.clone()) {
                    names.push(group);
                }
            }
        }
        names[explicit..].sort_by(|a, b| netcatty_domain::collation::compare(a, b));
        names
    }
}

// ============================================================================
// Pure Host Picker, SSH Note Link & External Link Helpers (`InlineMarkdownEditor.tsx` & `sshDeepLink.ts`)
// ============================================================================

