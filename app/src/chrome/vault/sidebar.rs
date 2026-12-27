//! Official Vault left navigation sidebar (`VaultViewLayout.tsx`, `VaultNavSidebar.tsx`,
//! `VaultNavCustomizePopover.tsx`, `domain/vaultNavConfig.ts`, `domain/pluginViewBadge.ts`).
//!
//! Default width: 208px (`VAULT_SIDEBAR_DEFAULT_WIDTH`), collapses to 56px
//! (`VAULT_SIDEBAR_COLLAPSED_WIDTH`) when clicking the Netcatty brand logo/wordmark.
//! Customization is opened exclusively via right-clicking any sidebar nav item
//! (`VaultNavSidebar.test.tsx:279-283` forbids a standalone Customize footer button).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::Icon;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_ui::prelude::{NcPopover, NcSwitch, NcSwitchSize, RADIUS_MD, RADIUS_SM};

use crate::chrome::vault::VaultAction;
use crate::model::VaultNavSection;
use crate::theme::NetcattyTokens;
use crate::ui_bridge::{ResizeLayoutGlobal, to_ui_tokens};

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(crate) mod peer_drop;


mod nav_config;
mod prefs;
mod popovers;
mod render;

pub use nav_config::*;
pub use prefs::*;
pub use render::render_vault_nav_sidebar;
#[allow(unused_imports)]
use self::{nav_config::*, popovers::*, prefs::*, render::*};

#[cfg(test)]
#[path = "sidebar/sidebar_tests.rs"]
mod sidebar_tests;
