use super::*;
use crate::chrome::sftp::state::{SftpTransferDirection, SftpTransferItem, SftpTransferStatus};
use crate::runtime::terminal_runtime::{opening_identity, TerminalSessionManager};
use netcatty_terminal::{SessionStatus, TerminalSessionEntity};
use netcatty_transport::SshConnectConfig;

pub(super) struct Navigation {
    pub(super) host_id: String,
    pub(super) path: Option<String>,
}

impl Navigation {
    pub(super) fn path_for(&self, host: &str) -> Option<&str> {
        self.path.as_deref().filter(|path| !path.is_empty() && self.host_id == host)
    }
}

pub(super) fn exact_remote_browser(
    browser: &crate::chrome::sftp::state::SftpTabState,
    host: &str,
    key: &str,
) -> bool {
    !key.is_empty() && key != LOCAL_FS_KEY && !browser.is_local
        && browser.connection_status == crate::chrome::sftp::state::ConnectionStatus::Connected
        && browser.host_id.as_deref() == Some(host)
        && browser.fs_key == key
}

impl Listing {
    // The caller has matched the launch attempt and selected endpoint. A tab
    // id and filesystem key can survive a reconnect, so dedupe on the live
    // channel itself. Leave the request intact until its browser is ready.
    pub(super) fn take_initial_location(
        &mut self,
        browser: Option<&crate::chrome::sftp::state::SftpTabState>,
        target: Option<&mut Navigation>,
    ) -> Option<String> {
        let target = target?;
        let browser = browser?;
        let channel = self.remote_channel.as_ref()?;
        if !self.attached || self.selected_endpoint.host_id != self.host_id
            || !exact_remote_browser(browser, &self.host_id, &self.key)
        {
            return None;
        }
        target.path_for(&self.host_id)?;
        let path = target.path.take()?;
        if self.last_location.as_ref().is_some_and(|(previous, applied)| {
            Weak::ptr_eq(previous, channel) && *applied == path
        }) {
            return None;
        }
        self.last_location = Some((channel.clone(), path.clone()));
        self.initial_follow_requested = true;
        self.initial_follow_ready = false;
        self.pending_live_target = None;
        self.pending_follow_probe = None;
        self.follow_sync_generation = self.follow_sync_generation.wrapping_add(1);
        Some(path)
    }
}

struct SshDropOrigin {
    mount: u64,
    launch: [u8; 32],
    endpoint: String,
}

pub(super) struct PendingDrop {
    ssh_origin: Option<SshDropOrigin>,
    pub(super) owner: String,
    pub(super) host_id: String,
    pub(super) key: String,
    pub(super) attempt: Weak<ScriptOutputBuffer>,
    pub(super) connection: Option<Weak<netcatty_transport::ssh::SshClientConnection>>,
    pub(super) directory: String,
    pub(super) paths: Vec<String>,
    pub(super) options: netcatty_transport::sftp::SftpOpenOptions,
    confirmed: bool,
    revealed: bool,
}

/// Single-channel SSH, Mosh and ET can need a fresh login. A Vault edit while
/// waiting for focus must not redirect the files to a different account or hop.
pub(super) fn matches_dedicated_drop_route(
    origin: &TerminalLaunchSpec,
    requested: &SshConnectConfig,
) -> bool {
    fn same_route(source: &SshConnectConfig, target: &SshConnectConfig) -> bool {
        source.hostname.eq_ignore_ascii_case(&target.hostname)
            && source.port == target.port
            && source.username == target.username
            && source.vault_host_id == target.vault_host_id
            && source.proxy == target.proxy
            && source.jump_chain.len() == target.jump_chain.len()
            && source.jump_chain.iter().zip(&target.jump_chain)
                .all(|(left, right)| same_route(left, right))
    }

    if !matches!(origin, TerminalLaunchSpec::Ssh(_) | TerminalLaunchSpec::Mosh(_) | TerminalLaunchSpec::EternalTerminal(_)) {
        return false;
    }
    // The embedded SSH config includes session login overrides and ET's
    // SSH port, which can differ from its interactive transport port.
    if let Some(ssh) = origin.ssh_config() {
        return same_route(ssh, requested);
    }
    requested.proxy.is_none() && requested.jump_chain.is_empty()
        && origin.network_target().is_some_and(|source| {
            source.hostname.eq_ignore_ascii_case(&requested.hostname)
                && source.username == requested.username
                && source.port == Some(requested.port)
        })
}

