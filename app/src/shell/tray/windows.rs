//! Windows notification-area item, owned by the main window's UI thread.
// The tray verifier also loads this file via #[path], outside the app module tree.
#[path = "windows/visibility.rs"]
pub(super) mod visibility;

use std::{cell::Cell, io::Cursor, mem::size_of};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        Shell::*,
        WindowsAndMessaging::*,
    },
};

const CALLBACK: u32 = WM_APP + 0x55a;
const ITEM_ID: u32 = 0x4e43;
const KEY_SELECT: u32 = NIN_SELECT + 1;

pub(super) enum Event {
    Main,
    Panel {
        monitor: u64,
        anchor: RECT,
        work: RECT,
        scale: f32,
    },
}

pub(super) struct StatusItem {
    state: Box<State>,
}

struct State {
    hwnd: HWND,
    publish: Box<dyn Fn(Event)>,
    variant: Cell<Option<&'static [u8]>>,
    icon: Cell<HICON>,
    modern: Cell<bool>,
    taskbar_created: u32,
}

fn icon_frame(directory: &[u8], edge: i32) -> Option<&[u8]> {
    let count = u16::from_le_bytes(directory.get(4..6)?.try_into().ok()?) as usize;
    let entries = directory.get(6..6 + count * 16)?.chunks_exact(16);
    let best = entries.min_by_key(|entry| {
        let width = if entry[0] == 0 {
            256
        } else {
            i32::from(entry[0])
        };
        ((width - edge).abs(), width < edge)
    })?;
    let offset = u32::from_le_bytes(best[12..16].try_into().ok()?) as usize;
    let length = u32::from_le_bytes(best[8..12].try_into().ok()?) as usize;
    directory.get(offset..offset.checked_add(length)?)
}

fn resized_variant(bytes: &[u8], edge: u32) -> Option<Vec<u8>> {
    use image::imageops::{FilterType, crop_imm, resize};
    let image = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (w, h) = image.dimensions();
    let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
    for (x, y, rgba) in image.enumerate_pixels() {
        if rgba[3] > 16 {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x);
            bottom = bottom.max(y);
        }
    }
    if left > right || top > bottom {
        return None;
    }
    let (l, t, r, b) = (
        left.saturating_sub(1),
        top.saturating_sub(1),
        (right + 1).min(w - 1),
        (bottom + 1).min(h - 1),
    );
    let side = (r - l + 1).max(b - t + 1).min(w).min(h);
    let x = ((l + r + 2).saturating_sub(side) / 2).min(w - side);
    let y = ((t + b + 2).saturating_sub(side) / 2).min(h - side);
    let crop = crop_imm(&image, x, y, side, side);
    let small = resize(&*crop, edge, edge, FilterType::Lanczos3);
    let mut data = Cursor::new(Vec::new());
    small.write_to(&mut data, image::ImageFormat::Png).ok()?;
    Some(data.into_inner())
}

