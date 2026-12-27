//! Vault Keychain subpage (`KeychainManager.tsx`, `KeyCard.tsx`, `IdentityCard.tsx`,
//! `GenerateStandardPanel.tsx`, `ImportKeyPanel.tsx`, `ViewKeyPanel.tsx`, `IdentityPanel.tsx`).
//!
//! Built on `netcatty_ui::prelude::*` + `crate::ui_bridge::{to_ui_tokens, UiInputRegistry}`:
//! - Unified `VaultPageHeader` (split `New Key` + `Import Certificate` + `New Identity` on left;
//!   real editable `NcInput` search + View Mode toggle on right)
//! - Stacked `Keys` (SSH keys + certificates) and `Identities` sections with `NcSoftCard` grid cards
//! - Official 380px `NcAsidePanel` with real `NcInput`/`NcTextarea`/`NcSwitch` forms for
//!   Generate Key, Import Key, Import Certificate, View Public Key, Edit Key, Identity, and
//!   interactive Export to Host (`ssh-copy-id` host picker list).

use super::host_picker::{self,TargetAction as HostPickerAction,TargetKind,TargetPicker};
use std::collections::BTreeMap;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_forms::NcInputSize;
use netcatty_ui::prelude::*;

use crate::chrome::vault::host_collection::VAULT_LIST_ROW_RADIUS;
use crate::chrome::vault::known_hosts::{
    VaultLiveInput, VaultLiveTextarea, live_input_value, remove_vault_editor_prefix,
    render_popover_dismiss_backdrop, view_text_callback,
};
use crate::model::{VAULT_GRID_CARD_HEIGHT, VAULT_LIST_ROW_HEIGHT};
use crate::theme::{MONO_FONT_FAMILY, NetcattyTokens, ResolvedThemeMode};
use crate::ui_bridge::{
    ResizeLayoutGlobal, ResizeTarget, UiInputRegistry, resize_drag_handle, to_ui_tokens,
};


mod types;
mod reorder;
mod refresh;
mod credential_picker;
mod state;
mod navigation;
mod view_cards;
mod view_body;
mod view_render;
mod passphrase;
mod aside_generate;
mod aside_generate_import;
mod import_file;
mod aside_details_export;
mod aside_export;
mod aside_identity;

pub use types::*;
pub use view_render::render_keychain_view;
#[allow(unused_imports)]
use self::{
    aside_details_export::*, aside_generate_import::*, aside_identity::*, types::*, view_body::*, view_render::*,
};

#[cfg(test)]
#[path = "keychain_tests.rs"]
mod keychain_tests;
