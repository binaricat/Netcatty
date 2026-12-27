//! Bounded two-pass SIXEL rasterization. The first pass validates geometry
//! and repeat counts before allocating a pixel buffer.
use image::{Rgba, RgbaImage};

/// DCS P2=1 requests transparency. Otherwise capture the active background
/// at the DCS boundary, respecting inverse SGR and the program's OSC palette.
pub(super) fn background(inner: &super::EngineInner) -> Rgba<u8> {
    use crate::themes::{default_dark_theme, resolve_ansi_color};
    use vte::ansi::Color;
    let cell = &inner.term.grid().cursor.template;
    let color = if cell.flags.contains(super::CellFlags::INVERSE) {
        cell.fg
    } else {
        cell.bg
    };
    let index = match color {
        Color::Spec(rgb) => return Rgba([rgb.r, rgb.g, rgb.b, 255]),
        Color::Named(name) => name as usize,
        Color::Indexed(index) => index as usize,
    };
    if let Some(rgb) = inner.term.colors()[index] {
        return Rgba([rgb.r, rgb.g, rgb.b, 255]);
    }
    let fallback;
    let palette = if let Some(palette) = &inner.base_palette {
        palette
    } else {
        fallback = default_dark_theme().palette();
        &fallback
    };
    let rgb = resolve_ansi_color(color, palette, false, false, false).to_rgb();
    let byte = |v: f32| (v * 255.).round() as u8;
    Rgba([byte(rgb.r), byte(rgb.g), byte(rgb.b), byte(rgb.a)])
}

fn number(data: &mut &[u8]) -> Option<usize> {
    let mut v = 0usize;
    while let Some((&b, tail)) = data.split_first() {
        if !b.is_ascii_digit() {
            break;
        }
        v = v.checked_mul(10)?.checked_add(usize::from(b - b'0'))?;
        *data = tail;
    }
    Some(v)
}

fn params(data: &mut &[u8]) -> Option<[usize; 5]> {
    let mut values = [0; 5];
    for v in &mut values {
        *v = number(data)?;
        if let Some(tail) = data.strip_prefix(b";") {
            *data = tail;
        } else {
            break;
        }
    }
    Some(values)
}

pub(super) const REGISTER_COUNT: usize = 4096;

/// The image addon's default palette uses VT340 colors in the first
/// sixteen registers, followed by the ANSI cube and grayscale ramp.
fn initial_palette() -> Vec<Rgba<u8>> {
    let mut colors = vec![Rgba([0; 4]); REGISTER_COUNT];
    let vt340 = [
        [0, 0, 0],
        [51, 51, 204],
        [204, 33, 33],
        [51, 204, 51],
        [204, 51, 204],
        [51, 204, 204],
        [204, 204, 51],
        [135, 135, 135],
        [66, 66, 66],
        [84, 84, 153],
        [153, 66, 66],
        [84, 153, 84],
        [153, 84, 153],
        [84, 153, 153],
        [153, 153, 84],
        [204, 204, 204],
    ];
    for (slot, [r, g, b]) in colors.iter_mut().zip(vt340) {
        *slot = Rgba([r, g, b, 255]);
    }
    let cube = [0, 95, 135, 175, 215, 255];
    for (i, slot) in colors[16..232].iter_mut().enumerate() {
        *slot = Rgba([cube[i / 36], cube[(i / 6) % 6], cube[i % 6], 255]);
    }
    for (i, slot) in colors[232..256].iter_mut().enumerate() {
        let value = 8 + i as u8 * 10;
        *slot = Rgba([value, value, value, 255]);
    }
    colors
}

