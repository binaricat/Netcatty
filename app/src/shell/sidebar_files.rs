//! Each terminal file sidebar follows its own terminal session and authenticated transport.
use super::*;
use crate::chrome::{
    sftp::state::{
        format_byte_size, join_posix_path, parent_posix_path, OpenEditorRequest, SftpFileEntry,
        LOCAL_FS_KEY,
    },
    side_panel::state::{SftpEntry, SftpPanelState},
};
use netcatty_transport::script_runner::ScriptOutputBuffer;
use netcatty_transport::{
    remote_desktop::DesktopRoute, sftp::open_sftp_or_scp, SftpFilenameEncoding,
};
use std::collections::VecDeque;
use std::sync::Weak;
mod path_memory;
mod retention;
mod mount;
mod split_focus;
mod remote_editor;
mod osc7337;
mod follow;
mod wsl;
mod locate;
mod encoding;
mod editor_channels;
mod health;
mod standalone;
mod transfer_target;

#[derive(Default)]
pub(super) struct SidebarFiles {
    mounts: mount::FilePanelMounts,
    editors: Vec<editor_channels::EditorChannel>,
    closed: HashMap<String, retention::ReopenState>,
    pending_login: Option<(gpui_kit::EntityId, Subscription)>,
    transfer_targets: HashMap<String, transfer_target::Navigation>,
    pending_drops: HashMap<String, VecDeque<transfer_target::PendingDrop>>,
    pub(super) active: Option<String>,
    pub(super) tabs: HashMap<String, Listing>,
}
impl SidebarFiles {
    pub(super) fn permits_shared_file_channel(&self, id: &str) -> bool {
        self.tabs.get(id).is_some_and(|listing| listing.allow_terminal_paths)
    }

    /// Hold this listing across async work, including transfer preflight before a
    /// transfer row, transport lease or external-editor watcher exists.
    pub(super) fn hold_for_operation(&self, key: &str) -> Option<Arc<()>> {
        self.tabs.values().find(|tab| tab.key == key && key != LOCAL_FS_KEY)
            .map(|tab| tab.operations.clone())
            .or_else(|| self.hold_editor_operation(key))
    }
}

/// The fields compared by Electron isSameSftpHostSelection. Capture them when the
/// sidebar selects its endpoint so subsequent edits cannot change the old identity.
#[derive(Clone, PartialEq, Eq)]
struct FilePanelEndpoint {
    host_id: String,
    protocol: String,
    target: netcatty_domain::models::settings::SessionNetworkTarget,
    identity_id: Option<String>,
    sudo: Option<bool>,
    file_protocol: netcatty_domain::models::SftpFileProtocol,
}

struct StandaloneOwner {
    workspace: String,
    mount: u64,
    terminal_host: Option<String>,
}

pub(super) struct Listing {
    // Record the source even before login succeeds, including route validation errors.
    opened_offline: bool,
    open_error: Option<String>,
    split_transport: Option<Weak<netcatty_transport::ssh::SshClientConnection>>,
    standalone: Option<StandaloneOwner>,
    paths: path_memory::EndpointPaths,
    selected_endpoint: FilePanelEndpoint,
    remote_channel: Option<Weak<dyn netcatty_transport::traits::SftpSession>>,
    last_location: Option<(Weak<dyn netcatty_transport::traits::SftpSession>, String)>,
    retention: retention::Retention,
    parked: bool,
    parked_encoding: Option<netcatty_transport::sftp::ParkedFilenameEncoding>,
    operations: Arc<()>,
    request: uuid::Uuid,
    attempt: Weak<ScriptOutputBuffer>,
    pub(super) key: String,
    pub(super) host_id: String,
    pub(super) label: String,
    folder: String,
    home_dir: Option<String>,
    wsl: Option<wsl::Wsl>,
    pinned_follow: Option<bool>,
    pending_split_home: bool,
    pending_live_target: Option<(u64, String)>,
    follow_sync_generation: u64,
    follow_last_cwd: Option<String>,
    follow_last_trusted: bool,
    handled_follow: Option<crate::chrome::sftp::follow_cwd::SftpFollowTerminalCwdBlock>,
    blocked_follow: Option<crate::chrome::sftp::follow_cwd::SftpFollowTerminalCwdBlock>,
    follow_loading: bool,
    initial_follow_requested: bool,
    // Interrupted or exhausted initial probes consume their slot. Do not
    // replay the pre-open cwd until a trusted report actually changes.
    initial_follow_ready: bool,
    pending_follow_probe: Option<uuid::Uuid>,
    rows: Arc<Vec<SftpFileEntry>>,
    state: SftpPanelState,
    attached: bool,
    same_terminal_host: bool,
    // Sending paths to the terminal or sharing its channel requires the same host.
    allow_terminal_paths: bool,
    // Reading a directory from the focused terminal can drive a different file host.
    accepts_terminal_cwd: bool,
    show_hidden: bool,
}
impl Listing {
    // A browser key may survive a reconnect or be registered to another channel.
    // A weak reference keeps channel ownership in the session registry.
    fn has_current_channel(&self, controller: &LiveSftpController) -> bool {
        if self.split_transport.as_ref().is_some_and(|origin| {
            !origin.upgrade().is_some_and(|ssh| !ssh.is_disconnected())
        }) {
            return false;
        }
        self.remote_channel.as_ref().is_none_or(|expected| {
            controller.session(&self.key).is_ok_and(|live| {
                Weak::ptr_eq(expected, &Arc::downgrade(&live))
                    && live.ssh_connection().is_none_or(|ssh| !ssh.is_disconnected())
            })
        })
    }

    fn apply_entries(&mut self, path: &str, entries: &Arc<Vec<SftpFileEntry>>, show_hidden: bool) {
        self.show_hidden = show_hidden;
        self.folder = path.into();
        self.state.cwd = path.into();
        self.rows = entries.clone();
        let mut visible: Vec<_> = entries.iter()
            .filter(|e| show_hidden || !e.is_hidden())
            .collect();
        visible.sort_by(|a, b| {
            b.is_navigable_dir()
                .cmp(&a.is_navigable_dir())
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        self.state.entries = visible.into_iter()
            .map(|e| SftpEntry {
                name: e.name.clone(),
                is_dir: e.is_navigable_dir(),
                size_label: if e.is_navigable_dir() {
                    String::new()
                } else {
                    format_byte_size(e.size)
                },
                permissions: e.permissions_symbolic(),
                modified: e.modified_label.clone(),
            })
            .collect();
        if self
            .state
            .selected_entry
            .as_ref()
            .is_some_and(|selected| !self.state.entries.iter().any(|e| &e.name == selected))
        {
            self.state.selected_entry = None;
        }
        self.state.status_notice = None;
    }
}

mod navigation;
mod operations;
mod transfers;

#[cfg(all(test, feature = "ui-tests"))]
#[path = "sidebar_files/sidebar_files_tests.rs"]
mod sidebar_files_tests;
#[cfg(all(test, feature = "ui-tests"))]
pub(super) use sidebar_files_tests::tests;

#[cfg(all(test, feature = "ui-tests"))]
mod command_cwd_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod connection_memory_tests;
