use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    const EXPECTED_OFFICIAL_198_IDS: &[&str] = &[
        "netcatty-dark", "netcatty-light", "ui-snow", "ui-pure-white", "ui-ivory", "ui-mist",
        "ui-mint", "ui-sand", "ui-lavender", "ui-pure-black", "ui-midnight", "ui-deep-blue",
        "ui-vscode", "ui-graphite", "ui-obsidian", "ui-forest", "flexoki-dark", "kanagawa-wave",
        "kanagawa-dragon", "hacker-green", "hacker-blue", "night-owl", "aura", "rose-pine",
        "rose-pine-moon", "rose-pine-dawn", "cobalt2", "octocat-dark", "octocat-light",
        "ayu-dark", "ayu-light", "cyberpunk", "cyberpunk-scarlet", "romania-night",
        "romania-day", "aubergine", "peach-fresh", "1984-dark", "1984-light", "winter-night",
        "winter-day", "tokyo-night", "tokyo-day", "catppuccin-latte", "catppuccin-mocha",
        "diwali", "movember", "atom-one-dark", "atom-one-light", "halloween", "dia-de-muertos",
        "gruvbox-dark", "gruvbox-light", "material-dark", "material-light", "manhatta",
        "plastic-world", "system-a-cup-of-coffee-light", "system-a-cup-of-coffee-dark",
        "system-abolkog-light", "system-abolkog-dark", "system-aurora-light",
        "system-aurora-dark", "system-ayu-light", "system-ayu-dark", "system-base16-flat-light",
        "system-base16-flat-dark", "system-base16-mocha-light", "system-base16-mocha-dark",
        "system-blue-dolphin-light", "system-blue-dolphin-dark",
        "system-calm-days-sober-nights-sky-light", "system-calm-days-sober-nights-sky-dark",
        "system-catppuccin-light", "system-catppuccin-dark", "system-chai-light",
        "system-chai-dark", "system-chinolor-light", "system-chinolor-dark",
        "system-cyberdyne-light", "system-cyberdyne-dark", "system-desert-light",
        "system-desert-dark", "system-django-reborn-again-light",
        "system-django-reborn-again-dark", "system-espresso-light", "system-espresso-dark",
        "system-eyehealth-light", "system-eyehealth-dark", "system-flexoki-light",
        "system-flexoki-dark", "system-fox-light", "system-fox-dark",
        "system-garbage-oracle-light", "system-garbage-oracle-dark", "system-github-light",
        "system-github-dark", "system-gruvbox-material-light", "system-gruvbox-material-dark",
        "system-homebrew-light", "system-homebrew-dark", "system-ic-orange-ppl-light",
        "system-ic-orange-ppl-dark", "system-ikki-light", "system-ikki-dark",
        "system-kanso-ink-light", "system-kanso-ink-dark", "system-kary-pro-colors-light",
        "system-kary-pro-colors-dark", "system-light-purple-light", "system-light-purple-dark",
        "system-mondrian-light", "system-mondrian-dark", "system-monochrome-light",
        "system-monochrome-dark", "system-monochrome-stone-light",
        "system-monochrome-stone-dark", "system-monokai-pro-spectrum-light",
        "system-monokai-pro-spectrum-dark", "system-monospace-light", "system-monospace-dark",
        "system-noctis-azureus-light", "system-noctis-azureus-dark",
        "system-noctis-hibernus-light", "system-noctis-hibernus-dark",
        "system-noir-essence-light", "system-noir-essence-dark", "system-nord-midnight-light",
        "system-nord-midnight-dark", "system-notionish-light", "system-notionish-dark",
        "system-phonebook-light", "system-phonebook-dark", "system-polychrome-light",
        "system-polychrome-dark", "system-purplepeter-light", "system-purplepeter-dark",
        "system-rainglow-codecourse-light", "system-rainglow-codecourse-dark",
        "system-rainglow-crisp-light", "system-rainglow-crisp-dark",
        "system-rainglow-lavender-light", "system-rainglow-lavender-dark",
        "system-remedy-tilted-light", "system-remedy-tilted-dark", "system-rose-pine-light",
        "system-rose-pine-dark", "system-selene-selenized-light",
        "system-selene-selenized-dark", "system-soft-color-light", "system-soft-color-dark",
        "system-tearout-light", "system-tearout-dark", "system-tokyo-night-light",
        "system-tokyo-night-dark", "system-tomorrow-night-eighties-light",
        "system-tomorrow-night-eighties-dark", "system-vaporizer-turquoise-light",
        "system-vaporizer-turquoise-dark", "system-xotopio-light", "system-xotopio-dark",
        "system-yuttari-light", "system-yuttari-dark", "system-zenbones-rosebones-light",
        "system-zenbones-rosebones-dark", "system-zhxo-red-light", "system-zhxo-red-dark",
        "basic", "homebrew", "grass", "man-page", "novel", "ocean", "pro", "red-sands",
        "solarized-dark", "solarized-light", "silver-aerogel", "dracula", "monokai",
        "nord-light", "nord-dark", "flexoki-light", "kanagawa-lotus", "everforest-dark",
        "everforest-light", "github-dark", "github-light", "ubuntu", "one-dark-pro",
        "horizon-dark", "palenight", "panda", "snazzy", "synthwave-84", "vesper",
        "kanso-dark", "kanso-light",
    ];

    #[test]
    fn exact_official_198_terminal_theme_count_and_ordered_ids() {
        let themes = all_themes();
        assert_eq!(themes.len(), 198);
        assert_eq!(EXPECTED_OFFICIAL_198_IDS.len(), 198);
        let actual_ids: Vec<&str> = themes.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(actual_ids, EXPECTED_OFFICIAL_198_IDS);

        // User-visible excludes the 14 ui-* themes (198 - 14 = 184).
        assert_eq!(UI_MATCH_TERMINAL_THEME_IDS.len(), 14);
        assert_eq!(user_visible_themes().len(), 184);

        // Follow-app includes exactly 124 themes (14 ui-* + 110 system-*).
        let follow_count = themes
            .iter()
            .filter(|t| is_follow_app_terminal_theme_id(&t.id))
            .count();
        assert_eq!(follow_count, 124);
    }

    #[test]
    fn global_terminal_appearance_resolves_follow_app_manual_and_host_overrides() {
        let mut g = GlobalTerminalAppearance::default();
        g.follow_app_terminal_theme = true;
        g.resolved_is_dark = false;
        g.light_ui_theme_id = "snow".to_string();
        g.dark_ui_theme_id = "midnight".to_string();

        // Follow-app ignores host override.
        let v_light = g.resolve_for_host(Some("h1"), Some(true), Some("dracula"), false);
        assert_eq!(v_light.theme_id, "ui-snow");
        assert_eq!(v_light.source, "follow-app");
        assert!(!v_light.palette.is_dark);

        // Switching UI mode to dark immediately resolves ui-midnight.
        g.resolved_is_dark = true;
        let v_dark = g.resolve_for_host(Some("h1"), Some(true), Some("dracula"), false);
        assert_eq!(v_dark.theme_id, "ui-midnight");
        assert!(v_dark.palette.is_dark);

        // Manual mode honors host override.
        g.follow_app_terminal_theme = false;
        let v_host = g.resolve_for_host(Some("h1"), Some(true), Some("dracula"), false);
        assert_eq!(v_host.theme_id, "dracula");
        assert_eq!(v_host.source, "host-override");

        // Ephemeral session uses manual global.
        let v_eph = g.resolve_for_host(None, None, None, true);
        assert_eq!(v_eph.theme_id, "netcatty-dark");
        assert_eq!(v_eph.source, "manual-global");
    }
}

