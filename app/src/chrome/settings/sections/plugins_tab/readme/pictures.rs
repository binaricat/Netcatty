use super::*;
use netcatty_domain::plugin_market::{CatalogEntry, SnapshotResourceRef, OFFICIAL_SOURCE_ID};
use regex::Regex;
use std::{
    collections::BTreeMap,
    sync::{Arc, LazyLock},
};

#[derive(Debug)]
pub(super) struct Picture {
    path: String,
    alt: String,
}

impl Picture {
    fn new(path: &str, alt: &str) -> Option<Self> {
        // This is a lookup key only. Never pass a README URL to GPUI.
        if !path.starts_with("/assets/") || path.len() > 80 {
            return None;
        }
        Some(Self {
            path: path.into(),
            alt: decode_html_entities(alt),
        })
    }
}

pub(super) fn extract(input: &str, dark: bool) -> Vec<Picture> {
    static IMAGES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?is)<picture\b[^>]*>.*?</picture\s*>|<img\b[^>]*>|!\[([^\]\n]*)\]\(\s*<?(/assets/[a-f0-9]{64}\.(?:png|webp))>?(?:\s+[^)]+)?\)"
    ).unwrap()
    });
    static TAGS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)<(source|img)\b[^>]*>").unwrap());
    static ATTR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?is)\s(srcset|src|media|alt)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#)
            .unwrap()
    });
    if !input.contains("/assets/") {
        return vec![];
    }
    IMAGES
        .captures_iter(input)
        .filter_map(|m| {
            if let Some(path) = m.get(2) {
                return Picture::new(path.as_str(), &m[1]);
            }
            let mut fallback = None;
            let mut selected = None;
            let mut alt = "";
            for tag in TAGS.captures_iter(m.get(0)?.as_str()) {
                let mut src = "";
                let mut media = String::new();
                let image = tag[1].eq_ignore_ascii_case("img");
                for attr in ATTR.captures_iter(tag.get(0)?.as_str()) {
                    let value = attr
                        .get(2)
                        .or_else(|| attr.get(3))
                        .or_else(|| attr.get(4))?
                        .as_str();
                    match attr[1].to_ascii_lowercase().as_str() {
                        "src" if image => src = value,
                        "srcset" if !image => src = value,
                        "alt" if image => alt = value,
                        "media" => media = value.to_ascii_lowercase(),
                        _ => {}
                    }
                }
                if image {
                    fallback = Some(src);
                } else if media.contains(if dark { "dark" } else { "light" }) {
                    selected = Some(src);
                }
            }
            Picture::new(selected.or(fallback)?, alt)
        })
        .take(8)
        .collect()
}

pub(super) type Images = BTreeMap<String, Arc<RenderImage>>;

pub(super) fn element(picture: Picture, images: &Images) -> AnyElement {
    let Some(image) = images.get(&picture.path) else {
        return div().child(picture.alt).into_any_element();
    };
    let size = image.size(0);
    // Img assigns its natural pixel height when height is auto. Let the
    // containing box compute the aspect ratio, then fill that box explicitly.
    div()
        .w_full()
        .min_w_0()
        .aspect_ratio(size.width.0 as f32 / size.height.0 as f32)
        .child(
            img(image.clone())
                .debug_selector(|| "plugin-readme-image".into())
                .size_full()
                .object_fit(ObjectFit::Contain)
                .rounded(px(6.)),
        )
        .into_any_element()
}

#[derive(IntoElement)]
pub(super) struct Article {
    blocks: Vec<ReadmeBlock>,
    assets: Vec<SnapshotResourceRef>,
    origin: String,
    official: bool,
    tokens: NetcattyTokens,
}
impl Article {
    pub(super) fn new(
        md: &str,
        entry: &CatalogEntry,
        source: &str,
        origin: &str,
        dark: bool,
        tokens: NetcattyTokens,
    ) -> Self {
        let blocks = parse_readme_blocks(md, dark);
        let mut assets = Vec::new();
        for block in &blocks {
            if let ReadmeBlock::Pictures(row) = block {
                for pic in row {
                    if let Some(r) = entry.readme_images.iter().find(|r| r.path == pic.path) {
                        if !assets.contains(r) {
                            assets.push(r.clone());
                        }
                    }
                }
            }
        }
        Self {
            blocks,
            assets,
            origin: origin.into(),
            official: source == OFFICIAL_SOURCE_ID,
            tokens,
        }
    }
}

