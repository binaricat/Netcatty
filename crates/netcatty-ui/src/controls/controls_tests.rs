use super::*;

#[cfg(test)]
mod tests {
    use crate::overlay::{Z_DIALOG_POPOVER, Z_POPOVER};
    use super::{
        COMBOBOX_INITIAL_RENDER_LIMIT, COMBOBOX_RENDER_LIMIT_STEP, ComboboxScrollableTarget,
        NcComboboxOption, NcSwitchSize, apply_combobox_wheel_scroll,
        can_combobox_open, combobox_next_render_limit, combobox_wheel_delta_to_pixels,
        combobox_window_start_for_active_index, filter_combobox_options,
        get_next_combobox_active_index, should_expand_combobox_window,
        should_reset_combobox_window, should_show_combobox_create_option, slider_ratio,
        slider_value_from_x,
    };

    #[test]
    fn slider_html_range_pointer_tracks_the_inset_thumb() {
        use super::super::toggles_and_sliders::slider_travel;
        for (x, expected) in [(0., 0.), (7.5, 0.), (16., 0.05), (91., 0.5), (166., 0.95), (174.5, 1.), (182., 1.)] {
            let (offset, width) = slider_travel(x, 182., 7.5);
            let actual = slider_value_from_x(offset, width, 0., 1., Some(0.05));
            assert!((actual - expected).abs() < 0.001);
        }
        assert_eq!(slider_travel(50., 100., 0.), (50., 100.));
    }

    #[test]
    fn slider_html_range_rdp_volume_matches_chromium_keyboard_steps() {
        use super::super::toggles_and_sliders::slider_key_value;
        let mut volume = 0.5;
        for (key, percent) in [
            ("pageup", 60), ("pagedown", 50), ("up", 55), ("down", 50),
            ("home", 0), ("pagedown", 0), ("end", 100), ("pageup", 100),
        ] {
            volume = slider_key_value(key, volume, 0., 1., Some(0.05), true).unwrap();
            assert_eq!((volume * 100.).round() as i32, percent, "{key}");
        }
        assert_eq!(slider_key_value("pageup", 0.5, 0., 1., Some(0.05), false), Some(1.));
        assert_eq!(slider_key_value("tab", 0.5, 0., 1., Some(0.05), true), None);
    }

    #[test]
    fn slider_math_clamps_and_steps_accurately() {
        assert_eq!(slider_ratio(0.5, 0.5, 1.0), 0.0);
        assert_eq!(slider_ratio(0.75, 0.5, 1.0), 0.5);
        assert_eq!(slider_ratio(1.2, 0.5, 1.0), 1.0);
        assert_eq!(slider_ratio(0.1, 0.5, 1.0), 0.0);

        let v = slider_value_from_x(100.0, 200.0, 50.0, 100.0, None);
        assert!((v - 75.0).abs() < 1e-4);

        assert_eq!(slider_value_from_x(-40.0, 200.0, 50.0, 100.0, None), 50.0);
        assert_eq!(slider_value_from_x(260.0, 200.0, 50.0, 100.0, None), 100.0);

        let stepped = slider_value_from_x(52.0, 200.0, 0.0, 100.0, Some(5.0));
        assert!((stepped - 25.0).abs() < 1e-4);

        assert_eq!(slider_value_from_x(10.0, 0.0, 10.0, 20.0, None), 10.0);
    }

    #[test]
    fn switch_dimensions_match_official_spec() {
        assert_eq!(NcSwitchSize::Standard.dimensions_px(), (44.0, 24.0, 20.0));
        assert_eq!(NcSwitchSize::Compact.dimensions_px(), (36.0, 20.0, 16.0));
    }

