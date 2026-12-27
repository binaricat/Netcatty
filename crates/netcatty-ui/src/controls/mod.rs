//! Official Netcatty interactive controls:
//! - `NcSelectTrigger`, `NcSelectPopover`, `NcSelectOption` (`components/ui/select.tsx`)
//! - `NcComboboxTrigger`, `NcMultiCombobox` (`components/ui/combobox.tsx`)
//! - `NcSwitch` (`Standard` 24×44 / `Compact` 20×36, `components/ui/switch.tsx`)
//! - `NcCheckbox` (`components/ui/checkbox.tsx`)
//! - `NcSlider` (real click + horizontal pointer-drag scrubbing, clamped + stepped)
//! - `NcSegmentedControl` (`rounded(RADIUS_LG) bg(secondary/60) p(4px)`)
//! - `NcTabs` (`Underline` & `Pill`)
//! - `NcBadge` & `NcTooltip`

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::collapsible::Collapsible as KitCollapsible;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::spinner::Spinner as KitSpinner;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::overlay::NcPortalLayer;
use crate::tokens::{RADIUS_FULL, RADIUS_LG, RADIUS_MD, RADIUS_SM, UiTokens};


mod select;
mod combobox;
mod multi_combobox;
mod toggles_and_sliders;
mod tabs_badges_tooltips;

pub use select::*;
pub use combobox::*;
pub use multi_combobox::*;
pub use toggles_and_sliders::*;
pub use tabs_badges_tooltips::*;
#[allow(unused_imports)]
use self::{
    combobox::*, multi_combobox::*, select::*, tabs_badges_tooltips::*, toggles_and_sliders::*,
};

#[cfg(test)]
#[path = "controls_tests.rs"]
mod controls_tests;
