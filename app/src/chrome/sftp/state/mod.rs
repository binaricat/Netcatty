//! State model, pure domain helpers, virtual filesystem seed, and action
//! reducer for the dual-pane SFTP workspace (`SftpView.tsx` parity).

#![allow(dead_code)]

use std::cell::Cell;
use std::sync::Arc;
use std::collections::{BTreeMap, HashMap, HashSet};

#[cfg(test)]
pub use netcatty_sftp_core::path::breadcrumb_segments;
pub use netcatty_sftp_core::path::{
    absolute_sftp_path, compute_conflict_rename, duplicate_transfer_name,
    absolute_entry, join_posix_path, pane_path, pane_root, parent_posix_path, path_leaf, path_separator,
};
use crate::chrome::sftp::interactions::{
    SamePanePasteResolution, SftpClipboardEntry, SftpClipboardOp,
    SftpClipboardState, create_sftp_bookmark, new_bookmark_id,
    move_sftp_bookmark, rename_sftp_bookmark,
    resolve_same_pane_paste_action,
};
use crate::chrome::sftp::transfer_center::{
    PersistedTransferTask, SftpConflictExistingType, SftpTransferCenter, TransferDestinationRef,
    TransferTaskStatus, assert_sftp_file_fits_builtin_editor, can_replace_sftp_conflict,
    find_active_path_conflict, get_sftp_conflict_type_key, path_conflict_message,
};
use crate::model::HostEntry;


/// Match JavaScript trim(). A pasted BOM is whitespace, NEL is a literal.
pub(super) fn search_term(value: &str) -> String {
    value
        .trim_matches(|ch: char| ch == '\u{feff}' || (ch.is_whitespace() && ch != '\u{85}'))
        .to_lowercase()
}

mod challenges;
pub(super) use challenges::Challenge;
mod display;
pub(crate) mod toolbar_layout;
mod pane_types;
mod entry_drafts;
mod clipboard;
mod transfer_modal_types;
mod transfer_targets;
pub(crate) use transfer_targets::QueueTarget;
mod actions;
mod workspace_queries;
mod listing_rows;
pub use listing_rows::ListedEntry;
mod workspace_apply_primary;
mod workspace_apply_secondary;
mod helpers;
mod browse_reconnect;

pub use pane_types::*;
pub use transfer_modal_types::*;
pub use actions::*;
pub use helpers::*;
#[allow(unused_imports)]
use self::{actions::*, helpers::*, pane_types::*, transfer_modal_types::*};

/// A window-close vote covers only the transfer roots visible at its start.
/// Manually paused and packed tasks belong to the vote, but never auto-resume.
#[derive(Debug, Clone)]
pub(crate) struct TransferCloseAttempt {
    pub id: uuid::Uuid,
    pub roots: HashSet<String>,
    pub resume: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct SftpWorkspaceState {
    pub default_show_hidden: bool,
    pub(crate) display: display::PaneDisplay,
    pub column_visibility: super::column_layout::SftpColumnVisibility,
    pub focused_side: SftpPaneSide,
    pub split_ratio: f32,
    pub magnified_side: Option<SftpPaneSide>,
    pub left: SftpPaneState,
    pub right: SftpPaneState,
    pub sidebar: SftpPaneState,
    pub transfers: Vec<SftpTransferItem>,
    pub(crate) transfer_refreshes: HashMap<String, (
        std::sync::Weak<dyn netcatty_transport::traits::SftpSession>,
        HashSet<String>,
    )>,
    pub transfer_center: SftpTransferCenter,
    pub transfer_queue_height: f32,
    pub transfer_queue_collapsed: bool,
    pub transfer_filter: SftpTransferFilter,
    pub(crate) close_pause: Option<TransferCloseAttempt>,
    /// Transfers the user paused; late progress events must not flip them back to active.
    pub user_paused: std::collections::HashSet<String>,
    pub(super) collapsed_transfer_parents: std::cell::RefCell<HashSet<String>>,
    pub(super) transfer_scroll: gpui_kit::ScrollHandle,
    pub(super) sidebar_transfer_scroll: gpui_kit::ScrollHandle,
    pub transfer_child_name_width: f32,
    pub active_popover: Option<SftpPopover>,
    pub file_menu_focus: Option<netcatty_ui::overlay::MenuFocus>,
    pub file_menu_scroll: gpui_kit::ScrollHandle,
    pub file_menu_position: gpui_kit::Point<gpui_kit::Pixels>,
    pub active_modal: Option<SftpModalState>,
    host_picker_queries: HashMap<(SftpPaneSide, HostPickerEntry), String>,
    pub host_picker_selected_index: Cell<usize>,
    pub host_picker_scroll: gpui_kit::ScrollHandle,
    pub host_picker_scrolled_to: Cell<usize>,
    pub host_picker_keyboard_nav: Cell<bool>,
    pub chmod_octal_input: String,
    /// Only this save may restore a failed permissions draft after Apply closed it.
    pub(crate) pending_chmod_save: Option<uuid::Uuid>,
    pub status_banner: Option<String>,
    pub bookmark_menu: BookmarkMenu,
    pub directories_first: bool,
    pub local_bookmarks: Vec<SftpBookmark>,
    pub global_bookmarks: Vec<SftpBookmark>,
    pub host_bookmarks: BTreeMap<String, Vec<SftpBookmark>>,
    pub clipboard: Option<SftpClipboardState>,
    live_conflicts: std::collections::VecDeque<PendingTransferConflict>,
    pub(super) credential_prompts: std::collections::VecDeque<Challenge<netcatty_transport::AuthPrompt>>,
    host_key_prompts: std::collections::VecDeque<Challenge<async_channel::Sender<netcatty_transport::types::HostKeyDecision>>>,
    typeahead: Option<(String,std::time::Instant,String)>,
    initial_local_connected: bool,
    next_seq: u64,
    pub browse_reconnect: super::reconnect_scheduler::SftpBrowseReconnectScheduler,
    /// Virtual filesystem directories keyed by `(fs_key, normalized_dir_path)`.
    fs_dirs: indexmap::IndexMap<(String, String), Arc<Vec<SftpFileEntry>>>,
    /// Virtual file contents keyed by `(fs_key, normalized_file_path)`.
    fs_contents: BTreeMap<(String, String), String>,
}

fn default_local_home_path() -> String {
    dirs::home_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/".to_string())
}

impl Default for SftpWorkspaceState {
    fn default() -> Self {
        Self::with_hidden_files(false)
    }
}


#[cfg(test)]
#[path = "state_tests.rs"]
mod state_tests;

#[cfg(test)]
mod preference_tests;