    #[test]
    fn combobox_wheel_deltas_and_scroll_match_official_tests() {
        // Port of components/combobox.test.ts:24-50
        assert_eq!(combobox_wheel_delta_to_pixels(12.0, 0), 12.0);
        assert_eq!(combobox_wheel_delta_to_pixels(3.0, 1), 48.0);
        assert_eq!(combobox_wheel_delta_to_pixels(1.0, 2), 280.0);

        let mut overflowing = ComboboxScrollableTarget {
            client_height: 100.0,
            scroll_height: 300.0,
            scroll_top: 20.0,
        };
        assert!(apply_combobox_wheel_scroll(&mut overflowing, 5.0, 1));
        assert_eq!(overflowing.scroll_top, 100.0);

        let mut non_overflowing = ComboboxScrollableTarget {
            client_height: 300.0,
            scroll_height: 300.0,
            scroll_top: 20.0,
        };
        assert!(!apply_combobox_wheel_scroll(&mut non_overflowing, 5.0, 1));
        assert_eq!(non_overflowing.scroll_top, 20.0);
    }

    #[test]
    fn combobox_search_and_create_option_match_official_tests() {
        // Port of components/combobox.test.ts:52-65
        let options = vec![
            NcComboboxOption::new("jetbrains-mono", "JetBrains Mono"),
            NcComboboxOption::new("local-maple-mono", "Maple Mono NF").sublabel("Installed font"),
            NcComboboxOption::new("system-ui", "System Default"),
        ];

        assert_eq!(
            filter_combobox_options(&options, "JETBRAINS", true),
            vec![&options[0]]
        );
        assert_eq!(
            filter_combobox_options(&options, "  JETBRAINS  ", true),
            vec![&options[0]]
        );
        assert_eq!(
            filter_combobox_options(&options, "local-maple", true),
            vec![&options[1]]
        );
        assert_eq!(
            filter_combobox_options(&options, "installed", true),
            vec![&options[1]]
        );
        assert!(filter_combobox_options(&options, "missing", true).is_empty());
        assert_eq!(
            filter_combobox_options(&options, "JetBrains Mono", false).len(),
            3
        );

        assert!(!should_show_combobox_create_option(
            &options,
            "JetBrains Mono",
            true,
            true
        ));
        assert!(should_show_combobox_create_option(
            &options,
            "Fira Code",
            true,
            true
        ));
        assert!(!should_show_combobox_create_option(
            &options,
            "Fira Code",
            true,
            false
        ));
        assert!(!should_show_combobox_create_option(
            &options,
            "   ",
            true,
            true
        ));
    }

    #[test]
    fn combobox_search_and_creation_use_the_same_ecmascript_trim() {
        let options = [NcComboboxOption::new("g1", "Ops").sublabel("Primary")];
        for field in ["OPS", "G1", "PRIMARY"] {
            let query = format!("\u{feff} {field}\u{feff}");
            assert_eq!(filter_combobox_options(&options, &query, true), vec![&options[0]]);
        }
        for existing in ["\u{feff}ops", "g1\u{feff}", "\u{feff} "] {
            assert!(!should_show_combobox_create_option(&options, existing, true, true));
        }
        assert!(filter_combobox_options(&options, "\u{85}Ops", true).is_empty());
        assert!(should_show_combobox_create_option(&options, "\u{85}Ops", true, true));
    }

