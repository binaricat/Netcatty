//! GPUI global state for device-local UI chrome sizing.

use gpui_kit::{App, Global};
pub use netcatty_domain::chrome_sizing::*;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GlobalUiChromeSizing(pub UiChromeSizing);

impl Global for GlobalUiChromeSizing {}

impl GlobalUiChromeSizing {
    pub fn current(cx: &App) -> UiChromeSizing {
        cx.try_global::<Self>()
            .map(|g| g.0.sanitized())
            .unwrap_or_default()
    }

    pub fn set(sizing: UiChromeSizing, cx: &mut App) {
        let next = Self(sizing.sanitized());
        if cx.try_global::<Self>() != Some(&next) {
            cx.set_global(next);
            cx.refresh_windows();
        }
    }
}
