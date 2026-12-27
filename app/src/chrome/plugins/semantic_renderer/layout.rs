use super::*;

#[cfg(test)]
mod cursor_tests;

pub(super) fn resolve_radius(p: &Value) -> Option<f32> {
    let raw = p
        .get("radius")
        .or_else(|| p["layout"].get("radius"))
        .and_then(Value::as_str)?;
    match raw {
        "none" => Some(0.0),
        "sm" => Some(4.0),
        "md" => Some(6.0),
        "lg" => Some(8.0),
        "full" => Some(9999.0),
        _ => None,
    }
}

pub(super) fn effective_radius(p: &Value, sharp: bool, default_px: f32) -> f32 {
    resolve_radius(p).unwrap_or(if sharp { 0.0 } else { default_px })
}

pub(super) fn is_explicit_zero_radius(p: &Value) -> bool {
    resolve_radius(p) == Some(0.0)
}

pub(super) fn hairline(t: &UiTokens) -> Hsla {
    t.border.alpha(if t.is_dark { 0.52 } else { 0.65 })
}

pub(super) fn hairline_strong(t: &UiTokens) -> Hsla {
    t.border.alpha(if t.is_dark { 0.78 } else { 0.85 })
}

pub(super) fn subtle_surface(t: &UiTokens) -> Hsla {
    t.muted.alpha(if t.is_dark { 0.28 } else { 0.38 })
}

pub(super) fn tone_fg(tone: &str, t: &UiTokens) -> Hsla {
    match tone {
        "muted" => t.muted_foreground,
        "primary" => t.primary,
        "success" => {
            if t.is_dark {
                rgb(0x34d399).into()
            } else {
                rgb(0x059669).into()
            }
        }
        "warning" => {
            if t.is_dark {
                rgb(0xfbbf24).into()
            } else {
                rgb(0xd97706).into()
            }
        }
        "danger" => {
            if t.is_dark {
                rgb(0xf87171).into()
            } else {
                rgb(0xdc2626).into()
            }
        }
        _ => t.foreground,
    }
}

