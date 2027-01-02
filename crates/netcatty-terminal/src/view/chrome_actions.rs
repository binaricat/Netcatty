use super::*;

impl TerminalView {
    pub(super) fn saved_highlights(&self, cx: &gpui_kit::App) -> Option<(bool, Vec<crate::KeywordHighlightRule>)> {
        let session = self.session.read(cx);
        if session.ephemeral_host || matches!(session.protocol.as_str(), "local" | "serial") {
            return None;
        }
        self.callbacks.host_highlights.as_ref()?(session.host_id.as_deref()?, cx)
    }

    fn edit_highlights(&mut self, edit: HostHighlightEdit, cx: &mut Context<Self>) -> bool {
        let Some(save) = self.callbacks.edit_host_highlights.clone() else { return false };
        if !self.highlight_popover_open || self.saved_highlights(cx).is_none() {
            return false;
        }
        let Some(id) = self.session.read(cx).host_id.clone() else { return false };
        self.hl_error = save(&id, edit, cx).err();
        cx.notify();
        self.hl_error.is_none()
    }

    fn publish_toolbar(&self, cx: &mut Context<Self>) {
        use crate::backend::ToolbarPreference;
        if let Some(prefs) = cx.try_global::<ToolbarPreference>() {
            let save = prefs.save.clone();
            cx.global_mut::<ToolbarPreference>().layout = self.toolbar_layout.clone();
            save(self.toolbar_layout.to_wire(), cx);
        }
        cx.notify();
    }

