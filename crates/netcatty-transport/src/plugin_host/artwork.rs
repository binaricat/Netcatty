//! Plugin artwork is decoded off the UI thread. Only pixels cross into the host.
//! Brand icons retain their separate, stricter manifest admission policy.
use super::package;
use image::{ImageFormat, ImageReader, RgbaImage};
use resvg::{tiny_skia, usvg};
use std::{io::Cursor, path::Path};

/// Shared SVG decoder for view images and package contributions. Never resolve
/// external references or embedded data, including nested SVG documents.
pub fn rasterize_svg(
    bytes: &[u8],
    max_edge: u32,
    max_pixels: usize,
    fit: Option<u32>,
) -> Option<RgbaImage> {
    let mut opt = usvg::Options::default();
    opt.image_href_resolver.resolve_string = Box::new(|_, _| None);
    opt.image_href_resolver.resolve_data = Box::new(|_, _, _| None);
    let svg = usvg::Tree::from_str(std::str::from_utf8(bytes).ok()?, &opt).ok()?;
    let mut size = svg.size().to_int_size();
    let edge = size.width().max(size.height());
    if edge > max_edge || size.width() as u64 * size.height() as u64 > max_pixels as u64 {
        return None;
    }
    let scale = fit.map_or(1., |target| target.min(max_edge) as f32 / edge as f32);
    if scale != 1. {
        size = size.scale_by(scale)?;
    }
    if size.width() as u64 * size.height() as u64 > max_pixels as u64 {
        return None;
    }
    let mut buffer = tiny_skia::Pixmap::new(size.width(), size.height())?;
    resvg::render(
        &svg,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut buffer.as_mut(),
    );
    // tiny-skia uses premultiplied color, unlike image::RgbaImage.
    let mut raster = RgbaImage::from_raw(size.width(), size.height(), buffer.take())?;
    for p in raster.pixels_mut() {
        let a = p.0[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut p.0[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    Some(raster)
}

pub(super) fn menu_pixels(dir: &Path, name: &str) -> Option<RgbaImage> {
    if !package::safe_name(name) {
        return None;
    }
    const EDGE: u32 = 4096;
    const SIZE: u32 = 64;
    let data = package::read_bounded(&dir.join(name), 512 * 1024).ok()?;
    let format = match Path::new(name)
        .extension()?
        .to_str()?
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => ImageFormat::Png,
        "webp" => ImageFormat::WebP,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "ico" => ImageFormat::Ico,
        "svg" => return rasterize_svg(&data, EDGE, 16 * 1024 * 1024, Some(SIZE)),
        _ => return None,
    };
    if image::guess_format(&data).ok()? != format {
        return None;
    }
    let mut reader = ImageReader::with_format(Cursor::new(data), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(EDGE);
    limits.max_image_height = Some(EDGE);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    Some(reader.decode().ok()?.thumbnail(SIZE, SIZE).to_rgba8())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contribution_artwork_is_bounded_and_never_resolves_references() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let pixels = image::RgbImage::from_pixel(100, 50, image::Rgb([250, 22, 5]));
        for name in ["a.png", "b.webp", "c.ico", "d.jpg", "e.jpeg"] {
            let file = dir.join(name);
            if name == "c.ico" {
                // ICO's embedded PNG must use 32-bit RGBA.
                image::DynamicImage::ImageRgb8(pixels.clone())
                    .to_rgba8()
                    .save(file)
                    .unwrap();
            } else {
                pixels.save(file).unwrap();
            }
            assert_eq!(menu_pixels(dir, name).expect(name).dimensions(), (64, 32));
        }
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="10" height="10" fill="red" opacity="0.5"/><image href="a.png" x="10" width="10" height="10"/></svg>"#;
        std::fs::write(dir.join("x.svg"), svg).unwrap();
        let image = menu_pixels(dir, "x.svg").unwrap();
        assert_eq!(image.dimensions(), (64, 32));
        assert_eq!(image.get_pixel(1, 1).0, [255, 0, 0, 128]);
        assert_eq!(image.get_pixel(50, 1).0[3], 0);
        assert!(rasterize_svg(svg.as_bytes(), 20, 199, None).is_none());
        assert!(rasterize_svg(svg.as_bytes(), 19, 200, None).is_none());
        std::fs::copy(dir.join("a.png"), dir.join("f.jpg")).unwrap();
        std::fs::write(dir.join("huge.png"), vec![0; 512 * 1024 + 1]).unwrap();
        for name in ["../a.png", "f.jpg", "huge.png", "x.html", "missing.svg"] {
            assert!(menu_pixels(dir, name).is_none());
        }
    }
}