pub(super) fn layout(mut el: Div, p: &Value, t: &UiTokens) -> Div {
    let l = &p["layout"];
    let value = |key: &str| {
        p.get(key)
            .or_else(|| l.get(key))
            .and_then(Value::as_str)
            .unwrap_or_default()
    };
    macro_rules! size {
        ($key:literal,$method:ident) => {
            if let Some(v) = l[$key].as_f64() {
                el = el.$method(px(v as f32));
            } else if let Some(v) = l[$key]
                .as_str()
                .and_then(|s| s.strip_suffix('%'))
                .and_then(|s| s.parse::<f32>().ok())
            {
                el = el.$method(relative(v / 100.));
            }
        };
    }
    size!("width", w);
    size!("height", h);
    size!("minWidth", min_w);
    size!("maxWidth", max_w);
    size!("minHeight", min_h);
    size!("maxHeight", max_h);
    macro_rules! spacing {
        ($($method:ident),*) => {$(if let Some(v)=l[stringify!($method)].as_f64(){ el=el.$method(px(v as f32)); })*}
    }
    spacing!(p, px, py, pl, pr, pt, pb, m, mx, my, mt, ml, mr, mb, gap);
    if l["ml"] == "auto" {
        el = el.ml_auto();
    }
    if l["mr"] == "auto" {
        el = el.mr_auto();
    }
    if l["mt"] == "auto" {
        el = el.mt_auto();
    }
    if l["mb"] == "auto" {
        el = el.mb_auto();
    }
    if l["centerX"] == true {
        el = el.mx_auto();
    }
    if l["spanAllColumns"] == true {
        el = el.col_span_full();
    }
    if l["absolute"] == true {
        el = el.absolute();
    }
    spacing!(left, top, right, bottom);
    if let Some(n) = l["flex"].as_f64() {
        // CSS numeric flex shorthands use 0%. In an auto-sized column
        // the unresolved percentage lets the child contribute its content
        // height. A fixed zero collapses scrollable children in dialogs.
        el = el.flex_grow(n as f32).flex_shrink_1().flex_basis(relative(0.));
    }
    if let Some(n) = l["flexGrow"].as_f64() {
        el = el.flex_grow(n as f32);
    }
    if let Some(n) = l["flexShrink"].as_f64() {
        el = el.flex_shrink(n as f32);
    }
    if let Some(n) = l["opacity"].as_f64() {
        el = el.opacity(n as f32);
    }
    el = match value("cursor") {
        "default" => el.cursor_default(),
        "pointer" => el.cursor_pointer(),
        "grab" => el.cursor_grab(),
        "grabbing" => el.cursor_grabbing(),
        "not-allowed" => el.cursor_not_allowed(),
        "col-resize" => el.cursor_col_resize(),
        "row-resize" => el.cursor_row_resize(),
        _ => el,
    };
    if p["overflow"] == "hidden" || l["clip"] == true {
        el = el.overflow_hidden();
    }
    el = match value("surface") {
        "background" => el.bg(t.background),
        "card" => el.bg(t.card),
        "subtle" => el.bg(subtle_surface(t)),
        "muted" => el.bg(t.muted.alpha(if t.is_dark { 0.52 } else { 0.62 })),
        "accent" => el.bg(t.accent.alpha(if t.is_dark { 0.72 } else { 0.82 })),
        "primary" => el.bg(t.primary),
        "success" => el.bg(rgb(0x10b981)),
        "warning" => el.bg(rgb(0xf59e0b)),
        "danger" => el.bg(rgb(0xef4444)),
        "primary-soft" => el.bg(t.primary.alpha(if t.is_dark { 0.14 } else { 0.11 })),
        "danger-soft" => {
            el.bg(Hsla::from(rgb(0xef4444)).alpha(if t.is_dark { 0.14 } else { 0.10 }))
        }
        "warning-soft" => {
            el.bg(Hsla::from(rgb(0xf59e0b)).alpha(if t.is_dark { 0.14 } else { 0.11 }))
        }
        "success-soft" => {
            el.bg(Hsla::from(rgb(0x10b981)).alpha(if t.is_dark { 0.14 } else { 0.11 }))
        }
        _ => el,
    };
    let border = value("border");
    let width = px(number(l, "borderWidthPx", 1.).clamp(0., 32.));
    el = match border {
        "all" => el.border(width).border_color(hairline(t)),
        "top" => el.border_t(width).border_color(hairline(t)),
        "bottom" => el.border_b(width).border_color(hairline(t)),
        "left" => el.border_l(width).border_color(hairline(t)),
        "right" => el.border_r(width).border_color(hairline(t)),
        "none" => el.border_0(),
        _ => el,
    };
    el = match value("alignSelf") {
        "start" => el.self_start(),
        "end" => el.self_end(),
        "flex-start" => el.self_flex_start(),
        "flex-end" => el.self_flex_end(),
        "center" => el.self_center(),
        "stretch" => el.self_stretch(),
        "baseline" => el.self_baseline(),
        _ => el,
    };
    if l["dashed"] == true {
        el = el.border_dashed();
    }
    let shadow = &l["shadow"];
    if let Some(color) = shadow["colorRgba"].as_u64() {
        el = el.shadow(vec![BoxShadow {
            color: rgba(color as u32).into(),
            offset: point(px(number(shadow, "x", 0.)), px(number(shadow, "y", 0.))),
            // GPUI uses Gaussian sigma. CSS specifies twice that value.
            blur_radius: px(number(shadow, "blur", 0.) * 0.5),
            spread_radius: px(number(shadow, "spread", 0.)),
            inset: false,
        }]);
    }
    if let Some(rgba_value) = l["backgroundRgba"].as_u64() {
        el = el.bg(rgba(rgba_value as u32));
    }
    if let Some(rgba_value) = l["borderRgba"].as_u64() {
        el = el.border_color(rgba(rgba_value as u32));
    }
    if let Some(radius) = l["radiusPx"].as_f64() {
        return el.rounded(px(radius as f32));
    }
    match value("radius") {
        "sm" => el.rounded(px(4.)),
        "md" => el.rounded(px(6.)),
        "lg" => el.rounded(px(8.)),
        "full" => el.rounded_full(),
        "none" => el.rounded(px(0.)),
        _ => el,
    }
}

