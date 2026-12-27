//! Global overlays & popovers (`QuickSwitcher.tsx`, `QuickConnectWizard.tsx`,
//! `AppLockOverlay.tsx`, `AppLockGate.tsx`, `TopTabsQuickControls.tsx`,
//! `GlobalSftpTransferCenter.tsx`, `ToastProvider`/`ToastContainer`,
//! host & tab context menus).
//!
//! Layout guarantees:
//! - `AppLockOverlay` covers the ENTIRE viewport (`inset-0` above `TopTabs`) as an
//!   opaque `bg-background` surface whose backdrop owns the window drag region,
//!   matching `AppLockOverlay.tsx:341-357`.
//! - Top-edge popovers (`TopTabsQuickControls`, `GlobalSftpTransferCenter`,
//!   `SyncStatusButton`, `TopTabOverflowMenu`) anchor downward below the 36px top tab bar
//!   with transparent body click-outside backdrops so clicking triggers toggles cleanly
//!   and clicking anywhere in the body dismisses.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
#[cfg(not(test))]
use std::sync::OnceLock;
use std::time::Instant;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::Sizable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use crate::chrome::vault::{QuickConnectTarget, is_switcher_quick_connect_input};
use netcatty_ui::prelude::{
    NcSwitch, NcSwitchSize, RADIUS_LG, RADIUS_MD, Z_DIALOG, Z_POPOVER, Z_TOAST,
};
use netcatty_domain::host_search::matches_search_query;
use parking_lot::Mutex;

use crate::chrome::distro_avatar::{AvatarSize, render_host_distro_badge};
use crate::chrome::protocol_visuals::{
    BLUE_500, TEAL_500, protocol_colors, render_protocol_badge, render_protocol_icon,
};
mod tab_overflow;
pub use tab_overflow::*;
use crate::model::{
    HostEntry, HostProtocol, SFTP_TAB_ID, SessionStatus, VAULT_TAB_ID, WorkTabItem, WorkTabKind,
};
use crate::theme::{MONO_FONT_FAMILY, NetcattyTokens, ThemeModePreference};



mod app_lock;
mod toast;
mod types;
mod quick_switcher;
mod quick_connect;
mod popovers;
mod bar_popovers;
mod context_menus;

pub use app_lock::*;
pub use toast::*;
pub use types::*;
pub use quick_switcher::*;
pub(crate) use quick_connect::quick_connect_warning;
pub use quick_connect::render_quick_connect_wizard;
pub use popovers::*;
pub use bar_popovers::*;
pub use context_menus::*;
#[allow(unused_imports)]
use self::{
    app_lock::*, bar_popovers::*, context_menus::*, popovers::*, quick_switcher::*, toast::*, types::*,
};

#[cfg(test)]
#[path = "overlays/overlays_tests.rs"]
mod overlays_tests;
