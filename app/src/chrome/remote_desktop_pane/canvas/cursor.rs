use super::*;
use crate::runtime::rdp_vnc_runtime::DesktopCursor;

#[derive(IntoElement)]
pub(super) struct CursorLayer {
    pub id: SharedString,
    pub cursor: Arc<DesktopCursor>,
    pub mode: ScalingMode,
    pub viewport: MonitorVirtualRect,
}

fn retire(cursor: &DesktopCursor, window: &mut Window) {
    if let Some(image) = cursor.image.as_ref() {
        let _ = window.drop_image(image.clone());
    }
}

impl RenderOnce for CursorLayer {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let cursor = self.cursor;
        let current = window.use_keyed_state(
            self.id,
            cx,
            |window, cx: &mut Context<Arc<DesktopCursor>>| {
                cx.on_release_in(window, |old, w, _| retire(old, w))
                    .detach();
                cursor.clone()
            },
        );
        if !Arc::ptr_eq(current.read(cx), &cursor) {
            let old = current.update(cx, |prev, _| std::mem::replace(prev, cursor.clone()));
            retire(&old, window);
        }
        let layer = canvas(
            |bounds, w, _| w.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hit, w, _| {
                let position = w.mouse_position();
                if !bounds.contains(&position) || !hit.is_hovered(w) {
                    return;
                }
                #[cfg(target_os = "macos")]
                hide_system_pointer(w);
                let Some(image) = cursor.image.as_ref() else {
                    return;
                };
                let fw = self.viewport.width.max(1) as f32;
                let fh = self.viewport.height.max(1) as f32;
                let (_, _, rw, rh) = netcatty_rdp_core::desktop_bounds(
                    bounds.size.width.into(),
                    bounds.size.height.into(),
                    fw,
                    fh,
                    self.mode,
                );
                let sx = rw / fw;
                let sy = rh / fh;
                let origin = point(
                    position.x - px(cursor.hotspot_x as f32 * sx),
                    position.y - px(cursor.hotspot_y as f32 * sy),
                );
                let extent = size(
                    px(cursor.width as f32 * sx),
                    px(cursor.height as f32 * sy),
                );
                let rect = Bounds::new(origin, extent);
                let _ = w.paint_image(rect, rect, Corners::default(), image.clone(), 0, false);
            },
        )
        .absolute()
        .inset_0();
        div()
            .absolute()
            .inset_0()
            .debug_selector(|| "rd-vnc-cursor".into())
            .child(layer)
    }
}

// AppKit restores the pointer automatically on the next motion, including
// a move outside the window. Do not change the global hide/unhide counter.
#[cfg(target_os = "macos")]
fn hide_system_pointer(w: &Window) {
    if !cfg!(test) && w.is_window_active() && w.is_window_hovered() {
        // SAFETY: GPUI paints on the AppKit main thread.
        unsafe {
            let _: () = objc2::msg_send![objc2::class!(NSCursor), setHiddenUntilMouseMoves: true];
        }
    }
}

#[cfg(all(test, feature = "ui-tests", target_os = "macos"))]
#[path = "cursor_tests.rs"]
mod tests;
