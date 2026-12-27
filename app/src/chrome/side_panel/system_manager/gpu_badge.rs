//! GPU vendor badge (`GpuVendorBadge.tsx`) and area+polyline sparkline (`GpuManagerTab.tsx:61-99`).

use std::sync::{Arc, OnceLock};

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_transport::system_manager::AcceleratorVendor;

use crate::theme::NetcattyTokens;

/// Simple Icons NVIDIA path (CC0-1.0).
const NVIDIA_PATH: &str = "M8.948 8.798v-1.43a6.7 6.7 0 0 1 .424-.018c3.922-.124 6.493 3.374 6.493 3.374s-2.774 3.851-5.75 3.851c-.398 0-.787-.062-1.158-.185v-4.346c1.528.185 1.837.857 2.747 2.385l2.04-1.714s-1.492-1.952-4-1.952a6.016 6.016 0 0 0-.796.035m0-4.735v2.138l.424-.027c5.45-.185 9.01 4.47 9.01 4.47s-4.08 4.964-8.33 4.964c-.37 0-.733-.035-1.095-.097v1.325c.3.035.61.062.91.062 3.957 0 6.82-2.023 9.593-4.408.459.371 2.34 1.263 2.73 1.652-2.633 2.208-8.772 3.984-12.253 3.984-.335 0-.653-.018-.971-.053v1.864H24V4.063zm0 10.326v1.131c-3.657-.654-4.673-4.46-4.673-4.46s1.758-1.944 4.673-2.262v1.237H8.94c-1.528-.186-2.73 1.245-2.73 1.245s.68 2.412 2.739 3.11M2.456 10.9s2.164-3.197 6.5-3.533V6.201C4.153 6.59 0 10.653 0 10.653s2.35 6.802 8.948 7.42v-1.237c-4.84-.6-6.492-5.936-6.492-5.936z";

/// Huawei petal mark for Ascend NPU.
const HUAWEI_PATH: &str = "M3.67 6.14S1.82 7.91 1.72 9.78v.35c.08 1.51 1.22 2.4 1.22 2.4 1.83 1.79 6.26 4.04 7.3 4.55 0 0 .06.03.1-.01l.02-.04v-.04C7.52 10.8 3.67 6.14 3.67 6.14zM9.65 18.6c-.02-.08-.1-.08-.1-.08l-7.38.26c.8 1.43 2.15 2.53 3.56 2.2.96-.25 3.16-1.78 3.88-2.3.06-.05.04-.09.04-.09zm.08-.78C6.49 15.63.21 12.28.21 12.28c-.15.46-.2.9-.21 1.3v.07c0 1.07.4 1.82.4 1.82.8 1.69 2.34 2.2 2.34 2.2.7.3 1.4.31 1.4.31.12.02 4.4 0 5.54 0 .05 0 .08-.05.08-.05v-.06c0-.03-.03-.05-.03-.05zM9.06 3.19a3.42 3.42 0 00-2.57 3.15v.41c.03.6.16 1.05.16 1.05.66 2.9 3.86 7.65 4.55 8.65.05.05.1.03.1.03a.1.1 0 00.06-.1c1.06-10.6-1.11-13.42-1.11-13.42-.32.02-1.19.23-1.19.23zm8.299 2.27s-.49-1.8-2.44-2.28c0 0-.57-.14-1.17-.22 0 0-2.18 2.81-1.12 13.43.01.07.06.08.06.08.07.03.1-.03.1-.03.72-1.03 3.9-5.76 4.55-8.64 0 0 .36-1.4.02-2.34zm-2.92 13.07s-.07 0-.09.05c0 0-.01.07.03.1.7.51 2.85 2 3.88 2.3 0 0 .16.05.43.06h.14c.69-.02 1.9-.37 3-2.26l-7.4-.25zm7.83-8.41c.14-2.06-1.94-3.97-1.94-3.98 0 0-3.85 4.66-6.67 10.8 0 0-.03.08.02.13l.04.01h.06c1.06-.53 5.46-2.77 7.28-4.54 0 0 1.15-.93 1.21-2.42zm1.52 2.14s-6.28 3.37-9.52 5.55c0 0-.05.04-.03.11 0 0 .03.06.07.06 1.16 0 5.56 0 5.67-.02 0 0 .57-.02 1.27-.29 0 0 1.56-.5 2.37-2.27 0 0 .73-1.45.17-3.14z";

