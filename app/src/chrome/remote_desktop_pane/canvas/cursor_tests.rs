use super::*;
use gpui_kit::test::TestWindowExt;
use image::{Frame, RgbaImage};
struct Fixture(Arc<DesktopCursor>);
impl Render for Fixture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().relative().size_full().bg(rgb(0)).child(CursorLayer {
            id: "test-vnc-cursor".into(),
            cursor: self.0.clone(),
            mode: ScalingMode::Stretch,
            viewport: MonitorVirtualRect { left: 0, top: 0, width: 256, height: 128 },
        })
    }
}

#[::core::prelude::v1::test]
#[ignore = "requires a Metal headless renderer"]
fn vnc_cursor_hotspot_paints_at_the_local_pointer() {
    let mut app = HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(crate::assets::AppAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    app.allow_parking();
    let handle = app.update(|cx| {
        gpui_kit::init(cx);
        let (h, _) = gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(128.), px(128.)),
                ))),
                ..Default::default()
            },
            cx,
            |_, cx| {
                let pixels = RgbaImage::from_pixel(16, 16, image::Rgba([0, 0, 255, 255]));
                cx.new(|_| {
                    Fixture(Arc::new(DesktopCursor {
                        hotspot_x: 8,
                        hotspot_y: 4,
                        width: 16,
                        height: 16,
                        image: Some(Arc::new(RenderImage::new(vec![Frame::new(pixels)]))),
                    }))
                })
            },
        )
        .unwrap();
        h.into()
    });
    for offset in [0u32, 32] {
        app.run_until_parked();
        app.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            w.simulate_mouse_move(point(px(48. + offset as f32), px(48.)), cx);
            w.render_frame(cx);
        })
        .unwrap();
        let image = app.capture_screenshot(handle).unwrap();
        let scale = image.width() / 128;
        let pixel = |x: u32, y: u32| image.get_pixel(x * scale, y * scale).0;
        assert!(pixel(45 + offset, 45)[0] > 200, "inside cursor");
        assert!(pixel(43 + offset, 45)[0] < 30, "left of cursor");
        assert!(pixel(45 + offset, 43)[0] < 30, "above cursor");
        assert!(pixel(52 + offset, 50)[0] < 30, "right of cursor");
        if offset > 0 {
            assert!(pixel(45, 45)[0] < 30, "old cursor must disappear");
        }
    }
}
