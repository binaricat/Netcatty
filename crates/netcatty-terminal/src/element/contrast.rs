//! xterm's minimum-contrast rule uses opaque sRGB channels, stepping each
//! channel 10% toward black or white until the requested contrast is reached.
use gpui_kit::{rgb, Hsla};
use netcatty_domain::appearance::{contrast_ratio_rgb, relative_luminance_rgb, RgbColor};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct ContrastCache(HashMap<(u32, u32, u8), Hsla>);

impl ContrastCache {
    pub fn foreground(&mut self, ch: char, fg: Hsla, bg: Hsla, ratio: u8, dim: bool) -> Hsla {
        if ratio <= 1 || matches!(ch as u32,0xe0a4..=0xe0d6|0x2500..=0x259f) {
            return fg;
        }
        let ratio = ratio.min(21);
        let key = (
            u32::from(fg.to_rgb()),
            u32::from(bg.to_rgb()),
            if dim { ratio } else { ratio * 2 },
        );
        *self
            .0
            .entry(key)
            .or_insert_with(|| adjust(fg, bg, f64::from(key.2) / 2.))
    }
}

fn channels(color: Hsla) -> RgbColor {
    let c = color.to_rgb();
    RgbColor {
        red: f64::from((c.r * 255.).round()),
        green: f64::from((c.g * 255.).round()),
        blue: f64::from((c.b * 255.).round()),
    }
}

fn adjust(original: Hsla, background: Hsla, ratio: f64) -> Hsla {
    let fg = channels(original);
    let bg = channels(background);
    if contrast_ratio_rgb(bg, fg) >= ratio {
        return original;
    }
    let approach = |lighter: bool| {
        let target = if lighter { 255. } else { 0. };
        let mut c = fg;
        loop {
            let next = |v: f64| v + (target - v).signum() * ((target - v).abs() * 0.1).ceil();
            let adjusted = RgbColor {
                red: next(c.red),
                green: next(c.green),
                blue: next(c.blue),
            };
            let contrast = contrast_ratio_rgb(bg, adjusted);
            if adjusted == c || contrast >= ratio {
                return (adjusted, contrast);
            }
            c = adjusted;
        }
    };
    let lighter = relative_luminance_rgb(fg) >= relative_luminance_rgb(bg);
    let (mut best, contrast) = approach(lighter);
    if contrast < ratio {
        let (other, other_contrast) = approach(!lighter);
        if other_contrast > contrast {
            best = other;
        }
    }
    rgb((best.red as u32) << 16 | (best.green as u32) << 8 | best.blue as u32).into()
}

#[cfg(test)]
#[test]
fn light_and_dark_contrast_preserve_box_drawing_and_dim_text() {
    let mut cache = ContrastCache::default();
    let fg = rgb(0x515151).into();
    let bg = rgb(0x505050).into();
    let adjusted = cache.foreground('A', fg, bg, 7, false);
    assert!(contrast_ratio_rgb(channels(adjusted), channels(bg)) >= 7.);
    let dim = cache.foreground('A', fg, bg, 7, true);
    assert!(contrast_ratio_rgb(channels(dim), channels(bg)) >= 3.5);
    assert!(relative_luminance_rgb(channels(dim)) < relative_luminance_rgb(channels(adjusted)));
    for ch in ['─', '█', '\u{e0b0}'] {
        assert_eq!(cache.foreground(ch, fg, bg, 7, false), fg);
    }
    assert_eq!(cache.foreground('A', fg, bg, 1, false), fg);
    let dark = cache.foreground('A', rgb(0xeeeeee).into(), rgb(0xffffff).into(), 21, false);
    assert_eq!(dark, Hsla::from(rgb(0)));
}
