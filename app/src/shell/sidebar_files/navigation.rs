use super::*;
use super::super::sftp_actions::UploadSource;
use crate::chrome::sftp::sidebar_toolbar as toolbar;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TerminalPathAction {
    Locate,
    Insert,
    ChangeDirectory,
}

impl NetcattyShell {
    pub(in crate::shell) fn sidebar_terminal_id(&self, cx: &App) -> Option<String> {
        self.sidebar_terminal_source(cx).map(|(_, id)| id)
    }

    pub(super) fn sidebar_terminal_source(&self, cx: &App) -> Option<(&str, String)> {
        if let Some(id) = &self.host_browsers.forwarded {
            return Some((&self.forwarded_browser_tab()?.id, id.clone()));
        }
        self.workspace_controller.focused_session_id(&self.active_tab_id, cx)
            .map(|id| (self.active_tab_id.as_str(), id))
    }

    /// A toolbar gesture or canvas menu belongs to its originating pane, including when
    /// the workspace focus is still on another terminal.
    pub(in crate::shell) fn open_terminal_file_tool(
        &mut self,
        id: &str,
        item: TerminalToolbarItem,
        cx: &mut Context<Self>,
    ) {
        if self.app_locked {
            return;
        }
        let Some(entity) = self.workspace_controller.sessions.get_session(id) else { return };
        let session = entity.read(cx);
        if !netcatty_terminal::toolbar_item_available_for_host(item, &session.protocol, session.host_id.as_deref())
            || netcatty_terminal::toolbar_is_item_disabled(item, session.status, &session.protocol)
        {
            return;
        }
        if item == TerminalToolbarItem::Browser && self.forward_browser_from_popup(id, cx) {
            return;
        }
        let Some(workspace) = self.workspace_controller.get_workspace(&self.active_tab_id) else { return };
        if !workspace.read(cx).panes.contains_key(id) { return; }
        self.release_forwarded_browser();
        let session = entity.read(cx);
        let host_id = session.host_id.as_deref().unwrap_or(id);
        let host = self.resolved_session_host(&self.active_tab_id, host_id);
        let requested = self.file_panel_endpoint(id, host_id, &session.protocol, host.as_ref(), true);
        workspace.update(cx, |ws, cx| ws.set_focused(id.to_owned(), cx));
        // The renderer switches an already-visible file panel on pane focus, before its
        // asynchronous Open SFTP command decides whether it should close the panel.
        if item == TerminalToolbarItem::Sftp && self.sidebar_files.active.as_deref() != Some(id)
            && self.side_panel_state.open && self.side_panel_state.has_tool(SidePanelTool::Sftp) {
            self.sync_sidebar_files(cx);
        }
        let close_sftp = item == TerminalToolbarItem::Sftp && self.side_panel_state.open
            && self.side_panel_state.focused_tool() == Some(SidePanelTool::Sftp)
            && self.side_panel_state.active_pane_count() <= 1
            && self.sidebar_files.active.as_deref().and_then(|owner| self.sidebar_files.tabs.get(owner))
                .is_some_and(|listing| listing.selected_endpoint == requested);
        match item {
            TerminalToolbarItem::Sftp => {
                self.sidebar_files.transfer_targets.remove(id);
                if close_sftp {
                    self.side_panel_state.apply(SidePanelAction::ClosePanel);
                } else {
                    self.side_panel_state.open_tool(SidePanelTool::Sftp);
                }
                self.sync_sidebar_files(cx);
            }
            TerminalToolbarItem::Browser => self.side_panel_state.open_tool(SidePanelTool::HostBrowser),
            _ => return,
        }
        cx.notify();
    }

