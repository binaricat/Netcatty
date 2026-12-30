//! Window-local lifetime for frames that are replaced rather than reused.
//! GPUI's image atlas outlives the CPU image and keys each upload by image ID.
use gpui_kit::*;
use std::sync::Arc;

#[derive(IntoElement)]
pub(crate) struct DesktopFrame {
    slot: ElementId,
    frame: Arc<RenderImage>,
    image: Img,
}

impl DesktopFrame {
    pub(crate) fn new(
        slot: impl Into<ElementId>,
        frame: Arc<RenderImage>,
        style: impl FnOnce(Img) -> Img,
    ) -> Self {
        Self {
            slot: slot.into(),
            image: style(img(frame.clone())),
            frame,
        }
    }
}

impl RenderOnce for DesktopFrame {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Release only this window's copy. A detached window has its own atlas.
        let current = window.use_keyed_state(
            self.slot,
            cx,
            |window, cx: &mut Context<Arc<RenderImage>>| {
                cx.on_release_in(window, |last, window, _| {
                    let _ = window.drop_image(last.clone());
                })
                .detach();
                self.frame.clone()
            },
        );
        if !Arc::ptr_eq(current.read(cx), &self.frame) {
            let old = current.update(cx, |frame, _| std::mem::replace(frame, self.frame));
            let _ = window.drop_image(old);
        }
        self.image
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::*;
    use gpui_kit::test::TestWindowExt;

    struct Screen(Option<Arc<RenderImage>>);

    impl Render for Screen {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().children(
                self.0
                    .clone()
                    .map(|frame| DesktopFrame::new("screen", frame, |image| image.size_full())),
            )
        }
    }

    #[::core::prelude::v1::test]
    fn replacing_and_hiding_frames_releases_old_images() {
        let app = TestAppContext::build_with_text_system(
            TestDispatcher::new(0),
            None,
            Arc::new(NoopTextSystem),
        );
        let (handle, screen) = app.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| Screen(None))
            })
            .unwrap()
        });
        let mut ui = VisualTestContext::from_window(handle, &app);
        let paint = |ui: &mut VisualTestContext, frame: Option<Arc<RenderImage>>| {
            ui.update(|window, cx| {
                screen.update(cx, |screen, cx| {
                    screen.0 = frame;
                    cx.notify();
                });
                window.render_frame(cx);
            });
            ui.run_until_parked();
        };
        let make = |width| {
            Arc::new(RenderImage::new(vec![image::Frame::new(
                image::RgbaImage::new(width, 32),
            )]))
        };
        let mut current = make(32);
        paint(&mut ui, Some(current.clone()));
        paint(&mut ui, Some(current.clone()));
        ui.update(|window, _| assert!(window.has_image_atlas_entry(&current)));
        for width in 32..52 {
            let next = make(width);
            paint(&mut ui, Some(next.clone()));
            ui.update(|window, _| {
                assert!(!window.has_image_atlas_entry(&current));
                assert!(window.has_image_atlas_entry(&next));
            });
            current = next;
        }
        paint(&mut ui, None);
        ui.update(|window, _| assert!(!window.has_image_atlas_entry(&current)));
        paint(&mut ui, Some(current.clone()));
        ui.update(|window, _| assert!(window.has_image_atlas_entry(&current)));
    }
}