impl PendingDrop {
    fn matches_or_rebinds(
        &mut self,
        id: &str,
        session: &TerminalSessionEntity,
        attempt: Option<&Weak<ScriptOutputBuffer>>,
        sessions: &TerminalSessionManager,
    ) -> bool {
        if session.host_id.as_deref() != Some(self.host_id.as_str()) {
            return false;
        }
        let Some(live) = attempt else { return false };
        let same_attempt = Weak::ptr_eq(live, &self.attempt);
        // Approval belongs to this login only, even on an identical reconnect.
        if self.confirmed && (!same_attempt || session.status != SessionStatus::Connected) {
            return false;
        }
        let Some(origin) = &self.ssh_origin else {
            return same_attempt
                && matches!(session.status, SessionStatus::Connecting | SessionStatus::Reconnecting | SessionStatus::Connected)
                && sessions.session_launch_spec(id)
                    .is_some_and(|spec| spec.protocol_badge() == session.protocol);
        };
        if session.protocol != "ssh" || sessions.mount_sequence(id) != Some(origin.mount) {
            return false;
        }
        if session.status != SessionStatus::Connected {
            // Manual reconnect has no retry notice. Keep the drop bound to
            // this mount and verify the authenticated route before resuming.
            // A failed channel open can arrive before the retry replaces the output
            // buffer. Invalidate its key immediately so it cannot pop the queue.
            if self.connection.take().is_some() {
                let Some((prefix, _)) = self.key.rsplit_once("#drop=") else { return false };
                self.key = format!("{prefix}#drop={}", uuid::Uuid::new_v4());
            }
            return true;
        }
        let Some(remote) = sessions.get_ssh_connection(id) else { return false };
        if same_attempt && self.connection.is_some() {
            return self.connection.as_ref().is_some_and(|old| old.ptr_eq(&Arc::downgrade(&remote)));
        }
        // An in-place reconnect keeps the pane but replaces its transport.
        // Only rebind to the original route and authenticated user.
        if sessions.session_launch_spec(id).and_then(opening_identity) != Some(origin.launch)
            || remote.endpoint_fingerprint() != origin.endpoint
        {
            return false;
        }
        let Some((prefix, _)) = self.key.rsplit_once("#drop=") else { return false };
        self.key = format!("{prefix}#drop={}", uuid::Uuid::new_v4());
        self.attempt = live.clone();
        self.connection = Some(Arc::downgrade(&remote));
        true
    }
}

impl NetcattyShell {
    pub(in crate::shell) fn queue_terminal_drop(
        &mut self,
        id: &str,
        host: &HostEntry,
        attempt: &Arc<ScriptOutputBuffer>,
        connection: Option<Weak<netcatty_transport::ssh::SshClientConnection>>,
        directory: String,
        paths: Vec<String>,
        options: netcatty_transport::sftp::SftpOpenOptions,
        confirmed: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(owner) = self.workspace_controller.workspace_for_session(id, cx) else {
            return false;
        };
        if self.terminal_popups.is_moved_tab(owner) {
            return false;
        }
        let sessions = &self.workspace_controller.sessions;
        let ssh_origin = if let Some(spec @ TerminalLaunchSpec::Ssh(_)) = sessions.session_launch_spec(id) {
            let Some(remote) = connection.as_ref().and_then(Weak::upgrade) else { return false };
            let Some(mount) = sessions.mount_sequence(id) else { return false };
            let Some(launch) = opening_identity(spec) else { return false };
            Some(SshDropOrigin {
                mount,
                launch,
                endpoint: remote.endpoint_fingerprint().to_owned(),
            })
        } else {
            None
        };
        let key = format!("{}#sidebar={id}#drop={}", self.sftp_endpoint_key(host), uuid::Uuid::new_v4());
        self.sidebar_files.pending_drops.entry(id.to_owned()).or_default().push_back(PendingDrop {
            ssh_origin,
            owner: owner.to_owned(),
            host_id: host.id.clone(),
            key,
            attempt: Arc::downgrade(attempt),
            connection,
            directory,
            paths,
            options,
            confirmed,
            revealed: false,
        });
        self.sync_sidebar_files(cx);
        cx.notify();
        true
    }