    #[test]
    fn combobox_arrow_nav_disabled_guard_and_sliding_window_match_official_tests() {
        // Port of components/combobox.test.ts:81-88, 102-143, 209-224, 271-275
        assert_eq!(get_next_combobox_active_index(-1, 3, 1), 0);
        assert_eq!(get_next_combobox_active_index(0, 3, 1), 1);
        assert_eq!(get_next_combobox_active_index(2, 3, 1), 0);
        assert_eq!(get_next_combobox_active_index(-1, 3, -1), 2);
        assert_eq!(get_next_combobox_active_index(0, 3, -1), 2);
        assert_eq!(get_next_combobox_active_index(0, 0, 1), -1);

        assert!(can_combobox_open(false, true));
        assert!(!can_combobox_open(true, true));
        assert!(can_combobox_open(true, false));

        assert_eq!(combobox_next_render_limit(COMBOBOX_INITIAL_RENDER_LIMIT, 10), None);
        assert_eq!(
            combobox_next_render_limit(COMBOBOX_INITIAL_RENDER_LIMIT, 500),
            Some(COMBOBOX_INITIAL_RENDER_LIMIT + COMBOBOX_RENDER_LIMIT_STEP)
        );
        assert_eq!(combobox_next_render_limit(480, 500), Some(500));
        assert_eq!(combobox_next_render_limit(500, 500), None);
        assert_eq!(combobox_next_render_limit(600, 500), None);

        let mk = |scroll_top: f32| ComboboxScrollableTarget {
            client_height: 280.0,
            scroll_height: 500.0 * 40.0,
            scroll_top,
        };
        assert!(!should_expand_combobox_window(
            &mk(0.0),
            COMBOBOX_INITIAL_RENDER_LIMIT,
            500
        ));
        assert!(should_expand_combobox_window(
            &mk(500.0 * 40.0 - 280.0 - 10.0),
            COMBOBOX_INITIAL_RENDER_LIMIT,
            500
        ));
        assert!(!should_expand_combobox_window(&mk(0.0), 500, 500));
        assert!(!should_expand_combobox_window(&mk(0.0), 0, 0));

        assert!(should_reset_combobox_window(&ComboboxScrollableTarget {
            client_height: 280.0,
            scroll_height: 2400.0,
            scroll_top: 0.0,
        }));
        assert!(should_reset_combobox_window(&ComboboxScrollableTarget {
            client_height: 280.0,
            scroll_height: 2400.0,
            scroll_top: 40.0,
        }));
        assert!(!should_reset_combobox_window(&ComboboxScrollableTarget {
            client_height: 280.0,
            scroll_height: 2400.0,
            scroll_top: 120.0,
        }));

        assert_eq!(combobox_window_start_for_active_index(10, 0, 60, 500), None);
        assert_eq!(
            combobox_window_start_for_active_index(499, 0, 60, 500),
            Some(440)
        );
        assert_eq!(
            combobox_window_start_for_active_index(499, 440, 60, 500),
            None
        );
        assert_eq!(
            combobox_window_start_for_active_index(0, 440, 60, 500),
            Some(0)
        );
        assert_eq!(combobox_window_start_for_active_index(2, 0, 60, 10), None);
        assert_eq!(combobox_window_start_for_active_index(-1, 0, 60, 500), None);
        assert_eq!(combobox_window_start_for_active_index(0, 0, 60, 0), None);
        assert!(Z_DIALOG_POPOVER > Z_POPOVER);
    }

    #[test]
    fn select_popover_defaults_match_electron_select_content() {
        use crate::prelude::{NcPortalLayer, NcSelectOption, NcSelectPopover, UiTokens};
        let tokens = UiTokens::dark_midnight();
        let pop = NcSelectPopover::new("select-test", vec![NcSelectOption::new("a", "A")], &tokens);
        assert_eq!(pop.min_width_px, 128.0);
        assert_eq!(pop.max_height_px, 384.0);
        assert_eq!(pop.portal_layer, NcPortalLayer::Default);
        let in_dlg = pop.in_dialog();
        assert_eq!(in_dlg.portal_layer, NcPortalLayer::Dialog);
        assert!(in_dlg.portal_layer.priority() > NcPortalLayer::Default.priority());
    }
}

#[cfg(test)]
mod tooltip_layout {
    use super::*;
    use gpui_kit::test::TestWindowExt;

    const MAX_POPUP_WIDTH: f32 = 260.0;
    const LINE_HEIGHT: f32 = 19.5;
    const LONG_HELP_TEXT: &str =
        "适用于必须通过 keyboard-interactive 输入密码和 MFA 的服务器。";

