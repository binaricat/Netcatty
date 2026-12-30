//! Settings -> Sync & Cloud tab (`SettingsSyncTab.tsx` + `CloudSyncControls.tsx`).
//!
//! Zero-knowledge AES-256-GCM encrypted sync with:
//! - Official End-to-End Encrypted Sync Master Key unlock/setup (`08-sync.png`)
//! - Real credential/endpoint forms for all 5 cloud providers (GitHub Gist, Google Drive,
//!   OneDrive, WebDAV, S3 Compatible) wired directly to `SyncRuntime::build_provider`,
//!   `test_connection`, `push_payload`, and `pull_and_merge`
//! - Local backup history and restore on this device when available

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_forms::{NcInput, NcInputSize};
use netcatty_ui::prelude::*;

use crate::chrome::settings::sections::{
    render_outline_button, render_toggle, setting_card, setting_row, view_value_cb,
};
use crate::chrome::settings::{
    CloudProviderState, SettingsWindowView, SyncProviderCredentials, SyncSubTab,
    build_sync_provider_config,
};
use crate::theme::hsl;
use crate::ui_bridge::{UiInputRegistry, to_ui_tokens};


pub(super) mod clear_local;
mod main_view;
mod welcome;
pub(super) use welcome::clear_form;
mod local_backups;
pub(crate) use local_backups::BackupControls;
pub(super) mod provider_cards;
mod credentials_form;
mod storage_form;
pub(super) use storage_form::StorageDraft;
mod history_and_actions;

pub(super) use main_view::render_sync_tab;
pub(super) use local_backups::render_backup_history_dialog;
#[allow(unused_imports)]
use self::{credentials_form::*, history_and_actions::*, local_backups::*, main_view::*, provider_cards::*};