    pub(super) fn sync_pending_terminal_drops(&mut self, cx: &mut Context<Self>) {
        if self.side_panel_state.active_tab_id != self.active_tab_id {
            return;
        }
        let active_source = self.sidebar_terminal_id(cx);
        let active_tab = &self.active_tab_id;
        let workspace = &self.workspace_controller;
        let popups = &self.terminal_popups;
        let sessions = &workspace.sessions;
        let side_open = self.side_panel_state.open && self.side_panel_state.has_tool(SidePanelTool::Sftp);
        let navigation = &self.sidebar_files.transfer_targets;
        let mut cancelled = false;
        self.sidebar_files.pending_drops.retain(|id, drops| {
            let attempt = sessions.get_script_output_buffer(id).as_ref().map(Arc::downgrade);
            let terminal = sessions.get_session(id);
            let terminal = terminal.as_ref().map(|terminal| terminal.read(cx));
            let owner = workspace.workspace_for_session(id, cx);
            drops.retain_mut(|drop| {
                // A merge or detach changes the tab, not the terminal or its
                // authenticated upload. Wait for that same pane to be focused
                // again before revealing the queue in its new workspace.
                if let Some(owner) = owner.filter(|owner| *owner != drop.owner) {
                    drop.owner = owner.to_owned();
                    drop.revealed = false;
                }
                let target_changed = navigation.get(id).is_some_and(|target| target.host_id != drop.host_id);
                let cancelled_here = drop.revealed && &drop.owner == active_tab
                    && (!side_open || active_source.as_ref().is_some_and(|source| source != id) || target_changed);
                // The terminal can be retargeted without replacing its output buffer.
                // A queued upload must never reopen the previous host as a dedicated route.
                let valid = owner == Some(drop.owner.as_str()) && !popups.is_moved_tab(&drop.owner)
                    && terminal.is_some_and(|session| drop.matches_or_rebinds(id, session, attempt.as_ref(), sessions));
                cancelled |= cancelled_here || !valid;
                valid && !cancelled_here
            });
            !drops.is_empty()
        });
        if cancelled {
            self.report_terminal_drop_cancelled(cx);
        }
        if let Some(id) = active_source {
            let Some(drops) = self.sidebar_files.pending_drops.get_mut(&id) else { return; };
            if drops.iter().all(|drop| !drop.revealed) {
                self.sidebar_files.transfer_targets.remove(&id);
            }
            if !side_open {
                self.side_panel_state.open_tool(SidePanelTool::Sftp);
            }
            for drop in drops {
                drop.revealed = true;
            }
        }
    }

    pub(super) fn start_ready_terminal_drop(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        if self.active_tab_id != self.side_panel_state.active_tab_id
            || self.sidebar_terminal_id(cx).as_deref() != Some(id)
            || !self.side_panel_state.open || !self.side_panel_state.has_tool(SidePanelTool::Sftp)
        {
            return false;
        }
        let Some(drops) = self.sidebar_files.pending_drops.get_mut(id) else { return false; };
        let Some(drop) = drops.front() else { return false; };
        if drop.owner != self.side_panel_state.active_tab_id
            || !self.workspace_controller.sessions.get_session(id).is_some_and(|session| {
                session.read(cx).status == SessionStatus::Connected
            })
            || !self.sidebar_files.tabs.get(id).is_some_and(|tab| {
                tab.attached && tab.key == drop.key && tab.host_id == drop.host_id
                    && tab.selected_endpoint.host_id == drop.host_id
                    && Weak::ptr_eq(&tab.attempt, &drop.attempt)
                    && tab.remote_channel.is_some() && tab.has_current_channel(&self.sftp_controller)
            })
        {
            return false;
        }
        let drop = drops.pop_front().expect("pending terminal drop");
        // A completed channel alone does not identify a surviving destination.
        if !self.sftp_state.sidebar.tabs.iter().any(|browser| {
            browser.id == id && exact_remote_browser(browser, &drop.host_id, &drop.key)
        }) {
            self.report_terminal_drop_cancelled(cx);
            return false;
        }
        self.list_sidebar_directory(id, drop.directory.clone(), cx);
        self.transfer_sftp_paths(LOCAL_FS_KEY.into(), drop.key, drop.directory, drop.paths,
            super::super::sftp_actions::FileTransferOrigin::Sidebar(id.to_owned(), drop.attempt, Some(super::super::sftp_actions::UploadSource::TerminalDrop)), cx);
        true
    }

