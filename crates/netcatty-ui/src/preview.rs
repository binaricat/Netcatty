//! User-provided previews only live while at least one view displays them.
//! Ordinary GPUI image assets stay loaded for the lifetime of the app.
use gpui_kit::*;
use std::{collections::HashMap, path::PathBuf, sync::Arc};

#[derive(Clone, Hash)]
enum Source {
    Bytes(Arc<Image>),
    File(PathBuf),
}

struct PreviewLoader;

impl Asset for PreviewLoader {
    type Source = Source;
    type Output = Result<Arc<RenderImage>, ImageCacheError>;

    fn load(
        source: Source,
        cx: &mut App,
    ) -> impl std::future::Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        let file = match &source {
            Source::File(path) => Some(ImgResourceLoader::load(
                Resource::Path(path.clone().into()),
                cx,
            )),
            Source::Bytes(_) => None,
        };
        async move {
            match source {
                Source::Bytes(image) => image.to_image_data(renderer).map_err(Into::into),
                Source::File(_) => file.unwrap().await,
            }
        }
    }
}

#[derive(Default)]
struct VisiblePreviews(HashMap<u64, usize>);
impl Global for VisiblePreviews {}

fn preview(source: Source) -> Img {
    let id = gpui_kit::hash(&source);
    img(move |window: &mut Window, cx: &mut App| {
        // The composer, message bubble and zoom view can share the same image.
        // Track each mount once, including when GPUI requests layout and paint separately.
        window.use_keyed_state(
            ("netcatty-preview", id),
            cx,
            |_, cx: &mut Context<Source>| {
                *cx.default_global::<VisiblePreviews>()
                    .0
                    .entry(id)
                    .or_default() += 1;
                cx.on_release(move |source, cx| {
                    let counts = &mut cx.global_mut::<VisiblePreviews>().0;
                    let count = counts.get_mut(&id).unwrap();
                    *count -= 1;
                    if *count == 0 {
                        counts.remove(&id);
                        if let Some(Ok(image)) = cx.fetch_asset::<PreviewLoader>(source) {
                            cx.drop_image(image, None);
                        }
                        cx.remove_asset::<PreviewLoader>(source);
                    }
                })
                .detach();
                source.clone()
            },
        );
        window.use_asset::<PreviewLoader>(&source, cx)
    })
}

pub fn image_preview(image: Arc<Image>) -> Img {
    preview(Source::Bytes(image))
}

pub fn file_preview(path: PathBuf) -> Img {
    preview(Source::File(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::test::TestWindowExt;

    struct Viewer {
        image: Arc<Image>,
        copies: usize,
    }

    impl Render for Viewer {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().children((0..self.copies).map(|index| {
                div()
                    .id(("preview", index))
                    .size(px(64.))
                    .child(image_preview(self.image.clone()).size_full())
            }))
        }
    }

    #[::core::prelude::v1::test]
    fn shared_preview_is_evicted_only_after_the_last_view_disappears() {
        let app = TestAppContext::build_with_text_system(
            TestDispatcher::new(0),
            None,
            Arc::new(NoopTextSystem),
        );
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32" fill="black"/></svg>"#;
        let image = Arc::new(Image::from_bytes(ImageFormat::Svg, svg.to_vec()));
        let source = Source::Bytes(image.clone());
        let (handle, viewer) = app.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| Viewer { image, copies: 2 })
            })
            .unwrap()
        });
        let mut ui = VisualTestContext::from_window(handle, &app);
        let paint = |ui: &mut VisualTestContext, copies| {
            ui.update(|window, cx| {
                viewer.update(cx, |viewer, cx| {
                    viewer.copies = copies;
                    cx.notify();
                });
                window.render_frame(cx);
            });
            ui.run_until_parked();
            ui.update(|window, cx| window.render_frame(cx));
        };
        paint(&mut ui, 2);
        let decoded = ui.update(|window, cx| {
            assert!(cx.has_asset::<PreviewLoader>(&source));
            let image = cx.fetch_asset::<PreviewLoader>(&source).unwrap().unwrap();
            assert!(window.has_image_atlas_entry(&image));
            image
        });
        paint(&mut ui, 1);
        ui.update(|window, cx| {
            assert!(cx.has_asset::<PreviewLoader>(&source));
            assert!(window.has_image_atlas_entry(&decoded));
        });
        paint(&mut ui, 0);
        ui.update(|window, cx| {
            assert!(cx.global::<VisiblePreviews>().0.is_empty());
            assert!(!cx.has_asset::<PreviewLoader>(&source));
            assert!(!window.has_image_atlas_entry(&decoded));
        });
    }
}