    pub(super) fn file_panel_endpoint(&self, id: &str, host_id: &str, protocol: &str,
        host: Option<&netcatty_domain::models::Host>, follows_origin: bool) -> FilePanelEndpoint {
        use netcatty_domain::models::{settings::SessionNetworkTarget, SftpFileProtocol};
        let mut target = SessionNetworkTarget {
            hostname: host.map(|h| h.hostname.clone()).unwrap_or_else(|| "localhost".into()),
            username: host.map(|h| h.username.clone()).unwrap_or_default(),
            port: host.and_then(|h| h.port),
        };
        let mut identity_id = host.and_then(|h| h.identity_id.clone());
        if follows_origin {
            let sessions = &self.workspace_controller.sessions;
            if let Some(ssh) = sessions.get_ssh_connection(id) {
                let (hostname, port, username) = ssh.peer_endpoint();
                target = SessionNetworkTarget { hostname: hostname.into(), username: username.into(), port: Some(port) };
            } else if let Some(ssh) = sessions.session_launch_spec(id).and_then(TerminalLaunchSpec::ssh_config) {
                target = SessionNetworkTarget { hostname: ssh.hostname.clone(), username: ssh.username.clone(), port: Some(ssh.port) };
            }
            if host.is_some_and(|h| {
                h.id == host_id && h.hostname == target.hostname
                    && crate::shell::host_protocol::ssh_dial_port(h) == target.port.unwrap_or(22)
            }) {
                if let Some(selected) = sessions.file_login_identity(id, host_id) {
                    identity_id.clone_from(selected);
                }
            }
        }
        FilePanelEndpoint {
            host_id: host_id.to_owned(),
            protocol: if follows_origin { protocol } else {
                host.and_then(|h| h.protocol.as_ref()).map(|p| p.as_str()).unwrap_or("ssh")
            }.to_owned(),
            target,
            identity_id,
            sudo: host.and_then(|h| h.sftp_sudo),
            file_protocol: host.and_then(|h| h.sftp_file_protocol).unwrap_or(SftpFileProtocol::Auto),
        }
    }

    fn pending_ssh_matches(
        &self,
        id: &str,
        live: &netcatty_terminal::TerminalSessionEntity,
        endpoint: &FilePanelEndpoint,
    ) -> bool {
        use netcatty_terminal::SessionStatus::{Connecting, Reconnecting};
        // Both raw states represent an active SSH dial. The retry countdown
        // changes display_status only, so it must not block a separate login.
        if !matches!(live.status, Connecting | Reconnecting)
            || live.host_id.as_deref() != Some(endpoint.host_id.as_str())
            || live.protocol != "ssh"
        {
            return false;
        }
        // Mosh and ET may carry an SSH setup config but aren't SSH sessions.
        matches!(self.workspace_controller.sessions.session_launch_spec(id), Some(TerminalLaunchSpec::Ssh(ssh))
            if ssh.hostname == endpoint.target.hostname
                && ssh.port == endpoint.target.port.unwrap_or(22)
                && ssh.username == endpoint.target.username)
    }

    // Another terminal may already be authenticating this destination. Wait
    // for it to settle, but never substitute its channel for a dedicated route.
    pub(super) fn wait_for_matching_ssh(
        &mut self,
        endpoint: &FilePanelEndpoint,
        cx: &mut Context<Self>,
    ) -> bool {
        let sessions = &self.workspace_controller.sessions;
        let Some((id, pending)) = sessions.session_entities().into_iter().find(|(id, terminal)| {
            self.pending_ssh_matches(id, terminal.read(cx), endpoint)
        }) else {
            self.sidebar_files.pending_login = None;
            return false;
        };
        let source = pending.entity_id();
        if self.sidebar_files.pending_login.as_ref().is_none_or(|(id, _)| *id != source) {
            // Background split panes do not necessarily repaint the shell.
            // Watch only the current blocker and re-evaluate all peers on wake.
            // A retry may reuse the entity but change its launch endpoint
            // without ever reporting a settled status for the old destination.
            let endpoint = endpoint.clone();
            let wake = cx.observe(&pending, move |shell, terminal, cx| {
                if shell.sidebar_files.pending_login.as_ref().is_some_and(|(id, _)| *id == source)
                    && !shell.pending_ssh_matches(&id, terminal.read(cx), &endpoint)
                {
                    shell.sidebar_files.pending_login = None;
                    cx.notify();
                }
            });
            self.sidebar_files.pending_login = Some((source, wake));
        }
        true
    }

