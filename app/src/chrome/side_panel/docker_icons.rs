use gpui_kit::*;
use regex::RegexSet;
use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Deserialize)]
struct Tile {
    path: String,
    background: u32,
}

#[derive(Deserialize)]
struct Rule {
    pattern: String,
    literal: Option<String>,
    exclude_suffix: Option<String>,
    #[serde(flatten)]
    tile: Tile,
}

#[derive(Deserialize)]
struct Catalog {
    fallback: Tile,
    rules: Vec<Rule>,
}

static ICONS: LazyLock<(Catalog, RegexSet)> = LazyLock::new(|| {
    let catalog: Catalog =
        serde_json::from_str(include_str!("../../../assets/docker-icons/rules.json"))
            .expect("validated bundled Docker icon catalog");
    let patterns = regex::RegexSetBuilder::new(catalog.rules.iter().map(|r| r.pattern.as_str()))
        .case_insensitive(true)
        .build()
        .expect("validated Docker icon matchers");
    (catalog, patterns)
});

fn resolve(image: &str) -> &'static Tile {
    let (catalog, patterns) = &*ICONS;
    let repository = image
        .split(':')
        .next()
        .unwrap_or_default()
        .rsplit('/')
        .next()
        .unwrap_or_default();
    let image = image.to_ascii_lowercase();
    let repository = repository.to_ascii_lowercase();
    let first_match = |subject: &str| {
        patterns.matches(subject).into_iter().find(|index| {
            let rule = &catalog.rules[*index];
            match (&rule.literal, &rule.exclude_suffix) {
                (Some(literal), Some(suffix)) => subject
                    .match_indices(literal)
                    .any(|(offset, text)| !subject[offset + text.len()..].starts_with(suffix)),
                _ => true,
            }
        })
    };
    first_match(&repository)
        .into_iter()
        .chain(first_match(&image))
        .min()
        .map(|index| &catalog.rules[index].tile)
        .unwrap_or(&catalog.fallback)
}

pub(super) fn docker_image_icon(image: &str) -> AnyElement {
    let tile = resolve(image);
    div()
        .debug_selector(move || format!("docker-image-{}", tile.path))
        .size(px(36.0))
        .flex_shrink_0()
        .rounded(px(6.0))
        .bg(rgb(tile.background))
        .flex()
        .items_center()
        .justify_center()
        .child(
            img(tile.path.as_str())
                .size(px(24.0))
                .rounded(px(4.0))
                .object_fit(ObjectFit::Contain),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::AppAssets;
    #[::core::prelude::v1::test]
    fn real_image_names_use_ordered_official_rules_and_all_tiles_are_embedded() {
        let (catalog, _) = &*ICONS;
        assert_eq!(
            resolve("registry:5000/tools/POSTGRES:16-alpine").path,
            "docker-icons/postgresql.svg"
        );
        assert_eq!(
            resolve("unknown.example/anonymous:7").path,
            catalog.fallback.path
        );
        assert_ne!(resolve("hivemq").path, "docker-icons/hive.svg");
        assert_eq!(
            resolve("company/hive-service").path,
            "docker-icons/hive.svg"
        );
        assert_ne!(resolve("javascript").path, "docker-icons/openjdk.svg");
        assert_eq!(resolve("java").path, "docker-icons/openjdk.svg");
        for tile in catalog
            .rules
            .iter()
            .map(|r| &r.tile)
            .chain([&catalog.fallback])
        {
            let asset = AppAssets
                .load(&tile.path)
                .unwrap()
                .expect("missing Docker tile");
            assert!(
                if tile.path.ends_with(".png") {
                    asset.starts_with(b"\x89PNG\r\n\x1a\n")
                } else {
                    std::str::from_utf8(&asset).unwrap().contains("<svg")
                },
                "{}",
                tile.path
            );
        }
    }
}
