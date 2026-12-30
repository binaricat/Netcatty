//! macOS-only integration test. Run scripts/plugin-baseline/ime-window/check.sh.
//! The app is a binary crate. Compile its real renderer in this test executable
//! without running desktop startup, restoring sessions or reading a user profile.
#![allow(dead_code, unused_imports)]
#[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
include!("../src/plugin_ime_window_test.rs");

#[cfg(not(all(target_os = "macos", feature = "ui-tests", not(test))))]
fn main() {
    panic!("macOS with --features ui-tests required");
}
