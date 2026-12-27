use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostDrawnPageStatus {
    Loading,
    Ready,
    Error(String),
}

/// Computes an outer-spandrel mask `PaintQuad` for a rounded, bordered GPUI
/// container whose `overflow_hidden()` only clips to an axis-aligned rectangle.
///
/// Painted inside the container's `overflow_hidden()` `ContentMask` (inset by
/// `border_width_px` from the container's outer bounds) immediately before the
/// container's own rounded border paints on top:
/// - Interior pixels (`<= outer_radius_px - border_width_px`) and straight
///   edges receive `alpha == 0.0` (untouched).
/// - Corner spandrels (`>= outer_radius_px`, still inside the rectangular clip)
///   receive `alpha == 1.0` of `outer_bg`, cleanly clipping full-bleed square
///   child backgrounds (e.g. plugin `SplitPane`, toolbars, status strips) to
///   the exact rounded corner arc.
pub fn rounded_surface_corner_mask_quad(
    inner_bounds: Bounds<Pixels>,
    outer_radius_px: f32,
    border_width_px: f32,
    outer_bg: Hsla,
) -> PaintQuad {
    let radius = outer_radius_px.max(0.0);
    let half_border = (border_width_px * 0.5).max(0.0);
    let pad = px(radius);
    let inset_radius = (radius - half_border).max(0.0);
    let outset = pad + px(half_border);
    let mask_bounds = Bounds {
        origin: point(
            inner_bounds.origin.x - outset,
            inner_bounds.origin.y - outset,
        ),
        size: size(
            inner_bounds.size.width + outset * 2.0,
            inner_bounds.size.height + outset * 2.0,
        ),
    };
    quad(
        mask_bounds,
        Corners::all(px(inset_radius) + pad),
        transparent_black(),
        Edges::all(pad),
        outer_bg,
        BorderStyle::Solid,
    )
}

/// Non-interactive corner-spandrel mask overlay for rounded `overflow_hidden()`
/// containers (`vault-surface`, `plugin-contribution-tab`) so full-bleed plugin
/// panes never bleed sharp 90° corners outside the host surface's border curve.
pub fn render_rounded_surface_corner_mask(
    outer_radius_px: f32,
    border_width_px: f32,
    outer_bg: Hsla,
) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let clip = window.content_mask().bounds;
            let inner_bounds = if clip.size.width > px(0.0) && clip.size.height > px(0.0) {
                bounds.intersect(&clip)
            } else {
                bounds
            };
            if inner_bounds.size.width <= px(0.0) || inner_bounds.size.height <= px(0.0) {
                return;
            }
            window.paint_quad(rounded_surface_corner_mask_quad(
                inner_bounds,
                outer_radius_px,
                border_width_px,
                outer_bg,
            ));
        },
    )
    .absolute()
    .inset_0()
    .size_full()
    .into_any_element()
}

pub fn render_plugin_host_drawn_page(
    view_id: &str,
    status: &HostDrawnPageStatus,
    loading_label: &str,
    tokens: &UiTokens,
    on_retry: Rc<dyn Fn(&mut Window, &mut App) + 'static>,
) -> impl IntoElement {
    let debug_id = format!("plugin-host-drawn-{view_id}");
    div()
        .id(SharedString::from(debug_id.clone()))
        .debug_selector(move || debug_id.clone())
        .relative()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .w_full()
        .h_full()
        .overflow_hidden()
        .p(px(12.0))
        .child(match status {
            HostDrawnPageStatus::Loading => div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .text_size(px(12.5))
                .text_color(tokens.muted_foreground)
                .child(
                    Icon::new(IconName::LoaderCircle)
                        .size(px(18.0))
                        .text_color(tokens.primary),
                )
                .child(loading_label.to_string())
                .into_any_element(),
            HostDrawnPageStatus::Error(msg) => div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(
                    div()
                        .max_w(px(420.0))
                        .p(px(16.0))
                        .rounded(px(RADIUS_MD))
                        .border_1()
                        .border_color(tokens.destructive.alpha(0.35))
                        .bg(tokens.card)
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.destructive)
                                .child("Plugin view failed to render"),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(tokens.muted_foreground)
                                .child(msg.clone()),
                        )
                        .child(
                            NcButton::new("plugin-view-retry", tokens)
                                .variant(NcButtonVariant::Default)
                                .size(NcButtonSize::Sm)
                                .icon(IconName::RotateCcw)
                                .label("Retry")
                                .accessibility_label("Retry")
                                .on_click(move |_, w, cx| on_retry(w, cx)),
                        ),
                )
                .into_any_element(),
            HostDrawnPageStatus::Ready => div().into_any_element(),
        })
}
