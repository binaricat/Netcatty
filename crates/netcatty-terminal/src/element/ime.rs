//! Keep the composition and its candidate rectangle inside the terminal grid.
use super::*;

impl TerminalElement {
    pub(super) fn paint_preedit(&self, font_size: Pixels, window: &mut Window, cx: &mut App) {
        let Some(preedit) = self.ime_preedit.as_ref().filter(|s| !s.is_empty()) else {
            return;
        };
        let metrics = *self.metrics_out.lock();
        let row = self.snapshot.cursor_row;
        if self.history_preview || row >= metrics.rows || metrics.cols == 0 {
            return;
        }
        let col = self.snapshot.cursor_col.min(metrics.cols - 1);
        let run = TextRun {
            len: preedit.len(),
            font: self.base_font(false, false),
            color: self.palette.foreground,
            background_color: None,
            underline: Some(UnderlineStyle {
                thickness: px(1.5),
                color: Some(self.palette.cursor),
                wavy: false,
            }),
            strikethrough: None,
        };
        let shaped = window.text_system().shape_line(
            SharedString::from(preedit.clone()),
            font_size,
            &[run],
            None,
        );
        // xterm sets overflow:hidden with direction:rtl and LRM markers to
        // expose the trailing text while retaining left-to-right input order.
        let bounds = metrics.preedit_bounds(col, row, shaped.width);
        let origin = point(
            bounds.origin.x - (shaped.width - bounds.size.width).max(px(0.)),
            bounds.origin.y,
        );
        window.with_content_mask(Some(gpui_kit::ContentMask { bounds }), |window| {
            window.paint_quad(fill(bounds, self.palette.background));
            let _ = shaped.paint(
                origin,
                metrics.line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        });
    }
}

impl TerminalLayoutMetrics {
    fn preedit_bounds(&self, col: usize, row: usize, width: Pixels) -> Bounds<Pixels> {
        let mut bounds = self.cell_bounds(col, row);
        let available = self.cell_width * (self.cols - col) as f32;
        bounds.size.width = width.max(px(1.)).min(available);
        bounds
    }

    // Text services can query the new marked text before the next paint.
    pub(crate) fn candidate_bounds(
        &self,
        col: usize,
        row: usize,
        text: &str,
        config: &TerminalConfig,
        window: &mut Window,
    ) -> Bounds<Pixels> {
        let fallbacks = crate::themes::typography::fallback_stack(config);
        let run = TextRun {
            len: text.len(),
            font: TerminalElement::configured_font(config, &fallbacks, false, false),
            color: Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shaped = window.text_system().shape_line(
            SharedString::from(text.to_owned()),
            px(config.font_size.clamp(8., 48.)),
            &[run],
            None,
        );
        self.preedit_bounds(col, row, shaped.width)
    }
}
