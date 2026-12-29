//! Remote desktop (RDP / VNC) session chrome (`RemoteDesktopPane.tsx`,
//! `RemoteDesktopToolbar.tsx`, `RdpCanvasView.tsx`, `VncCanvasView.tsx`,
//! `RemoteDesktopAuthDialog.tsx`, `RemoteDesktopCertDialog.tsx`,
//! `RemoteDesktopAiOverlay.tsx`, `RemoteDesktopAuditDialog.tsx`,
//! `RemoteDesktopSnipOverlay.tsx`, `knownRemoteDesktopCerts.ts`,
//! `rdpScancodeMap.ts`, `vncKeymap.ts`, `remoteDesktopHelpers.ts`).
//!
//! Covers:
//! - Full PS/2 Set 1 RDP scancode table (`rdp_scancode`), X11 keysym + QEMU XT
//!   scancode mapper (`vnc_keymap`), bidirectional key down + key up + modifier
//!   tracking + `release_all_inputs()` + Cmd->Ctrl + grab-release chords + IME
//!   Unicode text injection.
//! - 3-button pointer bitmask tracking (Left/Middle/Right) + vertical & horizontal
//!   wheel accumulator (40px threshold) + active-monitor slice viewport mapping.
//! - Persistent 3-way TOFU TLS certificate store (`known_certs`) and 3-way
//!   `RemoteDesktopCertDialog` (`Reject` / `Accept Once` / `Trust Always` or
//!   `Update & Trust Always` with MITM mismatch diff + Copy Fingerprint + Esc).
//! - Session-only `RemoteDesktopAuthDialog` with RDP `Domain`/`Username`/`Password`,
//!   collapsible VNC username, `split_windows_user_domain`, error alert banner,
//!   privacy hint, Escape cancel, and runtime credential side-channel handoff.
//! - Official 36px `RemoteDesktopToolbar` (`wide >= 820`, `compact 540..819`,
//!   `narrow < 540` with overflow menu, floating fullscreen pill + hover strip + pin),
//!   `Send Keys`, `Display` (4 modes, 7 presets, custom WxH 200..8192, HiDPI,
//!   multi-monitor, remote cursor, VNC force refresh), VNC-only 5-tier `Quality`,
//!   `Clipboard` (sync toggle, push, type-as-keystrokes, RDP files), RDP `Shared
//!   Folders`, RDP `Audio`, `Telemetry` pill, `Screenshot`/Recording pill,
//!   `Ask AI` split button + `AI Privacy Lock`, Active Monitor Switcher, and
//!   Clipboard Transfer pill — all with toggle-on-second-click + outside-click + Esc.
//! - Official 4-step Connecting overlay (`resolve_progress_step_index` + Bastion/SSH
//!   + Check icon + Cancel), 3-node Disconnected/Error overlay (`sanitize_remote_desktop_error`
//!   + red error styling + Open in System Client + Credentials + Reconnect + X close),
//!   `RemoteDesktopSnipOverlay`, `RemoteDesktopAiOverlay` (with human preemption),
//!   and `RemoteDesktopAuditDialog` (500-entry ring buffer).

#![allow(dead_code)]

use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder};
use netcatty_rdp_core::{ScalingMode, map_viewport_to_framebuffer};
use netcatty_forms::{NcInput, NcInputSize};
use netcatty_ui::prelude::{
    NcButton, NcButtonSize, NcButtonVariant, NcDialog, NcPopover,
    NcSlider, NcSwitch, NcSwitchSize, RADIUS_FULL, RADIUS_LG, RADIUS_MD, RADIUS_SM, RADIUS_XL,
    UiTokens, Z_DIALOG, Z_POPOVER,
};
use parking_lot::RwLock;

use crate::chrome::distro_avatar::{AvatarSize, render_distro_badge};
use crate::chrome::protocol_visuals::{
    AMBER_400, AMBER_500, BLUE_500, EMERALD_400, EMERALD_500, ROSE_500, SKY_400,
    TEAL_500, render_protocol_badge, render_protocol_icon,
};
use crate::model::{HostEntry, HostProtocol, SessionStatus, TERMINAL_TOPBAR_HEIGHT, WorkTabItem};
use crate::runtime::rdp_vnc_runtime::{DesktopSurface, PendingCertificatePrompt, RemoteDesktopSnapshot};
use crate::theme::{MONO_FONT_FAMILY, NetcattyTokens};
use crate::ui_bridge::{UiInputRegistry, to_ui_tokens};

// ============================================================================
// Public Action Contract & Runtime Credential / Control Side-Channels
// ============================================================================


pub mod known_certs;
pub mod rdp_scancode;
pub mod vnc_keymap;

mod audit_dialog;
mod fullscreen;
pub(crate) use fullscreen::Fullscreen;
mod monitors;
mod canvas;
mod dialogs;
mod display_config;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub(crate) mod folder_history;
mod overlays;
mod pane_root;
mod popover_actions;
mod popover_display;

pub(crate) fn show_clipboard_transfer(id:&str, state:RemoteDesktopClipboardTransferState, cx:&mut App) {
    mutate_session_ui(id,cx,|s|s.clipboard_transfer=Some(state));
}
mod popover_tools;
mod shared_and_ai;
mod state;
mod toolbar;
mod types;

pub use display_config::*;
pub use pane_root::{DesktopPaneHost, render_remote_desktop_pane};
pub use shared_and_ai::*;
pub use state::{
    close_session_state, initialize_host_settings,
    map_pointer_to_remote_framebuffer, release_all_inputs,
    remote_desktop_canvas_spec, resolve_bar_density, resolve_keystroke_wire_code,
    scaling_mode_label, RemoteDesktopCanvasKind, RemoteDesktopQuality, ToolbarBarDensity,
};
#[cfg(test)]
pub use state::{is_local_macos_app_shortcut, special_key_sequence, RemoteDesktopSpecialKey};
pub use types::*;

#[allow(unused_imports)]
pub(crate) use state::{
    window_input_changed, release_hidden_inputs, remember_pointer, initial_rdp_display, prepare_reconnect, prompt_credentials,
    desktop_canvas_focus, keyboard_grab_active, leave_canvas_for_chat, remote_key_held, remote_pane_has_focus,
    toolbar_popover_open,
};

#[allow(unused_imports)]
use self::{
    audit_dialog::*,
    canvas::*,
    dialogs::*,
    overlays::*,
    pane_root::*,
    popover_actions::*,
    popover_display::*,
    popover_tools::*,
    state::*,
    toolbar::*,
    types::*,
};

#[cfg(all(test, feature = "ui-tests"))]
mod snip_input;

#[cfg(test)]
mod tests;

mod tiles;
mod input_options;
mod overflow;

#[cfg(all(test, feature = "ui-tests", target_os = "macos"))]
mod toolbar_capture_tests;

#[cfg(all(test, feature = "ui-tests", target_os = "macos"))]
mod connection_capture_tests;