    pub(super) fn handle_chrome_action(
        &mut self,
        action: TerminalChromeAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keep_menu_open = matches!(
            action,
            TerminalChromeAction::OpenTopbarContextMenu(_)
                | TerminalChromeAction::ToolbarSubmenu(_)
                | TerminalChromeAction::ToggleToolbarItem(_)
                | TerminalChromeAction::SwapToolbarItems(_, _)
        );
        if !keep_menu_open && self.context_menu.is_some() {
            if let Some((_, submenu)) = self.toolbar_submenu.take() {
                submenu.restore(window, cx);
            }
            if let Some((menu, _)) = self.menu_focus.take() {
                menu.restore(window, cx);
            }
            self.context_menu = None;
        }
        let keep_overflow_open = matches!(
            action,
            TerminalChromeAction::ToggleOverflowMenu
                | TerminalChromeAction::ToggleOverflowSubmenu(_)
        );
        if !keep_overflow_open && self.overflow_menu_open {
            self.overflow_menu_open = false;
            self.overflow_submenu = None;
        }
        match action {
            TerminalChromeAction::ToggleSearch => {
                let was_open = self.session.read(cx).search.open;
                if was_open {
                    self.session.update(cx, |s, cx| s.close_search(cx));
                    self.focus_handle.focus(window, cx);
                } else {
                    self.session.update(cx, |s, cx| s.set_search_open(true, cx));
                    self.focus_search_pending = true;
                }
                cx.notify();
            }
            TerminalChromeAction::CloseSearch => {
                self.session.update(cx, |s, cx| s.close_search(cx));
                self.focus_handle.focus(window, cx);
                cx.notify();
            }
            TerminalChromeAction::SearchNext => {
                self.session.update(cx, |s, cx| s.search_next(cx));
            }
            TerminalChromeAction::SearchPrev => {
                self.session.update(cx, |s, cx| s.search_prev(cx));
            }
            TerminalChromeAction::ToggleSearchCase => {
                self.session.update(cx, |s, cx| {
                    s.search.case_sensitive = !s.search.case_sensitive;
                    s.update_search(cx);
                });
            }
            TerminalChromeAction::ToggleSearchRegex => {
                self.session.update(cx, |s, cx| {
                    s.search.regex = !s.search.regex;
                    s.update_search(cx);
                });
            }
            TerminalChromeAction::ToggleSearchWholeWord => {
                self.session.update(cx, |s, cx| {
                    s.search.whole_word = !s.search.whole_word;
                    s.update_search(cx);
                });
            }
            TerminalChromeAction::ToggleCompose => {
                let mut now_open = false;
                self.session.update(cx, |s, cx| {
                    now_open = !s.compose.open;
                    s.set_compose_open(now_open, cx);
                });
                self.compose_popover = None;
                self.compose_popover_query.clear();
                if !now_open {
                    self.focus_handle.focus(window, cx);
                }
                cx.notify();
            }
            TerminalChromeAction::CloseCompose => {
                self.session.update(cx, |s, cx| {
                    s.set_compose_open(false, cx);
                });
                self.compose_popover = None;
                self.compose_popover_query.clear();
                self.focus_handle.focus(window, cx);
                cx.notify();
            }
            TerminalChromeAction::SubmitCompose => {
                if let Some(input) = &self.compose_input {
                    let val = input.read(cx).value().to_string();
                    self.session.update(cx, |s, cx| {
                        s.compose.draft = val;
                        s.submit_compose(cx);
                    });
                    let next=self.session.read(cx).compose.draft.clone();
                    input.update(cx, |s, cx| s.set_value(next, window, cx));
                } else {
                    self.session.update(cx, |s, cx| s.submit_compose(cx));
                }
            }
            TerminalChromeAction::ToggleComposeSendTarget => {
                self.session.update(cx, |s, cx| {
                    if let Some(group) = s.compose_group().filter(|group| s.workspace_compose || group.has_multiple_members()) {
                        group.set_compose_target(!group.compose_target());
                        group.notify_members(cx);
                    }
                    cx.notify();
                });
                self.compose_popover = None;
                cx.notify();
            }
            TerminalChromeAction::OpenComposeContext(mut anchor) => {
                let size=window.viewport_size();
                let limit=if anchor.in_input {160.0} else {48.0};
                anchor.position.x=anchor.position.x.min(size.width-px(244.)).max(px(4.));
                anchor.position.y=anchor.position.y.min(size.height-px(limit)).max(px(4.));
                self.compose_menu_anchor=Some(anchor);
                self.compose_popover=Some(ComposePopoverKind::BroadcastMenu);
                cx.notify();
            }
            TerminalChromeAction::EditCompose(edit) => {
                use crate::chrome::ComposeEdit;
                self.compose_popover=None;
                let can_edit=self.session.read(cx).compose.branch_draft_status!=Some(crate::engine::BranchDraftStatus::Sending);
                if let Some(input)=self.compose_input.clone() {
                    input.read(cx).focus_handle(cx).focus(window,cx);
                    input.update(cx,|state,cx| match edit {
                        ComposeEdit::SelectAll => state.select_all(window,cx),
                        ComposeEdit::Paste => {
                            if !can_edit {return;}
                            if let Some(text)=cx.read_from_clipboard().and_then(|i|i.text()).filter(|s|!s.is_empty()) {
                                state.replace_text_in_range(None,&text,window,cx);
                            }
                        }
                        ComposeEdit::Copy | ComposeEdit::Cut => {
                            let selected=state.selected_text().to_string();
                            if !selected.is_empty() {
                                cx.write_to_clipboard(ClipboardItem::new_string(selected));
                                if can_edit && matches!(edit,ComposeEdit::Cut) {state.replace_text_in_range(None,"",window,cx);}
                            }
                        }
                    });
                }
                cx.notify();
            }
            TerminalChromeAction::ToggleAllowBroadcastDuringPassword => {
                if let Some(pref) = cx.try_global::<crate::backend::BroadcastPasswordPreference>() {
                    let enabled = !pref.enabled;
                    if (pref.save)(enabled).is_err() {return;}
                    cx.global_mut::<crate::backend::BroadcastPasswordPreference>().enabled = enabled;
                } else {
                    self.session.update(cx, |s, cx| {
                        s.compose.allow_broadcast_during_password = !s.compose.allow_broadcast_during_password;
                        cx.notify();
                    });
                }
                self.compose_popover = None;
                cx.notify();
            }
            TerminalChromeAction::ToggleComposePopover(kind) => {
                if self.compose_popover == Some(kind) {
                    self.compose_popover = None;
                    self.compose_popover_query.clear();
                } else {
                    self.compose_popover = Some(kind);
                    match kind {
                        ComposePopoverKind::DirectoryPicker=>self.session.update(cx,|s,cx|s.refresh_compose_context(true,cx)),
                        ComposePopoverKind::GitBranchPicker=>self.session.update(cx,|s,cx|s.refresh_compose_branches(cx)),
                        _=>{}
                    }
                    self.compose_popover_query.clear();
                    if kind==ComposePopoverKind::GitBranchPicker {let s=self.session.read(cx);self.compose_pickers.branches.reopen(s.cwd.clone(),s.compose.context_worktree.clone());}
                    if kind == ComposePopoverKind::DirectoryPicker {let bounds=self.compose_pickers.directory.trigger_bounds.clone(); self.compose_pickers.directory=Default::default();self.compose_pickers.directory.trigger_bounds=bounds; self.session.update(cx,|s,_|s.compose.context_notice=None);}
                    if matches!(kind, ComposePopoverKind::ManageSnippets | ComposePopoverKind::GitBranchPicker | ComposePopoverKind::DirectoryPicker) {
                        let inp=self.ensure_compose_popover_filter(window,cx);
                        let placeholder=netcatty_ui::i18n::Messages::current(cx).text(match kind {ComposePopoverKind::DirectoryPicker=>"terminal.directory.search",ComposePopoverKind::GitBranchPicker=>"terminal.gitBranch.search",_=>"terminal.composeBar.searchSnippets"});
                        inp.update(cx,|s,cx|{s.set_value("",window,cx);s.set_placeholder(placeholder,window,cx);});
                        inp.read(cx).focus_handle(cx).focus(window,cx);
                    } else if let Some(inp) = &self.compose_popover_filter {
                        inp.update(cx, |s, cx| {s.set_value("", window, cx);s.set_placeholder("Filter...",window,cx);});
                    }
                }
                cx.notify();
            }
            TerminalChromeAction::StepComposeBranch(down)=>{self.compose_pickers.branches.step(down);cx.notify();}
            TerminalChromeAction::HoverComposeBranch(i)=>{
                if self.compose_popover_filter.as_ref().is_some_and(|f|f.read(cx).focus_handle(cx).is_focused(window)) {
                    self.compose_pickers.branches.active=i;cx.notify();
                }
            }
            TerminalChromeAction::ChooseActiveComposeBranch=>{
                if let Some(name)=self.compose_pickers.branches.items.get(self.compose_pickers.branches.active).cloned() {
                    self.handle_chrome_action(TerminalChromeAction::SwitchGitBranch(name),window,cx);
                }
            }
            TerminalChromeAction::StepComposeDirectory(down) => {self.compose_pickers.directory.step(down);cx.notify();}
            TerminalChromeAction::HoverComposeDirectory(i) => {if self.compose_pickers.directory.active!=Some(i){self.compose_pickers.directory.active=Some(i);cx.notify();}}
            TerminalChromeAction::ChooseActiveComposeDirectory => {if let Some(action)=self.compose_pickers.directory.select(){self.handle_chrome_action(action,window,cx);}}
            TerminalChromeAction::DismissComposeOutside => {self.compose_popover=None;self.compose_popover_query.clear();cx.notify();}
            TerminalChromeAction::CloseComposePopover => {
                let manager = self.compose_popover.take() == Some(ComposePopoverKind::ManageSnippets);
                self.compose_popover_query.clear();
                if let Some(trigger) = self.compose_pickers.manager_focus.as_ref().filter(|_|manager) {
                    trigger.focus(window,cx);
                } else if let Some(inp) = &self.compose_input {
                    inp.read(cx).focus_handle(cx).focus(window, cx);
                }
                cx.notify();
            }
            TerminalChromeAction::SelectComposeDirectory(_) | TerminalChromeAction::NavigateComposeParentDirectory => {
                let choice=match action {TerminalChromeAction::SelectComposeDirectory(path)=>Some(path),_=>None};
                if let Some(receipt)=self.session.update(cx,|s,cx|s.choose_directory(choice.as_deref().unwrap_or(""),choice.is_none(),cx)){
                    cx.spawn_in(window,async move|this,cx|{
                        if receipt.recv().await!=Ok(true){return;}
                        let _=this.update_in(cx,|this,w,cx|{
                            if this.compose_popover==Some(ComposePopoverKind::DirectoryPicker){this.handle_chrome_action(TerminalChromeAction::CloseComposePopover,w,cx);}
                        });
                    }).detach();
                }
            }
            TerminalChromeAction::ToggleComposeShowHidden => {
                self.session.update(cx, |s, cx| {
                    s.compose.directory_show_hidden = !s.compose.directory_show_hidden;
                    cx.notify();
                });
            }
            TerminalChromeAction::RefreshComposeDirectories => {
                self.session.update(cx, |s,cx|s.refresh_compose_context(true,cx));
            }
            TerminalChromeAction::SwitchGitBranch(branch) => {
                let epoch=self.compose_pickers.branches.generation;
                if let Some(receipt)=self.session.update(cx,|s,cx|s.choose_branch(&branch,cx)){
                    cx.spawn_in(window,async move|this,cx|{
                        if receipt.recv().await!=Ok(true) {return;}
                        let _=this.update_in(cx,|this,w,cx|{
                            if this.compose_popover==Some(ComposePopoverKind::GitBranchPicker) && this.compose_pickers.branches.generation==epoch {
                                this.handle_chrome_action(TerminalChromeAction::CloseComposePopover,w,cx);
                            }
                        });
                    }).detach();
                }
            }
            TerminalChromeAction::StageDeleteGitBranch(branch) => {
                let inp=self.ensure_compose_input(window,cx);
                let selection=inp.read(cx).selected_range();
                let Some(draft)=self.session.update(cx, |s,cx|{let draft=s.stage_branch_draft(&branch);cx.notify();draft}) else {return};
                self.staged_compose_selection.get_or_insert(selection);
                inp.update(cx,|s,cx|s.set_value(draft,window,cx));
                inp.read(cx).focus_handle(cx).focus(window,cx);
                self.compose_popover=None;
                self.compose_popover_query.clear();
                cx.notify();
            }
            TerminalChromeAction::InsertComposeSnippet {id,send_now} => self.activate_snippet(&id,send_now,window,cx),
            TerminalChromeAction::TogglePinComposeSnippet(id) => self.change_snippet_pins(|s|s.toggle_pin_snippet(&id),cx),
            TerminalChromeAction::UnpinComposeSnippet(id) => self.change_snippet_pins(|s|s.unpin_snippet(&id),cx),
            TerminalChromeAction::QuickSnippetDrag(id,hint) => {
                let next=Some((id,hint));if self.quick_drag!=next{self.quick_drag=next;cx.notify();}
            }
            TerminalChromeAction::ReorderQuickSnippet(source,target,after) => self.change_snippet_pins(|s|s.reorder_pinned_snippet(&source,&target,after),cx),
            TerminalChromeAction::StartComposeResize(start_y) => {
                let start_h = self.session.read(cx).compose.height_px;
                self.compose_resize_drag = Some((f32::from(start_y), start_h));
                cx.notify();
            }
            TerminalChromeAction::CycleBroadcast => {
                if let Some(bus) = self.session.read(cx).broadcast.clone() {
                    let session = self.session.read(cx);
                    let Some(scope) = session.broadcast_toggle_scope() else { return };
                    let next = if scope != BroadcastScope::Off {
                        BroadcastScope::Off
                    } else if session.workspace_compose {
                        BroadcastScope::Workspace
                    } else {
                        BroadcastScope::Global
                    };
                    if let Some(apply) = &self.callbacks.on_broadcast_scope {
                        let sid = session.session_id.clone();
                        apply(&sid, next, cx);
                    } else {
                        bus.set_scope(next);
                    }
                    cx.notify();
                }
            }
            TerminalChromeAction::ToggleCompactActions => {
                self.compact_actions_open = !self.compact_actions_open;
                cx.notify();
            }
            TerminalChromeAction::ToggleOverflowMenu => {
                self.overflow_menu_open = !self.overflow_menu_open;
                if !self.overflow_menu_open {
                    self.overflow_submenu = None;
                } else {
                    self.highlight_popover_open = false;
                    self.compose_popover = None;
                }
                cx.notify();
            }
            TerminalChromeAction::CloseOverflowMenu => {
                self.overflow_menu_open = false;
                self.overflow_submenu = None;
                cx.notify();
            }
            TerminalChromeAction::ToggleOverflowSubmenu(sub) => {
                self.overflow_menu_open = true;
                self.overflow_submenu = if self.overflow_submenu == Some(sub) {
                    None
                } else {
                    Some(sub)
                };
                cx.notify();
            }
            TerminalChromeAction::SetEncoding(encoding) => {
                use crate::backend::HostEncodingPreference;
                if self.session.read(cx).sink.encoding_change_blocked() {
                    if let Some(prefs) = cx.try_global::<HostEncodingPreference>() {
                        (prefs.blocked)(cx);
                    }
                    cx.notify();
                    return;
                }
                self.session.update(cx, |s, cx| {
                    s.set_encoding(encoding, cx);
                    if let (Some(key), Some(prefs)) = (
                        s.config.encoding_preference_key.as_deref(),
                        cx.try_global::<HostEncodingPreference>(),
                    ) {
                        let host = s.host_id.as_deref().filter(|id| !s.is_ephemeral && !id.is_empty()
                            && !id.starts_with("serial-") && !id.starts_with("local-"));
                        (prefs.save.clone())(key, host, &s.encoding, cx);
                    }
                });
                self.overflow_menu_open = false;
                self.overflow_submenu = None;
                if let Some(cb) = &self.callbacks.on_toolbar_action {
                    let sid = self.session.read(cx).session_id.clone();
                    cb(sid, TerminalToolbarItem::Encoding);
                }
                cx.notify();
            }
            TerminalChromeAction::SessionLog(action) => {
                self.overflow_menu_open = false;
                self.overflow_submenu = None;
                if let Some(dispatch) = &self.callbacks.on_session_log {
                    let session_id = self.session.read(cx).session_id.clone();
                    dispatch(&session_id, action, window, cx);
                }
                cx.notify();
            }
            TerminalChromeAction::ConfigureOsc7 => {
                self.overflow_menu_open = false;
                self.overflow_submenu = None;
                let session = self.session.read(cx);
                if session.status == SessionStatus::Connected && session.offers_osc7_setup()
                    && self.callbacks.on_osc7_setup.is_some() {
                    self.session.update(cx, |s, cx| {
                        s.osc7_setup_open = true;
                        cx.notify();
                    });
                }
                cx.notify();
            }
            TerminalChromeAction::DismissOsc7Setup => {
                // Closing the dialog cannot cancel an installation already in flight.
                self.session.update(cx, |s, cx| {
                    s.osc7_setup_open = false;
                    cx.notify();
                });
                self.focus_handle.focus(window, cx);
                cx.notify();
            }
            TerminalChromeAction::ConfirmOsc7Setup => {
                let Some(cb) = self.callbacks.on_osc7_setup.clone() else { return };
                let s = self.session.read(cx);
                if s.status != SessionStatus::Connected || !s.offers_osc7_setup()
                    || !s.osc7_setup_open || s.osc7_setup_running {
                    return;
                }
                let sid = s.session_id.clone();
                self.session.update(cx, |s, cx| {
                    s.osc7_setup_running = true;
                    cx.notify();
                });
                if let Some(handles) = &self.osc7_setup_focus {
                    handles[0].focus(window, cx);
                }
                cb(&sid, window, cx);
                cx.notify();
            }
            TerminalChromeAction::RespondOsc7337(decision) => {
                let sid = self.session.read(cx).session_id.clone();
                let req = self
                    .session
                    .update(cx, |s, cx| s.respond_osc7337_confirm(cx));
                if let (Some(req), Some(cb)) = (req, self.callbacks.on_osc7337_decision.clone()) {
                    cb(&sid, req, decision, window, cx);
                }
                cx.notify();
            }
            TerminalChromeAction::StartRecording => {
                self.overflow_menu_open = false;
                self.overflow_submenu = None;
                self.session.update(cx, |s, cx| s.start_script_recording(cx));
                if let Some(prefs) = cx.try_global::<crate::backend::ToolbarPreference>() {
                    let sid = self.session.read(cx).session_id.clone();
                    (prefs.start_recording.clone())(&sid, cx);
                }
                cx.notify();
            }
            TerminalChromeAction::CopyAddress => {
                if let Some(hostname) = self.session.read(cx).copy_hostname().map(str::to_owned) {
                    cx.write_to_clipboard(ClipboardItem::new_string(hostname.clone()));
                    if let Some(notify) = &self.callbacks.hostname_copied {
                        notify(&hostname, cx);
                    }
                }
                cx.notify();
            }
            TerminalChromeAction::CopySelection => {
                self.pending_auto_copy = None;
                if let Some(text) = self.clipboard_selection(cx) {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
                cx.notify();
            }
            TerminalChromeAction::PasteClipboard => self.paste_clipboard(false, window, cx),
            TerminalChromeAction::PasteSelection => {
                if let Some(text) = self.clipboard_selection(cx) {
                    self.history_preview = None;
                    self.focus_handle.focus(window, cx);
                    self.paste_selected_text(&text, false, cx);
                }
            }
            TerminalChromeAction::UploadClipboardImage => self.paste_clipboard(true, window, cx),
            TerminalChromeAction::SelectAll => {
                if let Some(preview) = &self.history_preview {
                    preview.select_all();
                } else {
                    self.session.update(cx, |s, cx| s.select_all(cx));
                    // Electron pulses the user-selection tracker for Select All.
                    // Search and engine-driven selection changes never come here.
                    self.schedule_auto_copy(cx);
                }
                cx.notify();
            }
            TerminalChromeAction::ClearBuffer => {
                self.session.update(cx, |s, cx| s.clear_viewport(cx));
                cx.notify();
            }
            TerminalChromeAction::ToggleLineTimestamps => {
                let (host, enabled) = self.session.update(cx, |s, cx| {
                    s.config.show_line_timestamps = !s.config.show_line_timestamps;
                    cx.notify();
                    (s.host_id.clone(), s.config.show_line_timestamps)
                });
                if let (Some(host), Some(save)) = (host, self.callbacks.on_line_timestamps.clone()) {
                    cx.defer(move |cx| save(host, enabled, cx));
                }
            }
            TerminalChromeAction::ToggleHostInfoBar => {
                self.session.update(cx, |s, cx| {
                    s.config.show_host_info_bar = !s.config.show_host_info_bar;
                    cx.notify();
                });
                cx.notify();
            }
            TerminalChromeAction::ToggleServerStats => {
                self.session.update(cx, |s, cx| {
                    s.config.show_server_stats = !s.config.show_server_stats;
                    cx.notify();
                });
                cx.notify();
            }
            TerminalChromeAction::StatsChipHidden(card) => {
                if self.active_stats_hover == Some(card) {
                    self.active_stats_hover = None;
                    self.stats_hover_task = None;
                }
            }
            TerminalChromeAction::HoverServerStats(target) => {
                self.stats_hover_task = None;
                match target {
                    Some(card) => {
                        if self.active_stats_hover.is_some() {
                            self.active_stats_hover = Some(card);
                            cx.notify();
                        } else {
                            let timer = cx
                                .background_executor()
                                .timer(std::time::Duration::from_millis(200));
                            self.stats_hover_task = Some(cx.spawn(async move |view, cx| {
                                timer.await;
                                let _ = view.update(cx, |v, cx| {
                                    v.active_stats_hover = Some(card);
                                    cx.notify();
                                });
                            }));
                        }
                    }
                    None => {
                        if self.active_stats_hover.is_some() {
                            let timer = cx
                                .background_executor()
                                .timer(std::time::Duration::from_millis(100));
                            self.stats_hover_task = Some(cx.spawn(async move |view, cx| {
                                timer.await;
                                let _ = view.update(cx, |v, cx| {
                                    v.active_stats_hover = None;
                                    cx.notify();
                                });
                            }));
                        }
                    }
                }
            }
            TerminalChromeAction::OpenHostInfoMenu(pos) => {
                self.context_menu = Some((TerminalContextMenuKind::HostInfo,pos));
                cx.notify();
            }
            TerminalChromeAction::ToolbarSubmenu(next) => {
                if let Some((_, previous)) = self.toolbar_submenu.take() {
                    previous.restore(window, cx);
                }
                self.toolbar_submenu = next.map(|item|(item,netcatty_ui::overlay::MenuFocus::open(window,cx)));
                cx.notify();
            }
            TerminalChromeAction::SetToolbarPlacement(item, placement) => {
                self.toolbar_layout.set_placement(item,placement);
                self.publish_toolbar(cx);
            }
            TerminalChromeAction::ToggleToolbarItem(item) => {
                self.toolbar_layout.cycle(item);
                self.publish_toolbar(cx);
            }
            TerminalChromeAction::SwapToolbarItems(a, b) => {
                self.toolbar_layout.swap(a, b);
                self.publish_toolbar(cx);
            }
            TerminalChromeAction::ResetToolbarLayout => {
                self.toolbar_layout.reset();
                self.publish_toolbar(cx);
            }
            TerminalChromeAction::OpenTopbarContextMenu(pos) => {
                self.context_menu = Some((TerminalContextMenuKind::Topbar, pos));
                cx.notify();
            }
            TerminalChromeAction::CloseContextMenu => {
                self.context_menu = None;
                cx.notify();
            }
            TerminalChromeAction::TriggerToolbar(item) => {
                if let Some(cb) = &self.callbacks.on_toolbar_action {
                    let sid = self.session.read(cx).session_id.clone();
                    cb(sid, item);
                }
                cx.notify();
            }
            TerminalChromeAction::FocusDisconnectedPane => {
                self.focus_disconnected_pane(window, cx);
            }
            TerminalChromeAction::Reconnect => {
                if self.session.read(cx).attached_popup { return; }
                if let Some(cb) = &self.callbacks.on_reconnect {
                    let sid = self.session.read(cx).session_id.clone();
                    cb(sid);
                }
                cx.notify();
            }
            TerminalChromeAction::Disconnect => {
                if let Some(cb) = &self.callbacks.on_disconnect {
                    let sid = self.session.read(cx).session_id.clone();
                    cb(sid);
                }
                cx.notify();
            }
            TerminalChromeAction::SetPaneMagnified(magnified) => {
                if let Some(owner) = self.pane_workspace.clone() {
                    let session_id = self.session.read(cx).session_id.clone();
                    cx.defer(move |cx| {
                        let _ = owner.update(cx, |ws,cx| ws.set_pane_magnified(&session_id, magnified, cx));
                    });
                }
            }
            TerminalChromeAction::DetachPane => {
                window.dispatch_action(Box::new(crate::workspace::RequestPaneAction {
                    session_id: self.session.read(cx).session_id.clone(),
                    command: crate::workspace::PaneCommand::Detach,
                }), cx);
            }
            TerminalChromeAction::TogglePaneFocusMode => {
                if let Some(owner) = self.pane_workspace.clone() {
                    let session_id = self.session.read(cx).session_id.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = owner.update(cx, |ws, cx| {
                            if ws.panes.contains_key(&session_id) {
                                ws.set_focused(session_id, cx);
                                ws.toggle_view_mode(cx);
                                ws.focus_active_pane(window, cx);
                            }
                        });
                    });
                }
            }
            TerminalChromeAction::BeginPaneDrag(position) => {
                if let Some(owner) = self.pane_workspace.clone() {
                    let session_id = self.session.read(cx).session_id.clone();
                    cx.defer(move |cx| {
                        let _ = owner.update(cx, |ws, cx| ws.begin_pane_drag(session_id, position, cx));
                    });
                }
            }
            TerminalChromeAction::ClosePane => {
                if let Some(cb) = &self.callbacks.on_close_pane {
                    let sid = self.session.read(cx).session_id.clone();
                    cb(sid);
                }
                cx.notify();
            }
            TerminalChromeAction::CancelConnection
            | TerminalChromeAction::HostKeyDecision(crate::backend::HostKeyDecision::Reject) => {
                let session_id = self.session.update(cx, |session, cx| {
                    session.detach_stream();
                    session.dismiss_prompt(cx);
                    session.auto_reconnect_notice = None;
                    session.set_status(SessionStatus::Disconnected, cx);
                    session.last_error = Some("Connection cancelled".into());
                    session.push_connection_log("Cancelled by user.");
                    session.session_id.clone()
                });
                if let Some(close) = &self.callbacks.on_close_pane {
                    close(session_id);
                }
            }
            TerminalChromeAction::HostKeyDecision(decision) => {
                self.session.update(cx, |s, cx| {
                    if let Some(TerminalPrompt::HostKeyVerify { respond, .. }) =
                        s.active_prompt.take()
                    {
                        let _ = respond.try_send(decision);
                    }
                    cx.notify();
                });
                self.focus_handle.focus(window, cx);
            }
            TerminalChromeAction::ConfirmMultilinePaste(text) => {
                let sent = self.session.update(cx, |s, cx| s.confirm_paste(&text, false, cx));
                self.note_sent_paste(sent, cx);
                self.prompt_textarea = None;
                self.prompt_signature = None;
                self.focus_handle.focus(window, cx);
            }
            TerminalChromeAction::ConfirmMultilinePasteEdited => {
                let edited = self
                    .prompt_textarea
                    .as_ref()
                    .map(|ta| ta.read(cx).value().to_string())
                    .unwrap_or_else(|| match &self.session.read(cx).active_prompt {
                        Some(TerminalPrompt::MultilinePasteConfirm { text, .. }) => text.clone(),
                        _ => String::new(),
                    });
                let sent = self.session.update(cx, |s, cx| s.confirm_paste(&edited, false, cx));
                self.note_sent_paste(sent, cx);
                self.prompt_textarea = None;
                self.prompt_signature = None;
                self.focus_handle.focus(window, cx);
                cx.notify();
            }
            TerminalChromeAction::ConfirmMultilinePasteLineByLine => {
                let edited = self
                    .prompt_textarea
                    .as_ref()
                    .map(|ta| ta.read(cx).value().to_string())
                    .unwrap_or_else(|| match &self.session.read(cx).active_prompt {
                        Some(TerminalPrompt::MultilinePasteConfirm { text, .. }) => text.clone(),
                        _ => String::new(),
                    });
                self.session.update(cx, |s, cx| {
                    s.confirm_paste(&edited,true,cx);
                });
                self.prompt_textarea = None;
                self.prompt_signature = None;
                self.focus_handle.focus(window, cx);
                cx.notify();
            }
            TerminalChromeAction::SelectAuthMethod(method) => {
                self.auth_method.switch_login_tab(
                    method,
                    &mut self.prompt_inputs,
                    &mut self.prompt_revealed,
                    &self.session.read(cx).auth_keys,
                    self.auth_selected_key_id.as_deref(),
                );
                self.auth_key_dropdown_open = false;
                self.auth_identity_dropdown_open = false;
                self.auth_submit_menu_open = false;
                cx.notify();
            }
            TerminalChromeAction::ToggleAuthKeyDropdown => {
                self.auth_key_dropdown_open = !self.auth_key_dropdown_open;
                self.auth_identity_dropdown_open = false;
                self.auth_submit_menu_open = false;
                cx.notify();
            }
            TerminalChromeAction::SelectAuthKey(key_id) => {
                let found = self
                    .session
                    .read(cx)
                    .auth_keys
                    .iter()
                    .find(|k| k.id == key_id)
                    .cloned();
                if let Some(k) = found {
                    self.auth_selected_key_id = Some(k.id);
                    self.auth_method = if k.is_certificate {
                        TerminalAuthMethod::Certificate
                    } else {
                        TerminalAuthMethod::Key
                    };
                    if let Some(pp_inp) = self.prompt_inputs.get(1) {
                        let pp = k.passphrase.unwrap_or_default();
                        self.prompt_revealed[1] = false;
                        pp_inp.update(cx, |s, cx| {
                            s.set_masked(true, window, cx);
                            s.set_value(pp, window, cx);
                        });
                    }
                }
                self.auth_key_dropdown_open = false;
                cx.notify();
            }
            TerminalChromeAction::ToggleAuthIdentityDropdown => {
                self.auth_identity_dropdown_open = !self.auth_identity_dropdown_open;
                self.auth_key_dropdown_open = false;
                self.auth_submit_menu_open = false;
                cx.notify();
            }
            TerminalChromeAction::SelectAuthIdentity(ident_id) => {
                let found = self
                    .session
                    .read(cx)
                    .auth_identities
                    .iter()
                    .find(|it| it.id == ident_id)
                    .cloned();
                if let Some(it) = found {
                    self.auth_selected_identity_id = Some(it.id);
                    if let Some(secret) = self.prompt_inputs.get(1) {
                        secret.update(cx, |s,cx| {
                            s.set_value("",window,cx);
                            s.set_masked(true,window,cx);
                        });
                        if let Some(visible) = self.prompt_revealed.get_mut(1) { *visible = false; }
                    }
                    if let Some(user_inp) = self.prompt_inputs.first() {
                        let uname = it.username.clone();
                        user_inp.update(cx, |s, cx| s.set_value(uname, window, cx));
                    }
                    self.session.update(cx, |s, _| s.auth_username = it.username);
                }
                self.auth_identity_dropdown_open = false;
                cx.notify();
            }
            TerminalChromeAction::ToggleAuthSubmitMenu => {
                self.auth_submit_menu_open = !self.auth_submit_menu_open;
                self.auth_key_dropdown_open = false;
                self.auth_identity_dropdown_open = false;
                cx.notify();
            }
            TerminalChromeAction::SubmitAuth { save_to_host } => {
                self.prompt_remember = save_to_host;
                self.submit_active_prompt(window, cx);
            }
            TerminalChromeAction::SubmitFidoResponse(resp) => {
                let submitted = self
                    .session
                    .update(cx, |s, cx| s.submit_auth_prompt(vec![resp], false, cx));
                if submitted {
                    self.prompt_inputs.clear();
                    self.prompt_textarea = None;
                    self.prompt_signature = None;
                    self.focus_handle.focus(window, cx);
                }
                cx.notify();
            }
            TerminalChromeAction::SubmitPrompt => {
                self.submit_active_prompt(window, cx);
            }
            TerminalChromeAction::TogglePromptRemember => {
                self.prompt_remember = !self.prompt_remember;
                cx.notify();
            }
            TerminalChromeAction::TogglePromptMask(idx) => {
                if let (Some(input), Some(rev)) = (
                    self.prompt_inputs.get(idx),
                    self.prompt_revealed.get_mut(idx),
                ) {
                    *rev = !*rev;
                    let masked = !*rev;
                    input.update(cx, |s, cx| s.set_masked(masked, window, cx));
                    cx.notify();
                }
            }
            TerminalChromeAction::ApplyTotpSuggestion(code) => {
                if let Some(first) = self.prompt_inputs.first() {
                    first.update(cx, |s, cx| s.set_value(code, window, cx));
                }
                cx.notify();
            }
            TerminalChromeAction::ApplyTotpSuggestionAt { index, code } => {
                if let Some(target) = self.prompt_inputs.get(index) {
                    target.update(cx, |s, cx| s.set_value(code, window, cx));
                }
                cx.notify();
            }
            TerminalChromeAction::DismissPrompt => {
                self.session.update(cx, |s, cx| s.dismiss_prompt(cx));
                self.prompt_inputs.clear();
                self.prompt_textarea = None;
                self.prompt_revealed.clear();
                self.prompt_signature = None;
                self.prompt_remember = false;
                self.auth_key_dropdown_open = false;
                self.auth_identity_dropdown_open = false;
                self.auth_submit_menu_open = false;
                self.focus_handle.focus(window, cx);
            }
            TerminalChromeAction::ToggleConnectionLogs => {
                self.show_connection_logs = !self.show_connection_logs;
                cx.notify();
            }
            TerminalChromeAction::DismissConnectionDialog => {
                self.connection_dialog_dismissed = true;
                self.focus_handle.focus(window, cx);
                cx.notify();
            }
            TerminalChromeAction::SaveScreen => {
                if let Some(save)=&self.callbacks.on_save_screen{
                    let session=self.session.read(cx);
                    let raw=self.history_preview.as_ref().map(|p|p.screen_text()).unwrap_or_else(||session.engine.visible_screen_text());
                    let label = session.display_title(cx).to_owned();
                    save(session.session_id.clone(),label,raw,window,cx);
                }
            }
            TerminalChromeAction::AskAiSelection => {
                if self.session.read(cx).active_prompt.is_some() || self.session.read(cx).engine.sensitive_input.load(std::sync::atomic::Ordering::Acquire){ return; }
                if let Some(selected) = self.display_selection(cx) {
                    let trimmed = selected.trim().to_string();
                    if !trimmed.is_empty() {
                        let sid = self.session.read(cx).session_id.clone();
                        if let Some(cb) = &self.callbacks.on_ask_ai {
                            cb(sid, trimmed);
                        }
                    }
                }
                cx.notify();
            }
            TerminalChromeAction::ToggleHighlightPopover => {
                if !self.highlight_popover_open && self.saved_highlights(cx).is_none() {
                    return;
                }
                self.highlight_popover_open = !self.highlight_popover_open;
                self.hl_error = None;
                if !self.highlight_popover_open {
                    self.focus_handle.focus(window, cx);
                }
                cx.notify();
            }
            TerminalChromeAction::ToggleHighlightEnabled => {
                self.edit_highlights(HostHighlightEdit::ToggleEnabled, cx);
            }
            TerminalChromeAction::ToggleHighlightRule(id) => {
                self.edit_highlights(HostHighlightEdit::Toggle(id), cx);
            }
            TerminalChromeAction::DeleteHighlightRule(id) => {
                self.edit_highlights(HostHighlightEdit::Delete(id), cx);
            }
            TerminalChromeAction::ChangeHighlightColor(id, color) => {
                self.edit_highlights(HostHighlightEdit::Color(id, color), cx);
            }
            TerminalChromeAction::SelectHighlightColor(color) => {
                self.hl_selected_color = color;
                cx.notify();
            }
            TerminalChromeAction::AddHighlightRule => {
                let (label, pattern) = match (&self.hl_label_input, &self.hl_pattern_input) {
                    (Some(l), Some(p)) => (
                        l.read(cx).value().to_string(),
                        p.read(cx).value().to_string(),
                    ),
                    _ => (String::new(), String::new()),
                };
                let color = self.hl_selected_color.clone();
                if crate::engine::trim_highlight_field(&label).is_empty()
                    || crate::engine::trim_highlight_field(&pattern).is_empty()
                {
                    return;
                }
                let Ok(rule) = crate::validate_and_build_keyword_rule(&label, &pattern, &color) else {
                    self.hl_error = Some(netcatty_ui::i18n::Messages::current(cx)
                        .text("terminal.toolbar.hostHighlight.invalidPattern").to_owned());
                    cx.notify();
                    return;
                };
                let rule = netcatty_domain::models::KeywordHighlightRule {
                    id: uuid::Uuid::new_v4().to_string(),
                    label: rule.label,
                    patterns: rule.patterns,
                    color: rule.color,
                    enabled: true,
                    customized: None,
                };
                if self.edit_highlights(HostHighlightEdit::Add(rule), cx) {
                    self.hl_selected_color = HIGHLIGHT_COLOR_SWATCHES[0].to_string();
                    for input in [&self.hl_label_input, &self.hl_pattern_input].into_iter().flatten() {
                        input.update(cx, |s, cx| s.set_value("", window, cx));
                    }
                }
            }
            TerminalChromeAction::ResetHighlightRules => {
                self.edit_highlights(HostHighlightEdit::Clear, cx);
            }
            TerminalChromeAction::RespondOsc52Read(allow) => {
                self.session.update(cx, |s, cx| s.respond_osc52_read(allow, cx));
                self.focus_handle.focus(window, cx);
                cx.notify();
            }
            TerminalChromeAction::RespondOsc8Link(confirm) => {
                let url = self
                    .session
                    .update(cx, |s, cx| s.respond_osc8_link_confirm(confirm, cx));
                if let Some(url) = url {
                    self.open_detected_url(url, cx);
                }
                self.focus_handle.focus(window, cx);
                cx.notify();
            }
        }
    }
}


