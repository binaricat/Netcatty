use super::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GetCursorPos, SendMessageW, SetCursor, WindowFromPoint, HTCLIENT, WM_NCDESTROY,
            WM_SETCURSOR,
        },
    },
};

// GPUI sets a cursor on every WM_SETCURSOR, even when IronRDP already painted
// one. Scope the override to this hovered element, never the ShowCursor counter.
struct Override(HWND, usize);

pub(super) fn hide(id: SharedString, window: &mut Window, cx: &mut App) {
    window.use_keyed_state(id, cx, |window, cx: &mut Context<Option<Override>>| {
        let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(window).ok()?.as_raw()
        else {
            return None;
        };
        let hwnd = raw.hwnd.get() as HWND;
        let key = cx.entity_id().as_u64() as usize;
        // SAFETY: GPUI paints on the owning window thread. No borrowed data
        // is passed through the subclass, and each element has a unique key.
        unsafe {
            if SetWindowSubclass(hwnd, Some(pointer), key, 0) == 0 {
                return None;
            }
            SetCursor(std::ptr::null_mut());
        }
        Some(Override(hwnd, key))
    });
}

unsafe extern "system" fn pointer(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    key: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: these arguments come directly from the window subclass manager.
    unsafe {
        if msg == WM_SETCURSOR && w == hwnd as usize && l as u16 == HTCLIENT as u16 {
            SetCursor(std::ptr::null_mut());
            return 1;
        }
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(hwnd, Some(pointer), key);
        }
        DefSubclassProc(hwnd, msg, w, l)
    }
}

impl Drop for Override {
    fn drop(&mut self) {
        // SAFETY: the UI thread releases element state after the last frame
        // using it. Ask GPUI for its current cursor even on a stationary mouse.
        unsafe {
            let mut pos = POINT::default();
            if RemoveWindowSubclass(self.0, Some(pointer), self.1) != 0
                && GetCursorPos(&mut pos) != 0
                && WindowFromPoint(pos) == self.0
            {
                SendMessageW(self.0, WM_SETCURSOR, self.0 as usize, HTCLIENT as isize);
            }
        }
    }
}
