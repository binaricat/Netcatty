//! A minimized HWND can still be visible. SW_SHOW alone leaves it iconic.
use windows_sys::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{
        GetForegroundWindow, IsIconic, IsWindowVisible, SHOW_WINDOW_CMD, SW_HIDE, SW_RESTORE,
        SW_SHOW, ShowWindowAsync,
    },
};

pub(crate) fn window_state(hwnd: HWND) -> (bool, bool, bool) {
    unsafe {
        (
            IsIconic(hwnd) != 0,
            IsWindowVisible(hwnd) != 0,
            GetForegroundWindow() == hwnd,
        )
    }
}

fn show_command(visible: bool, minimized: bool) -> SHOW_WINDOW_CMD {
    match (visible, minimized) {
        (false, _) => SW_HIDE,
        (true, true) => SW_RESTORE,
        (true, false) => SW_SHOW,
    }
}

pub(crate) fn set_visible(hwnd: HWND, visible: bool) -> bool {
    unsafe { ShowWindowAsync(hwnd, show_command(visible, IsIconic(hwnd) != 0)) != 0 }
}

#[test]
fn minimized_windows_restore_without_unmaximizing_normal_windows() {
    assert_eq!(show_command(true, true), SW_RESTORE);
    assert_eq!(show_command(true, false), SW_SHOW);
    assert_eq!(show_command(false, true), SW_HIDE);
    assert_eq!(show_command(false, false), SW_HIDE);
}
