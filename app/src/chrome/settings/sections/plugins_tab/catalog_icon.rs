//! Catalog previews stay attached to the card that owns them. A new origin,
//! release or image digest never reuses a previously resolved image.
use super::super::*;
use super::shared::{find_catalog_entry_for_installed, render_plugin_brand_icon};
use crate::tokio_bridge::TokioRuntime;
use netcatty_domain::plugin_market::{CatalogEntry, SnapshotResourceRef, OFFICIAL_SOURCE_ID};
use netcatty_transport::plugin_host::download::fetch_catalog_icon;
use std::sync::Arc;

pub(super) fn render_catalog_icon(
    view: &SettingsWindowView,
    entry: &CatalogEntry,
    source_id: &str,
    origin: &str,
    dark: usize,
    size: f32,
    tokens: &NetcattyTokens,
) -> AnyElement {
    let installed = view
        .state
        .plugins
        .iter()
        .find(|p| p.id == entry.id && p.source.catalog_id() == Some(source_id))
        .filter(|p| find_catalog_entry_for_installed(view, p) == Some(entry));
    let fallback = render_plugin_brand_icon(
        installed.map(|p| &p.icons),
        entry.manifest.get("icon"),
        dark,
        size,
        tokens,
    );
    if installed.is_some() || entry.manifest["icon"]["kind"] == "theme" {
        return fallback;
    }
    let Some(asset) = entry.delivery_icons[dark]
        .as_ref()
        .or(entry.delivery_icons[1 - dark].as_ref())
    else {
        return fallback;
    };
    if source_id != OFFICIAL_SOURCE_ID
        && !view
            .state
            .plugin_sources
            .iter()
            .any(|s| s.enabled && s.source_id() == source_id && s.origin == origin)
    {
        return fallback;
    }
    CatalogIcon {
        key: format!(
            "catalog-preview:{source_id}:{}:{}:{}",
            entry.id, entry.commit, asset.sha256
        )
        .into(),
        origin: origin.to_owned(),
        official: source_id == OFFICIAL_SOURCE_ID,
        asset: asset.clone(),
        size,
        fallback,
    }
    .into_any_element()
}

#[derive(IntoElement)]
struct CatalogIcon {
    key: SharedString,
    origin: String,
    official: bool,
    asset: SnapshotResourceRef,
    size: f32,
    fallback: AnyElement,
}

pub(super) struct Preview {
    pub(super) image: Option<Arc<RenderImage>>,
    _load: Task<()>,
}

impl RenderOnce for CatalogIcon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            key,
            origin,
            official,
            asset,
            size,
            fallback,
        } = self;
        let state = preview(key, window, cx, async move {
            fetch_catalog_icon(&origin, official, &asset).await
        });
        if let Some(image) = state.read(cx).image.as_ref() {
            img(image.clone())
                .size(px(size))
                .flex_shrink_0()
                .object_fit(ObjectFit::Contain)
                .into_any_element()
        } else {
            fallback
        }
    }
}

pub(super) fn preview(
    key: SharedString,
    window: &mut Window,
    cx: &mut App,
    load: impl std::future::Future<Output = Option<image::RgbaImage>> + Send + 'static,
) -> Entity<Preview> {
    window.use_keyed_state(key, cx, move |window, cx: &mut Context<Preview>| {
        cx.on_release_in(window, |preview, window, _| {
            if let Some(image) = preview.image.take() {
                let _ = window.drop_image(image);
            }
        })
        .detach();
        let job = TokioRuntime::spawn(cx, load);
        let task = cx.spawn_in(window, async move |this, cx| {
            let Ok(Some(mut pixels)) = job.await else {
                return;
            };
            for pixel in pixels.pixels_mut() {
                pixel.0.swap(0, 2);
            }
            let image = Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]));
            let _ = this.update_in(cx, |state, window, _| {
                state.image = Some(image);
                window.refresh();
            });
        });
        Preview {
            image: None,
            _load: task,
        }
    })
}

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn marketplace_previews_release_images_when_cards_unmount() {
    use gpui_kit::test::TestWindowExt;
    struct Card {
        visible: bool,
        last: std::sync::Weak<RenderImage>,
    }
    impl Render for Card {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let mut root = div().size_full();
            if self.visible {
                let state = preview("test-preview".into(), window, cx, async {
                    Some(image::RgbaImage::new(72, 72))
                });
                if let Some(image) = state.read(cx).image.as_ref() {
                    self.last = Arc::downgrade(image);
                    root = root.child(img(image.clone()).size(px(32.0)));
                }
            }
            root
        }
    }
    let mut app = TestAppContext::single();
    // The downloader completes on a real Tokio worker outside the test scheduler.
    app.background_executor.allow_parking();
    app.update(gpui_kit::init);
    app.update(TokioRuntime::init);
    let (view, ui) = app.add_window_view(|_, _| Card {
        visible: false,
        last: Default::default(),
    });
    for cycle in 0..100 {
        for visible in [true, false] {
            ui.update(|_, cx| {
                view.update(cx, |v, cx| {
                    v.visible = visible;
                    cx.notify();
                })
            });
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
            loop {
                ui.run_until_parked();
                ui.update(|window, cx| window.render_frame(cx));
                if ui.read(|cx| view.read(cx).last.upgrade().is_some()) == visible {
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "cycle {cycle}, visible={visible}"
                );
                std::thread::yield_now();
            }
        }
    }
    // add_window_view retains its test context until TestAppContext::quit.
    drop(view);
    app.quit();
}
