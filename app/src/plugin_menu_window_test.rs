include!("plugin_window_test_root.rs");

#[path = "../examples/verify_plugin_menu/exercise.rs"]
mod exercise;
#[path = "shell/plugin_application_menu/fixture.rs"]
mod fixture;
#[path = "runtime/plugin_test_memory.rs"]
mod memory;

fn main() {
    exercise::run()
}