    pub(in crate::shell) fn prepare_sftp_file_menu(&mut self, action: &SftpAction, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(action, SftpAction::FocusPane(_)) {
            return;
        }
        if let Some(previous) = self.sftp_state.file_menu_focus.take() {
            previous.restore(window, cx);
        }
        match action {
            SftpAction::OpenTabMenu { .. } | SftpAction::OpenColumnMenu(..) => {
                self.sftp_state.file_menu_scroll = gpui_kit::ScrollHandle::new();
                self.sftp_state.file_menu_focus = Some(netcatty_ui::overlay::MenuFocus::open(window, cx));
            }
            SftpAction::TogglePopover(crate::chrome::sftp::state::SftpPopover::ContextMenu { .. }) => {
                if !window.last_input_was_keyboard() {
                    self.focus_handle.focus(window, cx);
                }
                self.sftp_state.file_menu_position = window.mouse_position();
                self.sftp_state.file_menu_scroll = gpui_kit::ScrollHandle::new();
                self.sftp_state.file_menu_focus = Some(netcatty_ui::overlay::MenuFocus::open(window, cx));
            }
            _ => {}
        }
    }

    // The file browser can be bound to a different host than its terminal.
    // Keep connection-time overrides even if the vault entry changes later.
    pub(super) fn sftp_workspace_host(&self, listing: Option<&Listing>, cx: &App)
        -> Option<crate::chrome::side_panel::tools::SftpWorkspaceHost>
    {
        let id = self.sidebar_files.active.clone().or_else(|| self.sidebar_terminal_id(cx))?;
        let session = self.workspace_controller.sessions.get_session(&id);
        let live = session.as_ref().map(|s| s.read(cx))
            .filter(|_| listing.is_none_or(|tab| tab.same_terminal_host));
        let host_id = listing.map(|tab| tab.host_id.as_str())
            .or_else(|| live.and_then(|s| s.host_id.as_deref())).unwrap_or(&id);
        let saved = self.host_by_id(host_id);
        let (label, protocol, target) = if let Some(tab) = listing {
            (tab.label.clone(), tab.selected_endpoint.protocol.clone(), tab.selected_endpoint.target.clone())
        } else {
            let s = live?;
            let mut target = self.file_panel_endpoint(&id, host_id, &s.protocol, None, true).target;
            if let Some(host) = saved.filter(|_| target.hostname == "localhost" && target.port.is_none()) {
                target.hostname.clone_from(&host.hostname);
                target.username.clone_from(&host.username);
                target.port = Some(host.port);
            }
            (s.label.clone(), s.protocol.clone(), target)
        };
        Some(crate::chrome::side_panel::tools::SftpWorkspaceHost {
            label, protocol, target,
            distro: live.and_then(|s| s.manual_distro.clone().or_else(|| s.distro.clone()))
                .or_else(|| saved.map(|h| h.distro.clone())),
            avatar: live.and_then(|s| s.avatar_override).or_else(|| saved.and_then(|h| h.avatar)),
        })
    }

