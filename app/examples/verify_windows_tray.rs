//! Verify notification-area registration, icon changes, callbacks and teardown on Windows.

#[cfg(windows)]
#[path = "../src/shell/tray/windows.rs"]
mod native;
#[cfg(windows)]
use windows_sys::Win32::UI::{Shell::*, WindowsAndMessaging::*};

#[cfg(windows)]
use std::{
    cell::{Cell, RefCell},
    mem::size_of,
    rc::Rc,
};
#[cfg(windows)]
fn main() {
    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    let w = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            20,
            20,
            400,
            300,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        )
    };
    assert!(!w.is_null());
    unsafe {
        ShowWindow(w, SW_SHOW);
    }
    let opened = Rc::new(Cell::new(0));
    let received = Rc::new(RefCell::new(Vec::new()));
    let o = opened.clone();
    let r = received.clone();
    let item = native::StatusItem::new(w, None, move |event| match event {
        native::Event::Main => o.set(o.get() + 1),
        native::Event::Panel {
            monitor,
            anchor,
            work,
            scale,
        } => r.borrow_mut().push((
            monitor,
            anchor.left,
            anchor.top,
            anchor.right,
            anchor.bottom,
            work.right - work.left,
            work.bottom - work.top,
            scale,
        )),
    })
    .expect("Shell_NotifyIcon must accept a real icon");
    let data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: w,
        uID: 0x4e43,
        ..Default::default()
    };
    assert!(
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) } != 0,
        "item actually exists in shell"
    );
    macro_rules! variants{($($id:literal),*)=>{ $(assert!(item.set_variant(Some(include_bytes!(concat!("../assets/brand/variants/",$id,".png")))));)* };}
    variants!(
        "bright",
        "dark",
        "colorful",
        "high-contrast",
        "white-navy",
        "white-sky",
        "white-rose",
        "white-emerald",
        "white-amber",
        "white-violet",
        "rainbow"
    );
    assert!(item.set_variant(None));
    let taskbar: Vec<u16> = "TaskbarCreated\0".encode_utf16().collect();
    unsafe {
        assert_ne!(Shell_NotifyIconW(NIM_DELETE, &data), 0);
        SendMessageW(w, RegisterWindowMessageW(taskbar.as_ptr()), 0, 0);
        assert_ne!(
            Shell_NotifyIconW(NIM_MODIFY, &data),
            0,
            "restores after Explorer restart"
        );
        let pos = 100 | (200 << 16);
        let modern = 0x4e43u32 << 16;
        SendMessageW(w, WM_APP + 0x55a, pos, (modern | NIN_SELECT) as isize);
        SendMessageW(w, WM_APP + 0x55a, pos, (modern | WM_CONTEXTMENU) as isize);
        if opened.get() == 0 {
            SendMessageW(w, WM_APP + 0x55a, 0x4e43, WM_LBUTTONUP as isize);
            SendMessageW(w, WM_APP + 0x55a, 0x4e43, WM_RBUTTONUP as isize);
        }
    }
    assert_eq!(opened.get(), 1);
    {
        let rows = received.borrow();
        assert_eq!(rows.len(), 1);
        let (monitor, x, y, r, b, ww, hh, scale) = rows[0];
        assert!(monitor > 0 && r > x && b > y && ww > 0 && hh > 0 && scale > 0.);
        println!(
            "Icon added, 12 designs selected, Explorer restart restored it, left activated main, right returned {}x{} work area at {} DPI scale",
            ww, hh, scale
        );
    }
    drop(item);
    assert_eq!(
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) },
        0,
        "item removed on disable"
    );
    unsafe {
        DestroyWindow(w);
    }
}

#[cfg(not(windows))]
fn main() {}
