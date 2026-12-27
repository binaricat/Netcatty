include!("plugin_window_test_root.rs");

#[path = "../examples/verify_plugin_ime/input.rs"]
mod input;
fn main() {
    input::run()
}
