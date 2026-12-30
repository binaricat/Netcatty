//! Display Control layouts use primary-relative signed coordinates. Publish
//! the server-constrained geometry so clipping and input use the same origin.
use crate::types::DesktopMonitor;
use ironrdp_displaycontrol::pdu::{
    DeviceScaleFactor, DisplayControlMonitorLayout, MonitorLayoutEntry, MonitorOrientation,
};

pub(super) fn build(monitors: &[DesktopMonitor]) -> Option<DisplayControlMonitorLayout> {
    if !(1..=16).contains(&monitors.len()) {
        return None;
    }
    let entries = monitors
        .iter()
        .map(|m| {
            let (w, h) = MonitorLayoutEntry::adjust_display_size(m.width, m.height);
            let scale = MonitorLayoutEntry::adjust_desktop_scale_factor(m.scale_factor);
            let entry = if m.is_primary {
                MonitorLayoutEntry::new_primary(w, h)
            } else {
                MonitorLayoutEntry::new_secondary(w, h)
            }
            .ok()?;
            Some(
                entry
                    .with_position(m.left, m.top)
                    .ok()?
                    .with_orientation(if w < h {
                        MonitorOrientation::Portrait
                    } else {
                        MonitorOrientation::Landscape
                    })
                    .with_desktop_scale_factor(scale)
                    .ok()?
                    .with_device_scale_factor(DeviceScaleFactor::from_desktop_scale_factor(scale)),
            )
        })
        .collect::<Option<Vec<_>>>()?;
    DisplayControlMonitorLayout::new(&entries).ok()
}
pub(super) fn effective(layout: &DisplayControlMonitorLayout) -> Vec<DesktopMonitor> {
    layout
        .monitors()
        .iter()
        .map(|entry| {
            let (left, top) = entry.position().unwrap_or_default();
            let (width, height) = entry.dimensions();
            DesktopMonitor {
                left,
                top,
                width,
                height,
                is_primary: entry.is_primary(),
                scale_factor: entry.desktop_scale_factor().unwrap_or(100),
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "layout_tests.rs"]
mod tests;