    struct TooltipHarness {
        text: SharedString,
        shortcut: Option<SharedString>,
        max_w: Option<Pixels>,
        anchored_in_trigger: bool,
        bounds: Rc<Cell<Bounds<Pixels>>>,
        reference_bounds: Rc<Cell<Bounds<Pixels>>>,
    }

    impl Render for TooltipHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let tokens = UiTokens::dark_midnight();
            let mut tooltip = NcTooltip::new(self.text.clone(), &tokens);
            if let Some(shortcut) = self.shortcut.clone() {
                tooltip = tooltip.shortcut(shortcut);
            }
            let measured = self.bounds.clone();
            let content = div()
                .id("tooltip-under-test")
                .when_some(self.max_w, |el, w| el.max_w(w))
                .line_height(px(LINE_HEIGHT))
                .relative()
                .child(tooltip)
                .child(
                    canvas(move |bounds, _, _| measured.set(bounds), |_, _, _, _| {})
                        .absolute()
                        .inset_0(),
                );

            let subject = if self.anchored_in_trigger {
                let target = Bounds::new(point(px(200.), px(200.)), size(px(20.), px(20.)));
                div()
                    .relative()
                    .size(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        deferred(
                            anchored()
                                .anchor(Anchor::BottomCenter)
                                .attach(target, Anchor::TopCenter)
                                .offset(point(px(0.), px(-4.)))
                                .snap_to_window_with_margin(px(4.))
                                .child(content),
                        )
                        .with_priority(crate::overlay::Z_CONTEXT_MENU),
                    )
                    .into_any_element()
            } else {
                div().flex().child(content).into_any_element()
            };

            let reference = self.reference_bounds.clone();
            let reference_block = div()
                .when_some(self.max_w, |el, w| el.max_w(w))
                .px(px(12.0))
                .py(px(6.0))
                .text_size(px(12.0))
                .line_height(px(LINE_HEIGHT))
                .relative()
                .child(self.text.clone())
                .child(
                    canvas(move |bounds, _, _| reference.set(bounds), |_, _, _, _| {})
                        .absolute()
                        .inset_0(),
                );

