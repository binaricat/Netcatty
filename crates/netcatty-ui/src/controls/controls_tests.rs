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
