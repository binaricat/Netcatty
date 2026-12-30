use super::{RemoteDesktopSnipRect, RgbImage};
use resvg::tiny_skia::{Pixmap, Transform};
use std::fmt::Write;

// Ticks belong to the full desktop. Neither crop boundary is a grid line.
fn ticks(start: u16, span: u16, pixels: u32) -> impl Iterator<Item = (u16, f64, bool)> {
    let end = start + span;
    let step = if span <= 500 { 50 } else { 100 };
    let has_major = (start / 100 + 1) * 100 < end;
    ((start / step + 1) * step..end)
        .step_by(step as usize)
        .map(move |tick| {
            let pos = f64::from(tick - start) / f64::from(span) * f64::from(pixels);
            (tick, pos, tick % 100 == 0 || !has_major)
        })
}

pub(super) fn draw(image: &mut RgbImage, crop: Option<RemoteDesktopSnipRect>) -> Option<()> {
    let (w, h) = image.dimensions();
    let (x, y, cw, ch) = crop.map_or((0, 0, 1000, 1000), |r| (r.x, r.y, r.width, r.height));
    let font = if w < 480 || h < 320 { 10 } else { 11 };
    let bh = font + 4;
    let mut svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}">"#);
    let mut labels = String::new();
    for (vertical, start, span, pixels) in [(true, x, cw, w), (false, y, ch, h)] {
        for (tick, pos, label) in ticks(start, span, pixels) {
            let p = pos.round() + 0.5;
            let path = if vertical {
                format!("M{p} 0V{h}")
            } else {
                format!("M0 {p}H{w}")
            };
            let (dash, width, halo, color, opacity) = if tick % 100 == 0 {
                ("none", 2.2, 0.45, "#22d3ee", 0.62)
            } else {
                ("4 4", 1.4, 0.30, "white", 0.32)
            };
            write!(
                svg,
                r#"<g stroke-dasharray="{dash}">
                <path d="{path}" stroke="black" stroke-width="{width}" stroke-opacity="{halo}"/>
                <path d="{path}" stroke="{color}" stroke-opacity="{opacity}"/></g>"#
            )
            .unwrap();
            if !label {
                continue;
            }
            let bw = (tick.to_string().len() as u32 * font * 6).div_ceil(10) + 6;
            let (bx, by) = if vertical {
                let left = (pos - f64::from(bw) / 2.).round() as u32;
                (left.min(w.saturating_sub(bw + 2)).max(2), 3)
            } else {
                let top = (pos - f64::from(bh) / 2.).round() as u32;
                (3, top.min(h.saturating_sub(bh + 2)).max(bh + 6))
            };
            write!(labels, r##"<g transform="translate({bx} {by})">
                <rect width="{bw}" height="{bh}" fill="#09090b" fill-opacity="0.78"/>
                <text x="3" y="{font}" font-family="JetBrains Mono" font-weight="600" font-size="{font}" fill="#e0f2fe" fill-opacity="0.96">{tick}</text></g>"##).unwrap();
        }
    }
    if labels.is_empty() {
        return Some(());
    }
    svg.push_str(&labels);
    svg.push_str("</svg>");
    let mut options = usvg::Options::default();
    options.fontdb_mut().load_font_data(
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/fonts/JetBrainsMono-SemiBold.ttf"
        ))
        .to_vec(),
    );
    let tree = usvg::Tree::from_str(&svg, &options).ok()?;
    let mut layer = Pixmap::new(w, h)?;
    resvg::render(&tree, Transform::identity(), &mut layer.as_mut());
    // tiny-skia stores premultiplied RGBA, the encoder expects opaque RGB.
    for (pixel, ink) in image.pixels_mut().zip(layer.data().chunks_exact(4)) {
        if ink[3] != 0 {
            for (base, &color) in pixel.0.iter_mut().zip(ink) {
                *base = color + ((u16::from(*base) * u16::from(255 - ink[3]) + 127) / 255) as u8;
            }
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::super::{RenderImage, encode_bytes};
    use super::*;

    #[test]
    fn global_ticks_exclude_edges_and_label_isolated_minor() {
        assert_eq!(
            ticks(100, 100, 400).collect::<Vec<_>>(),
            [(150, 200., true)]
        );
        assert_eq!(ticks(450, 50, 17).count(), 0);
        assert_eq!(ticks(200, 500, 500).next(), Some((250, 50., false)));
        assert_eq!(ticks(200, 501, 501).next(), Some((300, 100., true)));
    }

    #[test]
    fn encoded_grid_preserves_source_and_marks_final_pixels() {
        let frame = RenderImage::new(vec![image::Frame::new(image::RgbaImage::from_pixel(
            2000,
            1000,
            image::Rgba([40, 40, 40, 255]),
        ))]);
        let rect = Some(RemoteDesktopSnipRect {
            x: 100,
            y: 300,
            width: 200,
            height: 200,
            pixel_width: 0,
            pixel_height: 0,
        });
        let plain = encode_bytes(&frame, rect, false, false).unwrap();
        let (mime, data, w, h) = encode_bytes(&frame, rect, true, false).unwrap();
        assert_eq!((mime.as_str(), w, h), ("image/png", 400, 200));
        let png = image::load_from_memory(&data).unwrap().into_rgb8();
        assert_eq!(png.get_pixel(0, 0).0, [40; 3]);
        assert!(png.get_pixel(200, 70)[2] > 140);
        assert!(png.get_pixel(100, 64)[0] > 80);
        assert_eq!(png.get_pixel(100, 69).0, [40; 3]);
        for (x, y) in [(190, 4), (4, 94)] {
            assert!((x..x + 20).any(|i| (y..y + 12).any(|j| png.get_pixel(i, j)[2] > 190)));
        }
        assert_eq!(encode_bytes(&frame, rect, false, true).unwrap(), plain);
        for (high, width) in [(false, 1280), (true, 1920)] {
            let (mime, data, w, h) = encode_bytes(&frame, None, true, high).unwrap();
            assert_eq!((mime.as_str(), w, h), ("image/jpeg", width, width / 2));
            let jpg = image::load_from_memory(&data).unwrap().into_rgb8();
            assert!(jpg.get_pixel(width / 10, 47)[1] > 90);
            assert!(jpg.get_pixel(width / 20, 47)[1] < 60);
        }
    }
}
