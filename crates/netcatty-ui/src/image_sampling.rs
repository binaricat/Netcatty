//! Reduce oversized display-only RGBA textures. Keep the original aspect ratio,
//! sample every pixel, and never let fully transparent pixels tint an edge.

/// Returns None when the source should be used unchanged. `minimum` is in device
/// pixels. Only integral blocks avoid shifting edges or clipping the last row.
pub fn prefilter_rgba(
    bytes: &[u8],
    (w, h): (u32, u32),
    (min_w, min_h): (u32, u32),
) -> Option<(u32, u32, Vec<u8>)> {
    if min_w == 0
        || min_h == 0
        || bytes.len() != (w as usize).checked_mul(h as usize)?.checked_mul(4)?
    {
        return None;
    }
    let mut step = 1;
    while step < 128
        && w / (step * 2) >= min_w
        && h / (step * 2) >= min_h
        && w % (step * 2) == 0
        && h % (step * 2) == 0
    {
        step *= 2;
    }
    if step == 1 {
        return None;
    }
    let area = step * step;
    let mut out = Vec::with_capacity(bytes.len() / area as usize);
    for y in (0..h as usize).step_by(step as usize) {
        for x in (0..w as usize).step_by(step as usize) {
            let mut rgb = [0u32; 3];
            let mut alpha = 0;
            for row in y..y + step as usize {
                let offset = (row * w as usize + x) * 4;
                for pixel in bytes[offset..offset + 4 * step as usize].chunks_exact(4) {
                    let a = u32::from(pixel[3]);
                    alpha += a;
                    for channel in 0..3 {
                        rgb[channel] += u32::from(pixel[channel]) * a;
                    }
                }
            }
            out.extend(rgb.map(|sum| ((sum + alpha / 2) / alpha.max(1)) as u8));
            out.push(((alpha + area / 2) / area) as u8);
        }
    }
    Some((w / step, h / step, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thin_edges_keep_coverage_and_color() {
        let data = [0, 148, 240, 255, 255, 0, 0, 0].repeat(32);
        let (w, h, small) = prefilter_rgba(&data, (8, 8), (2, 2)).unwrap();
        assert_eq!((w, h), (2, 2));
        assert_eq!(small, [0, 148, 240, 128].repeat(4));
        assert!(prefilter_rgba(&data, (8, 8), (5, 1)).is_none());
        assert!(prefilter_rgba(&data, (7, 8), (1, 1)).is_none());
    }
}