impl RenderOnce for Article {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut images = Images::new();
        for asset in self.assets {
            let key = format!("readme:{}:{}", self.origin, asset.sha256).into();
            let path = asset.path.clone();
            let origin = self.origin.clone();
            let official = self.official;
            let state = super::super::catalog_icon::preview(key, window, cx, async move {
                netcatty_transport::plugin_host::download::fetch_readme_image(
                    &origin, official, &asset,
                )
                .await
            });
            if let Some(image) = state.read(cx).image.as_ref() {
                images.insert(path, image.clone());
            }
        }
        render_blocks(self.blocks, &self.tokens, &images)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn plugin_readme_theme_and_table_images_exclude_remote_and_code() {
        let a = format!("/assets/{}.webp", "a".repeat(64));
        let b = format!("/assets/{}.png", "b".repeat(64));
        let md = format!(
            r#"<picture>
          <source media="(prefers-color-scheme: dark)" srcset="{a}">
          <img src='{b}' alt="Workbench">
        </picture>
| Dark | Light |
| ---- | ----- |
| ![One]({a}) | ![Two]({b}) |
<img src="https://example.org/{a}">
```html
<img src="{b}">
```"#
        );
        for (dark, want) in [(false, &b), (true, &a)] {
            let rows: Vec<_> = parse_readme_blocks(&md, dark)
                .into_iter()
                .filter_map(|block| match block {
                    ReadmeBlock::Pictures(row) => Some(row),
                    _ => None,
                })
                .collect();
            assert_eq!(rows.len(), 2);
            assert_eq!(&rows[0][0].path, want);
            assert_eq!(rows[1].len(), 2);
            assert_eq!(rows[1][1].alt, "Two");
        }
    }
}

#[cfg(test)]
mod live {
    use super::{parse_readme_blocks, ReadmeBlock};
    #[tokio::test]
    #[ignore = "uses the live public plugin registry"]
    async fn plugin_readme_verified_live_catalog() {
        use netcatty_domain::plugin_market::DISTRIBUTION_ORIGIN as ORIGIN;
        use netcatty_transport::plugin_host::download::{
            fetch_catalog_readme, fetch_readme_image, fetch_remote_catalog,
        };
        let result = fetch_remote_catalog(ORIGIN, true).await;
        assert!(result.error.is_none(), "{:?}", result.error);
        let mut count = 0;
        for entry in result
            .entries
            .iter()
            .filter(|entry| !entry.readme_images.is_empty())
        {
            let markdown = fetch_catalog_readme(entry, ORIGIN, true).await.unwrap();
            let mut paths = std::collections::BTreeSet::new();
            for dark in [false, true] {
                for block in parse_readme_blocks(&markdown, dark) {
                    if let ReadmeBlock::Pictures(row) = block {
                        paths.extend(row.into_iter().map(|picture| picture.path));
                    }
                }
            }
            for asset in &entry.readme_images {
                assert!(
                    paths.contains(&asset.path),
                    "missing {} in {}",
                    asset.path,
                    entry.id
                );
                let image = fetch_readme_image(ORIGIN, true, asset).await.unwrap();
                assert!((1..=1024).contains(&image.width().max(image.height())));
                count += 1;
            }
            eprintln!(
                "{}: {} verified images",
                entry.id,
                entry.readme_images.len()
            );
        }
        assert!(count > 0);
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn plugin_readme_table_picture_has_nonzero_scaled_bounds() {
    use gpui_kit::test::TestWindowExt;
    struct Screen(Images, String);
    impl Render for Screen {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(400.)).child(render_blocks(
                parse_readme_blocks(&self.1, false),
                &NetcattyTokens::midnight(),
                &self.0,
            ))
        }
    }
    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let path = format!("/assets/{}.webp", "a".repeat(64));
    let md = format!(
        "|Test|Other|\n|---|---|\n|![test]({path})|![two](/assets/{}.png)|",
        "b".repeat(64)
    );
    let image = Arc::new(RenderImage::new(vec![image::Frame::new(
        image::RgbaImage::new(640, 400),
    )]));
    let (_, ui) = app.add_window_view(|_, _| Screen(BTreeMap::from([(path, image)]), md));
    ui.update(|w, cx| w.render_frame(cx));
    let bounds = ui
        .debug_bounds("plugin-readme-image")
        .expect("visible screenshot");
    assert!(
        bounds.size.width > px(100.) && bounds.size.width <= px(200.),
        "{bounds:?}"
    );
    assert!(
        (f32::from(bounds.size.width) / f32::from(bounds.size.height) - 1.6).abs() < 0.04,
        "{bounds:?}"
    );
}