/// DEC hue starts at blue. Use single-precision color levels like
/// the xterm SIXEL decoder, including the intermediate hue offsets.
fn hls(h: usize, l: usize, s: usize) -> Option<Rgba<u8>> {
    if h > 360 || l > 100 || s > 100 {
        return None;
    }
    let hue = (h + 240) as f32 / 360.;
    let light = l as f32 / 100.;
    let saturation = s as f32 / 100.;
    let high = if light < 0.5 {
        light * (1. + saturation)
    } else {
        light + saturation - light * saturation
    };
    let low = 2. * light - high;
    let slope = (high - low) * 6.;
    let channel = |phase: f32| {
        let t = if phase > 1. { phase - 1. } else { phase };
        let value = if t < 1. / 6. {
            low + slope * t
        } else if t < 0.5 {
            high
        } else if t < 2. / 3. {
            low + slope * (2. / 3. - f64::from(t)) as f32
        } else {
            low
        };
        (value * 255.).round() as u8
    };
    Some(Rgba([
        channel(hue + 1. / 3.),
        channel(hue),
        channel(hue - 1. / 3.),
        255,
    ]))
}

fn pass(
    mut data: &[u8],
    limit: usize,
    mut out: Option<&mut RgbaImage>,
    colors: &mut [Rgba<u8>],
) -> Option<(u32, u32)> {
    let (mut w, mut h, mut x, mut y) = (0usize, 0usize, 0usize, 0usize);
    let mut ink = Rgba([255; 4]);
    let mut work = limit * 2;
    while let Some((&mut_byte, tail)) = data.split_first() {
        let mut byte = mut_byte;
        data = tail;
        let mut count = 1;
        if byte == b'!' {
            count = number(&mut data)?.max(1);
            let (next, rest) = data.split_first()?;
            byte = *next;
            data = rest;
        }
        match byte {
            b'$' => x = 0,
            b'-' => {
                x = 0;
                y += 6;
            }
            b'"' => {
                let [_, _, width, height, _] = params(&mut data)?;
                w = w.max(width);
                h = h.max(height);
            }
            b'#' => {
                let [id, mode, r, g, b] = params(&mut data)?;
                // The validation pass never touches the live palette. Malformed
                // or oversized frames cannot change a later image's colors.
                if out.is_some() {
                    let index = id % colors.len();
                    let register = &mut colors[index];
                    if mode == 1 {
                        if let Some(color) = hls(r, g, b) {
                            *register = color;
                        }
                    } else if mode == 2 {
                        let channel = |p: usize| ((p.min(100) * 255 + 50) / 100) as u8;
                        *register = Rgba([channel(r), channel(g), channel(b), 255]);
                    }
                    ink = *register;
                }
            }
            b'?'..=b'~' => {
                work = work.checked_sub(count)?;
                let end = x.checked_add(count)?;
                w = w.max(end);
                let bits = byte - b'?';
                h = h.max(y + usize::try_from(8 - bits.leading_zeros()).ok()?.max(1));
                if let Some(image) = out.as_deref_mut() {
                    for row in 0..6 {
                        if bits & (1 << row) != 0 {
                            for col in x..end {
                                image.put_pixel(col as u32, (y + row) as u32, ink);
                            }
                        }
                    }
                }
                x = end;
            }
            b'\r' | b'\n' | b'\t' | b' ' => {}
            _ => return None,
        }
        if w > 8192 || h > 8192 || y > 8192 || w * h > limit {
            return None;
        }
    }
    Some((w as u32, h as u32))
}

#[derive(Default)]
pub(super) struct Palette(Vec<Rgba<u8>>, Option<usize>);

impl Palette {
    pub fn set_limit(&mut self, limit: usize) {
        self.1 = Some(limit.clamp(1, REGISTER_COUNT));
    }

    pub fn decode(&mut self, data: &[u8], limit: usize, background: Rgba<u8>) -> Option<RgbaImage> {
        let (w, h) = pass(data, limit, None, &mut [])?;
        if w == 0 || h == 0 {
            return None;
        }
        if self.0.is_empty() {
            self.0 = initial_palette();
        }
        let mut image = RgbaImage::from_pixel(w, h, background);
        pass(
            data,
            limit,
            Some(&mut image),
            &mut self.0[..self.1.unwrap_or(REGISTER_COUNT)],
        )?;
        Some(image)
    }
}
