use gpui_kit::{rgb, rgba, Rgba};

// As in browser form controls, composite a translucent authored color over
// the scheme's canvas, then switch the mark when contrast would drop below 3:1.
pub(super) fn checked_colors(accent: u32, dark: bool, disabled: bool) -> (Rgba, Rgba) {
    if disabled {
        return if dark {
            (rgb(0x757575), rgb(0x3b3b3b))
        } else {
            (rgb(0xd3d3d3), rgb(0xeeeeee))
        };
    }
    let mut fill = rgba(accent);
    if fill.a != 1. {
        let canvas = if dark { 18. / 255. } else { 1. };
        let blend = |c| fill.a * c + (1. - fill.a) * canvas;
        fill = Rgba {
            r: blend(fill.r),
            g: blend(fill.g),
            b: blend(fill.b),
            a: 1.,
        };
    }
    let linear = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let l = 0.2126 * linear(fill.r) + 0.7152 * linear(fill.g) + 0.0722 * linear(fill.b);
    let use_dark = if dark {
        (l + 0.05) >= 3. * (linear(59. / 255.) + 0.05)
    } else {
        (l + 0.05) * 3. > 1.05
    };
    (fill, rgb(if use_dark { 0x3b3b3b } else { 0xffffff }))
}

#[test]
fn checkbox_accent_contrast_matches_both_browser_schemes() {
    let light = rgb(0xffffff);
    let dark = rgb(0x3b3b3b);
    for (scheme, below, above) in [
        (false, 0x949494ff, 0x959595ff),
        (true, 0x848484ff, 0x858585ff),
    ] {
        assert_eq!(checked_colors(below, scheme, false), (rgba(below), light));
        assert_eq!(checked_colors(above, scheme, false), (rgba(above), dark));
    }
    assert_eq!(checked_colors(0, false, false), (light, dark));
    assert_eq!(checked_colors(0, true, false), (rgb(0x121212), light));
    assert_eq!(
        checked_colors(0xff0000ff, true, true),
        (rgb(0x757575), dark)
    );
    assert_eq!(
        checked_colors(0x000000ff, false, true),
        (rgb(0xd3d3d3), rgb(0xeeeeee))
    );
}
