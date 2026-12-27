use super::*;

// ============================================================================
// PluginViewPopover Positioning Engine (`PluginViewPopover.tsx`)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PopoverPlacement {
    #[default]
    BottomStart,
    BottomEnd,
    TopStart,
    TopEnd,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RectF {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PopoverPosition {
    pub left: f32,
    pub top: f32,
    pub flipped_vertical: bool,
}

/// Official `PluginViewPopover` positioning engine (`PluginViewPopover.tsx:1-125`):
/// computes viewport-clamped `(left, top)` from either an anchor element rect (with
/// automatic vertical flip on bottom overflow) OR explicit cursor `(x, y)` coordinates.
pub fn compute_popover_position(
    anchor: Option<RectF>,
    cursor: Option<(f32, f32)>,
    popover_size: (f32, f32),
    viewport: (f32, f32),
    placement: PopoverPlacement,
    gap_px: f32,
    margin_px: f32,
) -> PopoverPosition {
    let (pw, ph) = (popover_size.0.max(0.0), popover_size.1.max(0.0));
    let (vw, vh) = (
        viewport.0.max(margin_px * 2.0),
        viewport.1.max(margin_px * 2.0),
    );

    let (raw_left, raw_top, flipped) = if let Some(a) = anchor {
        let x = match placement {
            PopoverPlacement::BottomStart | PopoverPlacement::TopStart => a.left,
            PopoverPlacement::BottomEnd | PopoverPlacement::TopEnd => a.left + a.width - pw,
        };
        let prefer_bottom = matches!(
            placement,
            PopoverPlacement::BottomStart | PopoverPlacement::BottomEnd
        );
        if prefer_bottom {
            let below = a.top + a.height + gap_px;
            if below + ph + margin_px <= vh {
                (x, below, false)
            } else {
                let above = a.top - ph - gap_px;
                if above >= margin_px {
                    (x, above, true)
                } else {
                    (x, below, false)
                }
            }
        } else {
            let above = a.top - ph - gap_px;
            if above >= margin_px {
                (x, above, false)
            } else {
                (x, a.top + a.height + gap_px, true)
            }
        }
    } else if let Some((cx, cy)) = cursor {
        let flip = cy + ph + margin_px > vh && cy - ph >= margin_px;
        let y = if flip { cy - ph } else { cy };
        (cx, y, flip)
    } else {
        (margin_px, margin_px, false)
    };

    let max_left = (vw - pw - margin_px).max(margin_px);
    let max_top = (vh - ph - margin_px).max(margin_px);
    PopoverPosition {
        left: raw_left.clamp(margin_px, max_left),
        top: raw_top.clamp(margin_px, max_top),
        flipped_vertical: flipped,
    }
}