    pub(in crate::shell) fn resume_pending_terminal_drops(&mut self, cx: &mut Context<Self>) {
        if !self.sidebar_files.pending_drops.is_empty() {
            self.sync_sidebar_files(cx);
        }
    }

    pub(super) fn report_terminal_drop_cancelled(&self, cx: &App) {
        let messages = crate::chrome::i18n::Messages::current(cx);
        toast_error(messages.text("terminal.dragDrop.uploadCancelled"), Some("SFTP".into()));
    }

    pub(in crate::shell) fn open_transfer_target(&mut self, id: &str, cx: &mut Context<Self>) {
        self.navigate_transfer(id, false, cx);
    }

    pub(in crate::shell) fn open_transfer_resume_target(&mut self, id: &str, cx: &mut Context<Self>) {
        self.navigate_transfer(id, true, cx);
    }

    fn transfer_terminal(&self, cx: &App) -> Option<String> {
        self.sidebar_terminal_source(cx)
            .filter(|(tab, _)| transfer_terminal_tab(tab))
            .map(|(_, session)| session)
    }

    fn navigate_transfer(&mut self, id: &str, resume: bool, cx: &mut Context<Self>) {
        if self.app_locked { return; }
        let Some(item) = self.sftp_state.transfers.iter().find(|t| t.id == id) else {
            return;
        };
        if resume && matches!(item.status, SftpTransferStatus::Cancelled | SftpTransferStatus::Completed) {
            return;
        }
        let open_error = crate::chrome::i18n::Messages::current(cx)
            .text("sftp.transfers.openTargetFolderError");
        let (host_id, needle, dir, fallback) = match transfer_route(item, resume) {
            TransferRoute::Local(dir) => return self.open_transfer_directory(dir, cx),
            TransferRoute::LocalPanel => {
                if self.transfer_terminal(cx).is_some() {
                    self.side_panel_state.open_tool(SidePanelTool::Sftp);
                    self.sync_sidebar_files(cx);
                    cx.notify();
                }
                return;
            }
            TransferRoute::Remote { id, label, dir, fallback } => (id, label, dir, fallback),
        };
        let hosts = self.all_hosts_flat();
        let mut live = self.sidebar_files.tabs.iter()
            .filter(|(_, t)| t.attached && t.key != LOCAL_FS_KEY)
            .collect::<Vec<_>>();
        // Prefer the current tab. Hash map iteration order must not select
        // a different server each time a historical upload is opened.
        live.sort_by_key(|(id, _)| (
            Some(*id) != self.sidebar_files.active.as_ref(),
            self.tab_order.iter().position(|tab| tab == *id).unwrap_or(usize::MAX),
            id.as_str(),
        ));
        let host = pick_transfer_host(
            host_id, needle,
            hosts.iter().map(|h| (h.id.as_str(), h.label.as_str(), h.hostname.as_str())),
            live.iter().map(|(_, t)| (t.host_id.as_str(), t.label.as_str(), t.selected_endpoint.target.hostname.as_str())),
            fallback,
        ).map(str::to_owned);
        let Some(host_id) = host else {
            if !resume { toast_error(open_error, Some("SFTP".into())); }
            return;
        };
        if self.transfer_terminal(cx).is_none() {
            self.activate_vault_host_protocol(host_id.clone(), HostProtocol::Ssh, cx);
        }
        let Some(session) = self.transfer_terminal(cx) else {
            toast_error(open_error, Some("SFTP".into()));
            return;
        };
        self.sidebar_files.transfer_targets.insert(
            session,
            Navigation {
                host_id,
                path: Some(dir),
            },
        );
        self.side_panel_state.open_tool(SidePanelTool::Sftp);
        self.sync_sidebar_files(cx);
        cx.notify();
    }
}

fn transfer_terminal_tab(id: &str) -> bool {
    !matches!(id, "" | "vault" | "sftp") && !id.starts_with("editor:")
}

#[derive(Debug, PartialEq, Eq)]
enum TransferRoute<'a> {
    Local(String),
    LocalPanel,
    Remote { id: Option<&'a str>, label: &'a str, dir: String, fallback: bool },
}

