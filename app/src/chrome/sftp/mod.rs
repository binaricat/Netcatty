//! Dual-pane SFTP workspace (`SftpView.tsx` + `SftpTransferQueue.tsx` parity).
//!
//! Layout:
//! - Top dual-pane split (`Left` / resizable divider / `Right`, plus single-pane magnification)
//! - Resizable bottom `SftpTransferQueue` with progress bars, speed readouts, and controls
//! - Centered modal dialogs (Chmod, Archive create/extract, Conflict, Move/Copy, New File/Folder, Rename)

pub mod column_layout;
pub mod connected_hosts;
pub mod credentials;
pub use netcatty_sftp_core::{follow_cwd, transfer_center};
pub(super) mod host_picker;
pub mod global_center;
pub mod interactions;
pub(crate) mod modals;
pub(crate) mod pane;
pub(crate) mod reconnect_scheduler;
pub(crate) mod sidebar_toolbar;
pub mod state;
pub(crate) mod shortcuts;
mod queue_children;
use queue_children::{TransferChildrenState, transfer_children_toggle};

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::InputEvent;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_forms::{NcInput, NcInputSize};
use netcatty_ui::prelude::{
    NcButton, NcButtonSize, NcButtonVariant,
    RADIUS_MD, UiTokens,
};

use crate::chrome::protocol_visuals::{AMBER_400, EMERALD_400, SKY_400};
use crate::chrome::sftp::modals::render_sftp_modal;
use crate::chrome::sftp::pane::render_sftp_pane;
use crate::chrome::sftp::state::{
    SFTP_TRANSFER_CHILD_NAME_MAX_W, SFTP_TRANSFER_CHILD_NAME_MIN_W, SftpTransferDirection,
    SftpTransferFilter, format_transfer_bytes,
};
use crate::model::HostEntry;
use crate::theme::{MONO_FONT_FAMILY, NetcattyTokens};
use crate::ui_bridge::{
    ResizeLayoutGlobal, ResizeTarget, SFTP_SPLIT_MAX_RATIO, SFTP_SPLIT_MIN_RATIO,
    SFTP_TRANSFER_MAX_H, SFTP_TRANSFER_MIN_H, UiInputRegistry, to_ui_tokens,
};

#[allow(unused_imports)]
pub use state::{
    ConnectionStatus as SftpConnectionStatus, OpenEditorRequest, SftpAction, SftpEncoding, SftpModalState, SftpPaneSide, SftpTransferItem,
    SftpTransferStatus, SftpWorkspaceState,
};

// ---------------------------------------------------------------------------
// Live `UiInputRegistry` + `NcInput` binding helper for SFTP panes & modals
// ---------------------------------------------------------------------------

use crate::ui_bridge::WindowState;


mod bound_input_and_split;
mod transfer_queue;

pub use bound_input_and_split::{compute_split_ratio_from_pointer, render_sftp_view};
pub(crate) use transfer_queue::{
    ARCHIVE_CLEANUP_WARNING, EXTRACTION_WARNING, INTERRUPTED_EXTRACTION, PUBLICATION_UNKNOWN,
    RETAINED_STAGE, UNKNOWN_EXTRACTION, UNPUBLISHED_STAGE, cancelled_stage_warning,
    publication_unknown, render_scoped_transfer_queue,
};
#[allow(unused_imports)]
use self::{bound_input_and_split::*, transfer_queue::*};

pub(crate) fn copy_path_with_feedback(
    path: &str,
    success: &'static str,
    failure: &'static str,
    cx: &mut App,
) {
    if path.is_empty() {
        return;
    }
    let messages = netcatty_ui::i18n::Messages::current(cx);
    if crate::chrome::clipboard::write_text(cx, path.to_owned()) {
        crate::chrome::overlays::toast_success(messages.text(success), Some("SFTP".into()));
    } else {
        crate::chrome::overlays::toast_error(messages.text(failure), Some("SFTP".into()));
    }
}

#[cfg(test)]
#[path = "sftp_mod_tests.rs"]
mod sftp_mod_tests;
