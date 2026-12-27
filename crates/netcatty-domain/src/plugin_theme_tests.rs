use super::*;
use serde_json::json;

fn sample_ref(plugin_id: &str, theme_id: &str, variant: &str, digest: &str) -> ThemePackRef {
    ThemePackRef {
        plugin_id: plugin_id.into(),
        theme_id: theme_id.into(),
        version: "1.0.0".into(),
        digest: digest.into(),
        variant: variant.into(),
    }
}

fn sample_entry(
    plugin_id: &str,
    theme_id: &str,
    variant: &str,
    accent: &str,
    digest: &str,
    enabled: bool,
) -> ThemePackCatalogEntry {
    let base = if variant.ends_with("dark") {
        "dark"
    } else {
        "light"
    };
    let palette = resolve_palette(&json!({
        "formatVersion": 1,
        "base": base,
        "colors": { "accent": accent }
    }))
    .unwrap();
    ThemePackCatalogEntry {
        reference: sample_ref(plugin_id, theme_id, variant, digest),
        palette,
        enabled,
    }
}

#[test]
fn enforces_text_state_and_control_contrast_and_host_defaults() {
    let theme = |colors| json!({"formatVersion":1,"base":"light","colors":colors});
    for colors in [
        json!({"foreground":"#f5f5f5"}),
        json!({"accent":"#ffffff"}),
        json!({"input":"#f1f1f1"}),
        json!({"border":"red"}),
        json!({"ring":"#ff0000"}),
    ] {
        assert!(resolve_palette(&theme(colors)).is_err());
    }
    let dark = host_palette(true, true);
    let light = host_palette(false, true);
    assert_eq!(dark.colors["accent"], 0xffff00);
    assert_eq!(light.colors["accent"], 0x000080);
    assert_eq!(dark.colors["background"], 0);
    assert_eq!(light.colors["background"], 0xffffff);
    let fixed = resolve_palette(&theme(json!({}))).unwrap();
    assert_eq!(fixed, host_palette(false, false));
    assert_eq!(fixed.colors["accentForeground"], 0xffffff);
    assert_eq!(fixed.colors["ring"], fixed.colors["primary"]);
}

#[test]
fn optimistic_revision_guard_rejects_stale_and_exhausted_revisions() {
    let light_entry = sample_entry("com.example.forest", "com.example.forest.day", "light", "#14532d", "d1", true);
    let catalog = vec![light_entry.clone()];
    let initial = ThemePackSelection::default();
    assert_eq!(initial.revision, 0);

    // Apply with matching expected_revision=0 succeeds and increments to 1
    let applied = apply_theme_selection(
        &initial,
        &ThemeApplyRequest {
            expected_revision: 0,
            mode: ThemeMode::Light,
            choice: Some(ThemePackChoice {
                reference: light_entry.reference.clone(),
            }),
        },
        &catalog,
    )
    .unwrap();
    assert_eq!(applied.revision, 1);
    assert_eq!(applied.selected(ThemeMode::Light), Some(&light_entry.reference));
    assert_eq!(applied.selected(ThemeMode::Dark), None);

    // Stale expected_revision=0 is rejected
    let stale_err = apply_theme_selection(
        &applied,
        &ThemeApplyRequest {
            expected_revision: 0,
            mode: ThemeMode::Light,
            choice: None,
        },
        &catalog,
    )
    .unwrap_err();
    assert_eq!(
        stale_err,
        ThemeApplyError::RevisionMismatch {
            current: 1,
            expected: 0,
        }
    );

    // Exhausted MAX_SAFE_REVISION is rejected
    let exhausted = ThemePackSelection {
        revision: MAX_SAFE_REVISION,
        ..applied.clone()
    };
    let exhaust_err = apply_theme_selection(
        &exhausted,
        &ThemeApplyRequest {
            expected_revision: MAX_SAFE_REVISION,
            mode: ThemeMode::Light,
            choice: None,
        },
        &catalog,
    )
    .unwrap_err();
    assert_eq!(exhaust_err, ThemeApplyError::RevisionExhausted);
}

