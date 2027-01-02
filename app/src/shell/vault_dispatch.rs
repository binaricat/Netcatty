use super::*;

mod proxy;

use crate::chrome::vault::proxies::{ProxiesAction as ProxyAction, ProxyPreferencesChanged};

impl gpui_kit::EventEmitter<ProxyPreferencesChanged> for NetcattyShell {}

impl NetcattyShell {
    pub(super) fn notify_proxy_choices(&self, cx: &mut Context<Self>) {
        if self.settings_window(cx).is_some() {
            cx.emit(ProxyPreferencesChanged {
                choices: crate::chrome::settings::SettingsWindowView::saved_proxy_choices(self.vault_runtime.as_ref()),
                selected: self.effective_default_proxy_profile_id().map(str::to_owned),
            });
        }
    }

    pub(super) fn handle_vault_action(
        &mut self,
        action: VaultAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input_owner = window.window_handle().window_id();
        match action {
            VaultAction::ToggleSidebarCollapsed => {
                let current = ResizeLayoutGlobal::snapshot(self.input_owner, cx).dims.vault_sidebar_width;
                let width = if current < crate::model::VAULT_SIDEBAR_LABEL_THRESHOLD {
                    crate::model::VAULT_SIDEBAR_DEFAULT_WIDTH
                } else {
                    crate::model::VAULT_SIDEBAR_COLLAPSED_WIDTH
                };
                ResizeLayoutGlobal::set_vault_sidebar_width(width, cx);
                self.save_nav_width(width);
            }
            VaultAction::SelectNavSection(section) => {
                let previous = self.vault_nav_section;
                self.vault_host_viewport.marquee.stop();
                self.vault_focused_item = None;
                if section != VaultNavSection::Scripts {
                    self.vault_subpages.snippets.cancel_shortkey_recording();
                }
                if previous != section {
                    if previous == VaultNavSection::Hosts {
                        // Electron unmounts the Hosts aside panels when leaving Hosts, retaining the open flag.
                        self.reset_vault_hosts_aside(window, cx);
                    } else {
                        self.close_vault_subpage_transient_state(previous, cx);
                    }
                }
                self.vault_nav_section = section;
                self.vault_dropdown = None;
                if section == VaultNavSection::Hosts {
                    self.vault_selected_group_path = None;
                    if previous != VaultNavSection::Hosts && !self.work_editor_active {
                        self.close_deleted_host_editors();
                        if self.vault_aside.is_some()
                            && self.aside_editing_host_id.is_none()
                            && self.host_copy_draft.is_none()
                            && self.vault_aside != Some(VaultAsideKind::Group)
                        {
                            self.reset_vault_hosts_aside(window, cx);
                        }
                    }
                } else if section == VaultNavSection::KnownHosts {
                    self.known_hosts_mounted = true;
                    self.sync_known_hosts_active_hosts();
                    self.maybe_auto_import_system_known_hosts(cx);
                }
            }
            VaultAction::OpenSettings => {
                self.open_settings(window, cx);
                return;
            }
            VaultAction::ClearSearch => {
                self.vault_search_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
            }
            VaultAction::TriggerConnect => {
                // A search for a saved, restricted route must not create a new
                // direct connection that omits the host's proxy or credentials.
                let text = self.vault_search_input.read(cx).value();
                let query = crate::chrome::vault::host_filter_query(&text);
                if let Some(vault) = self.vault_runtime.as_ref().filter(|_| !query.is_empty()) {
                    let target = crate::chrome::vault::parse_quick_connect_input_with_warnings(query).target;
                    if let Some(error) = vault.payload().hosts.iter().filter(|host| {
                        host.label.trim().eq_ignore_ascii_case(query)
                            || host.hostname.trim().eq_ignore_ascii_case(query)
                            || target.as_ref().is_some_and(|t| host.hostname.trim().eq_ignore_ascii_case(&t.hostname))
                    }).find_map(|host| self.host_execution_error("", &host.id)) {
                        toast_error(error.to_owned(), None);
                        return;
                    }
                }
                self.handle_vault_connect_click(window, cx);
            }
            VaultAction::ToggleDropdown(dd) => {
                let open = self.vault_dropdown != Some(dd);
                self.close_vault_menu(window, cx);
                if open {
                    self.vault_dropdown = Some(dd);
                    if dd == VaultDropdown::TagFilter {
                        self.open_tag_fields(window, cx);
                    }
                }
            }
            VaultAction::CloseDropdown => self.close_vault_menu(window, cx),
            VaultAction::EditTag(tag) => self.begin_tag_edit(tag, window, cx),
            VaultAction::CancelTagEdit => self.cancel_tag_edit(),
            VaultAction::DeleteTag(tag) => self.change_host_tag(&tag, None),
            VaultAction::SetViewMode(mode) => {
                self.vault_host_viewport.marquee.stop();
                self.vault_focused_item = None;
                self.vault_view_mode = mode;
                self.save_vault_list_value(vault_tree::VIEW, mode);
            }
            VaultAction::ToggleTagFilter(tag) => {
                if !self.vault_selected_tags.remove(&tag) {
                    self.vault_selected_tags.insert(tag);
                }
            }
            VaultAction::ClearTagFilters => {
                self.vault_selected_tags.clear();
            }
            VaultAction::SetSortMode(mode) => {
                self.vault_sort_mode = mode;
                self.save_vault_list_value(vault_tree::SORT, mode);
                self.vault_dropdown = None;
            }
            VaultAction::ToggleMultiSelect => {
                self.vault_focused_item = None;
                self.vault_multi_select = !self.vault_multi_select;
                if !self.vault_multi_select {
                    self.vault_selected_hosts.clear();
                }
            }
            VaultAction::ToggleSelectHost(host_id) => {
                if !self.vault_selected_hosts.remove(&host_id) {
                    self.vault_selected_hosts.insert(host_id);
                }
            }
            VaultAction::SelectAllHosts { hosts, groups } => {
                self.vault_selected_hosts = hosts;
                crate::chrome::vault::VaultUiOverlayState::update(self.input_owner, cx, |s| {
                    s.selected_group_paths = groups;
                });
            }
            VaultAction::ClearSelection => {
                self.vault_selected_hosts.clear();
            }
            VaultAction::DropHostList(drop) => {
                if let Err(error) = self.apply_host_list_drop(drop,cx) { toast_error(error,None); }
            }
            VaultAction::MoveSelectedToGroup(target) => {
                let ids = self.vault_selected_hosts.clone();
                match self.move_vault_hosts(&ids, &target, cx) {
                    Ok(_) => {
                        self.vault_selected_hosts.clear();
                        self.vault_multi_select = false;
                        crate::chrome::vault::VaultUiOverlayState::update(self.input_owner, cx, |s| { s.move_hosts=None; s.selected_group_paths.clear(); });
                    }
                    Err(e) => { toast_error(e, None); }
                }
            }
            VaultAction::BulkConnectSelected => {
                self.connect_selected_vault_hosts(cx);
                return;
            }
            VaultAction::BulkDeleteSelected => {
                let ids: Vec<String> = self.vault_selected_hosts.iter().cloned().collect();
                if !ids.is_empty() {
                    match self.delete_hosts_by_id(&ids) {
                        Ok(()) => {
                            self.vault_multi_select = false;
                            crate::chrome::vault::VaultUiOverlayState::clear_group_selection(self.input_owner, cx);
                            let message = crate::chrome::i18n::Messages::current(cx)
                                .format("vault.hosts.deleteMultiple.success", &[("count", &ids.len().to_string())]);
                            toast_success(message,None);
                        }
                        Err(error) => { toast_error(error,None); }
                    }
                }
            }
            VaultAction::OpenHostContextMenu(host_id) => {
                if let Some((entry, _)) = self.find_host_with_group(&host_id) {
                    let saved = self.vault_runtime.as_ref().and_then(|v|v.find_domain_host(&host_id));
                    let protocol = saved.as_ref().and_then(|h|h.protocol.as_ref()).map(|p|p.as_str()).unwrap_or(entry.protocol.as_str());
                    let plugin = protocol.starts_with("plugin:");
                    let mut direct_protocols = Vec::new();
                    if let Some(host) = saved.as_ref().filter(|_| !plugin && !matches!(protocol, "local" | "serial")) {
                        let rdp = protocol != "rdp" && host.rdp_config.as_ref().is_some_and(|r|r.enabled == Some(true));
                        let vnc = protocol != "vnc" && host.vnc_config.as_ref().is_some_and(|v|v.enabled == Some(true));
                        let default = host_protocol::default_protocol(host);
                        let ask = host_protocol::should_ask(host);
                        for (available, option) in [(rdp || vnc, HostProtocol::Ssh), (rdp, HostProtocol::Rdp), (vnc, HostProtocol::Vnc)] {
                            if available && (ask || option != default) { direct_protocols.push(option); }
                        }
                    }
                    use crate::chrome::overlays::HostMenuSurface;
                    let surface = if self.active_tab_id != VAULT_TAB_ID {
                        HostMenuSurface::TerminalTree
                    } else if self.vault_view_mode == VaultViewMode::Tree {
                        HostMenuSurface::VaultTree
                    } else {
                        HostMenuSurface::Card
                    };
                    self.host_context_menu = Some(HostContextMenuState {
                        protocol: protocol.to_owned(),
                        anchor: window.mouse_position(),
                        pinned: saved.as_ref().and_then(|h|h.pinned).unwrap_or(false),
                        system_protocols: saved.as_ref().map(|h|{
                            let companions=crate::chrome::protocol_visuals::CompanionDesktops::from_host(h);
                            [(protocol=="rdp"||companions.names().any(|p|p=="RDP"),HostProtocol::Rdp),(protocol=="vnc"||companions.names().any(|p|p=="VNC"),HostProtocol::Vnc)].into_iter().filter_map(|(enabled,p)|enabled.then_some(p)).collect()
                        }).unwrap_or_default(),
                        direct_protocols,
                        enter_connects: if surface == HostMenuSurface::TerminalTree {
                            !matches!(&self.vault_host_viewport.inline_name,
                                Some((crate::chrome::vault::VaultListItem::Host(id), _)) if id == &host_id)
                        } else { !self.vault_multi_select && (
                            cx.try_global::<crate::chrome::vault::HostListPreferences>().is_none_or(|p| !p.select_before_connect)
                            || matches!(&self.vault_focused_item, Some(crate::chrome::vault::VaultListItem::Host(id)) if id == &host_id)
                        ) },
                        can_sftp: !plugin && !matches!(protocol, "local" | "serial" | "rdp" | "vnc"),
                        can_copy_address: !plugin,
                        surface,
                        host_id,
                    });
                }
            }
            VaultAction::NewSubgroup(parent)=>{
                if self.vault_view_mode == VaultViewMode::Tree { self.new_tree_group(&parent,window,cx); }
                else { self.open_new_group(Some(parent), window, cx); }
            }
            VaultAction::NewHostInGroup(group_path) => {
                self.open_new_host_for_group(HostProtocol::Ssh, Some(group_path), window, cx);
            }
            VaultAction::RequestRemoveGroups(paths,bulk)=>{
                let managed=self.vault_runtime.as_ref().map(|v| crate::runtime::vault_runtime::ManagedSshSource::for_groups(&v.snapshot().payload,&paths)).unwrap_or_default();
                crate::chrome::vault::VaultUiOverlayState::open_delete_group(self.input_owner, paths,managed,bulk,cx);
            }
            VaultAction::RemoveGroups(paths,delete_hosts,bulk,confirmed)=>{
                let selected=if bulk{self.vault_selected_hosts.clone()}else{Default::default()};
                if let Some(v)=&mut self.vault_runtime{
                    match v.remove_groups(&paths,delete_hosts,&selected,&confirmed){
                        Ok(())=>{
                            let mut groups=v.to_ui_host_groups();self.ungrouped_hosts.clear();
                            groups.retain(|g|if g.path.is_empty(){self.ungrouped_hosts.extend(g.hosts.clone());false}else{true});
                            self.groups=groups;
                            if self.vault_selected_group_path.as_deref().is_some_and(|cur| {
                                paths.iter().any(|p| cur == p || cur.starts_with(&format!("{p}/")))
                            }) {
                                self.vault_selected_group_path = None;
                            }
                            if bulk {
                                let count = selected.len() + crate::chrome::vault::VaultUiOverlayState::snapshot(
                                    self.input_owner, cx,
                                ).selected_group_paths.len();
                                let message = crate::chrome::i18n::Messages::current(cx).format(
                                    "vault.groups.deleteMultiple.success", &[("count", &count.to_string())],
                                );
                                toast_success(message, None);
                                self.vault_selected_hosts.clear();
                                self.vault_multi_select = false;
                            }
                            self.vault_subpages.snippets=v.to_ui_subpages().snippets;
                            crate::chrome::vault::VaultUiOverlayState::update(self.input_owner, cx,|s|{s.delete_group=None;s.selected_group_paths.clear();});
                            self.close_deleted_host_editors();
                            self.sync_known_hosts_active_hosts();
                        }
                        Err(netcatty_domain::DomainError::Storage(reason))
                            if reason == VaultRuntime::GROUP_SOURCES_CHANGED => {
                            let text = crate::chrome::i18n::Messages::current(cx);
                            toast_error(text.text("vault.groups.deleteDialog.sourcesChanged"), None);
                        }
                        Err(e) => { toast_error(e.to_string(), None); }
                    }
                }
            }
            VaultAction::ConnectDesktop(id,p)=>self.activate_vault_host_protocol(id,p,cx),
            VaultAction::OpenGroupAside(group_name) => {
                self.open_group_form(&group_name,window,cx);
            }
            VaultAction::SaveGroupAside => {
                if let Err(e) = self.save_group_form(cx) {
                    let draft = crate::chrome::vault::aside::HostAsideInteractiveState::snapshot(self.input_owner, cx);
                    if draft.group_protocols.name_error.is_none() {
                        toast_error(e, None);
                    }
                }
            }
            VaultAction::RenameGroupPath(old,new) => {
                match self.commit_group_form(&old, &new, None, cx) {
                    Ok(()) => {
                        crate::chrome::vault::VaultUiOverlayState::update(self.input_owner, cx, |s| {
                            s.rename_group = None;
                        });
                    }
                    Err(e) => {
                        let has_dialog = crate::chrome::vault::VaultUiOverlayState::snapshot(self.input_owner, cx)
                            .rename_group
                            .is_some();
                        if has_dialog {
                            crate::chrome::vault::VaultUiOverlayState::update(self.input_owner, cx, |s| {
                                if let Some(rg) = s.rename_group.as_mut() {
                                    rg.error = Some(e.clone());
                                }
                            });
                        } else {
                            toast_error(e, None);
                        }
                    }
                }
            }
            VaultAction::OpenSerialAside => {
                self.open_new_serial_form(window,cx);
            }
            VaultAction::CycleAsideAuthMethod => {
                self.aside_auth_method = match self.aside_auth_method {
                    "Auto" => "Password",
                    "Password" => "SSH Key",
                    "SSH Key" => "Certificate",
                    _ => "Auto",
                };
            }
            VaultAction::TestHostConnection(None) => self.run_host_aside_connection_test(cx),
            VaultAction::TestHostConnection(Some(protocol)) => self.run_host_connection_probe(protocol,cx),
            VaultAction::OpenHostAsideSubPanel(panel) => {
                if panel == HostAsideSubPanel::JumpChain {
                    UiInputRegistry::remove_prefix(input_owner, crate::chrome::vault::aside::KEY_SUB_JUMP_NEW, cx);
                }
                if panel==crate::chrome::vault::aside::HostAsideSubPanel::Proxy {
                    let choices=self.vault_runtime.as_ref().map(|v|crate::chrome::vault::aside::proxy::ProxyChoices::from_vault(&v.proxy_state())).unwrap_or_default();
                    HostAsideInteractiveState::update(input_owner, cx,|s|s.proxy_choices=choices);
                }
                self.host_editor_scroll = ScrollHandle::new();
                self.aside_sub_panel = Some(panel);
                self.restore_host_editor_width(cx);
            },
            VaultAction::ClearHostFormProxy => self.apply_group_proxy_preview(true,window,cx),
            VaultAction::PopHostAsideSubPanel => {
                if self.aside_sub_panel == Some(HostAsideSubPanel::EnvVars) {
                    crate::chrome::vault::aside::env_vars::save_rows(input_owner, cx);
                }
                self.cancel_editor_probe();
                self.host_editor_scroll = ScrollHandle::new();
                self.aside_sub_panel = None;
                self.restore_host_editor_width(cx);
            }
            VaultAction::HostIcon(icon_act) => match icon_act {
                HostIconPickerAction::SetSourceManual(m) => {
                    self.aside_icon_picker.source_manual = m;
                    self.aside_icon_picker.use_custom_type = false;
                    self.aside_icon_picker.dropdown_tab_type = false;
                    self.aside_icon_picker.choice_edited = true;
                    if m && (self.aside_distro.is_empty() || self.aside_distro=="unknown") {self.aside_distro="linux".into();}
                }
                HostIconPickerAction::SetDropdownTabType(is_type) => {
                    self.aside_icon_picker.dropdown_tab_type = is_type;
                }
                HostIconPickerAction::SelectBrand(brand) => {
                    self.aside_icon_picker.source_manual = true;
                    self.aside_icon_picker.choice_edited = true;
                    self.aside_distro = brand;
                    self.aside_icon_picker.use_custom_type = false;
                }
                HostIconPickerAction::SelectType(icon_id) => {
                    self.aside_icon_picker.source_manual = true;
                    self.aside_icon_picker.choice_edited = true;
                    self.aside_icon_picker.icon_id = icon_id;
                    self.aside_icon_picker.use_custom_type = true;
                }
                HostIconPickerAction::SetColorManual(m) => {
                    self.aside_icon_picker.color_manual = m;
                    self.aside_icon_picker.custom_hex.clear();
                    if !m { self.aside_icon_picker.color_id="blue"; }
                }
                HostIconPickerAction::SelectPresetColor(cid) => {
                    self.aside_icon_picker.color_id = cid;
                    self.aside_icon_picker.custom_hex.clear();
                }
                HostIconPickerAction::ApplyCustomHex(hex) => {
                    self.aside_icon_picker.custom_hex = hex;
                }
            },
            VaultAction::Subpage(sub_action) => {
                // Intercept live backend actions before/after updating UI state
                match &sub_action {
                    VaultSubpageAction::Proxies(action) if self.commit_proxy_action(action, cx) => return,
                    VaultSubpageAction::Snippets(action) if self.handle_vault_snippets_action(action, window, cx) => {
                        return;
                    }
                    VaultSubpageAction::Logs(crate::chrome::vault::logs::ConnectionLogsAction::OpenReplay(id))=>{
                        self.open_log_replay(id,window,cx);return
                    }
                    VaultSubpageAction::Logs(crate::chrome::vault::logs::ConnectionLogsAction::Desktop(action)) => { self.handle_desktop_playback(action.clone(),window,cx); return; }
                    VaultSubpageAction::Logs(crate::chrome::vault::logs::ConnectionLogsAction::ExportTerminal) => {
                        self.export_replay_transcript(window,cx);
                        return;
                    }
                    VaultSubpageAction::Logs(crate::chrome::vault::logs::ConnectionLogsAction::OpenAppearance)=>{
                        self.open_log_appearance(cx);return
                    }
                    VaultSubpageAction::Logs(crate::chrome::vault::logs::ConnectionLogsAction::CloseReplay) if self.log_replays.get(&self.active_tab_id).is_some() => {
                        self.close_tab(&self.active_tab_id.clone(),cx);cx.notify();return
                    }
                    VaultSubpageAction::Logs(action) if self.log_replays.get(&self.active_tab_id).is_some() => {
                        if let Some(replay)=self.log_replays.get_mut(&self.active_tab_id){replay.apply(action.clone());}
                        cx.notify();return
                    }
                    VaultSubpageAction::Logs(action) => {
                        self.apply_log_gallery_action(action.clone(),cx);
                        return;
                    }
                    VaultSubpageAction::Keychain(action)
                        if self.apply_identity_form(action, cx) || self.apply_keychain_action(action, cx) =>
                    {
                        if self.vault_subpages.keychain.aside.is_none() {
                            crate::chrome::vault::keychain::clear_keychain_form(self.input_owner, cx);
                        } else if matches!(action, KeychainAction::ConfirmGenerateKeyWith { .. })
                            && self.vault_subpages.keychain.is_generating
                        {
                            // The submit button loses its focus node when disabled.
                            self.focus_handle.focus(window, cx);
                        }
                        cx.notify();
                        return;
                    }
                    VaultSubpageAction::Notes(action) if self.apply_notes_io_action(action, window, cx) => {
                        cx.notify();
                        return;
                    }
                    VaultSubpageAction::Keychain(KeychainAction::ConfirmGenerateKey) => {
                        let label = format!("netcatty-key-{}", self.vault_subpages.keychain.keys.len() + 1);
                        self.apply_keychain_action(&KeychainAction::ConfirmGenerateKeyWith {
                            label, passphrase: String::new(), comment: String::new(),
                        }, cx);
                        cx.notify();
                        return;
                    }
                    VaultSubpageAction::Keychain(KeychainAction::ConfirmExport { key_id, host_id }) => {
                        self.export_key_to_selected_host(key_id, host_id, cx);
                        return;
                    }
                    VaultSubpageAction::KnownHosts(action) if self.apply_known_hosts_action(action, cx) => {
                        cx.notify();
                        return;
                    }
                    VaultSubpageAction::PortForward(PortForwardAction::HostPicker(crate::chrome::vault::host_picker::TargetAction::NewHost)) |
                    VaultSubpageAction::Keychain(KeychainAction::ExportPicker(crate::chrome::vault::host_picker::TargetAction::NewHost)) |
                    VaultSubpageAction::Snippets(SnippetsAction::Target(crate::chrome::vault::snippets::TargetAction::NewHost)) => {
                        self.open_new_host_aside(HostProtocol::Ssh,window,cx);
                        self.aside_group.clear();
                        cx.notify();
                        return;
                    }
                    VaultSubpageAction::PortForward(action @ PortForwardAction::HostPicker(_)) => {
                        self.vault_subpages.port_forwarding.apply(action.clone());
                        cx.notify();
                        return;
                    }
                    VaultSubpageAction::PortForward(action) => {
                        self.refresh_forward_hosts();
                        if self.execute_port_action(action,cx) {cx.notify();return;}
                    }
                    VaultSubpageAction::Snippets(a @ (SnippetsAction::Target(_) | SnippetsAction::ToggleTargetsAllHosts(_))) => {
                        self.vault_subpages.snippets.dispatch_target(a.clone(), self.input_owner, cx);
                        let state = &self.vault_subpages.snippets;
                        if matches!(a, SnippetsAction::Target(crate::chrome::vault::snippets::TargetAction::Open(..))) {
                            if let Some(picker) = state.target_picker.as_ref().filter(|p| p.is_inline()) {
                                picker.focus_inline(window, cx);
                            }
                        }
                        cx.notify();
                        return;
                    }
                    VaultSubpageAction::Snippets(action @ (SnippetsAction::RecordShortkey | SnippetsAction::ClearShortkey)) => {
                        if matches!(action, SnippetsAction::RecordShortkey) {
                            self.sync_settings_from_disk(cx);
                        }
                        self.vault_subpages.snippets.apply(action.clone());
                        cx.notify();
                        return;
                    }
                    VaultSubpageAction::Snippets(SnippetsAction::ConfirmMultiHostRun(item_id)) => {
                        if let Err(error) = self.run_vault_snippet(item_id, cx) {
                            self.vault_subpages.snippets.last_run_notice = Some(error.clone());
                            toast_error(error, None);
                            cx.notify();
                            return;
                        }
                    }
                    VaultSubpageAction::Snippets(SnippetsAction::ToggleRecordScript) => {
                        let Some(sid) = self.workspace_controller.focused_session_id(&self.active_tab_id, cx) else { return };
                        if let Some(steps) = self.script_recorder.stop(&sid) {
                            if !steps.is_empty() {
                                let code = netcatty_transport::script_runner::steps_to_code(
                                    &steps,
                                    ScriptLanguage::JavaScript,
                                );
                                if let Some(edit_id) =
                                    self.vault_subpages.snippets.editing_id.clone()
                                {
                                    self.vault_subpages.snippets.apply(SnippetsAction::SetItemCode(edit_id, code));
                                }
                            }
                        } else {
                            self.script_recorder.start(&sid);
                        }
                    }
                    _ => {}
                }

                let prev_view_modes = (
                    self.vault_subpages.keychain.list_mode,
                    self.vault_subpages.proxies.list_mode,
                    self.vault_subpages.known_hosts.list_mode,
                    self.vault_subpages.snippets.view_mode == crate::chrome::vault::snippets::SnippetsViewMode::List,
                );
                let snippets_changed = matches!(&sub_action, VaultSubpageAction::Snippets(_));
                let manages_own_writes = matches!(
                    &sub_action,
                    VaultSubpageAction::Proxies(_) | VaultSubpageAction::Keychain(_)
                );
                let effect = self.vault_subpages.apply(sub_action);
                let next_view_modes = (
                    self.vault_subpages.keychain.list_mode,
                    self.vault_subpages.proxies.list_mode,
                    self.vault_subpages.known_hosts.list_mode,
                    self.vault_subpages.snippets.view_mode == crate::chrome::vault::snippets::SnippetsViewMode::List,
                );
                if next_view_modes != prev_view_modes {
                    if let Some(settings) = self.settings_runtime.as_mut() {
                        let (k, pr, kh, scripts) = next_view_modes;
                        let mode_str = |list: bool| if list { "list" } else { "grid" };
                        let _ = settings.update_settings(|s| {
                            s.extras.insert("netcatty_keychain_view_mode_v1".into(), mode_str(k).into());
                            s.extras.insert("netcatty_proxies_view_mode_v1".into(), mode_str(pr).into());
                            s.extras.insert("netcatty_known_hosts_view_mode_v1".into(), mode_str(kh).into());
                            s.extras.insert("netcatty_vault_snippets_view_mode_v1".into(), mode_str(scripts).into());
                        });
                        self.last_settings_mtime = settings.settings_modified();
                    }
                }
                if let Some(effect) = effect {
                    match effect {
                        VaultSubpageEffect::ConnectHost(hid) => {
                            self.activate_vault_host(hid, window, cx);
                            return;
                        }
                        VaultSubpageEffect::CreateHostFromKnown { hostname, port } => {
                            self.next_id_seq += 1;
                            self.ungrouped_hosts.push(HostEntry {
                                group: None,
                                companion_rdp: false,
                                companion_vnc: false,
                                vault_index: usize::MAX,
                                notes: None,
                                avatar: None,
                                id: uuid::Uuid::new_v4().to_string(),
                                label: hostname.clone(),
                                hostname,
                                username: "root".into(),
                                port,
                                distro: "linux".into(),
                                protocol: HostProtocol::Ssh,
                                domain: None,
                                local_shell_name: None,
                                tags: vec!["known-host".into()],
                                created_at: 3000 + self.next_id_seq,
                            });
                        }
                    }
                }
                if !manages_own_writes {
                    self.persist_vault();
                }
                if snippets_changed { Self::refresh_compose_snippets(&self.vault_subpages.snippets, cx); }
            }
            VaultAction::SelectGroupBreadcrumb(path) => {
                self.vault_focused_item = None;
                self.vault_selected_group_path = path;
            }
            VaultAction::ToggleTreeGroup(path) => self.update_vault_tree(|paths| {
                if !paths.remove(&path) { paths.insert(path); }
            }),
            VaultAction::ExpandAllTreeGroups => {
                let all = self.vault_tree_filter.as_ref().map_or_else(
                    || self.groups.iter().flat_map(|g| netcatty_domain::host_tree::ancestor_group_paths(&g.path)).collect(),
                    |f| f.visible.clone(),
                );
                self.update_vault_tree(|paths| *paths = all);
            }
            VaultAction::CollapseAllTreeGroups => self.update_vault_tree(|paths| paths.clear()),
            VaultAction::FocusItem(item) => {
                self.vault_focused_item = Some(item);
                self.vault_list_focus.focus(window, cx);
            }
            VaultAction::ClickItem(item) => {
                use crate::chrome::vault::{HostListPreferences, VaultListItem};
                if self.vault_multi_select {
                    self.vault_focused_item = Some(item.clone());
                    self.vault_list_focus.focus(window, cx);
                    match item {
                        VaultListItem::Host(id) => self.handle_vault_action(VaultAction::ToggleSelectHost(id), window, cx),
                        VaultListItem::Group(path) => crate::chrome::vault::VaultUiOverlayState::toggle_group_selected(self.input_owner, path, cx),
                    }
                } else if cx.global::<HostListPreferences>().select_before_connect && self.vault_focused_item.as_ref() != Some(&item) {
                    self.vault_focused_item = Some(item);
                    self.vault_list_focus.focus(window, cx);
                } else {
                    self.vault_focused_item = Some(item);
                    self.handle_vault_action(VaultAction::OpenFocusedItem, window, cx);
                }
            }
            VaultAction::RenameInline(item) => self.begin_vault_name(item,window,cx),
            VaultAction::MarqueeSelection(ids,multi) => {
                self.vault_selected_hosts=ids; self.vault_multi_select=multi;
            }
            VaultAction::ClearItemFocus => self.vault_focused_item = None,
            VaultAction::OpenFocusedItem if self.vault_multi_select => {
                // Enter and Space toggle the focused checkbox, never connect or drill into a group.
                if let Some(item) = self.vault_focused_item.clone() {
                    self.handle_vault_action(VaultAction::ClickItem(item), window, cx);
                }
            }
            VaultAction::OpenFocusedItem => {
                use crate::chrome::vault::VaultListItem;
                if let Some(item) = self.vault_focused_item.take() {
                    let action = match item {
                        VaultListItem::Host(id) => VaultAction::ActivateHost(id),
                        VaultListItem::Group(path) if self.vault_view_mode == VaultViewMode::Tree => {
                            if cx.global::<crate::chrome::vault::HostListPreferences>().select_before_connect || self.vault_list_focus.is_focused(window) {
                                self.vault_focused_item = Some(VaultListItem::Group(path.clone()));
                            }
                            VaultAction::ToggleTreeGroup(path)
                        },
                        VaultListItem::Group(path) => VaultAction::SelectGroupBreadcrumb(Some(path)),
                    };
                    self.handle_vault_action(action, window, cx);
                }
            }
            VaultAction::ActivateHost(host_id) => {
                self.activate_vault_host(host_id, window, cx);
                return;
            }
            VaultAction::EditHost(host_id) => {
                self.open_edit_host_aside(&host_id, window, cx);
                return;
            }
            VaultAction::OpenNewHostAside(protocol) => {
                self.open_new_host_aside(protocol, window, cx);
                return;
            }
            VaultAction::OpenNewLocalShellAside => {
                self.open_new_local_shell_aside(window, cx);
                return;
            }
            VaultAction::CloseAside => {
                self.set_vault_aside(None);
                self.aside_editing_host_id = None;
                self.aside_sub_panel = None;
            }
            VaultAction::SelectAsideProtocol(protocol) => self.select_host_protocol_tab(protocol, window, cx),
            VaultAction::EnableAsideProtocol(protocol) => self.enable_host_protocol(protocol, window, cx),
            VaultAction::SwitchOnlyAsideProtocol(protocol) => self.switch_only_host_protocol(protocol, window, cx),
            VaultAction::RemoveAsideProtocol(protocol) => self.remove_host_protocol(protocol, window, cx),
            VaultAction::SelectAsideDistro(distro) => {
                self.aside_distro = distro;
            }
            VaultAction::CreateAsideGroup(raw) => {
                let path = netcatty_domain::host_tree::normalize_group_target_path(&raw);
                if path.is_empty() { return; }
                if !self.groups.iter().any(|g| g.path == path) {
                    let Some(vault) = self.vault_runtime.as_mut() else {
                        toast_error("Vault storage is unavailable", None);
                        return;
                    };
                    if let Err(err) = vault.create_group(&path) {
                        toast_error(err.to_string(), None);
                        return;
                    }
                    self.refresh_named_rows();
                }
                self.handle_vault_action(VaultAction::SelectAsideGroup(path), window, cx);
                return;
            }
            VaultAction::SelectAsideGroup(group) => {
                self.aside_group = if self.vault_aside == Some(VaultAsideKind::Host) {
                    let original = self.aside_editing_host_id.as_deref()
                        .and_then(|id| self.vault_runtime.as_ref()?.find_domain_host(id))
                        .and_then(|h| h.group.as_deref());
                    netcatty_domain::host_tree::host_group_for_save(&group, original).unwrap_or_default()
                } else { group };
                self.refresh_host_group_previews(window, cx);
            }
            VaultAction::SaveSerialAside=>{
                if let Err(e)=self.save_device_form(true,false,cx){crate::chrome::overlays::ToastHub::global().push(crate::chrome::overlays::ToastKind::Error,e,None,None,None,None);}
            }
            VaultAction::SaveHostAside => {
                self.save_host_aside(window, cx);
                return;
            }
            VaultAction::SaveLocalShellAside { connect } => {
                self.save_local_shell_aside(connect, window, cx);
                return;
            }
            VaultAction::ConnectSerialModal { save } => {
                if let Err(e) = self.connect_serial_modal(save, cx) {
                    toast_error(e, None);
                }
                return;
            }
            VaultAction::OpenModal(modal) => {
                self.vault_dropdown = None;
                if modal == VaultModal::Import && self.vault_import_request.is_some() {
                    return;
                }
                if self.vault_modal == Some(VaultModal::Import) {
                    self.vault_import_request = None;
                }
                self.plugin_import = None;
                self.vault_modal = Some(modal);
                self.vault_import_step=Default::default();
                if modal == VaultModal::Serial {
                    use crate::chrome::vault::aside::{KEY_SERIAL_MODAL_DEVICE, KEY_SERIAL_MODAL_BAUD};
                    UiInputRegistry::remove_prefix(self.input_owner, "serial-modal.", cx);
                    HostAsideInteractiveState::update(self.input_owner, cx, |draft| {
                        draft.serial_modal_options = Default::default();
                    });
                    HostAsideInteractiveState::refresh_serial_ports(true, window, cx);
                    let messages = crate::chrome::i18n::Messages::current(cx);
                    UiInputRegistry::ensure(KEY_SERIAL_MODAL_DEVICE, "", messages.text("serial.field.selectPort"), window, cx);
                    UiInputRegistry::ensure(KEY_SERIAL_MODAL_BAUD, "115200", messages.text("serial.field.baudRatePlaceholder"), window, cx);
                    // Radix focuses the first focusable element of the content: the port combobox.
                    UiInputRegistry::focus(KEY_SERIAL_MODAL_DEVICE, window, cx);
                    UiInputRegistry::ensure(crate::chrome::vault::aside::KEY_SERIAL_MODAL_LABEL, "", messages.text("serial.field.configLabelPlaceholder"), window, cx);
                    UiInputRegistry::ensure(crate::chrome::vault::aside::KEY_SERIAL_MODAL_CHARSET, "UTF-8", "", window, cx);
                }
                if modal == VaultModal::Import {
                    self.vault_import_progress = None;
                    self.import_destination.reset(&self.groups, window, cx);
                    self.load_plugin_importers(cx);
                }
                if modal == VaultModal::NewGroup {
                    self.open_new_group(self.vault_selected_group_path.clone(), window, cx);
                }
            }
            VaultAction::CloseModal => {
                self.plugin_import = None;
                if self.vault_modal == Some(VaultModal::Import) {
                    self.vault_import_request = None;
                }
                self.new_group_parent = None;
                self.vault_modal = None;
            }
            VaultAction::CreateNewGroup => {
                let name = self.new_group_input.read(cx).value();
                let name = name.trim();
                if name.is_empty() { return; }
                let path = self.new_group_parent.as_ref().map_or_else(|| name.to_owned(), |parent| format!("{parent}/{name}"));
                let Some(vault) = self.vault_runtime.as_mut() else {
                    toast_error("Vault storage is unavailable", None);
                    return;
                };
                if let Err(err) = vault.create_group(&path) {
                    toast_error(err.to_string(), None);
                    return;
                }
                self.groups = vault.to_ui_host_groups();
                self.ungrouped_hosts = self.groups.iter().find(|g| g.path.is_empty()).map(|g| g.hosts.clone()).unwrap_or_default();
                self.groups.retain(|g| !g.path.is_empty());
                self.vault_tree_expanded_paths.insert(path);
                self.new_group_parent = None;
                self.vault_modal = None;
            }
            VaultAction::PickPluginImport(importer) => self.pick_plugin_import(importer, cx),
            VaultAction::CancelPluginImport => self.load_plugin_importers(cx),
            VaultAction::CommitPluginImport => self.commit_plugin_import(cx),
            VaultAction::DownloadImportTemplate => self.download_vault_csv_template(cx),
            VaultAction::SelectImportFormat(fmt) => {
                use crate::chrome::vault::import_dialog::ImportStep;
                use netcatty_domain::importers::ImportFormat;
                match fmt {
                    ImportFormat::OpenSshConfig => self.vault_import_step=ImportStep::SshMode,
                    ImportFormat::MobaxtermIni => self.vault_import_step=ImportStep::Encoding,
                    ImportFormat::SecureCrt | ImportFormat::FinalShell => self.vault_import_step=ImportStep::Source(fmt),
                    _ => self.import_vault_hosts(fmt, Default::default(), window, cx),
                }
            }
            VaultAction::SetImportStep(step) => self.vault_import_step=step,
            VaultAction::CancelImportProgress => {
                if !self.vault_import_progress.as_ref().is_some_and(|p| p.cancellable()) { return; }
                self.vault_import_request = None;
                self.vault_import_progress = None;
            }
            VaultAction::CloseImportProgress => {
                if self.vault_import_request.is_some() { return; }
                self.vault_import_progress = None;
            }
            VaultAction::SetImportGroupMode(mode) => {
                self.import_destination.set_mode(mode, &self.groups, window, cx);
                if mode==crate::chrome::vault::import_dialog::GroupMode::Preserve {self.vault_import_step=Default::default();}
            }
            VaultAction::UnmanageGroup(group)=>{
                if let Some(vault)=self.vault_runtime.as_mut(){
                    match vault.unmanage_ssh_group(&group) {
                        Ok(removed) => {
                            self.refresh_named_rows();
                            if removed {
                                let m = crate::chrome::i18n::Messages::current(cx);
                                toast_success(m.text("vault.managedSource.unmanageSuccess"), None);
                            }
                        }
                        Err(e)=>{toast_error(e.to_string(),None);}
                    }
                }
            }
            VaultAction::SelectImportGroup(group) => {
                self.import_destination.existing.update(cx,|input,cx|input.set_value(group,window,cx));
            }
            VaultAction::PickImport(fmt, choice) => {
                self.vault_import_step=Default::default();
                self.import_vault_hosts(fmt, choice, window, cx);
            }
            VaultAction::ExportVaultFormat(fmt) => {
                self.vault_dropdown = None;
                self.vault_modal = None;
                self.export_vault_hosts(fmt, cx);
            }
            VaultAction::OpenLocalTerminal => {
                self.vault_dropdown = None;
                self.start_local_tab(None, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn active_work_tab(&self) -> Option<&WorkTabItem> {
        self.tabs
            .iter()
            .find(|t| t.id == self.active_tab_id)
            .or_else(|| self.tabs.first())
    }

    pub(super) fn host_by_id(&self, id: &str) -> Option<&HostEntry> {
        self.groups
            .iter()
            .flat_map(|g| g.hosts.iter())
            .chain(self.ungrouped_hosts.iter())
            .find(|h| h.id == id)
    }

    pub(super) fn on_toggle_quick_switcher(
        &mut self,
        _: &ToggleQuickSwitcher,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_locked {
            return;
        }
        self.top_bar_popover = None;
        self.tab_context_menu = None;
        self.host_context_menu = None;
        self.set_quick_switcher_open(!self.quick_switcher_open, window, cx);
        cx.notify();
    }

    pub(super) fn on_open_settings_action(
        &mut self,
        _: &OpenSettingsAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_locked {
            return;
        }
        self.open_settings(window, cx);
    }

    pub(super) fn set_quick_switcher_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if open == self.quick_switcher_open {
            return;
        }
        self.quick_switcher_open = open;
        if open {
            self.quick_shells = crate::runtime::local_shell::switcher_shells(self.settings_runtime.as_ref());
            let shell_focused = window.context_stack().iter()
                .any(|ctx| ctx.primary().is_some_and(|entry| entry.key.as_ref() == "NetcattyShell"));
            self.quick_switcher_previous_focus = if self.workspace_add_dialog.is_some() {
                // Removing the upper search returns DOM focus to the body; the lower search retains its value.
                Some(self.focus_handle.clone())
            } else {
                window.focused(cx).filter(|_| shell_focused)
            };
            self.quick_switcher_selected = 0;
            self.quick_switcher_keyboard_nav = true;
            self.quick_switcher_pointer = None;
            self.quick_switcher_input.update(cx, |input, cx| {
                input.set_value("", window, cx);
                input.focus(window, cx);
            });
        } else if let Some(previous) = self.quick_switcher_previous_focus.take() {
            previous.focus(window, cx);
        } else if let Some(workspace) = self.workspace_controller.get_workspace(&self.active_tab_id) {
            workspace.update(cx, |ws, cx| ws.focus_active_pane(window, cx));
        } else {
            self.focus_handle.focus(window, cx);
        }
    }

    pub(super) fn on_new_local_shell_action(
        &mut self,
        _: &NewLocalShellAction,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_local_tab(None,cx);
    }

    // The menu took keyboard focus even when its target was a background tab.
    pub(super) fn restore_tab_menu_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ws) = self.workspace_controller.get_workspace(&self.active_tab_id) {
            ws.update(cx, |ws, cx| ws.focus_active_pane(window, cx));
        }
    }

}

#[cfg(all(test,feature="ui-tests"))]
#[path="vault_collection_tests.rs"]
mod vault_collection_tests;
