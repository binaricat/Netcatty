//! SFTP modal dialogs (`SftpPermissionsDialog.tsx`, `SftpCreateArchiveDialog.tsx`,
//! `SftpConflictDialog.tsx`, `SftpMoveToDialog.tsx`, `SftpPaneDialogs.tsx`).
//!
//! Uses `netcatty_ui::{NcDialog, NcButton, NcCheckbox, NcField}` and real editable
//! `Entity<InputState>` fields (`SftpBoundInput`) for every text/octal input.

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
mod clipboard_upload;
mod confirmation;
mod conflict;
mod dialog_focus;
mod host_key;
mod permissions;
mod move_directory;
use move_directory::render_move_copy_modal;
use netcatty_forms::NcInputSize;
use netcatty_ui::prelude::{
    NcButton, NcButtonSize, NcButtonVariant, NcCheckbox, NcDialog, NcField, RADIUS_MD,
    UiTokens,
};

use crate::chrome::sftp::SftpBoundInput;
use crate::chrome::sftp::state::{
    SftpAction, SftpArchiveFormat, SftpCredentialKind, SftpModalState, SftpWorkspaceState,
};
use crate::chrome::sftp::transfer_center::derive_delete_confirm_display;
use crate::theme::{MONO_FONT_FAMILY, NetcattyTokens};
use crate::ui_bridge::to_ui_tokens;


mod entry_modals;
mod confirm_and_transfer_modals;

pub use entry_modals::*;
pub use confirm_and_transfer_modals::*;
#[allow(unused_imports)]
use self::{entry_modals::*, confirm_and_transfer_modals::*};
