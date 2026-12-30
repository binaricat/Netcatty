//! Vault Proxy Profiles subpage (`ProxyProfilesManager.tsx`).
//!
//! Built on `netcatty_ui::prelude::*` + `crate::ui_bridge::{to_ui_tokens, UiInputRegistry}`:
//! - Unified `VaultPageHeader` (`min-h-[56px]`, `+ Add Proxy` button on left; real editable
//!   `NcInput` search + Grid/List View Mode button on right)
//! - `NcSoftCard` grid cards / clean list rows with 44x44 protocol-tinted icon wells
//! - Official 380px `NcAsidePanel` with `NcSectionCard`s containing real `NcInput` fields
//!   (Name, Protocol segmented HTTP/SOCKS5/ProxyCommand, Host, Port, Username, masked Password,
//!   ProxyCommand, and Global Default `NcSwitch`).

use std::collections::BTreeMap;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_forms::NcInputSize;
use netcatty_ui::prelude::*;

use crate::chrome::vault::host_collection::VAULT_LIST_ROW_RADIUS;
use crate::chrome::vault::known_hosts::{
    VaultLiveInput, live_input_value, render_popover_dismiss_backdrop,
    view_text_callback,
};
use crate::model::{VAULT_GRID_CARD_HEIGHT, VAULT_LIST_ROW_HEIGHT};
use crate::theme::{MONO_FONT_FAMILY, NetcattyTokens, ResolvedThemeMode};
use crate::ui_bridge::{
    ResizeLayoutGlobal, ResizeTarget, UiInputRegistry, render_vertical_resize_handle, to_ui_tokens,
};


mod state;
mod list_view;
mod aside_form;

pub use state::*;
pub use list_view::render_proxies_view;
#[allow(unused_imports)]
use self::{aside_form::*, list_view::*, state::*};

#[cfg(test)]
#[path = "proxies_tests.rs"]
mod proxies_tests;

pub(crate) struct ProxyPreferencesChanged {
    pub choices: Vec<(String,String)>,
    pub selected: Option<String>,
}