#[test]
fn disable_uninstall_and_upgrade_fall_back_to_host_default_palette() {
    let dark_entry = sample_entry("com.example.forest", "com.example.forest.night", "dark", "#86efac", "sha-v1", true);
    let catalog = vec![dark_entry.clone()];
    let selection = apply_theme_selection(
        &ThemePackSelection::default(),
        &ThemeApplyRequest {
            expected_revision: 0,
            mode: ThemeMode::Dark,
            choice: Some(ThemePackChoice {
                reference: dark_entry.reference.clone(),
            }),
        },
        &catalog,
    )
    .unwrap();

    // Enabled -> plugin palette applies
    let active = resolve_active_palette(&selection, ThemeMode::Dark, false, &catalog, None);
    assert!(matches!(active, ResolvedThemePalette::Plugin { .. }));
    assert_eq!(active.palette().colors["accent"], 0x86efac);

    // Disabled -> falls back to host default dark palette
    let mut disabled_catalog = catalog.clone();
    disabled_catalog[0].enabled = false;
    let disabled = resolve_active_palette(&selection, ThemeMode::Dark, false, &disabled_catalog, None);
    assert_eq!(
        disabled,
        ResolvedThemePalette::HostFallback {
            palette: host_palette(true, false),
            high_contrast: false,
        }
    );

    // Also cannot newly apply a disabled theme
    assert_eq!(
        apply_theme_selection(
            &ThemePackSelection::default(),
            &ThemeApplyRequest {
                expected_revision: 0,
                mode: ThemeMode::Dark,
                choice: Some(ThemePackChoice {
                    reference: dark_entry.reference.clone(),
                }),
            },
            &disabled_catalog,
        ),
        Err(ThemeApplyError::ThemeUnavailable)
    );

    // Uninstalled (empty catalog) -> falls back to host default dark palette
    let uninstalled = resolve_active_palette(&selection, ThemeMode::Dark, false, &[], None);
    assert_eq!(
        uninstalled,
        ResolvedThemePalette::HostFallback {
            palette: host_palette(true, false),
            high_contrast: false,
        }
    );

    // Upgraded digest mismatch -> falls back to host default dark palette
    let upgraded_catalog = vec![sample_entry(
        "com.example.forest",
        "com.example.forest.night",
        "dark",
        "#86efac",
        "sha-v2",
        true,
    )];
    let upgraded = resolve_active_palette(&selection, ThemeMode::Dark, false, &upgraded_catalog, None);
    assert_eq!(
        upgraded,
        ResolvedThemePalette::HostFallback {
            palette: host_palette(true, false),
            high_contrast: false,
        }
    );

    // High-contrast always overrides plugin theme with host security palette
    let hc = resolve_active_palette(&selection, ThemeMode::Dark, true, &catalog, None);
    assert_eq!(
        hc,
        ResolvedThemePalette::HostFallback {
            palette: host_palette(true, true),
            high_contrast: true,
        }
    );
}

#[test]
fn light_and_dark_mode_switch_parity_and_base_mismatch_rejection() {
    let light_entry = sample_entry("com.example.forest", "com.example.forest.day", "light", "#14532d", "d1", true);
    let dark_entry = sample_entry("com.example.forest", "com.example.forest.night", "dark", "#86efac", "d1", true);
    let catalog = vec![light_entry.clone(), dark_entry.clone()];

    // Reject applying dark theme to light mode (base mismatch)
    assert_eq!(
        apply_theme_selection(
            &ThemePackSelection::default(),
            &ThemeApplyRequest {
                expected_revision: 0,
                mode: ThemeMode::Light,
                choice: Some(ThemePackChoice {
                    reference: dark_entry.reference.clone(),
                }),
            },
            &catalog,
        ),
        Err(ThemeApplyError::BaseMismatch)
    );

    // Select light theme at rev 0 -> rev 1
    let sel1 = apply_theme_selection(
        &ThemePackSelection::default(),
        &ThemeApplyRequest {
            expected_revision: 0,
            mode: ThemeMode::Light,
            choice: Some(ThemePackChoice {
                reference: light_entry.reference.clone(),
            }),
        },
        &catalog,
    )
    .unwrap();

    // Switching to Dark before selecting a dark plugin theme uses HostDefault dark
    assert_eq!(
        resolve_active_palette(&sel1, ThemeMode::Dark, false, &catalog, None),
        ResolvedThemePalette::HostDefault {
            palette: host_palette(true, false),
            high_contrast: false,
        }
    );
    assert_eq!(
        resolve_active_palette(&sel1, ThemeMode::Light, false, &catalog, None)
            .palette()
            .colors["accent"],
        0x14532d
    );

    // Select dark theme at rev 1 -> rev 2 preserves light selection independently
    let sel2 = apply_theme_selection(
        &sel1,
        &ThemeApplyRequest {
            expected_revision: 1,
            mode: ThemeMode::Dark,
            choice: Some(ThemePackChoice {
                reference: dark_entry.reference.clone(),
            }),
        },
        &catalog,
    )
    .unwrap();
    assert_eq!(sel2.revision, 2);
    assert_eq!(
        resolve_active_palette(&sel2, ThemeMode::Light, false, &catalog, None)
            .palette()
            .colors["accent"],
        0x14532d
    );
    assert_eq!(
        resolve_active_palette(&sel2, ThemeMode::Dark, false, &catalog, None)
            .palette()
            .colors["accent"],
        0x86efac
    );

    // Clearing Light slot restores Light HostDefault while keeping Dark plugin theme
    let sel3 = apply_theme_selection(
        &sel2,
        &ThemeApplyRequest {
            expected_revision: 2,
            mode: ThemeMode::Light,
            choice: None,
        },
        &catalog,
    )
    .unwrap();
    assert_eq!(sel3.revision, 3);
    assert!(matches!(
        resolve_active_palette(&sel3, ThemeMode::Light, false, &catalog, None),
        ResolvedThemePalette::HostDefault { .. }
    ));
    assert!(matches!(
        resolve_active_palette(&sel3, ThemeMode::Dark, false, &catalog, None),
        ResolvedThemePalette::Plugin { .. }
    ));

    // Wire JSON round-trip matches Electron ThemePackSelection schema
    let wire = serde_json::to_value(&sel3).unwrap();
    assert_eq!(wire["formatVersion"], 1);
    assert_eq!(wire["revision"], 3);
    assert!(wire["light"].is_null());
    assert_eq!(wire["dark"]["ref"]["pluginId"], "com.example.forest");
    let decoded: ThemePackSelection = serde_json::from_value(wire).unwrap();
    assert_eq!(decoded, sel3);
}
