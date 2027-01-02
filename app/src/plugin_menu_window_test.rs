//! Run scripts/plugin-baseline/application-menu.sh for isolated AppKit dispatch.
#![allow(dead_code, unused_imports)]
#[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
mod shell;
#[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
include!("plugin_window_test_root.rs");

#[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
#[path = "../examples/verify_plugin_menu/exercise.rs"]
mod exercise;
#[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
#[path = "shell/plugin_application_menu/fixture.rs"]
mod fixture;
#[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
#[path = "runtime/plugin_test_memory.rs"]
mod memory;

#[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
fn main() {
    exercise::run()
}
#[cfg(not(all(target_os = "macos", feature = "ui-tests", not(test))))]
fn main() {
    panic!("macOS with --features ui-tests required");
}
