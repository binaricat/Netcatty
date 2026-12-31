// Shared by isolated native plugin window examples. Keep this at the same
// level as main.rs so Rust resolves the binary's private module tree.
mod app_icon;
mod assets;
mod chrome;
mod external_editor;
mod mac_fonts;
mod main_window;
mod model;
mod runtime;
mod theme;
mod tokio_bridge;
mod ui_bridge;
mod upgrade_macos;
mod upgrade_startup;
use crate::assets::{AppAssets, register_startup_fonts};
use crate::shell::{NetcattyShell, bind_global_keybindings};
use crate::theme::init_appearance;
use crate::tokio_bridge::TokioRuntime;
use crate::ui_bridge::{ResizeLayoutGlobal, UiInputRegistry};
use crate::upgrade_startup::pending as upgrade_pending;
use gpui_kit::*;
const WINDOW_TITLE: &str = "Netcatty plugin test";
fn upgrade_failed() -> ! { std::process::exit(1) }
fn trim_allocator_heap() {}
fn schedule_allocator_trim(_: &App) {}
fn macos_traffic_light_position() -> Option<Point<Pixels>> {
    Some(point(px(12.), px(12.)))
}
fn shell_window_options(
    _: &str,
    _: WindowBounds,
    _: Size<Pixels>,
    _: WindowBackgroundAppearance,
) -> WindowOptions {
    unreachable!("only the isolated plugin window is opened")
}

fn open_main_window(
    _: Entity<theme::AppearanceStore>,
    _: bool,
    _: &mut App,
) -> anyhow::Result<(AnyWindowHandle, Entity<shell::NetcattyShell>)> {
    unreachable!("never launch a desktop session")
}
