use super::*;

impl SftpWorkspaceState {
    pub fn apply(&mut self, action: SftpAction) -> Option<OpenEditorRequest> {
        let action = self.current_conflict_action(action)?;
        let list_click = matches!(action, SftpAction::ClickListRow { .. });
        let tree_click = matches!(action, SftpAction::SelectTreePath { .. });
        self.sync_connection_challenges();
        if matches!(action, SftpAction::CloseModal) {
            if let Some(SftpModalState::HostKeyVerification { request, .. }) = self.host_key_prompts.front().map(|p| &p.modal) {
                return self.apply(SftpAction::ResolveHostKeyVerification { request: *request, accept: false, save: false });
            }
            if let Some(SftpModalState::Credentials { request, .. }) = self.credential_prompts.front().map(|p| &p.modal) {
                return self.apply(SftpAction::AnswerCredentials { request: *request, values: super::super::credentials::Answers(None) });
            }
        }
        // A blur from an unmounted input must not commit a cancelled edit or rename
        // a different host's bookmark after switching tabs.
        if let SftpAction::RenameBookmark { side, edit, global, bookmark_id, .. } = &action {
            if self.active_popover != Some(SftpPopover::Bookmarks(*side))
                || !matches!(&self.bookmark_menu, BookmarkMenu::Rename { edit: active, global: scope, id, .. }
                    if active == edit && scope == global && id == bookmark_id)
            {
                return None;
            }
        }
        let bookmarks_changed = matches!(&action, SftpAction::ToggleCurrentBookmark(_) | SftpAction::AddGlobalBookmark(_) |
            SftpAction::DeleteBookmark { .. } | SftpAction::RenameBookmark { .. } | SftpAction::ReorderBookmark { .. });
        let bookmarks_view_changed = bookmarks_changed || matches!(
            &action,
            SftpAction::SelectTab { .. } | SftpAction::DuplicateTab { .. }
                | SftpAction::MoveTabToOtherSide { .. }
                | SftpAction::CloseTab { .. }
                | SftpAction::DisconnectTab { .. }
                | SftpAction::OpenHostTab { .. }
                | SftpAction::OpenConnectedHostTab { .. }
                | SftpAction::SwitchTabTarget { .. }
                | SftpAction::OpenLocalTab(_)
        );
        self.live_conflicts.retain(|conflict| !conflict.reply.is_closed());
        if (self.active_modal.is_none() || self.move_dialog_busy()) && self.host_key_prompts.is_empty() {
            if let Some((index, _)) = self.foreground_transfer_conflict() {
                let pending = &mut self.live_conflicts[index];
                let SftpModalState::Conflict { apply_to_all, .. } = &mut pending.modal else { return None; };
                let choice = match &action {
                    SftpAction::ToggleConflictApplyAll => { *apply_to_all = !*apply_to_all; return None; }
                    SftpAction::ResolveConflict(choice) => Some(*choice),
                    SftpAction::CloseModal => Some(SftpConflictResolution::Skip),
                    _ => None,
                };
                if let Some(choice) = choice {
                    let repeat = *apply_to_all;
                    self.resolve_pending_transfer_conflict(index, choice, repeat);
                    return None;
                }
            }
        }
        match action {
            SftpAction::ResolveTransferConflict { id, resolution, apply_to_all } => {
                let position = self.live_conflicts.iter().position(|pending| {
                    pending.inline_item().is_some_and(|item| item.transfer_id == id)
                });
                if let Some(position) = position {
                    self.resolve_pending_transfer_conflict(position, resolution, apply_to_all);
                }
            }
            SftpAction::FocusPane(side) => {
                if self.focused_side != side {
                    self.keep_active_selection(side);
                }
                self.focused_side = side;
                if side != SftpPaneSide::Sidebar && self.magnified_side.is_some() {
                    self.magnified_side = Some(side);
                }
            }
            SftpAction::SetSplitRatio(ratio) => {
                if ratio.is_finite() {
                    self.split_ratio = ratio.clamp(SFTP_SPLIT_RATIO_MIN, SFTP_SPLIT_RATIO_MAX);
                }
            }
            SftpAction::NudgeSplitRatio(delta) => {
                if delta.is_finite() {
                    self.split_ratio = (self.split_ratio + delta)
                        .clamp(SFTP_SPLIT_RATIO_MIN, SFTP_SPLIT_RATIO_MAX);
                }
            }
            SftpAction::ResetSplitRatio => {
                self.split_ratio = 0.5;
            }
            SftpAction::ToggleMagnify(side) => {
                self.focused_side = side;
                if self.magnified_side == Some(side) {
                    self.magnified_side = None;
                } else {
                    self.magnified_side = Some(side);
                }
            }
            SftpAction::RestoreMagnify => {
                self.magnified_side = None;
            }
            SftpAction::ReorderTab { side, dragged, target, after } => {
                if side == SftpPaneSide::Sidebar || dragged == target { return None; }
                let pane = self.pane_mut(side);
                let from = pane.tabs.iter().position(|t| t.id == dragged)?;
                let to = pane.tabs.iter().position(|t| t.id == target)?;
                let index = to + usize::from(after) - usize::from(from < to);
                let tab = pane.tabs.remove(from);
                pane.tabs.insert(index, tab);
                self.active_popover = None;
            }
            SftpAction::MoveTabToOtherSide { side, tab_id } => {
                if side == SftpPaneSide::Sidebar || self.pane(side.opposite()).tabs.iter().any(|t| t.id == tab_id) {
                    return None;
                }
                let source = self.pane_mut(side);
                let index = source.tabs.iter().position(|t| t.id == tab_id)?;
                let mut tab = source.tabs.remove(index);
                // SftpView mounts a fresh keyed SftpPaneView under the other
                // side, so hook-local widths and sorting reset on a move.
                tab.column_widths = Default::default();
                tab.list_mouse_anchor = None;
                tab.sort_field = SftpSortField::Name;
                tab.sort_order = SftpSortOrder::Asc;
                if source.active_tab_id == tab_id {
                    source.active_tab_id = source.tabs.first().map(|t| t.id.clone()).unwrap_or_default();
                }
                let target = self.pane_mut(side.opposite());
                target.active_tab_id = tab_id;
                target.tabs.push(tab);
                self.focused_side = side.opposite();
                self.active_popover = None;
            }
            SftpAction::OpenTabMenu { side, tab_id, position, extended } => {
                // A tab menu can take focus without a preceding left click.
                self.apply(SftpAction::FocusPane(side));
                self.file_menu_position = position;
                self.active_popover = Some(SftpPopover::TabMenu { side, tab_id, extended });
            }
            SftpAction::DuplicateTab { side, tab_id, current_path } => {
                self.active_popover = None;
                let pane = self.pane(side);
                let Some(source) = pane.tabs.iter().find(|t| t.id == tab_id && t.can_duplicate()) else {
                    return None;
                };
                // A duplicate shares the authenticated filesystem, never the mutable UI,
                // request IDs, in-flight navigation, selection, or cancellation handles.
                let start = if current_path && !source.current_path.is_empty() {
                    &source.current_path
                } else {
                    &source.home_path
                };
                let mut tab = make_tab("", &source.label, source.is_local, source.host_id.clone(),
                    &source.fs_key, start, self.default_show_hidden);
                tab.home_path = source.home_path.clone();
                tab.connection_status = ConnectionStatus::Connected;
                tab.browse_source = source.browse_source.clone();
                tab.source_session_id = source.source_session_id.clone();
                tab.encoding = source.encoding;
                tab.id = self.next_id(&format!("sftp-{}-copy", side.id_prefix()));
                let tab = self.display.initialize(tab);
                let pane = self.pane_mut(side);
                pane.active_tab_id = tab.id.clone();
                pane.tabs.push(tab);
                self.apply(SftpAction::FocusPane(side));
            }
            SftpAction::SelectTab { side, tab_id } => {
                self.active_popover = None;
                let pane = self.pane_mut(side);
                if pane.tabs.iter().any(|t| t.id == tab_id) {
                    pane.active_tab_id = tab_id;
                    self.apply(SftpAction::FocusPane(side));
                }
            }
            SftpAction::CloseTab { side, tab_id } => {
                self.active_popover = None;
                let pane = self.pane_mut(side);
                if let Some(pos) = pane.tabs.iter().position(|t| t.id == tab_id) {
                    if let Some(cancel) = pane.tabs[pos].connect_cancel.take() {
                        cancel.cancel();
                    }
                    pane.tabs.remove(pos);
                    if pane.active_tab_id == tab_id {
                        let next_idx = pos.min(pane.tabs.len().saturating_sub(1));
                        pane.active_tab_id = pane.tabs.get(next_idx).map(|tab| tab.id.clone()).unwrap_or_default();
                    }
                    if side == SftpPaneSide::Left {
                        self.connect_initial_local_if_empty();
                    }
                    self.trim_directory_history(false);
                }
            }
            SftpAction::DisconnectTab { side, tab_id } => {
                self.focused_side = side;
                self.active_popover = None;
                let pane = self.pane_mut(side);
                if let Some(tab) = pane.tabs.iter_mut().find(|t| t.id == tab_id) {
                    if let Some(cancel) = tab.connect_cancel.take() {
                        cancel.cancel();
                    }
                    let show_hidden = tab.show_hidden;
                    let mut placeholder = make_tab(
                        &tab.id,
                        "New Tab",
                        false,
                        None,
                        "",
                        "/",
                        show_hidden,
                    );
                    placeholder.column_widths = tab.column_widths;
                    placeholder.sort_field = tab.sort_field;
                    placeholder.sort_order = tab.sort_order;
                    placeholder.view_mode = tab.view_mode;
                    placeholder.density = tab.density;
                    *tab = placeholder;
                    self.trim_directory_history(false);
                }
            }
            SftpAction::OpenLocalTab(side) => {
                self.active_popover = None;
                let id = self.next_id(&format!("sftp-{}-local", side.id_prefix()));
                let local_home = default_local_home_path();
                let tab = make_tab(
                    &id,
                    "Local",
                    true,
                    None,
                    LOCAL_FS_KEY,
                    &local_home,
                    self.default_show_hidden,
                );
                let tab = self.display.initialize(tab);
                let pane = self.pane_mut(side);
                pane.active_tab_id = id;
                pane.tabs.push(tab);
                self.apply(SftpAction::FocusPane(side));
            }
            SftpAction::OpenHostTab { side, host } => {
                self.active_popover = None;
                let fs_key = format!("host:{}", host.id);
                let home = if host.username.is_empty() || host.username == "root" {
                    "/root".to_string()
                } else {
                    format!("/home/{}", host.username)
                };
                let id = self.next_id(&format!("sftp-{}-{}", side.id_prefix(), host.id));
                let tab = make_tab(
                    &id,
                    &host.label,
                    false,
                    Some(host.id.clone()),
                    &fs_key,
                    &home,
                    self.default_show_hidden,
                );
                let tab = self.display.initialize(tab);
                let pane = self.pane_mut(side);
                pane.active_tab_id = id;
                pane.tabs.push(tab);
                self.apply(SftpAction::FocusPane(side));
            }
            SftpAction::OpenConnectedHostTab { side, host, source_session_id } => {
                self.active_popover = None;
                let fs_key = format!("host:{}", host.id);
                let home = if host.username.is_empty() || host.username == "root" {
                    "/root".to_string()
                } else {
                    format!("/home/{}", host.username)
                };
                let id = self.next_id(&format!("sftp-{}-{}", side.id_prefix(), host.id));
                let mut tab = make_tab(
                    &id,
                    &host.label,
                    false,
                    Some(host.id.clone()),
                    &fs_key,
                    &home,
                    self.default_show_hidden,
                );
                tab.source_session_id = source_session_id;
                let tab = self.display.initialize(tab);
                let pane = self.pane_mut(side);
                pane.active_tab_id = id;
                pane.tabs.push(tab);
                self.apply(SftpAction::FocusPane(side));
            }
            SftpAction::SwitchTabTarget { side, tab_id, target } => {
                self.focused_side = side;
                self.active_popover = None;
                let view_mode = self.display.mode(Some(match &target {
                    SftpSwitchTarget::Local => "local",
                    SftpSwitchTarget::Host {host, ..} => &host.id,
                }));
                let pane = self.pane_mut(side);
                if let Some(tab) = pane.tabs.iter_mut().find(|t| t.id == tab_id) {
                    if let Some(cancel) = tab.connect_cancel.take() {
                        cancel.cancel();
                    }
                    let density = tab.density;
                    // Switching endpoints reuses a pane, including an explicit hide override.
                    let show_hidden = tab.show_hidden;
                    let mut next = match target {
                        SftpSwitchTarget::Local => make_tab(
                            &tab.id,
                            "Local",
                            true,
                            None,
                            LOCAL_FS_KEY,
                            &default_local_home_path(),
                            show_hidden,
                        ),
                        SftpSwitchTarget::Host { host, source_session_id } => {
                            let fs_key = format!("host:{}", host.id);
                            let home = if host.username.is_empty() || host.username == "root" {
                                "/root".to_string()
                            } else {
                                format!("/home/{}", host.username)
                            };
                            let mut t = make_tab(
                                &tab.id,
                                &host.label,
                                false,
                                Some(host.id.clone()),
                                &fs_key,
                                &home,
                                show_hidden,
                            );
                            t.source_session_id = source_session_id;
                            t
                        }
                    };
                    next.column_widths = tab.column_widths;
                    next.sort_field = tab.sort_field;
                    next.sort_order = tab.sort_order;
                    next.view_mode = view_mode;
                    next.density = density;
                    *tab = next;
                    pane.active_tab_id = tab_id;
                }
            }
            SftpAction::EditToolbarLayout(change, available) => {
                self.display.toolbar = toolbar_layout::update(&self.display.toolbar, change, &available);
            }
            SftpAction::SetToolbarLayout(layout) => self.display.toolbar = layout,
            SftpAction::OpenColumnMenu(side, position) => {
                self.focused_side = side;
                self.file_menu_position = position;
                self.active_popover = Some(SftpPopover::ColumnMenu(side));
            }
            SftpAction::ResizeColumns(side, widths) => {
                self.pane_mut(side).active_tab_mut()?.column_widths = widths;
            }
            SftpAction::ToggleColumnVisibility(key) => {
                let mut visible = self.column_visibility;
                visible.toggle(key);
                self.set_visible_columns(visible);
            }
            SftpAction::ToggleDirectoriesFirst(side) => {
                self.focused_side = side;
                self.directories_first = !self.directories_first;
                self.reveal_single_selection(SftpPaneSide::Left);
                self.reveal_single_selection(SftpPaneSide::Right);
            }
            SftpAction::RequestDeleteBookmark { side, bookmark } => {
                if self.active_popover != Some(SftpPopover::Bookmarks(side)) || self.visible_modal().is_some() {
                    return None;
                }
                let tab_id = self.pane(side).active_tab()?.id.clone();
                self.active_popover = None;
                self.bookmark_menu = BookmarkMenu::Browse;
                self.active_modal = Some(SftpModalState::BookmarkRemoval { side, tab_id, bookmark });
            }
            SftpAction::BookmarkMenu(menu) => self.bookmark_menu = menu,
            SftpAction::SetBookmarkDraft { edit, draft } => self.bookmark_menu.update_draft(edit, draft),
            SftpAction::TogglePopover(popover) => {
                self.bookmark_menu = BookmarkMenu::Browse;
                if matches!(popover, SftpPopover::ColumnMenu(_)) {
                    self.file_menu_position = Default::default();
                }
                // Another right-click repositions the menu even on the same target.
                if !matches!(popover, SftpPopover::ContextMenu { .. })
                    && self.active_popover.as_ref() == Some(&popover) {
                    self.active_popover = None;
                } else {
                    self.active_popover = Some(popover);
                }
                self.reset_host_picker_cursor();
            }
            SftpAction::ClosePopover => {
                self.bookmark_menu = BookmarkMenu::Browse;
                self.active_popover = None;
                self.reset_host_picker_cursor();
            }
            SftpAction::SetHostPickerQuery(side, entry, query) => {
                if self.active_popover == Some(SftpPopover::HostPicker(side, entry)) {
                    self.host_picker_queries.insert((side, entry), query);
                    self.reset_host_picker_cursor();
                }
            }
            SftpAction::NavigateBack(side) => {
                self.focused_side = side;
                self.active_popover = None;
                if let Some(tab) = self.pane_mut(side).active_tab_mut() {
                    tab.go_back();
                }
            }
            SftpAction::NavigateForward(side) => {
                self.focused_side = side;
                self.active_popover = None;
                if let Some(tab) = self.pane_mut(side).active_tab_mut() {
                    tab.go_forward();
                }
            }
            SftpAction::NavigateUp(side) => {
                self.focused_side = side;
                self.active_popover = None;
                if let Some(tab) = self.pane_mut(side).active_tab_mut() {
                    tab.go_up();
                }
            }
            SftpAction::NavigateHome(side) => {
                self.focused_side = side;
                self.active_popover = None;
                if let Some(tab) = self.pane_mut(side).active_tab_mut() {
                    tab.go_home();
                }
            }
            SftpAction::NavigateTo { side, path } => {
                self.focused_side = side;
                self.active_popover = None;
                let normalized = self.pane(side).active_tab().map(|t| pane_path(&path, &t.current_path, &t.home_path))?;
                let fs_key = self.pane(side).active_tab().map(|t| t.fs_key.clone());
                if let Some(fs_key) = fs_key {
                    self.ensure_dir_exists(&fs_key, &normalized);
                    if let Some(tab) = self.pane_mut(side).active_tab_mut() {
                        tab.visit_directory(&normalized);
                    }
                }
            }
            SftpAction::BeginEditPath(side) => {
                self.focused_side = side;
                self.active_popover = None;
                if let Some(tab) = self.pane_mut(side).active_tab_mut() {
                    tab.path_edit = Some(uuid::Uuid::new_v4());
                    tab.path_input = tab.current_path.clone();
                    tab.path_suggestion = None;
                }
            }
            SftpAction::SetPathInput { side, edit, value, completion } => {
                if let Some(tab) = self.pane_mut(side).active_tab_mut().filter(|t| t.path_edit == Some(edit)) {
                    // A programmatic Tab fill can echo through the input's change listener.
                    // Only a new draft should reset its highlighted suggestion.
                    if completion.is_some() || tab.path_input != value {
                        tab.path_input = value;
                        tab.path_suggestion = completion;
                    }
                }
            }
            SftpAction::HighlightPathSuggestion { side, edit, index } => {
                if let Some(tab) = self.pane_mut(side).active_tab_mut().filter(|t| t.path_edit == Some(edit)) {
                    tab.path_suggestion = Some(index);
                }
            }
            SftpAction::CommitPathEdit { side, edit, value } => {
                if let Some(tab) = self.pane_mut(side).active_tab_mut().filter(|t| t.path_edit == Some(edit)) {
                    tab.navigate_to(trim_path_input(&value));
                }
            }
            SftpAction::CancelPathEdit(side) => {
                if let Some(tab) = self.pane_mut(side).active_tab_mut() {
                    tab.path_edit = None;
                    tab.path_suggestion = None;
                    tab.path_input = tab.current_path.clone();
                }
            }
            SftpAction::HostPickerPointerMoved => {
                self.host_picker_keyboard_nav.set(false);
            }
            SftpAction::AddEmptyTab(side) => {
                self.focused_side = side;
                let show_hidden = self.default_show_hidden;
                let id = self.next_id(&format!("sftp-{}-new", side.id_prefix()));
                let tab = self.display.initialize(make_tab(&id, "New Tab", false, None, "", "/", show_hidden));
                let pane = self.pane_mut(side);
                pane.tabs.push(tab);
                pane.active_tab_id = id;
                self.active_popover = Some(SftpPopover::HostPicker(side, HostPickerEntry::SwitchTab));
                self.reset_host_picker_cursor();
            }
            SftpAction::HostPickerStep { delta, item_count } => {
                self.host_picker_keyboard_nav.set(true);
                self.host_picker_selected_index.set(netcatty_ui::virtual_list::step_list_index(
                    self.host_picker_selected_index.get() as isize, item_count, delta,
                ));
            }
            SftpAction::ToggleCurrentBookmark(side) | SftpAction::AddGlobalBookmark(side) => {
                self.active_popover = None;
                let tab = self.pane(side).active_tab()?;
                let (path, local, host) = (tab.current_path.clone(), tab.is_local, tab.host_id.clone());
                if path.is_empty() { return None; }
                let global = matches!(action, SftpAction::AddGlobalBookmark(_));
                let global_index = self.global_bookmarks.iter().position(|b| b.path == path);
                if global {
                    if global_index.is_none() {
                        self.global_bookmarks.push(create_sftp_bookmark(new_bookmark_id(true), &path, true));
                    }
                } else {
                    let scoped = if local { Some(&mut self.local_bookmarks) }
                        else { host.map(|id| self.host_bookmarks.entry(id).or_default()) };
                    match (scoped, global_index) {
                        (Some(entries), _) if entries.iter().any(|b| b.path == path) => entries.retain(|b| b.path != path),
                        (_, Some(index)) => { self.global_bookmarks.remove(index); }
                        (Some(entries), None) => entries.push(create_sftp_bookmark(new_bookmark_id(false), &path, false)),
                        (None, None) => {}
                    }
                }
            }
            SftpAction::NavigateBookmark { side, path } => {
                return self.apply(SftpAction::NavigateTo { side, path });
            }
            SftpAction::DeleteBookmark { side, global, ref bookmark_id }
            | SftpAction::RenameBookmark { side, global, ref bookmark_id, .. }
            | SftpAction::ReorderBookmark { side, global, from_id: ref bookmark_id, .. } => {
                if matches!(action, SftpAction::DeleteBookmark { .. }) {
                    if !self.confirm_bookmark_removal(side, global, bookmark_id) { return None; }
                } else {
                    self.bookmark_menu = BookmarkMenu::Manage;
                }
                let tab = self.pane(side).active_tab()?;
                let host_id = tab.host_id.clone();
                let list = if global {
                    &mut self.global_bookmarks
                } else if tab.is_local {
                    &mut self.local_bookmarks
                } else {
                    self.host_bookmarks.get_mut(&host_id?)?
                };
                match &action {
                    SftpAction::DeleteBookmark { .. } => list.retain(|b| &b.id != bookmark_id),
                    SftpAction::RenameBookmark { label, .. } => rename_sftp_bookmark(list, bookmark_id, label),
                    SftpAction::ReorderBookmark { to_id, .. } => move_sftp_bookmark(list, bookmark_id, to_id),
                    _ => unreachable!(),
                }
            }
            SftpAction::AnswerCredentials {request,values} => {
                if matches!(self.credential_prompts.front().map(|p| &p.modal), Some(SftpModalState::Credentials {request: id, ..}) if *id == request) {
                    if let Some(prompt) = self.credential_prompts.pop_front() { super::super::credentials::answer(prompt.reply, values); }
                }
            }
            SftpAction::DismissHostKeyVerification(request) => {
                return self.apply(SftpAction::ResolveHostKeyVerification { request, accept: false, save: false });
            }
            SftpAction::ResolveHostKeyVerification { request, accept, save } => {
                if !matches!(self.host_key_prompts.front().map(|p| &p.modal), Some(SftpModalState::HostKeyVerification { request: id, .. }) if *id == request) { return None; }
                use netcatty_transport::types::HostKeyDecision;
                if let Some(pending) = self.host_key_prompts.pop_front() {
                    let decision = match (accept, save) {
                        (false, _) => HostKeyDecision::Reject,
                        (true, true) => HostKeyDecision::AcceptAndSave,
                        (true, false) => HostKeyDecision::AcceptOnce,
                    };
                    let _ = pending.reply.try_send(decision);
                }
            }
            SftpAction::CopyCurrentPath(_) => {}
            SftpAction::ToggleViewMode(side) => {
                self.focused_side = side;
                if let Some(tab) = self.pane_mut(side).active_tab_mut() {
                    tab.view_mode = match tab.view_mode {
                        SftpViewMode::List => {
                            tab.filter_focus = None;
                            tab.filter_query.clear();
                            tab.selected_names.clear();
                            tab.list_mouse_anchor = None;
                            tab.last_selected_name = None;
                            tab.selected_tree_paths.clear();
                            tab.last_selected_tree_path = None;
                            tab.keyboard_focus = None;
                            SftpViewMode::Tree
                        }
                        SftpViewMode::Tree => {
                            tab.reset_tree();
                            tab.selected_tree_paths.clear();
                            tab.last_selected_tree_path = None;
                            tab.keyboard_focus = None;
                            SftpViewMode::List
                        }
                    };
                }
            }
            SftpAction::ToggleDensity(side) => {
                self.focused_side = side;
                if let Some(tab) = self.pane(side).active_tab() {
                    self.set_list_compact(tab.density == SftpListDensity::Comfortable);
                }
            }
            SftpAction::ToggleFilter(side) => {
                self.focused_side = side;
                if let Some(tab) = self.pane_mut(side).active_tab_mut() {
                    tab.filter_focus = tab.filter_focus.is_none().then(|| FilterOpening::Focus(uuid::Uuid::new_v4()));
                }
            }
            SftpAction::FocusFilter { side, take_focus } => {
                self.focused_side = side;
                if let Some(tab) = self.pane_mut(side).active_tab_mut() {
                    tab.filter_focus = Some(if take_focus {
                        FilterOpening::Focus(uuid::Uuid::new_v4())
                    } else {
                        FilterOpening::Background
                    });
                }
            }
            SftpAction::EscapeFilter(side) => {
                if let Some(tab) = self.pane_mut(side).active_tab_mut() {
                    if tab.filter_query.is_empty() {
                        tab.filter_focus = None;
                    } else {
                        tab.filter_query.clear();
                    }
                }
            }
            SftpAction::DismissFilter(side) => {
                if let Some(tab) = self.pane_mut(side).active_tab_mut() {
                    tab.filter_focus = None;
                    tab.filter_query.clear();
                }
            }
            SftpAction::SetFilter { side, directory, query } => {
                let tab = self.pane_mut(side).active_tab_mut()?;
                if tab.filter_focus.is_none() || !directory.matches(tab) {
                    return None;
                }
                tab.filter_query = query;
                self.focused_side = side;
                self.reveal_single_selection(side);
                self.retain_visible_tree_selection(side);
            }
            SftpAction::SetTextEncoding { side, encoding } => {
                self.focused_side = side;
                self.active_popover = None;
                if let Some(tab) = self.pane_mut(side).active_tab_mut().filter(|t| !t.is_local) {
                    tab.text_encoding = encoding;
                }
            }
            SftpAction::SetEncoding { side, encoding } => {
                self.focused_side = side;
                self.active_popover = None;
                if let Some(tab) = self.pane_mut(side).active_tab_mut().filter(|t| !t.is_local) {
                    tab.encoding = encoding;
                    tab.confirm_directory();
                    tab.path_input = tab.current_path.clone();
                    tab.path_edit = None;
                    tab.path_suggestion = None;
                    tab.selected_names.clear();
                    tab.list_mouse_anchor = None;
                    tab.last_selected_name = None;
                    tab.selected_tree_paths.clear();
                    tab.last_selected_tree_path = None;
                    tab.reset_tree();
                    tab.keyboard_focus = None;
                    let key = tab.fs_key.clone();
                    if self.clipboard.as_ref().is_some_and(|c| c.source_fs_key == key) {
                        self.clipboard = None;
                    }
                    self.forget_directory_cache(&key);
                }
            }
            SftpAction::ToggleHiddenFiles(side) => {
                self.focused_side = side;
                if let Some(tab) = self.pane_mut(side).active_tab_mut() {
                    tab.show_hidden = !tab.show_hidden;
                }
                self.retain_visible_tree_selection(side);
                self.reveal_single_selection(side);
            }
            SftpAction::RefreshPane(side) => {
                self.focused_side = side;
                self.active_popover = None;
                if let Some(tab) = self.pane_mut(side).active_tab_mut().filter(|tab| !tab.fs_key.is_empty()) {
                    tab.begin_refresh();
                    let previous_error = tab.error.clone();
                    if previous_error.is_some() && self.status_banner == previous_error {
                        self.status_banner = None;
                    }
                }
            }
            SftpAction::ToggleErrorLogs(side) => {
                self.focused_side = side;
                if let Some(tab) = self.pane_mut(side).active_tab_mut() {
                    tab.show_error_logs = !tab.show_error_logs;
                }
            }
            SftpAction::SortBy { side, field } => {
                self.focused_side = side;
                if let Some(tab) = self.pane_mut(side).active_tab_mut() {
                    if tab.sort_field == field {
                        tab.sort_order = tab.sort_order.toggle();
                    } else {
                        tab.sort_field = field;
                        tab.sort_order = SftpSortOrder::Asc;
                    }
                }
                self.reveal_single_selection(side);
            }
            SftpAction::SelectEntry { side, name, additive, range }
            | SftpAction::ClickListRow { side, name, additive, range }
            | SftpAction::SelectTreePath { side, entry_path: name, additive, range } => {
                self.focused_side = side;
                self.active_popover = None;
                self.keep_active_selection(side);
                let Some(tab) = self.pane(side).active_tab() else { return None };
                let tree = tab.view_mode == SftpViewMode::Tree;
                // Selection ranges skip status rows. Scrolling must include them.
                let rows = self.visible_tree_rows(tab);
                let row_count = rows.len();
                let mut ordered = Vec::with_capacity(row_count);
                let mut position = None;
                for (index, row) in rows.into_iter().enumerate() {
                    let SftpVisibleRow::Entry { entry, parent_dir, .. } = row else { continue };
                    if entry.name == ".." { continue; }
                    let key = if tree { join_posix_path(&parent_dir, &entry.name) } else { entry.name.clone() };
                    if key == name { position = Some((ordered.len(), index)); }
                    ordered.push(key);
                }
                let Some((target, row_index)) = position else { return None };
                let tab = self.pane_mut(side).active_tab_mut().unwrap();
                // List clicks maintain their own Shift-click index. Only tree
                // clicks also move the pane's keyboard anchor and cursor.
                let list_mouse = list_click && !tree && side != SftpPaneSide::Sidebar;
                let mut mouse_anchor = None;
                let (selected, anchor) = if tree {
                    (&mut tab.selected_tree_paths, &mut tab.last_selected_tree_path)
                } else if list_mouse {
                    (&mut tab.selected_names, &mut mouse_anchor)
                } else {
                    (&mut tab.selected_names, &mut tab.last_selected_name)
                };
                let click = (tree && tree_click).then(|| tab.tree_last_click.replace(name.clone())).flatten();
                // useSftpPaneDragAndSelect keeps a separate mouse index. Arrow
                // navigation and typeahead update only the keyboard anchor.
                if !tree && selected.is_empty() { tab.list_mouse_anchor = None; }
                // Tree Shift-click takes precedence over Cmd/Ctrl only when
                // the previous mouse target is still visible (handleNodeClick).
                let range = range && (!list_click || tab.list_mouse_anchor.is_some())
                    && (!tree_click || click.as_ref().is_some_and(|path| ordered.contains(path)));
                if list_click && !tree {
                    if let Some(index) = tab.list_mouse_anchor.filter(|_| range) {
                        *anchor = Some(ordered[index.min(ordered.len() - 1)].clone());
                    } else {
                        tab.list_mouse_anchor = Some(target);
                        *anchor = Some(name.clone());
                    }
                }
                let mut anchor_index = target;
                if range {
                    if tree && tree_click {
                        *anchor = click.or_else(|| Some(name.clone()));
                    }
                    let start = anchor.as_ref().and_then(|s| ordered.iter().position(|n| n == s))
                        .unwrap_or(target);
                    anchor_index = start;
                    selected.clear();
                    // Tree Shift-click selects siblings of the target. Shift+Arrow
                    // follows all visible rows and has its own keyboard anchor.
                    let parent = (tree && tree_click).then(|| parent_posix_path(&name));
                    selected.extend(ordered[start.min(target)..=start.max(target)].iter()
                        .filter(|path| parent.as_ref().is_none_or(|dir| *dir == parent_posix_path(path)))
                        .cloned());
                    if anchor.is_none() { *anchor = Some(name.clone()); }
                } else {
                    if !additive { selected.clear(); }
                    if !selected.shift_remove(&name) { selected.insert(name.clone()); }
                    *anchor = Some(name.clone());
                }
                if selected.is_empty() {
                    tab.tree_last_click = None;
                    tab.list_mouse_anchor = None;
                }
                if !list_mouse {
                    tab.keyboard_focus = Some(name);
                    tab.keyboard_range = (anchor_index, target);
                }
                tab.reveal_row(row_index, row_count);
            }
            SftpAction::Typeahead { side, key } => {
                let tab = self.pane(side).active_tab()?;
                let rows = self.visible_rows(tab);
                // Empty listings (including a lone "..") do not start a prefix.
                if !rows.iter().any(|(entry, _, _)| entry.name != "..") { return None; }
                let tree = tab.view_mode == SftpViewMode::Tree;
                let tab_id = tab.id.clone();
                let now = std::time::Instant::now();
                let mut query=self.typeahead.take()
                    .filter(|(id,last,_)|id==&tab_id && now.duration_since(*last)<=std::time::Duration::from_secs(1))
                    .map(|(_,_,query)|query).unwrap_or_default();
                // Lowercase the whole query as Electron does. Greek final
                // sigma depends on the preceding letters, unlike char::to_lowercase.
                query.push(key);
                let query = query.to_lowercase();
                self.typeahead = Some((tab_id,now,query.clone()));
                let (entry,_,parent) = rows.into_iter()
                    .find(|(entry,_,_)| entry.name != ".." && entry.name.to_lowercase().starts_with(&query))?;
                let name = if tree { join_posix_path(&parent, &entry.name) } else { entry.name.clone() };
                return self.apply(SftpAction::SelectEntry { side, name, additive: false, range: false });
            }
            SftpAction::SelectAllVisible(side) => self.select_all_visible(side),
            SftpAction::MoveSelection { side, delta, extend } => {
                let tab = self.pane(side).active_tab()?;
                let tree = tab.view_mode == SftpViewMode::Tree;
                let order: Vec<String> = self.visible_rows(tab).into_iter()
                    .filter(|(entry, _, _)| entry.name != "..")
                    .map(|(entry, _, dir)| {
                        if tree { join_posix_path(&dir, &entry.name) } else { entry.name.clone() }
                    }).collect();
                if order.is_empty() { return None; }
                let (selected, anchor) = if tree {
                    (&tab.selected_tree_paths, &tab.last_selected_tree_path)
                } else {
                    (&tab.selected_names, &tab.last_selected_name)
                };
                // useSftpKeyboardShortcuts stores row indices. Sorting changes
                // the names under them; only a deselected focus resets both.
                let indexed = tree || side != SftpPaneSide::Sidebar;
                let (origin, focus) = tab.keyboard_focus.as_ref()
                    .map_or((0, 0), |_| tab.keyboard_range);
                let tracked = if indexed {
                    order.get(focus).filter(|name| selected.contains(*name)).map(|_| focus)
                } else {
                    tab.keyboard_focus.as_ref().filter(|s| selected.contains(*s))
                        .and_then(|s| order.iter().position(|n| n == s))
                };
                let cur = tracked.or_else(|| {
                    if indexed {
                        // Electron resyncs from the last Set entry. A filtered
                        // target starts at row zero, an empty selection before it.
                        return selected.last().map(|last| {
                            order.iter().position(|name| name == last).unwrap_or(0)
                        });
                    }
                    // The sidebar uses the most recently selected visible row.
                    order.iter().enumerate()
                        .filter_map(|(row, name)| selected.get_index_of(name).map(|rank| (rank, row)))
                        .max()
                        .map(|(_, row)| row)
                });
                if extend && indexed {
                    let start = tracked.map_or_else(|| cur.unwrap_or(0), |_| origin.min(order.len() - 1));
                    let tab = self.pane_mut(side).active_tab_mut()?;
                    let anchor = if tree { &mut tab.last_selected_tree_path } else { &mut tab.last_selected_name };
                    *anchor = Some(order[start].clone());
                } else if extend && (tracked.is_none() || !anchor.as_ref().is_some_and(|a| selected.contains(a) && order.contains(a))) {
                    self.pane_mut(side).active_tab_mut()?.last_selected_name = Some(order[cur.unwrap_or(0)].clone());
                }
                let next = (cur.map_or(-1, |i| i as i64) + i64::from(delta)).clamp(0, order.len() as i64 - 1) as usize;
                let key = order[next].clone();
                // useSftpKeyboardShortcuts captures arrows on window before the
                // tree container can change its last-clicked path. Shift-click
                // therefore still starts at the mouse selection in both views.
                self.apply(SftpAction::SelectEntry { side, name: key, additive: false, range: extend });
            }
            SftpAction::ClearSelection(side) => {
                if let Some(tab) = self.pane_mut(side).active_tab_mut() {
                    tab.dismiss_selection();
                }
            }
            SftpAction::SetTreePathState { side, dir_path, loading, error } => {
                if let Some(tab) = self.pane_mut(side).active_tab_mut() {
                    if loading { tab.loading_tree_paths.insert(dir_path.clone()); }
                    else { tab.loading_tree_paths.remove(&dir_path); }
                    if error { tab.error_tree_paths.insert(dir_path); }
                    else { tab.error_tree_paths.remove(&dir_path); }
                }
                self.retain_visible_tree_selection(side);
            }
            SftpAction::CopySelected(side) | SftpAction::CutSelected(side) => {
                let op = if matches!(action, SftpAction::CutSelected(_)) { SftpClipboardOp::Cut } else { SftpClipboardOp::Copy };
                if let Err(message) = self.copy_selection(side, op) {
                    self.status_banner = Some(message.into());
                }
            }
            // The shell owns native file pickers, live transfers and their completion.
            SftpAction::CancelClipboardUpload(request) => {
                // A delayed dismissal belongs only to the paste that opened it.
                if matches!(&self.active_modal, Some(SftpModalState::ClipboardUpload {
                    request: current, ..
                }) if *current == request) {
                    self.active_modal = None;
                }
            }
            SftpAction::PasteNativeClipboard(_) | SftpAction::ConfirmClipboardUpload(_) | SftpAction::PasteClipboard(_) | SftpAction::RequestUploadFiles { .. }
            | SftpAction::DropFileRows {..} | SftpAction::DropLocalPaths {..} | SftpAction::FileMenu {..} | SftpAction::RequestUploadFolder { .. } | SftpAction::RequestDownloadToLocal { .. } => {
                self.active_popover = None;
            }
            SftpAction::ToggleTreeDir { side, dir_path } => {
                self.active_popover = None;
                self.focused_side = side;
                let normalized = absolute_sftp_path(&dir_path);
                if let Some(tab) = self.pane_mut(side).active_tab_mut() {
                    if tab.expanded_tree_paths.remove(&normalized) {
                        tab.error_tree_paths.remove(&normalized);
                        tab.loading_tree_paths.remove(&normalized);
                        tab.tree_requests.remove(&normalized);
                        self.trim_directory_history(false);
                    } else {
                        tab.error_tree_paths.remove(&normalized);
                        tab.expanded_tree_paths.insert(normalized);
                    }
                }
                self.retain_visible_tree_selection(side);
            }
            SftpAction::ActivateEntry { side, name } | SftpAction::ActivateTreePath { side, entry_path: name } => {
                self.focused_side = side;
                self.active_popover = None;
                let lookup = self.pane(side).active_tab().and_then(|tab| {
                    let path = if absolute_entry(&tab.current_path, &name) { name.clone() } else { join_posix_path(&tab.current_path, &name) };
                    let dir = parent_posix_path(&path);
                    self.raw_entries(&tab.fs_key, &dir)
                        .iter()
                        .find(|e| path_leaf(&path) == Some(e.name.as_str()))
                        .cloned()
                        .map(|entry| {
                            (
                                tab.fs_key.clone(),
                                tab.id.clone(),
                                tab.host_id.clone().unwrap_or_else(||tab.fs_key.clone()),
                                dir,
                                tab.label.clone(),
                                tab.text_encoding.into(),
                                entry,
                            )
                        })
                });
                if let Some((fs_key, owner_tab_id, host_id, dir, host_label, encoding, entry)) = lookup {
                    if entry.is_navigable_dir() {
                        let next_path=join_posix_path(&dir,&entry.name);
                        self.ensure_dir_exists(&fs_key, &next_path);
                        if let Some(tab) = self.pane_mut(side).active_tab_mut() {
                            tab.navigate_to(&next_path);
                        }
                    } else {
                        let full_path = join_posix_path(&dir, &entry.name);

                        return Some(OpenEditorRequest {
                            title: entry.name,
                            path: full_path,
                            host_label,
                            fs_key, owner_tab_id, host_id, size: entry.size,
                            encoding,
                        });
                    }
                }
            }
            SftpAction::OpenEntryInEditor { side, name } => {
                self.active_popover = None;
                let lookup = self.pane(side).active_tab().and_then(|tab| {
                    self.raw_entries(&tab.fs_key, &tab.current_path)
                        .iter()
                        .find(|e| e.name == name && !e.is_navigable_dir())
                        .cloned()
                        .map(|entry| {
                            (
                                tab.fs_key.clone(),
                                tab.id.clone(),
                                tab.host_id.clone().unwrap_or_else(||tab.fs_key.clone()),
                                tab.current_path.clone(),
                                tab.label.clone(),
                                tab.text_encoding.into(),
                                entry,
                            )
                        })
                });
                if let Some((fs_key, owner_tab_id, host_id, dir, host_label, encoding, entry)) = lookup {
                    if let Err(msg) = assert_sftp_file_fits_builtin_editor(Some(entry.size)) {
                        self.status_banner = Some(msg);
                        return None;
                    }
                    let full_path = join_posix_path(&dir, &entry.name);

                    return Some(OpenEditorRequest {
                        title: entry.name,
                        path: full_path,
                        host_label,
                        fs_key, owner_tab_id, host_id, size: entry.size,
                        encoding,
                    });
                }
            }
            other => {
                if let Some(req) = self.apply_secondary_action(other) {
                    return Some(req);
                }
            }
        }
        if bookmarks_view_changed { self.sync_connection_challenges(); self.refresh_bookmarks(); }
        None
    }

}
