use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn official_theme_defaults_and_mode_resolution() {
        assert_eq!(ThemeModePreference::default(), ThemeModePreference::System);
        assert_eq!(DEFAULT_THEME_MODE, ThemeModePreference::System);
        assert_eq!(DEFAULT_LIGHT_UI_THEME, "snow");
        assert_eq!(DEFAULT_DARK_UI_THEME, "midnight");
        assert_eq!(default_ui_theme_id(ResolvedThemeMode::Light), "snow");
        assert_eq!(default_ui_theme_id(ResolvedThemeMode::Dark), "midnight");
        assert_eq!(DEFAULT_ACCENT_MODE, AccentMode::Theme);
        assert_eq!(DEFAULT_WINDOW_OPACITY, 1.0);
        assert!(!DEFAULT_WINDOW_BACKGROUND_BLUR);

        assert_eq!(
            resolve_theme_mode(ThemeModePreference::System, ResolvedThemeMode::Dark),
            ResolvedThemeMode::Dark
        );
        assert_eq!(
            resolve_theme_mode(ThemeModePreference::System, ResolvedThemeMode::Light),
            ResolvedThemeMode::Light
        );
        assert_eq!(
            resolve_theme_mode(ThemeModePreference::Light, ResolvedThemeMode::Dark),
            ResolvedThemeMode::Light
        );
        assert_eq!(
            resolve_theme_mode(ThemeModePreference::Dark, ResolvedThemeMode::Light),
            ResolvedThemeMode::Dark
        );
    }

    #[test]
    fn official_core_and_extended_palette_counts_and_ids() {
        assert_eq!(core_ui_themes_for_mode(ResolvedThemeMode::Light).len(), CORE_LIGHT_COUNT);
        assert_eq!(core_ui_themes_for_mode(ResolvedThemeMode::Dark).len(), CORE_DARK_COUNT);
        assert_eq!(core_light_ui_themes().len(), 7);
        assert_eq!(extended_light_ui_themes().len(), EXTENDED_LIGHT_COUNT);
        assert_eq!(LIGHT_UI_THEMES.len(), 62);

        assert_eq!(core_dark_ui_themes().len(), 7);
        assert_eq!(extended_dark_ui_themes().len(), EXTENDED_DARK_COUNT);
        assert_eq!(DARK_UI_THEMES.len(), 62);

        let core_light_ids: Vec<&str> = core_light_ui_themes().iter().map(|p| p.id).collect();
        assert_eq!(
            core_light_ids,
            vec!["snow", "pure-white", "ivory", "mist", "mint", "sand", "lavender"]
        );

        let core_dark_ids: Vec<&str> = core_dark_ui_themes().iter().map(|p| p.id).collect();
        assert_eq!(
            core_dark_ids,
            vec![
                "pure-black",
                "midnight",
                "deep-blue",
                "vscode",
                "graphite",
                "obsidian",
                "forest"
            ]
        );

        // Extended light and dark expose the exact same 55 IDs in the same order.
        let ext_light_ids: Vec<&str> = extended_light_ui_themes().iter().map(|p| p.id).collect();
        let ext_dark_ids: Vec<&str> = extended_dark_ui_themes().iter().map(|p| p.id).collect();
        assert_eq!(ext_light_ids, ext_dark_ids);

        // Core palettes appear first, followed by extended palettes.
        assert_eq!(ui_themes_for_mode(ResolvedThemeMode::Light)[0].id, "snow");
        assert_eq!(
            ui_themes_for_mode(ResolvedThemeMode::Dark)[0].id,
            "pure-black"
        );
        assert_eq!(
            ui_themes_for_mode(ResolvedThemeMode::Dark)[1].id,
            "midnight"
        );
        assert_eq!(
            ui_themes_for_mode(ResolvedThemeMode::Dark)[7].collection,
            UiThemeCollection::Extended
        );
    }

    #[test]
    fn resolving_midnight_and_snow_yields_official_tokens() {
        let midnight = resolve_ui_theme(ResolvedThemeMode::Dark, "midnight");
        assert_eq!(midnight.id, "midnight");
        assert_eq!(midnight.name, "Midnight");
        assert_eq!(midnight.tokens.background, "220 28% 10%");
        assert_eq!(midnight.tokens.foreground, "210 40% 95%");
        assert_eq!(midnight.tokens.card, "220 22% 12%");
        assert_eq!(midnight.tokens.primary, "200 100% 61%");
        assert_eq!(midnight.tokens.secondary, "220 16% 16%");
        assert_eq!(midnight.tokens.border, "220 22% 18%");

        let snow = resolve_ui_theme(ResolvedThemeMode::Light, "snow");
        assert_eq!(snow.id, "snow");
        assert_eq!(snow.name, "Snow");
        assert_eq!(snow.tokens.background, "216 33% 96%");
        assert_eq!(snow.tokens.foreground, "222 47% 12%");
        assert_eq!(snow.tokens.card, "0 0% 100%");
        assert_eq!(snow.tokens.primary, "208 100% 50%");
        assert_eq!(snow.tokens.secondary, "220 16% 90%");
        assert_eq!(snow.tokens.border, "220 16% 82%");

        // Unknown IDs fall back to midnight (dark) / snow (light) like Restore.
        assert_eq!(
            resolve_ui_theme(ResolvedThemeMode::Dark, "nonexistent-pack").id,
            "midnight"
        );
        assert_eq!(
            resolve_ui_theme(ResolvedThemeMode::Light, "nonexistent-pack").id,
            "snow"
        );

        // Every single HSL token across all 124 built-in presets parses cleanly.
        for preset in LIGHT_UI_THEMES.iter().chain(DARK_UI_THEMES.iter()) {
            let t = preset.tokens;
            for tok in [
                t.background,
                t.foreground,
                t.card,
                t.card_foreground,
                t.popover,
                t.popover_foreground,
                t.primary,
                t.primary_foreground,
                t.secondary,
                t.secondary_foreground,
                t.muted,
                t.muted_foreground,
                t.accent,
                t.accent_foreground,
                t.destructive,
                t.destructive_foreground,
                t.border,
                t.input,
                t.ring,
            ] {
                assert!(
                    parse_hsl_token(tok).is_some(),
                    "Invalid HSL token `{tok}` in preset `{}`",
                    preset.id
                );
            }
        }

        let midnight_tokens = NetcattyTokens::midnight();
        assert_eq!(midnight_tokens.resolved_mode, ResolvedThemeMode::Dark);
        assert_eq!(midnight_tokens.palette_id, "midnight");
        assert_eq!(midnight_tokens.background, hsl(220.0, 28.0, 10.0));

        let snow_tokens = NetcattyTokens::snow();
        assert_eq!(snow_tokens.resolved_mode, ResolvedThemeMode::Light);
        assert_eq!(snow_tokens.palette_id, "snow");
        assert_eq!(snow_tokens.background, hsl(216.0, 33.0, 96.0));

        // Custom accent overrides primary/accent/ring and computes readable foreground.
        let custom_dark = NetcattyTokens::resolve(
            ResolvedThemeMode::Dark,
            "midnight",
            AccentMode::Custom,
            "48 96% 53%", // bright yellow -> dark readable foreground
        );
        assert_eq!(custom_dark.primary, hsl(48.0, 96.0, 53.0));
        assert_eq!(custom_dark.accent, custom_dark.primary);
        assert_eq!(custom_dark.ring, custom_dark.primary);
        assert_eq!(custom_dark.primary_foreground, hsl(0.0, 0.0, 0.0));
    }

    #[test]
    fn frosted_glass_activation_rule_matches_official() {
        // Off -> always inactive
        assert!(!is_window_background_blur_active(false, 1.0));
        assert!(!is_window_background_blur_active(false, 0.85));
        assert!(!is_window_background_blur_active(false, 0.70));

        // On at 100% opacity -> inactive (toggle state kept, effect hidden)
        assert!(!is_window_background_blur_active(true, 1.0));
        assert!(!is_window_background_blur_active(true, 1.05));

        // On below 100% -> active
        assert!(is_window_background_blur_active(true, 0.85));
        assert!(is_window_background_blur_active(true, 0.70));
        assert!(is_window_background_blur_active(true, 0.50));

        // Non-finite opacity -> inactive
        assert!(!is_window_background_blur_active(true, f32::NAN));
        assert!(!is_window_background_blur_active(true, f32::INFINITY));
        assert!(!is_window_background_blur_active(true, f32::NEG_INFINITY));

        // Opacity clamping
        assert_eq!(clamp_window_opacity(1.0), 1.0);
        assert_eq!(clamp_window_opacity(0.85), 0.85);
        assert_eq!(clamp_window_opacity(0.20), 0.5);
        assert_eq!(clamp_window_opacity(1.50), 1.0);
        assert_eq!(clamp_window_opacity(f32::NAN), 1.0);

        // Background appearance stays Opaque at 100% even if blur is requested.
        assert_eq!(
            window_background_appearance_for(true, 1.0),
            WindowBackgroundAppearance::Opaque
        );
        assert_eq!(
            window_background_appearance_for(false, 0.70),
            WindowBackgroundAppearance::Opaque
        );
        assert_eq!(
            window_background_appearance_for(true, 0.85),
            if cfg!(target_os = "macos") {
                WindowBackgroundAppearance::Blurred
            } else {
                WindowBackgroundAppearance::Opaque
            }
        );
    }

    #[test]
    fn gtk_settings_ini_detection_parses_dark_and_light() {
        assert_eq!(
            parse_gtk_ini_mode("[Settings]\ngtk-application-prefer-dark-theme=1\n"),
            Some(ResolvedThemeMode::Dark)
        );
        assert_eq!(
            parse_gtk_ini_mode("[Settings]\ngtk-application-prefer-dark-theme=false\n"),
            Some(ResolvedThemeMode::Light)
        );
        assert_eq!(
            parse_gtk_ini_mode("[Settings]\ngtk-theme-name=Adwaita-dark\n"),
            Some(ResolvedThemeMode::Dark)
        );
        assert_eq!(
            parse_gtk_ini_mode("[Settings]\ngtk-theme-name=Adwaita\n"),
            Some(ResolvedThemeMode::Light)
        );
        assert_eq!(parse_gtk_ini_mode("[Settings]\n"), None);
    }

    #[test]
    fn native_window_appearance_maps_to_light_or_dark() {
        assert_eq!(
            resolved_mode_from_window_appearance(WindowAppearance::Light),
            ResolvedThemeMode::Light
        );
        assert_eq!(
            resolved_mode_from_window_appearance(WindowAppearance::VibrantLight),
            ResolvedThemeMode::Light
        );
        assert_eq!(
            resolved_mode_from_window_appearance(WindowAppearance::Dark),
            ResolvedThemeMode::Dark
        );
        assert_eq!(
            resolved_mode_from_window_appearance(WindowAppearance::VibrantDark),
            ResolvedThemeMode::Dark
        );
    }

    #[test]
    fn custom_theme_mutations_persist_to_settings_runtime_and_reload() {
        let dir = std::env::temp_dir().join(format!(
            "netcatty-custom-theme-persist-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");

        let mut store = CustomThemeStore::new();
        let mut t1 = terminal_appearance::renderer_to_domain_theme(
            &netcatty_terminal::themes::all_themes()[0],
        );
        t1.id = "custom-disk-1".to_string();
        t1.name = "Disk Persisted Theme".to_string();
        store.add_theme(t1.clone());
        persist_custom_themes_to_settings_runtime(Some(&dir), &store)
            .expect("persist add succeeds");

        // Reload into a fresh CustomThemeStore from SettingsRuntime on disk.
        let loaded = load_custom_themes_from_settings_runtime(Some(&dir))
            .expect("load succeeds");
        let mut reloaded = CustomThemeStore::new();
        reloaded.load_from_json_values(&loaded);
        assert_eq!(reloaded.get_custom_themes().len(), 1);
        assert_eq!(reloaded.get_custom_themes()[0].id, "custom-disk-1");
        assert_eq!(reloaded.get_custom_themes()[0].name, "Disk Persisted Theme");
        assert_eq!(reloaded.get_custom_themes()[0].is_custom, Some(true));

        // Update and re-persist.
        let mut updated = t1.clone();
        updated.name = "Disk Persisted Theme v2".to_string();
        assert!(store.update_theme("custom-disk-1", updated));
        persist_custom_themes_to_settings_runtime(Some(&dir), &store)
            .expect("persist update succeeds");
        let loaded2 = load_custom_themes_from_settings_runtime(Some(&dir)).expect("reload2");
        reloaded.load_from_json_values(&loaded2);
        assert_eq!(reloaded.get_custom_themes()[0].name, "Disk Persisted Theme v2");

        // Delete and re-persist.
        assert!(store.delete_theme("custom-disk-1"));
        persist_custom_themes_to_settings_runtime(Some(&dir), &store)
            .expect("persist delete succeeds");
        let loaded3 = load_custom_themes_from_settings_runtime(Some(&dir)).expect("reload3");
        reloaded.load_from_json_values(&loaded3);
        assert!(reloaded.get_custom_themes().is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod composite_tests {
    use super::*;

    fn hex(value: u32) -> Hsla {
        Rgba {
            r: ((value >> 16) & 0xff) as f32 / 255.0,
            g: ((value >> 8) & 0xff) as f32 / 255.0,
            b: (value & 0xff) as f32 / 255.0,
            a: 1.0,
        }
        .into()
    }

    fn bytes(color: Hsla) -> [u8; 3] {
        let rgba: Rgba = color.into();
        [rgba.r, rgba.g, rgba.b].map(|c| (c * 255.0).round() as u8)
    }

    #[test]
    fn selected_row_matches_electron_chromium_composite() {
        let out = composite_opaque_over(hex(0xf1f4f8), hex(0x0088ff), 0.15);
        assert_eq!(bytes(out), [205, 227, 249]);
    }
}
