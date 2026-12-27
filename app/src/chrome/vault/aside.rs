//! Official New Host / Host Details inline aside (`HostDetailsPanel.tsx`,
//! `HostDetailsConnectionSections.tsx`, `HostDetailsAdvancedSections.tsx`,
//! `LocalShellHostDetailsPanel.tsx`, `GroupDetailsPanel`, `SerialHostDetailsPanel`)
//! and Vault dialogs (`NewGroup`, `ImportVaultDialog`, `Export`, `SerialConnectModal`,
//! `VaultDeleteConfirmDialog`).
//!
//! 1:1 JSX/CSS semantic parity with `netcatty-ui`:
//! - Aside canvas: `NcAsidePanel` (`bg-background border-l border-border/60`, 420px / 380px)
//! - Section cards: `NcSectionCard` (`bg-card rounded-xl border-border/60 p-3.5 space-y-2.5`)
//! - Inputs & textareas: `NcInput` / `NcRegisteredInput` / `NcRegisteredTextarea`
//!   (`bg-background border-input rounded-md`, ZERO `rounded_none()`, ZERO flat grey inputs!)

use gpui_kit::assets::IconName;
use gpui_kit::base::{Popover, PopoverState};
use gpui_kit::component::Icon;
use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_domain::importers::{
    CsvImporter, FinalShellImporter, ImportFormat, MobaXtermImporter, NetcattyJsonImporter,
    OpenSshConfigImporter, PuttyRegImporter, RdpFileImporter, SecureCrtImporter, VaultImporter,
};
use netcatty_domain::models::EnvVar;
use netcatty_transport::serial::{SerialPortSummary, list_serial_port_infos};
use netcatty_forms::{NcInput, NcInputSize, NcMultilineTextarea};
use netcatty_ui::prelude::{
    EMERALD_500, NcAsidePanel, NcBadge, NcButton, NcButtonSize, NcButtonVariant, NcCheckbox,
    NcCollapsible, NcCombobox, NcComboboxOption, NcConfirmDialog, NcDialog, NcMultiCombobox,
    NcSectionCard, NcSegmentItem, NcSegmentedControl, NcSelectOption, NcSelectPopover,
    NcSelectTrigger, NcSwitch, NcSwitchSize, RADIUS_MD, RADIUS_SM, RED_500, UiTokens,
};

pub(crate) mod authenticator;
pub(crate) mod env_vars;
pub(crate) mod serial_credentials;
pub mod proxy;
pub(crate) mod ssh_algorithms;
pub(crate) mod choice;
pub mod desktop_settings;
pub(super) mod group_picker;
mod protocol_login;
pub(crate) mod protocol_hints;
mod tag_picker;
mod connect_scripts;
pub(crate) mod plugin_connection;
pub(crate) mod login_identity;
pub(crate) mod group_login;
pub(crate) mod group_protocols;
pub(crate) mod group_desktop;
use choice::host_choice;
use crate::chrome::vault::host_icon::{HostIconPickerState, render_host_icon_picker};
use crate::chrome::vault::{VaultAction, VaultModal};
use crate::model::HostProtocol;
use crate::theme::{MONO_FONT_FAMILY, NetcattyTokens};
use crate::ui_bridge::{
    NcRegisteredInput, NcRegisteredTextarea, UiInputRegistry, to_ui_tokens,
};

// ---------------------------------------------------------------------------
// Input Registry Keys for Host Aside / Modals
// ---------------------------------------------------------------------------

pub const KEY_HOST_SFTP_DIR: &str = "host-aside.sftp_start_dir";
pub const KEY_HOST_NOTES: &str = "host-aside.notes";
pub const KEY_HOST_FONT_FAMILY: &str = "host-aside.font_family";
pub const KEY_HOST_MOSH_PORTS: &str = "host-aside.mosh_ports";
pub const KEY_HOST_MOSH_SERVER: &str = "host-aside.mosh_server";
pub const KEY_HOST_ET_PORT: &str = "host-aside.et_port";
pub const KEY_HOST_AGENT_SOCK: &str = "host-aside.agent_socket";
pub const KEY_HOST_X11_DISPLAY: &str = "host-aside.x11_display";
pub const KEY_HOST_SCROLLBACK: &str = "host-aside.scrollback";
pub const KEY_HOST_KEEPALIVE_SEC: &str = "host-aside.keepalive_sec";
pub const KEY_HOST_KEEPALIVE_COUNT: &str = "host-aside.keepalive_count";
pub const KEY_HOST_CONNECT_TIMEOUT: &str = "host-aside.connect_timeout";
pub const KEY_HOST_AUTH_TIMEOUT: &str = "host-aside.auth_timeout";
pub const KEY_HOST_STARTUP_CMD: &str = "host-aside.startup_cmd";
pub const KEY_HOST_TOTP_SECRET: &str = "host-aside.totp_secret";
pub const KEY_HOST_PRE_SCRIPT: &str = "host-aside.pre_script";
pub const KEY_HOST_POST_SCRIPT: &str = "host-aside.post_script";
pub const KEY_HOST_KEY_SEARCH: &str = "host-aside.ssh_key_search";
pub const KEY_HOST_CERT_SEARCH: &str = "host-aside.ssh_cert_search";
pub const KEY_HOST_LOCAL_KEY_PATH: &str = "host-aside.local_key_path";


mod types;
mod host_credentials;
mod host_details;
mod sftp_options;
pub(crate) mod host_device;
mod host_notes;
mod sub_panels;
mod jump_chain;
mod group_appearance;
mod font_size;
mod serial_view;
mod serial_advanced;
mod serial_discovery;
#[cfg(all(test, feature = "ui-tests"))]
pub(crate) use serial_discovery::SerialPortFixture;
mod local_and_modals;

pub use types::*;
pub use host_details::render_host_details_aside;
pub use sub_panels::render_group_details_aside;
pub use serial_view::{render_serial_host_aside, serial_baud_to_u32};
pub use local_and_modals::{
    VaultDeleteConfirmDialogProps, render_generic_vault_delete_confirm_dialog,
    render_local_shell_aside, render_vault_delete_confirm_dialog, render_vault_modal,
};
#[allow(unused_imports)]
use self::{
    host_credentials::*, host_details::*, local_and_modals::*, serial_advanced::*, serial_view::*, sub_panels::*, types::*,
};

#[cfg(test)]
#[path = "aside/aside_tests.rs"]
mod aside_tests;

/// HostDetailsOverrideReset keeps the entire control clickable even when
/// the translated action name would otherwise push the value off the row.
fn override_reset(
    id: impl Into<SharedString>,
    label: &'static str,
    size: NcButtonSize,
    ui: &UiTokens,
) -> Stateful<Div> {
    let id = id.into();
    let primary = ui.primary;
    let icon_size = if matches!(size, NcButtonSize::IconXs) { 13. } else { 14. };
    div()
        .id(id.clone())
        .debug_selector(move || id.to_string())
        .role(Role::Button)
        .aria_label(label)
        .focusable()
        .tab_index(0)
        .flex_none()
        .size(px(size.height_px()))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_color(primary)
        .hover(move |s| s.text_color(primary.alpha(0.8)))
        .tooltip(move |w, cx| Tooltip::new(label).build(w, cx))
        .child(Icon::new(IconName::RotateCcw).size(px(icon_size)))
}