    pub(in crate::shell) fn render_sidebar_files(
        &self,
        tokens: &crate::theme::NetcattyTokens,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(loading) = self.file_panel_placeholder(tokens) {
            return loading;
        }
        let tab = self
            .sidebar_files
            .active
            .as_ref()
            .and_then(|id| self.sidebar_files.tabs.get(id));
        let body = tab
            .filter(|t| t.attached && !self.side_panel_state.sftp.cwd.is_empty())
            .and_then(|listing| {
                crate::chrome::sftp::pane::render_sidebar_browser(
                    tokens,
                    &self.sftp_state,
                    width,
                    self.remote_editor_label(),
                    listing.allow_terminal_paths,
                    |shell: &mut Self, action, w, cx| {
                        shell.prepare_sftp_file_menu(&action, w, cx);
                        shell.handle_sidebar_browser_action(action, w, cx)
                    },
                    cx,
                )
            });
        let (path_editor, body) = body.unzip();
        let transfer_queue = tab.and_then(|listing| {
            crate::chrome::sftp::render_scoped_transfer_queue(
                tokens,
                &self.sftp_state,
                &listing.key,
                self.side_panel_state.available_surface_height + crate::chrome::top_tabs::titlebar_height(cx),
                ResizeLayoutGlobal::snapshot(self.input_owner, cx),
                |shell: &mut Self, action, _w, cx| {
                    shell.handle_sftp_action(action, cx);
                },
                cx,
            )
        });
        let show_switcher = self.workspace_controller.pane_count(&self.active_tab_id, cx) > 1;
        let workspace_host = if show_switcher { self.sftp_workspace_host(tab, cx) } else { None };
        let picker_open = show_switcher && self.side_panel_state.sftp.host_picker_open;
        let connected_hosts = if picker_open { self.sftp_connected_hosts(cx) } else { Vec::new() };
        let available_hosts = if picker_open { self.all_hosts_flat() } else { Vec::new() };
        let (go, follow) = self.sidebar_terminal_controls(cx);
        let available = toolbar::Available { remote: self.sftp_state.sidebar.active_tab().is_some_and(|t| !t.is_local), go, follow, locate: self.sidebar_location(cx).is_some() };
        let actions = self.sftp_state.sidebar.active_tab().filter(|_| body.is_some()).map(|tab| {
            let owner = tab.clipboard_connection;
            let path = tab.toolbar_display_path().to_owned();
            toolbar::render(
                self.input_owner, tokens, &self.sftp_toolbar_layout, tab, &self.sftp_state, available, width,
                move |shell: &mut Self, action, w, cx| {
                    if !matches!(action, toolbar::Action::Customize(_))
                        && !shell.sftp_state.sidebar.active_tab().is_some_and(|tab|
                            tab.clipboard_connection == owner && tab.toolbar_display_path() == path)
                    {
                        return;
                    }
                    shell.on_sftp_toolbar(action, available, w, cx)
                },
                cx,
            )
        });
        let open_state = tab.filter(|listing| {
            !listing.attached && !listing.parked
                && (listing.open_error.is_some()
                    || listing.state.status_notice.as_deref() == Some("Opening files…"))
                && self.sidebar_files.active.as_ref().is_some_and(|id| {
                    self.workspace_controller.sessions.get_script_output_buffer(id)
                        .is_some_and(|live| Weak::ptr_eq(&listing.attempt, &Arc::downgrade(&live)))
                })
        }).map(|listing| {
            let request = listing.request;
            let owner = cx.weak_entity();
            crate::chrome::side_panel::tools::render_sftp_open_state(
                tokens,
                listing.open_error.as_deref(),
                move |window, cx| {
                    let _ = owner.update(cx, |shell, cx| {
                        let active = shell.sidebar_files.active.as_ref()
                            .and_then(|id| shell.sidebar_files.tabs.get(id));
                        if active.is_some_and(|tab| tab.request == request && tab.open_error.is_some()) {
                            shell.handle_side_panel_action(SidePanelAction::SftpRefresh, window, cx);
                        }
                    });
                },
                cx,
            )
        });
        crate::chrome::side_panel::tools::render_sftp_panel(
            tokens,
            &self.side_panel_state.sftp,
            actions,
            path_editor,
            body.or(open_state),
            transfer_queue,
            workspace_host,
            &connected_hosts,
            &available_hosts,
            |shell: &mut Self, action, w, cx| shell.handle_side_panel_action(action, w, cx),
            cx,
        )
    }
    fn on_sftp_toolbar(
        &mut self,
        action: toolbar::Action,
        available: toolbar::Available,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use toolbar::Tool::*;
        use crate::chrome::sftp::state::SftpSortField;
        let tool = match action {
            toolbar::Action::Browser(action) => return self.handle_sidebar_browser_action(action, window, cx),
            toolbar::Action::Run(tool) => tool,
            toolbar::Action::Customize(change) => {
                if let Some(settings) = &mut self.settings_runtime {
                    match settings.update_local_ui(toolbar::KEY, |raw| toolbar::Layout::update(raw, change, available)) {
                        Ok(raw) => {
                            self.sftp_toolbar_layout = toolbar::Layout::load(&raw);
                            self.sftp_state.display.toolbar = raw;
                        }
                        Err(err) => { toast_error(err.to_string(), None); }
                    }
                } else {
                    self.sftp_toolbar_layout.change(change, available);
                }
                cx.notify();
                return;
            }
        };
        let side = SftpPaneSide::Sidebar;
        let Some(tab) = self.sftp_state.sidebar.active_tab() else { return };
        let action = match tool {
            Bookmark if self.sftp_state.sidebar.bookmarks.is_empty() => SftpAction::ToggleCurrentBookmark(side),
            Bookmark => SftpAction::TogglePopover(crate::chrome::sftp::state::SftpPopover::Bookmarks(side)),
            Encoding => SftpAction::TogglePopover(crate::chrome::sftp::state::SftpPopover::Encoding(side)),
            Locate => {
                if let Some((id, path)) = self.sidebar_location(cx) {
                    self.send_sidebar_terminal_path(id, path, TerminalPathAction::Locate, window, cx);
                }
                return;
            }
            CopyPath => SftpAction::CopyCurrentPath(side),
            Density => SftpAction::ToggleDensity(side),
            Go => return self.handle_side_panel_action(SidePanelAction::SftpGoToTerminalDirectory, window, cx),
            Follow => return self.handle_side_panel_action(SidePanelAction::SftpToggleTerminalDirectoryFollow, window, cx),
            Refresh => return self.handle_side_panel_action(SidePanelAction::SftpRefresh, window, cx),
            Upload => SftpAction::RequestUploadFiles { side, target_dir: tab.current_path.clone() },
            Download => {
                let paths = self.sftp_state.selected_paths(side);
                if paths.is_empty() { return; }
                SftpAction::RequestDownloadToLocal { side, paths }
            }
            Folder | File => SftpAction::OpenNewEntryModal { side, is_folder: tool == Folder, tree_directory: None },
            View => SftpAction::ToggleViewMode(side),
            Hidden => SftpAction::ToggleHiddenFiles(side),
            Filter => SftpAction::ToggleFilter(side),
            Name | Size => SftpAction::SortBy {
                side, field: if tool == Name { SftpSortField::Name } else { SftpSortField::Size },
            },
        };
        self.prepare_sftp_file_menu(&action, window, cx);
        self.handle_sidebar_browser_action(action, window, cx);
    }

