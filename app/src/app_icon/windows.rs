use std::{cell::RefCell, collections::HashMap};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{
        CreateIconFromResourceEx, DestroyIcon, GetSystemMetrics, SendMessageW, HICON, ICON_BIG,
        ICON_SMALL, SM_CXICON, SM_CXSMICON, WM_SETICON,
    },
};

struct Icon(HICON);
impl Drop for Icon {
    fn drop(&mut self) {
        unsafe {
            DestroyIcon(self.0);
        }
    }
}

thread_local! {
    // WM_SETICON does not copy the icon. Keep one handle per design and system
    // size until the UI thread exits so closing one window never frees another's icon.
    static ICONS: RefCell<HashMap<(&'static str, i32), Icon>> = RefCell::new(HashMap::new());
}

pub(super) fn apply(hwnd: HWND, variant: &'static super::Variant) {
    ICONS.with_borrow_mut(|icons| {
        for (kind, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
            let size = unsafe { GetSystemMetrics(metric) }.max(1);
            let icon = icons.entry((variant.id, size)).or_insert_with(|| {
                Icon(unsafe {
                    CreateIconFromResourceEx(
                        variant.platform_bytes.as_ptr(),
                        variant.platform_bytes.len() as u32,
                        1,
                        0x30000,
                        size,
                        size,
                        0,
                    )
                })
            });
            if !icon.0.is_null() {
                unsafe {
                    SendMessageW(hwnd, WM_SETICON, kind as usize, icon.0 as isize);
                }
            }
        }
    });
}
