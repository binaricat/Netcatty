use super::*;
use crate::chrome::plugins::{PLUGIN_ASSET_MAX_EDGE_PX, PLUGIN_ASSET_MAX_OUTPUT_BYTES};
use std::io::Cursor;

pub(crate) fn decode_image(
    bytes: Vec<u8>,
    mask: Option<u8>,
    rotate: bool,
    small: bool,
) -> Option<(RenderImage, usize)> {
    let valid = |w: u32, h: u32| {
        w > 0
            && h > 0
            && w <= PLUGIN_ASSET_MAX_EDGE_PX
            && h <= PLUGIN_ASSET_MAX_EDGE_PX
            && w as usize * h as usize * 4 <= PLUGIN_ASSET_MAX_OUTPUT_BYTES
    };
    let mut raster = if let Ok(format) = image::guess_format(&bytes) {
        if !matches!(
            format,
            image::ImageFormat::Png | image::ImageFormat::WebP | image::ImageFormat::Jpeg
        ) {
            return None;
        }
        let (w, h) = image::ImageReader::with_format(Cursor::new(&bytes), format)
            .into_dimensions()
            .ok()?;
        if !valid(w, h) {
            return None;
        }
        image::load_from_memory_with_format(&bytes, format)
            .ok()?
            .into_rgba8()
    } else {
        netcatty_transport::plugin_host::rasterize_svg(
            &bytes,
            PLUGIN_ASSET_MAX_EDGE_PX,
            PLUGIN_ASSET_MAX_OUTPUT_BYTES / 4,
            None,
        )?
    };
    if small { raster = prefilter(raster); }
    for p in raster.pixels_mut() {
        if let Some(channel) = mask {
            // CSS monochrome filters keep the original coverage, including AA edges.
            p.0[..3].fill(channel);
        } else {
            p.0.swap(0, 2);
        }
    }
    if rotate {
        image::imageops::rotate180_in_place(&mut raster);
    }
    let cost = raster.len();
    Some((RenderImage::new(vec![image::Frame::new(raster)]), cost))
}

pub(super) fn image(
    view: &str,
    key: SharedString,
    p: &Value,
    scale: f32,
    cx: &mut App,
) -> AnyElement {
    let w = px(number(p, "width", 32.));
    let h = px(number(p, "height", 32.));
    let mask = match string(p, "maskColor") {
        "white" => Some(255),
        "black" => Some(0),
        _ => None,
    };
    // Two cache sizes only, even when an author animates the dimensions.
    let small = w.max(h) * scale <= px(SMALL_EDGE as f32);
    if let Some(image) = crate::runtime::plugin_host_views::image(
        view,
        string(p, "src"),
        mask,
        p["rotate180"] == true,
        small,
        cx,
    ) {
        crate::chrome::desktop_frame::DesktopFrame::new(key, image, |img| {
            img.w(w).h(h).object_fit(match string(p, "fit") {
                "cover" => ObjectFit::Cover,
                "fill" => ObjectFit::Fill,
                _ => ObjectFit::Contain,
            })
        })
        .into_any_element()
    } else {
        div()
            .w(w)
            .h(h)
            .truncate()
            .child(string(p, "alt").to_owned())
            .into_any_element()
    }
}

const SMALL_EDGE: u32 = 64;

// Bilinear sampling alone can miss thin lines when the texture is much
// larger than its display box. Average integral blocks before uploading,
// weighting RGB by coverage so transparent pixels cannot tint the ink.
// Never change the aspect ratio or undersample a narrow image.
fn prefilter(source: image::RgbaImage) -> image::RgbaImage {
    netcatty_ui::image_sampling::prefilter_rgba(
        &source, source.dimensions(), (SMALL_EDGE, SMALL_EDGE),
    )
    .and_then(|(w, h, bytes)| image::RgbaImage::from_raw(w, h, bytes))
    .unwrap_or(source)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn reducing_raster_images_keeps_thin_lines_and_ignores_hidden_colors() {
        let mut src = image::RgbaImage::from_pixel(128, 128, image::Rgba([255, 0, 0, 0]));
        for y in 0..128 {
            src.put_pixel(1, y, image::Rgba([0, 148, 240, 255]));
        }
        let small = prefilter(src);
        assert_eq!(small.dimensions(), (64, 64));
        for y in 0..64 {
            assert_eq!(small.get_pixel(0, y).0, [0, 148, 240, 128]);
            assert_eq!(small.get_pixel(1, y).0, [0; 4]);
        }
        for (before, after) in [
            ((256, 512), (64, 128)),
            ((256, 64), (256, 64)),
            ((129, 128), (129, 128)),
        ] {
            assert_eq!(
                prefilter(image::RgbaImage::new(before.0, before.1)).dimensions(),
                after
            );
        }
    }
}
