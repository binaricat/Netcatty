//! Vault Known Hosts & Remote Desktop Certificates subpage
//! (`KnownHostsManager.tsx`, `RemoteDesktopCertList.tsx`).
//!
//! Built on `netcatty_ui::prelude::*` + `crate::ui_bridge::{to_ui_tokens, UiInputRegistry}`:
//! - Unified `VaultPageHeader` (`min-h-[56px]`, real editable `NcInput` search + segmented
//!   `SSH Host Keys` / `Remote Desktop Certificates` tablist with `NcBadge` counts on left;
//!   View Mode + Sort + divider + `Scan System` / `Import File` or `Clear All` `NcButton`s on right)
//! - `NcSoftCard` grid cards / clean list rows with `44x44` `Server` icon well for SSH host keys
//!   and `36x36` `RDP` protocol icon well + SHA-256 fingerprint for RD certs.
//! - Also provides `pub(super)` reactive input helpers (`VaultLiveInput`, `VaultLiveTextarea`,
//!   `live_input_value`) shared across all 7 Vault subpages.

use crate::ui_bridge::WindowState;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::{
    EditorState, Input, InputEvent, InputState, TabSize, TextareaState,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_forms::{NcInput, NcInputSize, NcMultilineTextarea};
use netcatty_ui::prelude::*;

use crate::chrome::protocol_visuals::render_protocol_icon;
use crate::chrome::vault::host_collection::VAULT_LIST_ROW_RADIUS;
use crate::model::{HostProtocol, VAULT_GRID_CARD_HEIGHT, VAULT_LIST_ROW_HEIGHT};
use crate::theme::{MONO_FONT_FAMILY, NetcattyTokens};
use crate::ui_bridge::{UiInputRegistry, to_ui_tokens};


mod inspection;
mod certificate_menu;
pub use inspection::CertificateDetails;


mod editor_widgets_a;
mod editor_widgets_b;
mod textarea_resize;
mod state;
mod toolbar;
mod render;

pub use editor_widgets_a::*;
pub use editor_widgets_b::*;
pub use state::*;
pub use render::*;
#[allow(unused_imports)]
use self::{editor_widgets_a::*, editor_widgets_b::*, render::*, state::*};

#[cfg(test)]
#[path = "known_hosts/known_hosts_tests.rs"]
mod known_hosts_tests;
