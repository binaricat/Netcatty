use netcatty_chat_ui::ai::AiImageDimensions;
use std::sync::{Arc, LazyLock};
use svgtypes::{Length, LengthUnit, ViewBox};
use usvg::roxmltree;

/// Read only the root image geometry. SVG pixel lengths use the browser's 96 dpi.
/// Relative percentages don't give an image an intrinsic width or height.
fn dimensions(root: roxmltree::Node<'_, '_>) -> AiImageDimensions {
    let length = |name| {
        let value = root.attribute(name)?.trim().parse::<Length>().ok()?;
        let scale = match value.unit {
            LengthUnit::None | LengthUnit::Px => 1.,
            LengthUnit::In => 96.,
            LengthUnit::Cm => 96. / 2.54,
            LengthUnit::Mm => 96. / 25.4,
            LengthUnit::Pt => 96. / 72.,
            LengthUnit::Pc | LengthUnit::Em => 16.,
            LengthUnit::Ex => 8.,
            LengthUnit::Percent => return None,
        };
        let px = (value.number * scale) as f32;
        (px.is_finite() && px >= 0.).then_some(px)
    };
    let view_box = root
        .attribute("viewBox")
        .and_then(|s| s.parse::<ViewBox>().ok());
    AiImageDimensions {
        width: length("width"),
        height: length("height"),
        ratio: view_box
            .filter(|v| v.w > 0. && v.h > 0.)
            .map(|v| (v.w / v.h) as f32)
            .filter(|r| r.is_finite() && *r > 0.),
    }
}

/// Imported images are standalone documents. Resolve embedded data, but never
/// follow file references. The encoded attachment sent to the model is untouched.
pub(super) fn prepare(bytes: &[u8]) -> Option<(Vec<u8>, AiImageDimensions)> {
    let source = std::str::from_utf8(bytes).ok()?;
    let doc = roxmltree::Document::parse(source).ok()?;
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return None;
    }
    let geometry = dimensions(root);
    let (width, height) = match (geometry.width, geometry.height, geometry.ratio) {
        (None, None, Some(ratio)) => ((150. * ratio).min(300.), (300. / ratio).min(150.)),
        (width, height, ratio) => (
            width
                .or_else(|| height.zip(ratio).map(|(h, r)| h * r))
                .unwrap_or(300.),
            height
                .or_else(|| width.zip(ratio).map(|(w, r)| w / r))
                .unwrap_or(150.),
        ),
    };
    if !width.is_finite() || !height.is_finite() || width <= 0. || height <= 0. {
        return None;
    }
    let start = root.range().start + 1;
    let tag_end =
        start + source[start..].find(|ch: char| ch.is_whitespace() || ch == '/' || ch == '>')?;
    let mut normalized = source.to_owned();
    let mut original_lengths = root
        .attributes()
        .filter(|a| a.namespace().is_none() && matches!(a.name(), "width" | "height"))
        .map(|a| a.range())
        .collect::<Vec<_>>();
    original_lengths.sort_by_key(|r| std::cmp::Reverse(r.start));
    for range in original_lengths {
        normalized.replace_range(range, "");
    }
    normalized.insert_str(tag_end, &format!(r#" width="{width}" height="{height}""#));
    let mut options = usvg::Options::default();
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    if doc.descendants().any(|e| e.has_tag_name("text")) {
        static FONTS: LazyLock<Arc<usvg::fontdb::Database>> = LazyLock::new(|| {
            let mut fonts = usvg::fontdb::Database::new();
            fonts.load_system_fonts();
            Arc::new(fonts)
        });
        options.fontdb = FONTS.clone();
    }
    let tree = usvg::Tree::from_data(normalized.as_bytes(), &options).ok()?;
    let canonical = tree.to_string(&usvg::WriteOptions::default());
    // GPUI rasterizes an SVG at its declared dimensions. Keep its decoded
    // buffer within the largest 2x zoomed preview while preserving the viewBox.
    let size = tree.size();
    let max_scale = (1600. / size.width()).min(1400. / size.height());
    let scale = if geometry.width.is_none() && geometry.height.is_none() && geometry.ratio.is_some()
    {
        max_scale
    } else {
        max_scale.min(2.)
    };
    let display = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="0 0 {} {}">{canonical}</svg>"#,
        (size.width() * scale).max(1.),
        (size.height() * scale).max(1.),
        size.width(),
        size.height()
    );
    Some((display.into_bytes(), geometry))
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use serde_json::json;

    #[test]
    fn vector_preview_keeps_original_upload_and_renders_solid_edges() {
        let source = br##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="55">
            <rect width="100%" height="100%" fill="#00f"/>
            <image x="0" y="0" width="55" height="150" xlink:href="missing-decoration.png"/>
            </svg>"##;
        let file = super::super::ChatFile::from_record(&json!({
            "filename":"figure.svg","mediaType":"image/svg+xml","base64Data":STANDARD.encode(source)
        }))
        .unwrap();
        assert_eq!(STANDARD.decode(&file.file.base64_data).unwrap(), source);
        let preview = file.preview.as_ref().unwrap();
        assert!(!std::str::from_utf8(&preview.bytes)
            .unwrap()
            .contains("missing-decoration"));
        let tree = usvg::Tree::from_data(&preview.bytes, &usvg::Options::default()).unwrap();
        let size = tree.size().to_int_size();
        assert_eq!((size.width(), size.height()), (110, 300));
        let mut pixmap = resvg::tiny_skia::Pixmap::new(size.width(), size.height()).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
        for (x, y) in [(0, 0), (54, 150), (109, 299)] {
            let color = pixmap.pixel(x, y).unwrap();
            assert_eq!(
                (color.red(), color.green(), color.blue(), color.alpha()),
                (0, 0, 255, 255),
                "{x},{y}"
            );
        }
    }
}