#[cfg(test)]
#[std::prelude::v1::test]
fn semantic_border_width_preserves_only_the_requested_edges() {
    let t = UiTokens::light_snow();
    for side in ["top", "right", "bottom", "left", "all"] {
        let props = json!({"layout": {"border": side, "borderWidthPx": 2.5, "borderRgba": 0}});
        let mut el = layout(div(), &props, &t);
        let widths = &el.style().border_widths;
        for (edge, actual) in [
            ("top", widths.top),
            ("right", widths.right),
            ("bottom", widths.bottom),
            ("left", widths.left),
        ] {
            let expected = (side == edge || side == "all").then(|| px(2.5).into());
            assert_eq!(actual, expected);
        }
    }
    let mut legacy = layout(div(), &json!({"layout": {"border": "bottom"}}), &t);
    assert_eq!(legacy.style().border_widths.bottom, Some(px(1.).into()));
}

pub(super) fn stack(mut el: Div, p: &Value) -> Div {
    el = el.flex();
    if p["direction"] != "row" {
        el = el.flex_col();
    }
    if p["wrap"] == true {
        el = el.flex_wrap();
    }
    if let Some(v) = p["gap"].as_f64() {
        el = el.gap(px(v as f32));
    }
    if let Some(v) = p["rowGap"].as_f64() {
        el = el.gap_y(px(v as f32));
    }
    el = match string(p, "align") {
        "center" => el.items_center(),
        "start" => el.items_start(),
        "end" => el.items_end(),
        "baseline" => el.items_baseline(),
        _ => el.items_stretch(),
    };
    match string(p, "justify") {
        "center" => el.justify_center(),
        "end" => el.justify_end(),
        "between" => el.justify_between(),
        "around" => el.justify_around(),
        "evenly" => el.justify_evenly(),
        _ => el.justify_start(),
    }
}

// The browser's control face or its metric-compatible Linux counterpart.
pub(super) const CONTROL_FONT: &str = if cfg!(target_os = "linux") {
    "Liberation Sans"
} else {
    "Arial"
};

// Color timing adds metadata even to anonymous text. Preserve the exact
// advance for single-line controls. Wrappable labels still need the full
// measured box: pixel snapping can otherwise push the last word down.
pub(super) fn intrinsic_control_label(p: &Value) -> bool {
    let layout = &p["layout"];
    layout.is_null()
        || (p["noWrap"] == true
            && layout
                .as_object()
                .is_some_and(|props| props.keys().all(|key| key == "easeMs")))
}

// Core Text reports the system medium face at 0.23 on recent macOS.
// font-kit maps this above 500, then prefers regular for a query at 500.
// Ask for the next heavier face only if it really is an intermediate face.
#[cfg(target_os = "macos")]
fn system_medium(window: &Window) -> FontWeight {
    let mut font = window.text_style().font();
    if font.family.as_ref() != ".SystemUIFont" {
        return FontWeight::MEDIUM;
    }
    select_medium(|weight| {
        font.weight = weight;
        window.text_system().resolve_font(&font)
    })
}

#[cfg(any(test, target_os = "macos"))]
fn select_medium<T: Eq>(mut face: impl FnMut(FontWeight) -> T) -> FontWeight {
    let medium = face(FontWeight::MEDIUM);
    if medium == face(FontWeight::NORMAL) {
        let next = FontWeight(FontWeight::MEDIUM.0 + 1.);
        let candidate = face(next);
        if candidate != medium && candidate != face(FontWeight::SEMIBOLD) {
            return next;
        }
    }
    FontWeight::MEDIUM
}

#[cfg(test)]
#[std::prelude::v1::test]
fn medium_face_never_promotes_regular_to_semibold() {
    let medium = FontWeight::MEDIUM;
    let next = FontWeight(medium.0 + 1.);
    assert_eq!(select_medium(|w| w.0 as u16), medium);
    assert_eq!(select_medium(|_| 0), medium);
    assert_eq!(select_medium(|w| w > medium), medium);
    assert_eq!(
        select_medium(|w| if w <= medium {
            0
        } else if w == next {
            1
        } else {
            2
        }),
        next
    );
}

