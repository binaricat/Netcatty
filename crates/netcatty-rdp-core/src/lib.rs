//! Pointer mapping, recording geometry and rate selection shared by RDP and VNC.

mod pixels;
pub use pixels::swap_red_blue;
mod pointer;
pub use pointer::{ScalingMode, desktop_bounds, map_viewport_to_framebuffer};

/// The recorder rejects empty frames before sizing the fixed video canvas.
pub fn recording_size(width: u32, height: u32) -> (u32, u32) {
    let scale = 1f64
        .min(1920. / f64::from(width))
        .min(1080. / f64::from(height));
    let even = |n| ((f64::from(n) * scale).floor() as u32).max(2) & !1;
    (even(width), even(height))
}

#[derive(Debug, PartialEq, Eq)]
pub struct FrameRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Center a resized desktop on the original canvas, leaving odd padding on the right or bottom.
pub fn aspect_fit((sw, sh): (u32, u32), (width, height): (u32, u32)) -> FrameRect {
    let scale = (f64::from(width) / f64::from(sw)).min(f64::from(height) / f64::from(sh));
    let fit = |n| ((f64::from(n) * scale).round() as u32).max(1);
    let w = fit(sw).min(width);
    let h = fit(sh).min(height);
    FrameRect {
        x: (width - w) / 2,
        y: (height - h) / 2,
        width: w,
        height: h,
    }
}

/// Return the effective frame rate and video bits per second as a pair.
pub fn recording_rate(requested_fps: u32) -> (u32, u32) {
    match requested_fps {
        5 => (5, 1_000_000),
        15 => (15, 2_500_000),
        _ => (10, 1_800_000),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recording_canvas_caps_each_axis_and_even_aligns_without_upscaling() {
        assert_eq!(recording_size(3840, 2160), (1920, 1080));
        assert_eq!(recording_size(2560, 1600), (1728, 1080));
        assert_eq!(recording_size(1281, 721), (1280, 720));
        assert_eq!(recording_size(4096, 1), (1920, 2));
    }

    #[test]
    fn resized_desktop_centers_inside_fixed_canvas() {
        assert_eq!(
            aspect_fit((1000, 1000), (1920, 1080)),
            FrameRect { x: 420, y: 0, width: 1080, height: 1080 }
        );
        assert_eq!(
            aspect_fit((3, 1), (16, 10)),
            FrameRect { x: 0, y: 2, width: 16, height: 5 }
        );
    }

    #[test]
    fn recording_bitrate_follows_effective_fps() {
        assert_eq!(recording_rate(5), (5, 1_000_000));
        assert_eq!(recording_rate(15), (15, 2_500_000));
        for fps in [0, 6, 10, 60] {
            assert_eq!(recording_rate(fps), (10, 1_800_000));
        }
    }
}
