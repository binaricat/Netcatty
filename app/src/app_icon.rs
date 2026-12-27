//! The settings thumbnails and macOS Dock use different original artwork.
use gpui_kit::{App, Global};

pub struct Variant {
    pub id: &'static str,
    pub label: &'static str,
    pub thumbnail: &'static str,
    thumbnail_bytes: &'static [u8],
    pub platform_bytes: &'static [u8],
}

macro_rules! variant {
    ($id:literal, $key:literal) => {
        Variant {
            id: $id,
            label: concat!("settings.appearance.appIcon.", $key),
            thumbnail: concat!("brand/variants/", $id, ".png"),
            thumbnail_bytes: include_bytes!(concat!("../assets/brand/variants/previews/", $id, ".png")),
            #[cfg(not(target_os = "macos"))]
            platform_bytes: include_bytes!(concat!("../assets/brand/variants/", $id, ".png")),
            #[cfg(target_os = "macos")]
            platform_bytes: include_bytes!(concat!("../assets/brand/variants/macos/", $id, ".png")),
        }
    };
}

pub const GROUPS: &[(&str, &[Variant])] = &[
    (
        "settings.appearance.appIcon.group.classic",
        &[
            variant!("original", "original"),
            variant!("bright", "bright"),
            variant!("dark", "dark"),
            variant!("colorful", "colorful"),
            variant!("high-contrast", "highContrast"),
        ],
    ),
    (
        "settings.appearance.appIcon.group.white",
        &[
            variant!("white-navy", "whiteNavy"),
            variant!("white-sky", "whiteSky"),
            variant!("white-rose", "whiteRose"),
            variant!("white-emerald", "whiteEmerald"),
            variant!("white-amber", "whiteAmber"),
            variant!("white-violet", "whiteViolet"),
        ],
    ),
    (
        "settings.appearance.appIcon.group.special",
        &[variant!("rainbow", "rainbow")],
    ),
];

pub fn resolve(id: &str) -> &'static Variant {
    // The first GPUI preview saved these two IDs in camelCase.
    let id = match id {
        "whiteNavy" => "white-navy",
        "highContrast" => "high-contrast",
        id => id,
    };
    GROUPS
        .iter()
        .flat_map(|(_, group)| *group)
        .find(|v| v.id == id)
        .unwrap_or(&GROUPS[0].1[0])
}

pub fn thumbnail_bytes(path: &str) -> Option<&'static [u8]> {
    GROUPS
        .iter()
        .flat_map(|(_, group)| *group)
        .find(|v| v.thumbnail == path)
        .map(|v| v.thumbnail_bytes)
}

pub struct ActiveIcon(pub &'static str);
impl Global for ActiveIcon {}

pub fn select(variant: &'static Variant, cx: &mut App) -> bool {
    if cx
        .try_global::<ActiveIcon>()
        .is_some_and(|v| v.0 == variant.id)
    {
        return true;
    }
    #[cfg(target_os = "macos")]
    if let Some(main) = objc2::MainThreadMarker::new() {
        if !apply_dock(variant, main) {
            return false;
        }
    }
    cx.set_global(ActiveIcon(variant.id));
    #[cfg(windows)]
    crate::shell::tray::update_icon(variant, cx);
    #[cfg(any(windows, target_os = "linux"))]
    cx.defer(move |cx| {
        for handle in cx.windows() {
            let _ = handle.update(cx, |_, window, _| apply_window(window, variant));
        }
    });
    true
}

#[cfg(target_os = "macos")]
fn dock_image(variant: &Variant) -> Option<objc2::rc::Retained<objc2_app_kit::NSImage>> {
    use objc2::AnyThread;
    use objc2_app_kit::NSImage;
    use objc2_foundation::{NSData, NSSize};
    let data = NSData::with_bytes(variant.platform_bytes);
    let image = NSImage::initWithData(NSImage::alloc(), &data)?;
    // AppKit snapshots the logical size at display scale. Keep the original
    // 1024px artwork without asking for a 2048px backing image on Retina.
    image.setSize(NSSize::new(256., 256.));
    Some(image)
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn dock_icons_keep_full_artwork_at_a_bounded_logical_size() {
    for variant in GROUPS.iter().flat_map(|(_, group)| *group) {
        let image = dock_image(variant).expect(variant.id);
        assert_eq!(image.size(), objc2_foundation::NSSize::new(256., 256.));
        let rep = image.representations().objectAtIndex(0);
        assert_eq!((rep.pixelsWide(), rep.pixelsHigh()), (1024, 1024), "{}", variant.id);
    }
}

#[cfg(target_os = "macos")]
pub fn apply_dock(variant: &Variant, main: objc2::MainThreadMarker) -> bool {
    use objc2_app_kit::NSApplication;
    let Some(image) = dock_image(variant) else {
        return false;
    };
    // AppKit owns the application-wide image and is called only from its main thread.
    unsafe {
        NSApplication::sharedApplication(main).setApplicationIconImage(Some(&image));
    }
    true
}

#[cfg(windows)]
#[path = "app_icon/windows.rs"]
mod windows;
#[cfg(target_os = "linux")]
#[path = "app_icon/x11.rs"]
mod x11;

#[cfg(any(windows, target_os = "linux"))]
pub fn track_new_windows(cx: &mut App) {
    cx.observe_new::<gpui_kit::base::Root>(|_, window, cx| {
        if let (Some(window), Some(active)) = (window, cx.try_global::<ActiveIcon>()) {
            apply_window(window, resolve(active.0));
        }
    })
    .detach();
}

#[cfg(any(windows, target_os = "linux"))]
fn apply_window(window: &gpui_kit::Window, variant: &'static Variant) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    match handle.as_raw() {
        #[cfg(windows)]
        RawWindowHandle::Win32(h) => windows::apply(h.hwnd.get() as _, variant),
        #[cfg(target_os = "linux")]
        RawWindowHandle::Xcb(h) => apply_x11(h.window.get(), variant),
        #[cfg(target_os = "linux")]
        RawWindowHandle::Xlib(h) => apply_x11(h.window as u32, variant),
        _ => {}
    }
}

#[cfg(target_os = "linux")]
fn apply_x11(window: u32, variant: &'static Variant) {
    if let (Ok(pixels), Ok((conn, _))) = (x11::icon_pixels(variant.platform_bytes), x11rb::connect(None)) {
        let _ = x11::set_window_icon(&conn, window, &pixels);
    }
}
