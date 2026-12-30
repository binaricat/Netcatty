use super::*;
use crate::runtime::rdp_vnc_runtime::surface::Tile;
use gpui_kit::test::TestWindowExt;

struct Screen(Option<Arc<DesktopSurface>>, Option<MonitorVirtualRect>);
impl Render for Screen {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .size_full()
            .bg(rgb(0x111111))
            .children(self.0.clone().map(|frame| DesktopCanvas {
                id: "test-desktop".into(),
                frame,
                viewport: self.1,
                mode: ScalingMode::Stretch,
            }))
    }
}

fn tile(x: u32, w: u32, bgra: [u8; 4]) -> Tile {
    let pixels = image::RgbaImage::from_pixel(w + 2, 130, image::Rgba(bgra));
    Tile {
        x,
        y: 0,
        w,
        h: 128,
        image: Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])),
    }
}

#[::core::prelude::v1::test]
#[cfg(target_os = "macos")]
#[ignore = "requires a macOS Metal device"]
fn native_tiled_desktop_retains_only_visible_images() {
    let mut app = HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(crate::assets::AppAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    app.update(|cx| gpui_kit::init(cx));
    let mut screen = None;
    let window: AnyWindowHandle = app
        .open_window(size(px(343.), px(170.)), |_, cx| {
            let view = cx.new(|_| Screen(None, None));
            screen = Some(view.clone());
            view
        })
        .unwrap()
        .into();
    let screen = screen.unwrap();
    let draw = |app: &mut HeadlessAppContext, tiles: Option<Vec<Tile>>| {
        app.update_window(window, |_, w, cx| {
            screen.update(cx, |view, cx| {
                view.0 = tiles.map(|tiles| {
                    Arc::new(DesktopSurface {
                        width: 437,
                        height: 128,
                        tiles,
                    })
                });
                cx.notify();
            });
            w.render_frame(cx);
        })
        .unwrap();
    };
    let left = tile(0, 256, [0, 0, 255, 255]);
    let right = tile(256, 181, [0, 0, 255, 255]);
    draw(&mut app, Some(vec![left.clone(), right.clone()]));
    let initial = app.capture_screenshot(window).unwrap();
    assert!(initial.get_pixel(10, 10)[0] > 240);
    if let Some((x, y, p)) = initial
        .enumerate_pixels()
        .find(|(_, _, p)| p[0] <= 240 || p[1] >= 10 || p[2] >= 10)
    {
        panic!("gap at ({x},{y}): {p:?}, frame {:?}", initial.dimensions());
    }
    for step in 0..100 {
        let next = tile(256, 181, [255, step, 0, 255]);
        draw(&mut app, Some(vec![left.clone(), next]));
    }
    let updated = app.capture_screenshot(window).unwrap();
    assert!(
        updated.get_pixel(10, 10)[0] > 240 && updated.get_pixel(updated.width() - 10, 10)[2] > 240
    );
    // Selecting the second monitor must exclude the first monitor even when
    // a previously uploaded frame is reused and contains both monitors.
    app.update_window(window, |_, w, cx| {
        screen.update(cx, |view, cx| {
            view.1 = Some(MonitorVirtualRect {
                left: 256,
                top: 0,
                width: 181,
                height: 128,
            });
            cx.notify();
        });
        w.render_frame(cx);
    })
    .unwrap();
    let cropped = app.capture_screenshot(window).unwrap();
    assert!(cropped.get_pixel(10, 10)[2] > 240 && cropped.get_pixel(10, 10)[0] < 10);
    app.update_window(window, |_, w, _| w.remove_window())
        .unwrap();
}

// Metal only exposes rendered pixels. The test atlas also exposes membership.
#[::core::prelude::v1::test]
fn tiled_desktop_releases_only_replaced_or_hidden_images() {
    let app = TestAppContext::build_with_text_system(
        TestDispatcher::new(0),
        None,
        Arc::new(NoopTextSystem),
    );
    let (handle, screen) = app.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| Screen(None, None))
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    let paint = |ui: &mut VisualTestContext, tiles: Option<Vec<Tile>>| {
        ui.update(|w, cx| {
            screen.update(cx, |view, cx| {
                view.0 = tiles.map(|tiles| {
                    Arc::new(DesktopSurface {
                        width: 437,
                        height: 128,
                        tiles,
                    })
                });
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
    };
    let left = tile(0, 256, [0, 0, 255, 255]);
    let mut right = tile(256, 181, [0, 0, 255, 255]);
    paint(&mut ui, Some(vec![left.clone(), right.clone()]));
    for step in 0..100 {
        let next = tile(256, 181, [255, step, 0, 255]);
        paint(&mut ui, Some(vec![left.clone(), next.clone()]));
        ui.update(|w, _| {
            assert!(w.has_image_atlas_entry(&left.image));
            assert!(w.has_image_atlas_entry(&next.image));
            assert!(!w.has_image_atlas_entry(&right.image));
        });
        right = next;
    }
    paint(&mut ui, None);
    ui.update(|w, _| {
        assert!(!w.has_image_atlas_entry(&left.image));
        assert!(!w.has_image_atlas_entry(&right.image));
    });
}

#[::core::prelude::v1::test]
#[cfg(target_os = "macos")]
#[ignore = "requires a macOS Metal device"]
fn dynamic_retina_preserves_single_pixel_stripes() {
    struct Stripes(Arc<DesktopSurface>);
    impl Render for Stripes {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().relative().size_full().child(DesktopCanvas {
                id: "retina-stripes".into(),
                frame: self.0.clone(),
                viewport: None,
                mode: ScalingMode::DynamicResize,
            })
        }
    }

    let mut app = HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(crate::assets::AppAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    app.update(|cx| gpui_kit::init(cx));
    let (w, h, _) = super::super::monitors::initial(640., 480., 2.);
    let (width, height) = (u32::from(w), u32::from(h));
    let mut tiles = Vec::new();
    for x in (0..width).step_by(256) {
        let pixels = image::RgbaImage::from_fn(258, height + 2, |i, _| {
            let value = if i.clamp(1, 256) % 2 == 1 { 0 } else { 255 };
            image::Rgba([value, value, value, 255])
        });
        tiles.push(Tile {
            x, y: 0, w: 256, h: height,
            image: Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])),
        });
    }
    let surface = Arc::new(DesktopSurface { width, height, tiles });
    let window = app.open_window(size(px(640.), px(480.)), |_, cx| {
        cx.new(|_| Stripes(surface))
    }).unwrap().into();
    app.simulate_window_scale_factor_change(window, 2.);
    app.update_window(window, |_, w, cx| w.render_frame(cx)).unwrap();
    let output = app.capture_screenshot(window).unwrap();
    assert_eq!(output.dimensions(), (width, height));
    for x in 0..width {
        let sample = output.get_pixel(x, height / 2)[0];
        assert!(if x % 2 == 0 { sample < 10 } else { sample > 245 }, "column {x} = {sample}");
    }
    app.update_window(window, |_, w, _| w.remove_window()).unwrap();
}
