//! Run scripts/plugin-baseline/application-menu.sh on macOS. Real AppKit
//! dispatch into an isolated shell, no synthetic input sent to other apps.
#![allow(dead_code, unused_imports)]
#[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
include!("../src/plugin_menu_window_test.rs");

#[cfg(not(all(target_os = "macos", feature = "ui-tests", not(test))))]
fn main() {
    panic!("macOS with --features ui-tests required");
}
