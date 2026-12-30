use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defer_system_changes_until_a_live_preview_ends() {
        let mut completion = Completion {
            baseline: "nctdrv".into(),
            visible_line: "nctdriver selected".into(),
            query_policy: Some(("macos", false, true)),
            ..Default::default()
        };
        completion.tracker.preview_active = true;
        let detected = ("linux", false, true);
        assert!(!completion.should_query("nctdriver selected", detected));
        completion.tracker.preview_active = false;
        assert!(completion.should_query("nctdrv", detected));
    }

    #[test]
    fn shell_repainting_a_preview_may_erase_and_return_in_separate_reads() {
        let mut completion = Completion {
            baseline: "prin".into(),
            visible_line: "prin".into(),
            pending_echo: Some(("prin".into(), Instant::now())),
            ..Default::default()
        };
        for frame in [Some("printf example"), None, Some(""), Some("pr")] {
            assert!(completion.awaiting_shell_redraw(frame));
            assert_eq!(completion.baseline, "prin");
        }
        assert!(!completion.awaiting_shell_redraw(Some("prin")));
        assert!(completion.pending_echo.is_none());
    }

    #[test]
    fn popup_colors_mix_the_active_terminal_theme() {
        use crate::themes::mix_srgb_hsla;
        use gpui_kit::Rgba;
        let background = gpui_kit::rgb(0x1e1e2e).into();
        let foreground = gpui_kit::rgb(0xcdd6f4).into();
        let cursor = gpui_kit::rgb(0xf5c2e7).into();
        let paint = popup_paint(background, foreground, cursor, gpui_kit::rgb(0x45475a).into(), false);
        let close = |left: gpui_kit::Hsla, right: gpui_kit::Hsla| {
            let left = Rgba::from(left);
            let right = Rgba::from(right);
            (left.r - right.r).abs() < 0.004
                && (left.g - right.g).abs() < 0.004
                && (left.b - right.b).abs() < 0.004
        };
        assert!(close(paint.bg, mix_srgb_hsla(foreground, background, 0.08)));
        assert!(close(paint.border, mix_srgb_hsla(foreground, background, 0.25)));
        assert!(close(paint.selected, mix_srgb_hsla(cursor, background, 0.26)));
        assert!(close(paint.hover, mix_srgb_hsla(cursor, background, 0.12)));
        assert!(close(paint.dim, mix_srgb_hsla(foreground, background, 0.50)));
        assert_eq!(paint.rail[0].offset.x, px(2.));
        assert!(paint.rail[0].inset);
        assert_eq!(paint.shadow[0].offset.y, px(2.));
        let upward = popup_paint(background, foreground, cursor, cursor, true);
        assert_eq!(upward.shadow[0].offset.y, px(-2.));
        assert_eq!(source_chip("history").name, "History");
        assert_eq!(source_chip("snippet").label, "{}");
        assert!((SOURCE_TINT_ALPHA - 21.0 / 255.0).abs() < f32::EPSILON);
    }
}