    pub(super) fn handle_sidebar_browser_action(&mut self, action: SftpAction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.sidebar_files.active.clone() else {
            return;
        };
        if !self.sidebar_source_available(&id, cx) {
            return;
        }
        let Some(listing) = self.sidebar_files.tabs.get(&id).filter(|t| t.attached) else {
            return;
        };
        let key = listing.key.clone();
        let attempt = listing.attempt.clone();
        let side = SftpPaneSide::Sidebar;
        match &action {
            SftpAction::DropLocalPaths {
                directory, paths, ..
            } => {
                let paths = self.native_upload_paths(paths, cx);
                if paths.is_empty() {
                    return;
                }
                self.transfer_sftp_paths(
                    LOCAL_FS_KEY.into(),
                    key,
                    directory.clone(),
                    paths,
                    super::super::sftp_actions::FileTransferOrigin::Sidebar(id, attempt, Some(UploadSource::Files)),
                    cx,
                );
                return;
            }
            SftpAction::RequestUploadFiles { target_dir, .. }
            | SftpAction::RequestUploadFolder { target_dir, .. } => {
                self.sidebar_file_picker(
                    id,
                    attempt,
                    key,
                    Some((
                        target_dir.clone(),
                        matches!(action, SftpAction::RequestUploadFolder { .. }),
                    )),
                    vec![],
                    cx,
                );
                return;
            }
            SftpAction::RequestDownloadToLocal { paths, .. } => {
                self.sidebar_file_picker(id, attempt, key, None, paths.clone(), cx);
                return;
            }
            SftpAction::FileMenu {
                target, command, ..
            } => {
                self.sidebar_menu_command(&id, target, *command, window, cx);
                return;
            }
            SftpAction::ActivateEntry { name: raw, .. }
            | SftpAction::ActivateTreePath {
                entry_path: raw, ..
            } => {
                let path = if netcatty_sftp_core::path::absolute_entry(&listing.folder, raw) {
                    raw.clone()
                } else {
                    join_posix_path(&listing.folder, raw)
                };
                if self
                    .settings_runtime
                    .as_ref()
                    .is_some_and(|rt| rt.settings().sftp_double_click_behavior == "transfer")
                    && self
                        .sftp_state
                        .raw_entries(&key, &parent_posix_path(&path))
                        .iter()
                        .any(|e| {
                            Some(e.name.as_str()) == netcatty_sftp_core::path::path_leaf(&path)
                                && !e.is_navigable_dir()
                        })
                {
                    self.sidebar_file_picker(id, attempt, key, None, vec![path], cx);
                    return;
                }
            }
            SftpAction::ToggleHiddenFiles(_) => {
                // The file browser remembers this choice per pane.
                if let Some(t) = self.sftp_state.pane_mut(side).active_tab_mut() {
                    t.show_hidden = !t.show_hidden;
                }
                cx.notify();
                return;
            }
            _ => {}
        }
        // The Electron sidebar owns only its left pane, so the other-pane target is disconnected.
        if matches!(
            action,
            SftpAction::TransferSelectedToOpposite(_) | SftpAction::TransferEntryToOpposite { .. }
        ) {
            self.unavailable_sftp_copy_target(cx);
            return;
        }
        let focused_workbench_side = self.sftp_state.focused_side;
        self.handle_sftp_action(action, cx);
        self.sftp_state.focused_side = focused_workbench_side;
        self.sync_sidebar_selection(&id);
    }