fn svg_image(path_data: &str, hex_fill: &str) -> Arc<Image> {
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="{hex_fill}"><path d="{path_data}"/></svg>"#
    );
    Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
}

fn vendor_mark_image(vendor: AcceleratorVendor, is_dark: bool) -> Arc<Image> {
    static NVIDIA_DARK: OnceLock<Arc<Image>> = OnceLock::new();
    static NVIDIA_LIGHT: OnceLock<Arc<Image>> = OnceLock::new();
    static ASCEND_DARK: OnceLock<Arc<Image>> = OnceLock::new();
    static ASCEND_LIGHT: OnceLock<Arc<Image>> = OnceLock::new();

    match (vendor, is_dark) {
        (AcceleratorVendor::Nvidia, true) => NVIDIA_DARK
            .get_or_init(|| svg_image(NVIDIA_PATH, "#020617"))
            .clone(),
        (AcceleratorVendor::Nvidia, false) => NVIDIA_LIGHT
            .get_or_init(|| svg_image(NVIDIA_PATH, "#ffffff"))
            .clone(),
        (AcceleratorVendor::Ascend, true) => ASCEND_DARK
            .get_or_init(|| svg_image(HUAWEI_PATH, "#020617"))
            .clone(),
        (AcceleratorVendor::Ascend, false) => ASCEND_LIGHT
            .get_or_init(|| svg_image(HUAWEI_PATH, "#ffffff"))
            .clone(),
    }
}

pub fn thermometer_icon(size_px: f32, color: Hsla) -> AnyElement {
    let hex = format!(
        "#{:02x}{:02x}{:02x}",
        (color.to_rgb().r * 255.0).round() as u8,
        (color.to_rgb().g * 255.0).round() as u8,
        (color.to_rgb().b * 255.0).round() as u8,
    );
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{hex}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14 4v10.54a4 4 0 1 1-4 0V4a2 2 0 0 1 4 0Z"/></svg>"#
    );
    let image = Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()));
    img(image)
        .size(px(size_px))
        .flex_shrink_0()
        .into_any_element()
}

pub fn vendor_display_label(
    vendor: AcceleratorVendor,
    messages: crate::chrome::i18n::Messages,
) -> &'static str {
    match vendor {
        AcceleratorVendor::Nvidia => messages.text("systemManager.gpu.vendor.nvidia"),
        AcceleratorVendor::Ascend => messages.text("systemManager.gpu.vendor.ascend"),
    }
}

