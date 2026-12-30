//! Official Netcatty terminal color themes (all 198 presets), dynamic chrome/surface
//! color derivation (`infrastructure/theme/terminalAppearanceTokens.ts`), and the live
//! GPUI `GlobalTerminalAppearance` observable.

use gpui_kit::{rgba, App, Global, Hsla, Rgba};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[path = "themes_data.rs"]
mod themes_data;
pub use themes_data::OFFICIAL_TERMINAL_THEMES;
pub mod typography;


mod spec;
mod appearance;

pub use spec::*;
pub use appearance::*;
#[allow(unused_imports)]
use self::{appearance::*, spec::*};

#[cfg(test)]
#[path = "themes/themes_tests.rs"]
mod themes_tests;
