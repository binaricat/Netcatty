use objc2_app_kit::{NSView, NSVisualEffectMaterial, NSVisualEffectView};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub(super) fn apply(window: &gpui_kit::Window, opacity: f32, blurred: bool) {
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
        return;
    };
    // SAFETY: GPUI borrows its rendering NSView on the AppKit main thread.
    let view: &NSView = unsafe { raw.ns_view.cast().as_ref() };
    let Some(native) = view.window() else { return };
    // In HUD mode the effect must stay at full strength. Composite the whole
    // Metal view once above it, including the opaque gpui-component root.
    let alpha = f64::from(opacity);
    native.setAlphaValue(if blurred { 1.0 } else { alpha });
    view.setAlphaValue(if blurred { alpha } else { 1.0 });
    if blurred {
        // GPUI inserts its effect below the renderer at index zero.
        if let Some(backdrop) = native
            .contentView()
            .and_then(|v| v.subviews().firstObject())
        {
            if let Some(effect) = backdrop.downcast_ref::<NSVisualEffectView>() {
                effect.setMaterial(NSVisualEffectMaterial::HUDWindow);
            }
        }
    }
}