fn transfer_route(item: &SftpTransferItem, resume: bool) -> TransferRoute<'_> {
    use SftpTransferDirection::*;
    let folder = |path| transfer_destination_folder(path, item.details.is_directory);
    let target = item.details.target_host_id.as_deref().filter(|id| !id.is_empty());
    // Local panes can have UUID connection ids. Route by direction and host metadata.
    match (resume, item.direction) {
        (true, LocalCopy) => TransferRoute::LocalPanel,
        (true, Download | RemoteToRemote) => TransferRoute::Remote {
            id: item.details.source_host_id.as_deref(),
            label: &item.source_label,
            dir: folder(&item.source_path),
            fallback: false,
        },
        (false, Download | LocalCopy) if target.is_none() => TransferRoute::Local(folder(&item.target_path)),
        _ => TransferRoute::Remote {
            id: target,
            label: &item.target_label,
            dir: folder(&item.target_path),
            fallback: !resume && item.direction == Upload,
        },
    }
}

fn transfer_destination_folder(path: &str, directory: bool) -> String {
    if directory || path.ends_with(['/', '\\']) {
        return path.to_owned();
    }
    if path.is_empty() { return "/".into(); }
    if netcatty_sftp_core::path::windows_path(path) {
        return netcatty_sftp_core::path::parent_posix_path(path);
    }
    match path.rsplit_once(['/', '\\']) {
        Some(("", _)) => "/".into(),
        Some((parent, _)) => parent.into(),
        None => path.into(),
    }
}

type HostRef<'a> = (&'a str, &'a str, &'a str);

fn pick_transfer_host<'a>(
    id: Option<&str>,
    name: &str,
    vault: impl Iterator<Item = HostRef<'a>> + Clone,
    live: impl Iterator<Item = HostRef<'a>> + Clone,
    allow_upload_fallback: bool,
) -> Option<&'a str> {
    let name = name.trim().to_lowercase();
    let matches_id = |host: &HostRef<'a>| !host.0.is_empty() && Some(host.0) == id;
    let matches_label = |host: &HostRef<'a>| {
        !name.is_empty() && name != "local"
            && (host.1.trim().to_lowercase() == name || host.2.trim().to_lowercase() == name)
    };
    vault.clone().find(matches_id)
        .or_else(|| vault.clone().find(matches_label))
        .or_else(|| live.clone().find(matches_id))
        .or_else(|| live.clone().find(matches_label))
        .or_else(|| live.clone().find(|h| allow_upload_fallback && !h.0.is_empty() && h.0 != LOCAL_FS_KEY))
        .map(|host| host.0)
}

#[cfg(test)]
mod tests {
    use super::{matches_dedicated_drop_route, pick_transfer_host, transfer_destination_folder,
        SshConnectConfig, TerminalLaunchSpec};

    #[test]
    fn transfer_navigation_checks_terminal_scope() {
        for id in ["", "vault", "sftp", "editor:1"] {
            assert!(!super::transfer_terminal_tab(id));
        }
        for id in ["session:1", "workspace:1"] {
            assert!(super::transfer_terminal_tab(id));
        }
    }

    #[test]
    fn transfer_navigation_uses_remote_source_for_resume_and_never_guesses_upload_on_resume() {
        use super::{transfer_route, SftpTransferDirection::*, SftpTransferItem, SftpTransferStatus, TransferRoute::*};
        let mut row = SftpTransferItem {
            id: "task".into(), file_name: "a".into(), source_path: "/src/a".into(),
            target_path: "/dst/a".into(), source_label: "Origin".into(), target_label: "Local".into(),
            direction: Download, status: SftpTransferStatus::Interrupted, total_bytes: 1,
            transferred_bytes: 0, speed_bytes_per_sec: 0, details: Default::default(), error: None,
        };
        row.details.source_host_id = Some("one".into());
        row.details.target_connection_id = Some("123e4567-e89b-12d3-a456-426614174000".into());
        let source = Remote { id: Some("one"), label: "Origin", dir: "/src".into(), fallback: false };
        assert_eq!(transfer_route(&row, false), Local("/dst".into()));
        assert_eq!(transfer_route(&row, true), source);
        row.direction = RemoteToRemote;
        row.target_label = "Destination".into();
        row.details.target_host_id = Some("two".into());
        assert_eq!(transfer_route(&row, true), source);
        assert_eq!(transfer_route(&row, false), Remote {
            id: Some("two"), label: "Destination", dir: "/dst".into(), fallback: false,
        });
        row.details.target_host_id = None;
        row.direction = Upload;
        row.details.is_directory = true;
        for resume in [true, false] {
            assert_eq!(transfer_route(&row, resume), Remote {
                id: None, label: "Destination", dir: "/dst/a".into(), fallback: !resume,
            });
        }
        row.direction = LocalCopy;
        assert_eq!(transfer_route(&row, true), LocalPanel);
        assert_eq!(transfer_route(&row, false), Local("/dst/a".into()));
        assert_eq!(transfer_destination_folder("", false), "/");
    }

