use super::*;

pub(super) fn initial(width: f32, height: f32, scale: f32) -> (u16, u16, u32) {
    let m = dynamic(width.floor().max(640.), height.floor().max(480.), scale);
    (m.width as u16, m.height as u16, m.scale_factor)
}

#[core::prelude::v1::test]
fn initial_display_uses_physical_even_pixels() {
    assert_eq!(initial(1440., 900., 2.), (2880, 1800, 200));
    assert_eq!(initial(901., 701., 1.25), (1126, 876, 125));
    assert_eq!(initial(3000., 2000., 3.), (3840, 2160, 200));
    assert_eq!(initial(210., 160., 1.), (640, 480, 100));
}

pub(super) fn dynamic(width: f32, height: f32, scale: f32) -> MonitorLayoutSpec {
    let dpi = scale.clamp(1., 2.);
    MonitorLayoutSpec {
        width: ((width * dpi).clamp(320., 3840.) as u32) & !1,
        height: ((height * dpi).clamp(240., 2160.) as u32) & !1,
        left: 0,
        top: 0,
        is_primary: true,
        scale_factor: (100. * dpi).round() as u32,
    }
}

// Keep a primary-relative horizontal layout even when local screens are
// stacked or positioned to the left of the primary. GPUI reports logical
// bounds and only exposes the display scale for the current window.
fn arrange(mut screens: Vec<(Bounds<Pixels>, bool)>, scale: f32) -> Vec<MonitorLayoutSpec> {
    screens.sort_by_key(|(b, p)| (!*p, b.origin.x, b.origin.y));
    screens.truncate(16);
    screens.sort_by_key(|(b, _)| (b.origin.x, b.origin.y));
    let primary = screens.iter().position(|(_, p)| *p).unwrap_or(0);
    let mut entries: Vec<_> = screens
        .into_iter()
        .enumerate()
        .map(|(i, (b, _))| {
            let size = |n: Pixels, cap: f32| (n.as_f32() * scale).clamp(200., cap) as u32;
            MonitorLayoutSpec {
                width: size(b.size.width, 3840.),
                height: size(b.size.height, 2160.),
                left: 0,
                top: 0,
                is_primary: i == primary,
                scale_factor: (scale * 100.).round() as u32,
            }
        })
        .collect();
    let sum = entries.iter().map(|e| e.width).sum::<u32>();
    let ratio = (8192. / sum.max(1) as f32).min(1.);
    let mut next = 0;
    let mut remaining = entries.len() as u32;
    for e in &mut entries {
        remaining -= 1;
        e.width = ((e.width as f32 * ratio) as u32).clamp(200, 8192 - next - remaining * 200) & !1;
        e.height = ((e.height as f32 * ratio) as u32).max(200) & !1;
        e.left = next as i32;
        next += e.width;
    }
    if let Some(main) = entries.get(primary) {
        let offset = main.left;
        for entry in &mut entries {
            entry.left -= offset;
        }
    }
    entries
}

pub(super) fn layout(
    mode: RdpMultiMonitorMode,
    area: Size<Pixels>,
    scale: f32,
    cx: &App,
) -> Vec<MonitorLayoutSpec> {
    let dpi = scale.clamp(1., 2.);
    if mode == RdpMultiMonitorMode::AllLocal {
        let primary = cx.primary_display().map(|d| d.id());
        let screens = cx
            .displays()
            .into_iter()
            .map(|d| (d.bounds(), Some(d.id()) == primary))
            .collect::<Vec<_>>();
        if screens.len() > 1 {
            return arrange(screens, dpi);
        }
    }
    let mut main = dynamic(
        area.width.as_f32().max(640.),
        area.height.as_f32().max(480.),
        dpi,
    );
    if mode == RdpMultiMonitorMode::Dual {
        main.width = main.width.min(2560);
        vec![
            main,
            MonitorLayoutSpec {
                left: main.width as i32,
                is_primary: false,
                ..main
            },
        ]
    } else {
        vec![main]
    }
}

pub(super) fn viewport(
    entries: &[MonitorLayoutSpec],
    selection: ActiveMonitorSelection,
    fb: (u16, u16),
) -> Option<MonitorVirtualRect> {
    let ActiveMonitorSelection::Index(i) = selection else {
        return None;
    };
    let bounds = compute_monitor_virtual_bounds(entries)?;
    if (bounds.width, bounds.height) != (fb.0.into(), fb.1.into()) {
        return None;
    }
    bounds.monitor_rects.get(i).copied()
}

#[cfg(test)]
#[path = "monitors_tests.rs"]
mod tests;
