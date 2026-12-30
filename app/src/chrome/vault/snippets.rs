//! Vault Scripts & Snippets subpage (`SnippetsManager.tsx`, `SnippetsRightPanel.tsx`,
//! `ScriptEditorPanel.tsx`, `SnippetTargetsSection.tsx`, `VaultPageHeader.tsx`).
//!
//! Built on `netcatty_ui::prelude::*` + `crate::ui_bridge::{to_ui_tokens, UiInputRegistry}`:
//! - Unified `VaultPageHeader` with real editable `NcInput` search, `+ New` popover, `Import`,
//!   `Shell History`, View Mode / Kind Filter / Sort / Multi-select controls
//! - Breadcrumb bar, `Script Packages` folder cards, and `Scripts` `NcSoftCard` grid/list items
//! - Official inline `NcAsidePanel` (`380px`) with `NcSectionCard`s containing real `NcInput` /
//!   `NcTextarea` / `NcSegmentedControl` / `NcSwitch` controls for Name, Language, Package,
//!   Trigger + regex pattern, multi-line Code editor with live `{{var}}` detection, `noAutoRun`,
//!   multi-line mode, and Keyboard Shortcut
//! - Real `New Package` `NcDialog` with package name `NcInput`
//! - Real `{{var}}` Variable Prompt `NcDialog` with an `NcInput` per detected variable and
//!   live interpolated command preview before running.

mod targets;
pub(crate) use targets::{target_count, matches_target, render_target_picker, render_target_section, TargetAction, TargetPicker};
use crate::model::{HostEntry, HostGroup};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Write as _;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_ui::i18n::Messages;
use netcatty_forms::NcInputSize;
use netcatty_ui::prelude::*;
use serde::{Deserialize, Serialize};

use crate::chrome::protocol_visuals::{SKY_400, SKY_500, VIOLET_400, VIOLET_500};
use crate::chrome::vault::aside::{
    VaultDeleteConfirmDialogProps, render_generic_vault_delete_confirm_dialog,
};
use crate::chrome::vault::host_collection::VAULT_LIST_ROW_RADIUS;
use crate::chrome::vault::known_hosts::{
    VaultLiveInput, VaultLiveTextarea, live_input_value, render_popover_dismiss_backdrop,
    view_text_callback,
};
use crate::model::{VAULT_GRID_CARD_HEIGHT, VAULT_LIST_ROW_HEIGHT};
use crate::theme::{MONO_FONT_FAMILY, NetcattyTokens, ResolvedThemeMode};
use crate::ui_bridge::{
    ResizeLayoutGlobal, ResizeTarget, UiInputRegistry, render_vertical_resize_handle, to_ui_tokens,
};

const SKY_700: u32 = 0x0369a1;
const VIOLET_700: u32 = 0x6d28d9;
const SLATE_950: u32 = 0x020617;

pub(super) fn automation_icon_colors(is_dark: bool) -> (Hsla, Hsla) {
    if is_dark {
        (rgb(VIOLET_400).into(), rgb(SLATE_950).into())
    } else {
        (rgb(VIOLET_700).into(), white())
    }
}

const SNIPPETS_SEARCH_PREFIX: &str = "vault.snippets.search.";
const SNIPPETS_EDIT_PREFIX: &str = "vault.snippets.edit.";
const SNIPPETS_RUNVAR_PREFIX: &str = "vault.snippets.runvar.";
const SNIPPETS_NEWPKG_PREFIX: &str = "vault.snippets.newpkg.";
const SNIPPETS_RENAMEPKG_PREFIX: &str = "vault.snippets.renamepkg.";


pub(crate) fn clear_editor_inputs(owner: gpui_kit::WindowId, cx: &mut App) {
    super::known_hosts::remove_vault_editor_prefix(owner, SNIPPETS_EDIT_PREFIX, cx);
}

pub(crate) fn live_editor_field(owner: gpui_kit::WindowId, key: &str, fallback: &str, cx: &App) -> String {
    live_input_value(owner, key, fallback, cx)
}

mod import_export;
mod types;
mod draft;
pub use draft::SnippetDraft;
mod state;
mod library;
mod library_drag;
mod motion;
pub(crate) use library_drag::{LibraryEntry,LibraryMove,Placement};
mod view_body;
mod view_dialogs;
pub(crate) mod preview;
mod view_main;
mod editor_aside;
mod history;
use history::render_shell_history_aside;
pub(crate) use history::history_label_key;
mod command_editor;
mod quick_command;
pub(crate) use quick_command::QuickCommand;
mod script_editor;
pub(crate) use script_editor::ScriptEditor;
mod package_picker;

pub use import_export::*;
pub use types::*;
pub use view_main::render_snippets_view;
#[allow(unused_imports)]
use self::{
    editor_aside::*, import_export::*, types::*, view_body::*, view_dialogs::*, view_main::*,
};

#[cfg(test)]
#[path = "snippets/snippets_tests.rs"]
mod snippets_tests;