    #[test]
    fn dedicated_drop_checks_ssh_route_even_when_terminal_and_host_ids_stay_the_same() {
        let gateway = SshConnectConfig {
            hostname: "jump.example".into(),
            username: "jump".into(),
            port: 2222,
            ..Default::default()
        };
        for mut spec in [
            TerminalLaunchSpec::Ssh(SshConnectConfig {
                hostname: "node.example".into(),
                username: "dev".into(),
                port: 2201,
                single_channel_ssh: true,
                ..Default::default()
            }),
            TerminalLaunchSpec::mosh_target("pane".into(), "node.example".into(), "dev".into(), 2201),
            TerminalLaunchSpec::et_target("node.example".into(), "dev".into(), 2201),
        ] {
            let config = match &mut spec {
                TerminalLaunchSpec::Ssh(ssh) => ssh,
                TerminalLaunchSpec::Mosh(mosh) => mosh.ssh.as_deref_mut().unwrap(),
                TerminalLaunchSpec::EternalTerminal(et) => {
                    et.et_port = 2022;
                    et.ssh.as_deref_mut().unwrap()
                }
                _ => unreachable!(),
            };
            config.vault_host_id = Some("same-host".into());
            config.jump_chain.push(gateway.clone());
            let mut request = config.clone();
            request.session_id = "fresh-sftp".into();
            assert!(matches_dedicated_drop_route(&spec, &request));
            request.vault_host_id = Some("different-host".into());
            assert!(!matches_dedicated_drop_route(&spec, &request));
            request.vault_host_id = Some("same-host".into());
            request.port = 2022;
            assert!(!matches_dedicated_drop_route(&spec, &request));
            request.port = 2201;
            request.username.push('x');
            assert!(!matches_dedicated_drop_route(&spec, &request));
            request.username.pop();
            request.hostname.push('x');
            assert!(!matches_dedicated_drop_route(&spec, &request));
            request.hostname.pop();
            request.jump_chain[0].username.push('x');
            assert!(!matches_dedicated_drop_route(&spec, &request));
            request.jump_chain.clear();
            assert!(!matches_dedicated_drop_route(&spec, &request));
        }
    }

    #[test]
    fn transfer_navigation_prefers_ids_before_duplicate_live_labels() {
        let hosts = [("first", "Zone", " ÉTÉ "), ("second", "Zone", "other")];
        let pick = |id, label: &str, fallback| {
            pick_transfer_host(id, label, std::iter::empty(), hosts.into_iter(), fallback)
        };
        assert_eq!(pick(Some("second"), "Zone", true), Some("second"));
        assert_eq!(pick(None, " été ", false), Some("first"));
        assert_eq!(pick(None, "local", false), None);
        assert_eq!(pick(None, "", true), Some("first"));
        let saved = [("saved", " zone ", "")];
        assert_eq!(pick_transfer_host(Some("second"), "ZONE", saved.into_iter(), hosts.into_iter(), true), Some("saved"));
        let local = [("local", "Local", "")];
        assert_eq!(pick_transfer_host(None, "Local", std::iter::empty(), local.into_iter(), true), None);
    }

    #[test]
    fn transfer_navigation_uses_the_containing_directory_for_relative_files() {
        for (path, parent) in [("logs/a.txt", "logs"), ("abc", "abc"), ("/a", "/"),
            (r"dir\name", "dir"), ("/one/two/", "/one/two/"), (r"C:\logs\name", r"C:\logs")] {
            assert_eq!(transfer_destination_folder(path, false), parent);
            assert_eq!(transfer_destination_folder(path, true), path);
        }
    }
}
