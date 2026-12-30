//! Official Netcatty overlay primitives:
//! - `NcAsidePanel` (`components/ui/aside-panel.tsx`): 380/420px right drawer, rounded(8.4px) back/close buttons
//! - `NcDialog` & `NcConfirmDialog` (`components/ui/dialog.tsx`)
//! - `NcPopover` (`components/ui/popover.tsx`)
//! - `NcContextMenu` & `NcContextMenuItem` (`components/ui/context-menu.tsx`)
//! - `NcToast` (`components/ui/toast.tsx`)

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::button::{NcButton, NcButtonSize, NcButtonVariant};
use crate::tokens::{RADIUS_FULL, RADIUS_LG, RADIUS_MD, RADIUS_SM, RADIUS_XL, UiTokens};


mod portal_and_aside;
mod dialogs;
mod menus_and_popovers;
mod toasts;

pub use portal_and_aside::*;
pub use dialogs::*;
pub use menus_and_popovers::*;
pub use toasts::*;
#[allow(unused_imports)]
use self::{dialogs::*, menus_and_popovers::*, portal_and_aside::*, toasts::*};

#[cfg(test)]
#[path = "overlay_tests.rs"]
mod overlay_tests;

mod menu_keyboard;
pub use menu_keyboard::{MenuFocus, MenuRows, is_context_menu_key};
