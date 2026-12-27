use super::*;

#[derive(IntoElement)]
pub(super) struct DesktopCanvas {
    pub id: SharedString,
    pub frame: Arc<DesktopSurface>,
    pub mode: ScalingMode,
    pub viewport: Option<MonitorVirtualRect>,
}

// Track the last surface actually displayed in this window, not the last
// packet received. Skipped frames must neither upload nor strand atlas entries.
fn retire(old: &DesktopSurface, next: Option<&DesktopSurface>, window: &mut Window) {
    for (index, tile) in old.tiles.iter().enumerate() {
        if next
            .and_then(|surface| surface.tiles.get(index))
            .is_some_and(|new| Arc::ptr_eq(&new.image, &tile.image))
        {
            continue;
        }
        let _ = window.drop_image(tile.image.clone());
    }
}
impl RenderOnce for DesktopCanvas {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let frame = self.frame;
        let current = window.use_keyed_state(
            self.id,
            cx,
            |window, cx: &mut Context<Arc<DesktopSurface>>| {
                cx.on_release_in(window, |last, window, _| retire(last, None, window))
                    .detach();
                frame.clone()
            },
        );
        if !Arc::ptr_eq(current.read(cx), &frame) {
            let old = current.update(cx, |prev, _| std::mem::replace(prev, frame.clone()));
            retire(&old, Some(&frame), window);
        }
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let view = self.viewport.unwrap_or(MonitorVirtualRect {
                    left: 0,
                    top: 0,
                    width: frame.width,
                    height: frame.height,
                });
                let fw = view.width as f32;
                let fh = view.height as f32;
                let (left, top, w, h) = netcatty_rdp_core::desktop_bounds(
                    bounds.size.width.into(),
                    bounds.size.height.into(),
                    fw,
                    fh,
                    self.mode,
                );
                let scale = window.scale_factor();
                let edge = |p: f32| px((p * scale).round() / scale);
                let x = |offset: u32| {
                    edge(
                        f32::from(bounds.origin.x)
                            + left
                            + (offset as f32 - view.left as f32) * w / fw,
                    )
                };
                let y = |offset: u32| {
                    edge(
                        f32::from(bounds.origin.y)
                            + top
                            + (offset as f32 - view.top as f32) * h / fh,
                    )
                };
                let clip = Bounds::new(point(x(view.left), y(view.top)), size(px(w), px(h)))
                    .intersect(&bounds);
                window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                    for tile in &frame.tiles {
                        let origin = point(x(tile.x), y(tile.y));
                        let extent =
                            size(x(tile.x + tile.w) - origin.x, y(tile.y + tile.h) - origin.y);
                        let rect = Bounds::new(origin, extent);
                        if extent.width <= px(0.)
                            || extent.height <= px(0.)
                            || !rect.intersects(&clip)
                        {
                            continue;
                        }
                        // Crop the one-pixel filtering border out of the visible
                        // region. The canvas clips the whole desktop at its edges.
                        let dx = extent.width / tile.w as f32;
                        let dy = extent.height / tile.h as f32;
                        let padded = Bounds::new(
                            point(origin.x - dx, origin.y - dy),
                            size(extent.width + dx * 2., extent.height + dy * 2.),
                        );
                        let _ = window.paint_image(
                            rect,
                            padded,
                            Corners::default(),
                            tile.image.clone(),
                            0,
                            false,
                        );
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "tiles_tests.rs"]
mod tests;
