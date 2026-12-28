//! Shared plugin navigation and validation. Live approvals, selection and
//! host actions use shell::plugin_requests and its runtime-bound requests.
use super::{
    render_plugin_contribution_icon, render_plugin_view_badge, PluginViewBadgeDisplay,
    PluginViewBadgeVariant,
};
use crate::ui_bridge::{
    PLUGIN_AI_SIDEBAR_DEFAULT_WIDTH, PLUGIN_AI_SIDEBAR_MAX_WIDTH, PLUGIN_AI_SIDEBAR_MIN_WIDTH,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_ui::prelude::{UiTokens, RADIUS_SM};
#[cfg(test)]
use std::collections::HashSet;
use std::rc::Rc;

pub const MAX_HOST_ACTION_SELECTION: usize = 50;
#[cfg(test)]
const MAX_AGENT_TARGETS: usize = 32;
mod navigation;
pub use navigation::*;
#[cfg(test)]
mod validation;
#[cfg(test)]
pub use validation::*;

#[cfg(test)]
mod tests;
