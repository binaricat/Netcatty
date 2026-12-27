/// Remote desktop canvas scaling modes for accurate pointer coordinate translation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScalingMode {
    /// Aspect-ratio-preserving fit centered inside viewport (letterboxed / pillarboxed).
    #[default]
    Fit,
    /// Native 1:1 framebuffer pixels centered when smaller than the viewport.
    ActualSize,
    /// Stretch framebuffer to fill the entire viewport.
    Stretch,
    /// Dynamic resize (framebuffer tracks viewport 1:1).
    DynamicResize,
}

/// The canvas and pointer hit-testing must use the same scaling and centering.
pub fn desktop_bounds(viewport_w:f32, viewport_h:f32, fbw:f32, fbh:f32, mode:ScalingMode) -> (f32,f32,f32,f32) {
    match mode {
        // Dynamic resize paints the previous frame with Contain until the peer responds.
        ScalingMode::Fit | ScalingMode::DynamicResize => {
            let scale = (viewport_w / fbw).min(viewport_h / fbh);
            let rw = fbw * scale;
            let rh = fbh * scale;
            let rx = (viewport_w - rw) * 0.5;
            let ry = (viewport_h - rh) * 0.5;
            (rx, ry, rw, rh)
        }
        ScalingMode::ActualSize => {
            let rx = (viewport_w - fbw) * 0.5;
            let ry = (viewport_h - fbh) * 0.5;
            (rx, ry, fbw, fbh)
        }
        ScalingMode::Stretch => (0.0, 0.0, viewport_w, viewport_h),
    }
}

/// Map a viewport-local pointer coordinate `(local_x, local_y)` into exact framebuffer
/// pixel coordinates `(fb_x, fb_y)`. Returns `None` if the pointer lies outside the
/// active rendered framebuffer rectangle (e.g., inside letterbox/pillarbox margins).
pub fn map_viewport_to_framebuffer(
    viewport_w: f32,
    viewport_h: f32,
    fb_w: u16,
    fb_h: u16,
    mode: ScalingMode,
    local_x: f32,
    local_y: f32,
) -> Option<(u16, u16)> {
    if !viewport_w.is_finite()
        || !viewport_h.is_finite()
        || !local_x.is_finite()
        || !local_y.is_finite()
        || viewport_w <= 0.0
        || viewport_h <= 0.0
        || fb_w == 0
        || fb_h == 0
    {
        return None;
    }

    if local_x < 0.0 || local_y < 0.0 || local_x >= viewport_w || local_y >= viewport_h {
        return None;
    }

    let fbw = f32::from(fb_w);
    let fbh = f32::from(fb_h);

    let (rx, ry, rw, rh) = desktop_bounds(viewport_w, viewport_h, fbw, fbh, mode);
    if local_x < rx || local_x >= rx + rw || local_y < ry || local_y >= ry + rh {
        return None;
    }

    let norm_x = ((local_x - rx) / rw).clamp(0.0, 1.0);
    let norm_y = ((local_y - ry) / rh).clamp(0.0, 1.0);
    let px = (norm_x * fbw).floor().clamp(0.0, fbw - 1.0) as u16;
    let py = (norm_y * fbh).floor().clamp(0.0, fbh - 1.0) as u16;
    Some((px, py))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_tracks_clipped_actual_and_pending_dynamic_frames() {
        let actual = |x, y| map_viewport_to_framebuffer(1100., 728., 1400, 828, ScalingMode::ActualSize, x, y);
        assert_eq!(actual(0., 0.), Some((150, 50)));
        assert_eq!(actual(1099., 727.), Some((1249, 777)));
        assert_eq!(actual(1100., 727.), None);
        let dynamic = |x| map_viewport_to_framebuffer(1400., 828., 800, 600, ScalingMode::DynamicResize, x, 414.);
        assert_eq!(dynamic(147.), None);
        assert_eq!(dynamic(148.), Some((0, 300)));
        assert_eq!(dynamic(1252.), None);
    }

    #[test]
    fn scaling_mode_preserves_wire_names_and_default() {
        assert_eq!(ScalingMode::default(), ScalingMode::Fit);
        for (mode, name) in [
            (ScalingMode::Fit, "fit"),
            (ScalingMode::ActualSize, "actualSize"),
            (ScalingMode::Stretch, "stretch"),
            (ScalingMode::DynamicResize, "dynamicResize"),
        ] {
            let json = serde_json::json!(name);
            assert_eq!(serde_json::to_value(mode).unwrap(), json);
            assert_eq!(serde_json::from_value::<ScalingMode>(json).unwrap(), mode);
        }
    }

    #[test]
    fn map_viewport_to_framebuffer_covers_all_four_scaling_modes() {
        // Fit mode with pillarboxing: 1600x800 viewport, 800x800 square fb -> rendered at x=[400..1200)
        assert_eq!(
            map_viewport_to_framebuffer(1600.0, 800.0, 800, 800, ScalingMode::Fit, 399.0, 400.0),
            None
        );
        assert_eq!(
            map_viewport_to_framebuffer(1600.0, 800.0, 800, 800, ScalingMode::Fit, 1200.0, 400.0),
            None
        );
        assert_eq!(
            map_viewport_to_framebuffer(1600.0, 800.0, 800, 800, ScalingMode::Fit, 400.0, 0.0),
            Some((0, 0))
        );
        assert_eq!(
            map_viewport_to_framebuffer(1600.0, 800.0, 800, 800, ScalingMode::Fit, 800.0, 400.0),
            Some((400, 400))
        );

        // Fit mode with letterboxing: 800x1000 viewport, 800x400 fb -> rendered at y=[300..700)
        assert_eq!(
            map_viewport_to_framebuffer(800.0, 1000.0, 800, 400, ScalingMode::Fit, 400.0, 299.0),
            None
        );
        assert_eq!(
            map_viewport_to_framebuffer(800.0, 1000.0, 800, 400, ScalingMode::Fit, 400.0, 500.0),
            Some((400, 200))
        );

        // ActualSize: 1000x800 viewport, 600x400 fb -> centered at x=[200..800), y=[200..600)
        assert_eq!(
            map_viewport_to_framebuffer(1000.0, 800.0, 600, 400, ScalingMode::ActualSize, 199.0, 300.0),
            None
        );
        assert_eq!(
            map_viewport_to_framebuffer(1000.0, 800.0, 600, 400, ScalingMode::ActualSize, 250.0, 225.0),
            Some((50, 25))
        );

        // Stretch: 1000x500 viewport, 2000x1000 fb -> 2x mapping across full viewport
        assert_eq!(
            map_viewport_to_framebuffer(1000.0, 500.0, 2000, 1000, ScalingMode::Stretch, 500.0, 250.0),
            Some((1000, 500))
        );
        assert_eq!(
            map_viewport_to_framebuffer(1000.0, 500.0, 2000, 1000, ScalingMode::Stretch, -1.0, 250.0),
            None
        );

        // DynamicResize: 1280x800 -> 1280x800 exact pixel match
        assert_eq!(
            map_viewport_to_framebuffer(1280.0, 800.0, 1280, 800, ScalingMode::DynamicResize, 640.0, 400.0),
            Some((640, 400))
        );
    }
}
