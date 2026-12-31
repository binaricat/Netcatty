//! Verify that native large and small icon handles follow the selected design.
#[cfg(windows)]
struct Variant {
    id: &'static str,
    platform_bytes: &'static [u8],
}
#[cfg(windows)]
#[path = "../src/app_icon/windows.rs"]
mod native_windows;

#[cfg(windows)]
fn main() {
    use std::collections::HashSet;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, SendMessageW, ICON_BIG, ICON_SMALL, WM_GETICON,
        WS_OVERLAPPEDWINDOW,
    };
    macro_rules! designs { ($($id:literal),*) => { &[$(Variant { id: $id, platform_bytes: include_bytes!(concat!("../assets/brand/variants/",$id,".png")) }),*] }; }
    const DESIGNS: &[Variant] = designs!(
        "original",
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
    let class: Vec<_> = "STATIC\0".encode_utf16().collect();
    let create = || unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            50,
            50,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        )
    };
    let first = create();
    let second = create();
    assert!(!first.is_null() && !second.is_null());
    let mut handles = HashSet::new();
    let read = |hwnd| unsafe {
        [ICON_BIG, ICON_SMALL].map(|kind| SendMessageW(hwnd, WM_GETICON, kind as usize, 0))
    };
    for design in DESIGNS {
        native_windows::apply(first, design);
        native_windows::apply(second, design);
        let shown = read(first);
        assert!(
            shown.iter().all(|&handle| handle != 0),
            "Windows could not show {}",
            design.id
        );
        assert!(handles.insert(shown), "No change for {}", design.id);
        assert_eq!(shown, read(second));
    }
    unsafe {
        DestroyWindow(first);
    }
    native_windows::apply(second, &DESIGNS[0]);
    assert!(handles.contains(&read(second)));
    unsafe {
        DestroyWindow(second);
    }
    println!("Verified all 12 small and large icons on two Windows windows");
}
#[cfg(not(windows))]
fn main() {}