/// Official `GpuVendorBadge` (`GpuVendorBadge.tsx:48-82`):
/// `bg-slate-500 text-white dark:bg-slate-400 dark:text-slate-950`, brand mark + truncated label + Tooltip.
pub fn render_gpu_vendor_badge(
    id: impl Into<ElementId>,
    vendor: AcceleratorVendor,
    tokens: &NetcattyTokens,
    messages: crate::chrome::i18n::Messages,
) -> AnyElement {
    let is_dark = tokens.resolved_mode == crate::theme::ResolvedThemeMode::Dark;
    let label = vendor_display_label(vendor, messages);
    let (bg, fg) = if is_dark {
        (rgb(0x94A3B8), rgb(0x020617))
    } else {
        (rgb(0x64748B), rgb(0xFFFFFF))
    };
    let mark = vendor_mark_image(vendor, is_dark);
    let selector = format!("sp-gpu-vendor-badge-{}", vendor.as_str());

    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .h(px(24.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(4.0))
        .rounded_full()
        .px(px(8.0))
        .bg(bg)
        .text_color(fg)
        .text_size(px(10.0))
        .font_weight(FontWeight::MEDIUM)
        .tooltip(move |w, cx| Tooltip::new(label).build(w, cx))
        .child(img(mark).size(px(12.0)).flex_shrink_0())
        .child(
            div()
                .max_w(px(72.0))
                .truncate()
                .child(label),
        )
        .into_any_element()
}

/// Compute normalized `(x_ratio, y_ratio)` points in `[0.0, 1.0]` for `GpuSparkline` (`GpuManagerTab.tsx:71-78`).
pub fn compute_sparkline_points(values: &[f32]) -> Vec<(f32, f32)> {
    let safe: Vec<f32> = if values.len() > 1 {
        values.to_vec()
    } else {
        let single = values.first().copied().unwrap_or(0.0);
        vec![single, single]
    };
    let denom = (safe.len() - 1).max(1) as f32;
    safe.iter()
        .enumerate()
        .map(|(idx, &raw)| {
            let x_ratio = idx as f32 / denom;
            let clamped = if raw.is_finite() {
                raw.clamp(0.0, 100.0)
            } else {
                0.0
            };
            let y_ratio = clamped / 100.0;
            (x_ratio, y_ratio)
        })
        .collect()
}

/// Compact nvtop-style area + polyline chart (`GpuManagerTab.tsx:62-99`).
pub fn render_gpu_sparkline(
    id: impl Into<ElementId>,
    selector: String,
    values: &[f32],
    color: Hsla,
    opacity: f32,
) -> AnyElement {
    let points = compute_sparkline_points(values);
    let area_color = color.alpha(0.12 * opacity);
    let stroke_color = color.alpha(opacity);

    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .w_full()
        .h(px(28.0))
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds, _, window, _| {
                    if bounds.size.width <= px(1.0) || bounds.size.height <= px(1.0) {
                        return;
                    }
                    let w = bounds.size.width;
                    let h = bounds.size.height;
                    let pad = px(2.0);
                    let usable_h = (h - pad * 2.0).max(px(1.0));
                    let coords: Vec<Point<Pixels>> = points
                        .iter()
                        .map(|&(xr, yr)| {
                            point(
                                bounds.origin.x + w * xr,
                                bounds.origin.y + h - pad - usable_h * yr,
                            )
                        })
                        .collect();
                    if coords.len() < 2 {
                        return;
                    }

                    let mut fill = PathBuilder::fill();
                    fill.move_to(point(bounds.origin.x, bounds.origin.y + h));
                    for &pt in &coords {
                        fill.line_to(pt);
                    }
                    fill.line_to(point(bounds.origin.x + w, bounds.origin.y + h));
                    fill.close();
                    if let Ok(path) = fill.build() {
                        window.paint_path(path, area_color);
                    }

                    let mut stroke = PathBuilder::stroke(px(2.0));
                    if let PathStyle::Stroke(opts) = &mut stroke.style {
                        opts.line_cap = LineCap::Round;
                    }
                    stroke.move_to(coords[0]);
                    for &pt in coords.iter().skip(1) {
                        stroke.line_to(pt);
                    }
                    if let Ok(path) = stroke.build() {
                        window.paint_path(path, stroke_color);
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::i18n::Messages;

    #[::core::prelude::v1::test]
    fn vendor_labels_and_sparkline_points_match_electron() {
        let m = Messages::for_locale("en");
        assert_eq!(vendor_display_label(AcceleratorVendor::Nvidia, m), "NVIDIA");
        assert_eq!(vendor_display_label(AcceleratorVendor::Ascend, m), "Ascend");

        let single = compute_sparkline_points(&[42.0]);
        assert_eq!(single, vec![(0.0, 0.42), (1.0, 0.42)]);

        let multi = compute_sparkline_points(&[0.0, 50.0, 120.0, f32::NAN]);
        assert_eq!(multi.len(), 4);
        assert!((multi[0].0 - 0.0).abs() < 1e-5 && (multi[0].1 - 0.0).abs() < 1e-5);
        assert!((multi[2].1 - 1.0).abs() < 1e-5);
        assert!((multi[3].0 - 1.0).abs() < 1e-5 && (multi[3].1 - 0.0).abs() < 1e-5);
    }
}
