//! Isolated macOS Monitor host selection and Database SQLite. Run scripts/plugin-baseline/monitor/native-picker.sh.
#![allow(dead_code, unused_imports)]
#[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
include!("../src/plugin_window_test_root.rs");
#[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
#[path = "verify_plugin_picker/exercise.rs"]
mod exercise;
#[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
fn main() {
    exercise::run()
}
#[cfg(not(all(target_os = "macos", feature = "ui-tests", not(test))))]
fn main() {
    panic!("requires macOS and ui-tests")
}
