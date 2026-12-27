//! Vault Port Forwarding subpage (`PortForwardingNew.tsx`, `RuleCard.tsx`,
//! `EditPanel.tsx`, `NewFormPanel.tsx`, `PortForwardRuleFields.tsx`).
//!
//! Built on `netcatty_ui::prelude::*` + `crate::ui_bridge::{to_ui_tokens, UiInputRegistry}`:
//! - Unified `VaultPageHeader` (`New Forwarding` dropdown + `Start all` + `Stop all` buttons
//!   on left; real editable `NcInput` search + View Mode + Sort on right)
//! - `NcSoftCard` grid cards / clean list rows with `44x44` `L`/`R`/`D` badges and Play/Stop toggles
//! - Official 380px `NcAsidePanel` with `NcSectionCard`s containing real `NcInput` fields
//!   (Label, Type segmented Local/Remote/Dynamic, Bind Address, Local Port, Remote Host,
//!   Remote Port, SSH Host picker, `autoStart` and `autoReconnect` `NcSwitch`es).

use std::collections::BTreeMap;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_forms::NcInputSize;
use netcatty_ui::prelude::*;

use crate::chrome::vault::host_collection::VAULT_LIST_ROW_RADIUS;
use crate::chrome::vault::known_hosts::{
    live_input_value, render_popover_dismiss_backdrop, vault_header_icon_chevron_btn,
    view_text_callback, VaultLiveInput,
};
use crate::model::{VAULT_GRID_CARD_HEIGHT, VAULT_LIST_ROW_HEIGHT};
use crate::theme::{NetcattyTokens, ResolvedThemeMode, MONO_FONT_FAMILY};
use crate::ui_bridge::{
    render_vertical_resize_handle, to_ui_tokens, ResizeLayoutGlobal, ResizeTarget, UiInputRegistry,
};

use super::host_picker::{self, TargetAction as HostPickerAction, TargetKind, TargetPicker};
use crate::chrome::distro_avatar::{AvatarSize, render_host_distro_badge_with_override};
use crate::model::{HostEntry, HostGroup};

mod list_controls;
mod wizard;
mod traffic;


mod state;
mod list_view;
mod aside_form;

pub use state::*;
pub use list_view::render_port_forwarding_view;
#[allow(unused_imports)]
use self::{aside_form::*, list_view::*, state::*};

#[cfg(test)]
#[path = "port_forwarding/pf_tests.rs"]
mod pf_tests;
