//! Loading, recovery, positioning and retention for plugin views.
#[cfg(test)]
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
#[cfg(test)]
use std::time::{Duration, Instant};

#[cfg(test)]
use super::{
    PluginViewStateScope, PLUGIN_ASSET_MAX_PATHS_PER_INSTANCE, PLUGIN_ASSET_MAX_SOURCE_BYTES,
    PLUGIN_ASSET_MAX_TOTAL_BYTES_PER_INSTANCE, PLUGIN_UI_IDLE_TTL_SECS,
    PLUGIN_UI_MAX_ACTIVATE_PARAMS_BYTES, PLUGIN_UI_MAX_RETAINED_INSTANCES,
    PLUGIN_UI_MAX_UPDATES_PER_SEC,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::*;
use netcatty_ui::prelude::{NcButton, NcButtonSize, NcButtonVariant, UiTokens, RADIUS_MD};
#[cfg(test)]
mod validation;
#[cfg(test)]
pub use validation::*;
#[cfg(test)]
mod retention;
#[cfg(test)]
pub use retention::*;
#[cfg(test)]
mod input;
#[cfg(test)]
pub use input::*;
#[cfg(test)]
mod popover;
#[cfg(test)]
pub use popover::*;
mod render;
pub use render::*;

#[cfg(test)]
mod tests;

/// A surface supplies a private mount key. Every placement uses the same renderer,
/// retained input state, viewport notifications and retry handling.
pub(crate) fn render_mounted_view(
    key: &str, tokens: &UiTokens, window: &mut Window, cx: &mut App,
) -> AnyElement {
    use crate::runtime::plugin_host_views as views;
    if let Some(tree) = views::semantic_state(key, cx) {
        return super::semantic_renderer::render(key, &tree, tokens, window, cx);
    }
    let retry = key.to_owned();
    render_plugin_host_drawn_page(
        key, &views::render_state(key, cx), "Loading plugin view...", tokens,
        Rc::new(move |_, cx| views::retry_failed(&retry, cx)),
    ).into_any_element()
}
