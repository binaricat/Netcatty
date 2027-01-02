//! Settings -> System tab (`SettingsSystemTab.tsx` + `AppLockSettingsSection.tsx`).
//!
//! Includes:
//! - Software Updates & Launch at Login
//! - Real HTTP Proxy URL + Bypass `NcInput`s
//! - Real `AppLock` "Set / Change / Disable Master Password" `NcDialog` wired to
//!   `SettingsRuntime::set_app_lock_password` / `verify_app_lock_password` / `clear_app_lock`
//! - Live Temp Dir readout using `netcatty_transport::local_pty::{netcatty_temp_dir,
//!   temp_dir_size_bytes, clear_temp_dir}` with working `Open Folder` & `Clear Temp Files`
//! - Session Restore, Logs & Recordings, Protocol Handlers, Debug & Tray

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_domain::release_check::{self, UpdatePhase};
use netcatty_forms::{NcInput, NcInputSize};
use netcatty_ui::prelude::*;
use std::path::PathBuf;

use crate::chrome::settings::sections::{
    render_outline_button, render_select_dropdown, render_toggle,
    section_block, setting_card, setting_row,
};
use crate::chrome::settings::{
    AppLockDialogMode, CrashLogEntry, CrashLogFileSummary, SettingsTab, SettingsWindowView,
    app_lock_timeout_minutes_from_str, format_bytes_human, map_app_lock_change_error,
    open_directory_in_os, validate_app_lock_change_typed,
};
use crate::theme::MONO_FONT_FAMILY;
use crate::ui_bridge::{UiInputRegistry, to_ui_tokens};


mod actions;
mod diagnostics;
mod protection;
mod upper_sections;
mod lower_sections;
mod app_lock_modal;

pub(super) use upper_sections::render_system_tab;
pub(super) use app_lock_modal::render_app_lock_modal;
#[allow(unused_imports)]
use self::{app_lock_modal::*, lower_sections::*, upper_sections::*};