pub(super) fn text(
    mut el: Div,
    p: &Value,
    t: &UiTokens,
    sharp: bool,
    label: Option<&SharedString>,
    window: &Window,
    cx: &App,
) -> Div {
    let tone = tone_fg(string(p, "tone"), t);
    let variant = string(p, "variant");
    let (default_size, default_line) = match variant {
        "h1" => (16.0, 22.0),
        "h2" => (14.5, 20.0),
        "h3" => (13.0, 18.0),
        "caption" => (11.5, 16.0),
        "code" => (11.5, 16.0),
        "mono" => (12.0, 17.0),
        _ => (12.5, 18.0),
    };
    let (size, line_h) = match string(p, "size") {
        "xs" => (11.0, 15.0),
        "sm" => (12.0, 16.5),
        "md" => (13.0, 18.5),
        "lg" => (15.5, 21.0),
        "xl" => (18.0, 24.0),
        _ => (default_size, default_line),
    };
    let weight = match string(p, "weight") {
        "bold" => FontWeight::BOLD,
        "semibold" => FontWeight::SEMIBOLD,
        #[cfg(target_os = "macos")]
        "medium" if p["controlFont"] != true && !matches!(variant, "mono" | "code") => {
            system_medium(window)
        }
        "medium" => FontWeight::MEDIUM,
        "normal" => FontWeight::NORMAL,
        _ if matches!(variant, "h1" | "h2" | "h3") => FontWeight::SEMIBOLD,
        _ => FontWeight::NORMAL,
    };
    let font_size = px(number(p, "fontSize", size));
    if p["italic"] == true {
        el = el.italic();
    }
    if p["strikethrough"] == true {
        el = el.line_through();
    }
    if p["tabularNumbers"] == true {
        el = el.font_features(netcatty_ui::tokens::tabular_numbers());
    }
    if matches!(variant, "mono" | "code") {
        el = el
            .font_family(crate::theme::MONO_FONT_FAMILY)
            .font_features(netcatty_ui::tokens::tabular_numbers());
    } else if p["controlFont"] == true {
        el = el.font_family(CONTROL_FONT);
    }
    // GPUI rounds each text width up to a logical pixel. In a row of
    // intrinsic, single-line labels that error accumulates before the row
    // is snapped to the screen. Keep the fractional glyph advance instead.
    if let Some(value) = label.filter(|s| {
        (p["controlFont"] == true
            || (p["noWrap"] == true
                && (label::localized(s, cx) || string(p, "weight") == "medium")))
            && !matches!(variant, "mono" | "code")
            && intrinsic_control_label(p)
            && p["truncate"] != true
            && number(p, "letterSpacingPx", 0.) == 0.
            && !s.is_empty()
            && s.len() <= 256
            && !s.contains(['\n', '\r', '\t'])
    }) {
        let mut style = window.text_style();
        if p["controlFont"] == true {
            style.font_family = CONTROL_FONT.into();
        }
        style.font_weight = weight;
        if p["italic"] == true {
            style.font_style = FontStyle::Italic;
        }
        if p["tabularNumbers"] == true {
            style.font_features = netcatty_ui::tokens::tabular_numbers();
        }
        let runs = label::runs(value, &style, label::localized(value, cx));
        let line = window
            .text_system()
            .shape_line(value.clone(), font_size, &runs, None);
        if line.width > px(0.) {
            el = el.max_w(line.width);
        }
    }
    if variant == "code" {
        let code_radius = effective_radius(p, sharp, 4.0);
        el = el
            .px(px(5.))
            .py(px(1.5))
            .rounded(px(code_radius))
            .bg(t.muted.alpha(if t.is_dark { 0.55 } else { 0.68 }));
    }
    if p["noWrap"] == true {
        el = el.whitespace_nowrap();
    }
    if p["truncate"] == true {
        el = el.min_w_0().truncate();
    }
    let tone = p["colorRgba"]
        .as_u64()
        .map(|v| Hsla::from(rgba(v as u32)))
        .unwrap_or(tone);
    el = match string(p, "textAlign") {
        "center" => el.text_center(),
        "right" => el.text_right(),
        _ => el,
    };
    el.text_size(font_size)
        .line_height(px(number(p, "lineHeight", line_h)))
        .font_weight(weight)
        .text_color(tone)
}
