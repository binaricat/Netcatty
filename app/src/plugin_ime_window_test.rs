//! Drive the real renderer without desktop startup. Run scripts/plugin-baseline/ime-window/check.sh.
#![allow(dead_code, unused_imports)]
#[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
mod shell;
#[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
include!("plugin_window_test_root.rs");

#[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
#[path = "../examples/verify_plugin_ime/input.rs"]
mod input;
#[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
fn main() {
    input::run()
}
#[cfg(not(all(target_os = "macos", feature = "ui-tests", not(test))))]
fn main() {
    panic!("macOS with --features ui-tests required");
}
