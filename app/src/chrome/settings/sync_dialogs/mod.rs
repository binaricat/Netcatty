//! Cloud Sync dialogs and recovery banners:
//! - `SyncBlockedBanner` (`components/sync/SyncBlockedBanner.tsx`)
//! - Force-Push Confirmation Modal (`CloudSyncDialogs.tsx:867-938`)
//! - `ConflictModal` (`CloudSyncControls.tsx:567-708`)
//! - Unlock Master Key Dialog (`CloudSyncDialogs.tsx:755-830`)

use chrono::TimeZone as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_domain::models::{
    CloudSyncPayloadEntityKey, ConflictResolution, SyncChangeEntityKey, SyncPayload,
};
use netcatty_domain::sync::{ShrinkFinding, ShrinkReason};
use netcatty_forms::NcInput;
use netcatty_ui::prelude::*;

use super::{SettingsWindowView, SyncSubTab};
use crate::runtime::sync_runtime::ManualChoice;
use crate::theme::hsl;
use crate::ui_bridge::{UiInputRegistry, to_ui_tokens};


mod key_dialogs;
mod unlock_and_backup_dialogs;

pub(crate) use key_dialogs::*;
pub(crate) use unlock_and_backup_dialogs::*;
#[allow(unused_imports)]
use self::{key_dialogs::*, unlock_and_backup_dialogs::*};