#[cfg(test)]
mod timestamp_palette_tests {
    use super::*;
    #[test]
    fn timestamp_color_uses_the_same_bright_slots_as_the_terminal_theme() {
        let mut theme = default_dark_theme();
        for i in [14, 11, 13] {
            assert_eq!(
                theme.palette().timestamp,
                parse_hex_hsla(&theme.ansi[i]).unwrap()
            );
            theme.ansi[i].clear();
        }
        assert_eq!(theme.palette().timestamp, theme.palette().foreground);
    }
}


#[cfg(test)]
mod compose_color_tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn compose_palette_matches_chromium_for_light_dark_and_transparent_themes() {
        // getComputedStyle on the original TerminalComposeBar.buildTheme result.
        let samples = [
            ("#102030","#d0a080", [[0.12298, 0.165647, 0.213333, 1.0], [0.476863, 0.401569, 0.360784, 1.0], [0.138039, 0.175686, 0.219608, 1.0], [0.107922, 0.155608, 0.207059, 1.0], [0.153098, 0.185725, 0.225882, 1.0]]),
            ("#faf8f0","#302820", [[0.91702, 0.907294, 0.875922, 1.0], [0.544706, 0.523922, 0.492549, 1.0], [0.901176, 0.89098, 0.859608, 1.0], [0.932863, 0.923608, 0.892235, 1.0], [0.885333, 0.874667, 0.843294, 1.0]]),
            ("#10305040","#d0905020", [[0.0941177, 0.203922, 0.313726, 0.240941], [0.348344, 0.331035, 0.313726, 0.181961], [0.102374, 0.20805, 0.313726, 0.238431], [0.086032, 0.199879, 0.313726, 0.243451], [0.110805, 0.212265, 0.313726, 0.235922]]),
            ("#ffffff00","#00000000", [[0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0]]),
        ];
        for (background, foreground, expected) in samples {
            let bg = parse_hex_hsla(background).unwrap();
            let fg = parse_hex_hsla(foreground).unwrap();
            for (ratio, channels) in [0.08,0.55,0.10,0.06,0.12].into_iter().zip(expected) {
                let actual: Rgba = mix_srgb_hsla(fg,bg,ratio).into();
                for (got,want) in [actual.r,actual.g,actual.b,actual.a].into_iter().zip(channels) {
                    assert!((got-want).abs()<0.00001,"{background} with {foreground} at {ratio}: {got} vs {want}");
                }
            }
        }
        assert_eq!(parse_hex_hsla("#abcd"),parse_hex_hsla("#aabbccdd"));
        assert_eq!(parse_hex_hsla("#中"), None);
        assert_eq!(parse_hex_hsla("#12é45"), None);
    }
}

#[test]
fn selection_background_preserves_opaque_theme_and_mixes_explicit_ansi() {
    let mut theme = default_dark_theme();
    theme.selection = "#add6ff".into();
    let palette = theme.palette();
    assert_eq!(palette.selected_background(None), hex_rgb(0xadd6ff));
    assert_eq!(palette.selected_background(Some(hex_rgb(0xff0000))),
        mix_srgb_hsla(hex_rgb(0xadd6ff), hex_rgb(0xff0000), 128. / 255.));
    theme.selection = "#ff000080".into();
    let palette = theme.palette();
    assert_eq!(palette.selection, mix_srgb_hsla(hex_rgb(0xff0000), palette.background, 128. / 255.));
}