            div()
                .size_full()
                .flex()
                .flex_col()
                .items_start()
                .child(subject)
                .child(reference_block)
        }
    }

    fn measure_tooltip(
        ui: &mut VisualTestContext,
        view: &Entity<TooltipHarness>,
        text: &'static str,
        shortcut: Option<&'static str>,
        max_w: Option<Pixels>,
        anchored_in_trigger: bool,
    ) -> (Bounds<Pixels>, Bounds<Pixels>, Vec<Quad>, f32) {
        let bounds = Rc::new(Cell::new(Bounds::default()));
        let reference = Rc::new(Cell::new(Bounds::default()));
        ui.update(|window, cx| {
            view.update(cx, |harness, cx| {
                harness.text = SharedString::from(text);
                harness.shortcut = shortcut.map(SharedString::from);
                harness.max_w = max_w;
                harness.anchored_in_trigger = anchored_in_trigger;
                harness.bounds = bounds.clone();
                harness.reference_bounds = reference.clone();
                cx.notify();
            });
            window.render_frame(cx);
        });
        ui.run_until_parked();
        let (quads, scale) = ui.update(|window, cx| {
            window.render_frame(cx);
            (window.painted_quads(), window.scale_factor())
        });
        (bounds.get(), reference.get(), quads, scale)
    }

    #[::core::prelude::v1::test]
    fn tooltip_wraps_long_text_inside_max_w_and_keeps_short_tooltips_compact() {
        let mut app = TestAppContext::single();
        app.update(gpui_kit::init);
        let (view, ui) = app.add_window_view(|_, _| TooltipHarness {
            text: SharedString::from(""),
            shortcut: None,
            max_w: None,
            anchored_in_trigger: false,
            bounds: Rc::default(),
            reference_bounds: Rc::default(),
        });

        let (short_unconstrained, _, _, _) =
            measure_tooltip(ui, &view, "Delete", None, None, false);
        let (short_constrained, _, _, _) =
            measure_tooltip(ui, &view, "Delete", None, Some(px(MAX_POPUP_WIDTH)), true);
        assert!(
            short_constrained.size.width < px(MAX_POPUP_WIDTH),
            "short tooltip must stay compact, got {:?}",
            short_constrained.size
        );
        assert_eq!(short_constrained.size.width, short_unconstrained.size.width);
        assert!((short_constrained.size.height - short_unconstrained.size.height).abs() <= px(1.));

        let (long_anchored, long_reference, long_quads, scale) = measure_tooltip(
            ui,
            &view,
            LONG_HELP_TEXT,
            None,
            Some(px(MAX_POPUP_WIDTH)),
            true,
        );
        assert!(
            long_anchored.size.width <= px(MAX_POPUP_WIDTH),
            "constrained tooltip width must not exceed max_w, got {:?}",
            long_anchored.size
        );
        assert!(
            long_anchored.size.height > short_constrained.size.height,
            "long tooltip must wrap onto multiple lines instead of overflowing a single line: long={:?}, short={:?}",
            long_anchored.size,
            short_constrained.size
        );
        assert_eq!(
            long_anchored.size.height, long_reference.size.height,
            "tooltip wrapped height should match block text wrapping at the same max_w"
        );
        assert!(
            long_quads.iter().any(|quad| {
                quad.bounds.size.width <= px(MAX_POPUP_WIDTH + 0.5).scale(scale)
                    && quad.bounds.size.height
                        >= (long_anchored.size.height - px(0.5)).scale(scale)
            }),
            "tooltip background quad must expand vertically to enclose wrapped text: quads={long_quads:?}"
        );

        let (short_with_shortcut, _, short_shortcut_quads, scale) = measure_tooltip(
            ui,
            &view,
            "Copy",
            Some("Ctrl+K"),
            Some(px(MAX_POPUP_WIDTH)),
            false,
        );
        assert!(short_with_shortcut.size.width < px(MAX_POPUP_WIDTH));
        assert!(
            short_with_shortcut.size.height < px(LINE_HEIGHT * 2.0),
            "short tooltip with shortcut must stay single-line, got {:?}",
            short_with_shortcut.size
        );
        let short_badge_width = short_shortcut_quads
            .iter()
            .map(|quad| quad.bounds.size.width)
            .min()
            .expect("shortcut badge quad should be painted");

        let (long_with_shortcut, _, long_shortcut_quads, _) = measure_tooltip(
            ui,
            &view,
            LONG_HELP_TEXT,
            Some("Ctrl+K"),
            Some(px(MAX_POPUP_WIDTH)),
            true,
        );
        assert!(long_with_shortcut.size.width <= px(MAX_POPUP_WIDTH));
        assert!(
            long_with_shortcut.size.height > short_with_shortcut.size.height,
            "long tooltip with shortcut must wrap onto multiple lines: long={:?}, short={:?}",
            long_with_shortcut.size,
            short_with_shortcut.size
        );
        let bg_quad = long_shortcut_quads
            .iter()
            .max_by_key(|quad| quad.bounds.size.width)
            .expect("tooltip background quad should be painted");
        let badge_quad = long_shortcut_quads
            .iter()
            .min_by_key(|quad| quad.bounds.size.width)
            .expect("shortcut badge quad should be painted");
        assert!(
            (badge_quad.bounds.size.width - short_badge_width).0.abs() <= px(1.0).scale(scale).0,
            "shortcut badge must not shrink when tooltip text wraps: long={:?}, short={:?}",
            badge_quad.bounds.size,
            short_badge_width
        );
        assert!(
            badge_quad.bounds.right() <= bg_quad.bounds.right() + px(0.5).scale(scale),
            "shortcut badge must remain inside tooltip background: badge={:?}, bg={:?}",
            badge_quad.bounds,
            bg_quad.bounds
        );
    }
}