    pub(in crate::shell) fn sync_sidebar_selection(&mut self, id: &str) {
        if let (Some(panel), Some(tab)) = (
            self.sidebar_files.tabs.get_mut(id),
            self.sftp_state.sidebar.tabs.iter().find(|tab| tab.id == id),
        ) {
            panel.state.selected_entry = tab.last_selected_name.clone().or_else(|| {
                tab.last_selected_tree_path
                    .as_deref()
                    .and_then(|p| netcatty_sftp_core::path::path_leaf(p))
                    .map(str::to_owned)
            });
        }
        self.display_sidebar_file_state();
    }
    pub(super) fn sidebar_file_picker(
        &mut self,
        id: String,
        attempt: Weak<ScriptOutputBuffer>,
        key: String,
        upload: Option<(String, bool)>,
        sources: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let Some((dir, folders)) = upload else {
            let Some(tab) = self.sidebar_files.tabs.get(&id) else { return };
            self.request_sftp_download(
                SftpPaneSide::Sidebar, key, tab.label.clone(), &sources,
                super::super::sftp_actions::FileTransferOrigin::Sidebar(id, attempt, None), cx,
            );
            return;
        };
        self.sftp_state.active_popover = None;
        let options = Self::upload_picker_options(folders, cx);
        let prompt = cx.prompt_for_paths(options);
        let operation = self.sidebar_files.hold_for_operation(&key);
        cx.spawn(async move |this, cx| {
            let _operation = operation;
            let paths = match prompt.await {
                Ok(Ok(Some(paths))) if !paths.is_empty() => paths,
                Ok(Err(e)) => {
                    toast_error(e.to_string(), None);
                    return;
                }
                _ => return,
            };
            let _ = this.update(cx, |s, cx| {
                let live = s
                    .workspace_controller
                    .sessions
                    .get_script_output_buffer(&id)
                    .is_some_and(|live| Weak::ptr_eq(&attempt, &Arc::downgrade(&live)))
                    && s.sidebar_source_available(&id, cx);
                if !live {
                    toast_error(
                        "The terminal connection changed before the file was selected.",
                        None,
                    );
                    return;
                }
                let origin = super::super::sftp_actions::FileTransferOrigin::Sidebar(id, attempt, Some(if folders { UploadSource::Folder } else { UploadSource::Files }));
                let paths = s.picked_upload_paths(&paths, folders, cx);
                if paths.is_empty() {
                    return;
                }
                s.transfer_sftp_paths(
                    LOCAL_FS_KEY.into(),
                    key,
                    dir,
                    paths,
                    origin,
                    cx,
                );
            });
        })
        .detach();
        cx.notify();
    }
    pub(in crate::shell) fn remote_editor_label(&self) -> &'static str {
        crate::external_editor::selected_label(self.settings_runtime.as_ref().and_then(|rt|rt.settings().extras.get("externalEditor")))
    }
    pub(in crate::shell) fn open_remote_editor_for_entry(&self, key:&str, path:&str, directory:bool,cx:&mut Context<Self>) {
        let Some(connection)=self.sftp_controller.session(key).ok().and_then(|fs|fs.ssh_connection()) else {
            toast_error("The remote file connection has ended.", Some("SFTP".into())); return;
        };
        let host_id = self
            .sidebar_files
            .tabs
            .values()
            .find(|t| t.key == key)
            .map(|t| t.host_id.clone())
            .or_else(|| {
                self.sftp_state
                    .left
                    .tabs
                    .iter()
                    .chain(self.sftp_state.right.tabs.iter())
                    .find(|t| t.fs_key == key)
                    .and_then(|t| t.host_id.clone())
            });
        let config=self.settings_runtime.as_ref().and_then(|rt|rt.settings().extras.get("externalEditor")).cloned();
        let path=path.to_owned();
        let runtime=TokioRuntime::handle(cx);
        cx.spawn(async move |_,cx|{
            let result=runtime.spawn_blocking(move||{
                anyhow::ensure!(!*connection.subscribe_disconnect().borrow(),"The remote file connection has ended.");
                remote_editor::launch_connected(config.as_ref(), &connection, host_id.as_deref(), &path, directory)
            }).await;
            let error=match result {Ok(Ok(()))=>return, Ok(Err(error))=>error.to_string(),Err(error)=>error.to_string()};
            cx.update(|_|{toast_error(error,Some("SFTP".into()));});
        }).detach();
    }

    pub(super) fn send_sidebar_terminal_path(
        &self,
        id: &str,
        target: &str,
        action: TerminalPathAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let change_dir = action != TerminalPathAction::Insert;
        let Some(generation) = self.workspace_controller.sessions.session_generation(id) else {
            return;
        };
        let Some(browser) = self.sftp_state.sidebar.active_tab().filter(|tab| tab.id == id) else {
            return;
        };
        // Never queue a paste from a password prompt. Inserting a quoted path
        // can extend a draft, but submitting cd requires an idle prompt.
        let Some(terminal) = self.workspace_controller.sessions.get_session(id) else {
            return;
        };
        let session = terminal.read(cx);
        if session.engine.is_sensitive_input() || (change_dir && !session.ready_for_context_command()) {
            return;
        }
        let connection = browser.clipboard_connection;
        let owner = cx.weak_entity();
        let id = id.to_owned();
        let target = target.to_owned();
        // Let the menu restore its previous focus before a successful write
        // hands keyboard input back to the terminal that received the path.
        window.defer(cx, move |window, cx| {
            let Some(owner) = owner.upgrade() else {
                return;
            };
            let shell = owner.read(cx);
            let sessions = &shell.workspace_controller.sessions;
            // A toolbar click also depends on the confirmed breadcrumb and
            // current shell. The context menu may instead target a child.
            let current = if action == TerminalPathAction::Locate {
                shell.sidebar_location(cx) == Some((id.as_str(), target.as_str()))
            } else {
                shell.sidebar_terminal_path_owner(cx) == Some(id.as_str())
            };
            if !current
                || sessions.session_generation(&id) != Some(generation)
                || !shell.sftp_state.sidebar.active_tab().is_some_and(|tab|
                    tab.id == id && tab.clipboard_connection == connection)
            {
                return;
            }
            if let Some(terminal) = sessions.get_session(&id) {
                let outcome = terminal.update(cx, |terminal, cx| {
                    terminal.send_file_path(&target, change_dir, cx)
                });
                if outcome == netcatty_terminal::engine::FilePathOutcome::Sent {
                    let shell = owner.read(cx);
                    if let Some(pane) = shell.workspace_controller.get_workspace(&shell.active_tab_id)
                        .and_then(|ws| ws.read(cx).panes.get(&id).cloned())
                    {
                        let focus = pane.read(cx).focus_handle.clone();
                        focus.focus(window, cx);
                    }
                } else if outcome == netcatty_terminal::engine::FilePathOutcome::UnsafeDraft {
                    let msg = crate::chrome::i18n::Messages::current(cx);
                    crate::chrome::overlays::toast_warning(
                        msg.text("sftp.terminal.insertBlockedUnsafeQuote"),
                        Some("SFTP".into()),
                    );
                }
            }
        });
    }

    pub(super) fn sidebar_menu_command(
        &mut self,
        id: &str,
        target: &str,
        command: crate::chrome::sftp::state::FileMenuCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::chrome::sftp::state::FileMenuCommand::*;
        let side = SftpPaneSide::Sidebar;
        self.sftp_state.active_popover = None;
        if matches!(command, InsertPath | ChangeTerminalDir)
            && (!self.sidebar_files.tabs.get(id).is_some_and(|t| t.allow_terminal_paths)
                || crate::chrome::sftp::transfer_center::has_unsafe_terminal_control_chars(target))
        {
            cx.notify();
            return;
        }
        let Some(tab) = self.sftp_state.sidebar.active_tab().filter(|t| t.id == id) else {
            return;
        };
        let parent = parent_posix_path(target);
        if command == ChangeTerminalDir && tab.current_path == target {
            self.send_sidebar_terminal_path(id, target, TerminalPathAction::ChangeDirectory, window, cx);
            cx.notify();
            return;
        }
        if matches!(command, InsertPath | ChangeTerminalDir) {
            let valid = self.sftp_state.raw_entries(&tab.fs_key, &parent).iter().any(|entry| {
                Some(entry.name.as_str()) == netcatty_sftp_core::path::path_leaf(target)
                    && (command == InsertPath || entry.is_navigable_dir())
            });
            if valid {
                let action = if command == ChangeTerminalDir {
                    TerminalPathAction::ChangeDirectory
                } else {
                    TerminalPathAction::Insert
                };
                self.send_sidebar_terminal_path(id, target, action, window, cx);
            }
        } else {
            // Recheck the live entry using the same rules as the dual-pane menu.
            self.handle_sftp_file_action(
                &SftpAction::FileMenu { side, target: target.into(), command },
                cx,
            );
        }
        cx.notify();
    }
}