impl State {
    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: ITEM_ID,
            ..Default::default()
        }
    }

    fn refresh(&self, add: bool) -> bool {
        let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
        let original = include_bytes!("../../../assets/tray/tray-icon.ico");
        let variant = self
            .variant
            .get()
            .and_then(|v| resized_variant(v, size as u32));
        let Some(frame) = variant.as_deref().or_else(|| icon_frame(original, size)) else {
            return false;
        };
        let icon = unsafe {
            CreateIconFromResourceEx(
                frame.as_ptr(),
                frame.len() as u32,
                1,
                0x30000,
                size,
                size,
                0,
            )
        };
        if icon.is_null() {
            return false;
        }
        let mut data = self.data();
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.hIcon = icon;
        data.uCallbackMessage = CALLBACK;
        for (to, from) in data.szTip.iter_mut().zip("Netcatty".encode_utf16()) {
            *to = from;
        }
        let ok = unsafe { Shell_NotifyIconW(if add { NIM_ADD } else { NIM_MODIFY }, &data) } != 0;
        if !ok {
            unsafe { DestroyIcon(icon) };
            return false;
        }
        let previous = self.icon.replace(icon);
        if !previous.is_null() {
            unsafe { DestroyIcon(previous) };
        }
        if add {
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            self.modern
                .set(unsafe { Shell_NotifyIconW(NIM_SETVERSION, &data) } != 0);
        }
        true
    }

    fn panel(&self, event_point: Option<POINT>) {
        let mut cursor = POINT::default();
        if let Some(point) = event_point {
            cursor = point
        } else if unsafe { GetCursorPos(&mut cursor) } == 0 {
            return;
        }
        let monitor = unsafe { MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
            return;
        }
        let (mut dpi, mut dpi_y) = (96, 96);
        if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y) } < 0 {
            dpi = 96;
        }
        let scale = dpi.max(1) as f32 / 96.;
        let slop = (96. * scale).round() as i32;
        let identifier = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: self.hwnd,
            uID: ITEM_ID,
            ..Default::default()
        };
        let mut anchor = RECT::default();
        let got = unsafe { Shell_NotifyIconGetRect(&identifier, &mut anchor) } >= 0;
        if !got
            || anchor.right <= anchor.left
            || anchor.bottom <= anchor.top
            || cursor.x < anchor.left - slop
            || cursor.x > anchor.right + slop
            || cursor.y < anchor.top - slop
            || cursor.y > anchor.bottom + slop
        {
            anchor = RECT {
                left: cursor.x,
                top: cursor.y,
                right: cursor.x + 1,
                bottom: cursor.y + 1,
            };
        }
        (self.publish)(Event::Panel {
            monitor: monitor as u64,
            anchor,
            work: info.rcWork,
            scale,
        });
    }
}

// SetWindowSubclass invokes this only on the owning UI thread. StatusItem keeps
// the boxed state at a stable address and removes the subclass before freeing it.
unsafe extern "system" fn messages(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    let state = unsafe { &*(data as *const State) };
    if msg == CALLBACK {
        let event = (l as u32) & 0xffff;
        if state.modern.get() {
            if matches!(event, NIN_SELECT | KEY_SELECT) {
                (state.publish)(Event::Main);
            }
            if event == WM_CONTEXTMENU {
                state.panel(Some(POINT {
                    x: w as i16 as i32,
                    y: (w >> 16) as i16 as i32,
                }));
            }
        } else {
            if event == WM_LBUTTONUP {
                (state.publish)(Event::Main);
            }
            if event == WM_RBUTTONUP {
                state.panel(None);
            }
        }
        return 0;
    }
    if msg == state.taskbar_created && msg != 0 {
        state.refresh(true);
    } else if matches!(msg, WM_DPICHANGED | WM_DISPLAYCHANGE | WM_SETTINGCHANGE) {
        state.refresh(false);
    }
    unsafe { DefSubclassProc(hwnd, msg, w, l) }
}

impl StatusItem {
    pub(super) fn new(
        hwnd: HWND,
        variant: Option<&'static [u8]>,
        publish: impl Fn(Event) + 'static,
    ) -> Option<Self> {
        let taskbar: Vec<u16> = "TaskbarCreated\0".encode_utf16().collect();
        let item = Self {
            state: Box::new(State {
                hwnd,
                variant: Cell::new(variant),
                publish: Box::new(publish),
                icon: Cell::new(std::ptr::null_mut()),
                modern: Cell::new(false),
                taskbar_created: unsafe { RegisterWindowMessageW(taskbar.as_ptr()) },
            }),
        };
        let ptr = &*item.state as *const State as usize;
        if unsafe { SetWindowSubclass(hwnd, Some(messages), ITEM_ID as usize, ptr) } == 0
            || !item.state.refresh(true)
        {
            return None;
        }
        Some(item)
    }
    pub(super) fn set_variant(&self, bytes: Option<&'static [u8]>) -> bool {
        self.state.variant.set(bytes);
        self.state.refresh(false)
    }
}
impl Drop for StatusItem {
    fn drop(&mut self) {
        unsafe {
            RemoveWindowSubclass(self.state.hwnd, Some(messages), ITEM_ID as usize);
            Shell_NotifyIconW(NIM_DELETE, &self.state.data());
            let icon = self.state.icon.get();
            if !icon.is_null() {
                DestroyIcon(icon);
            }
        }
    }
}
