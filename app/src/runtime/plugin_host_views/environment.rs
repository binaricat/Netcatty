use super::HostViewRegistry;
use gpui_kit::{App, Hsla, SharedString};
use netcatty_ui::tokens::{MONO_FONT_FAMILY, RADIUS_BASE, UiTokens};
use std::collections::BTreeMap;

#[derive(PartialEq)]
pub(super) struct Environment {
    pub(super) palette: UiTokens,
    locale: &'static str,
    family: SharedString,
    reduced_motion: bool,
}

pub fn update_environment(palette: UiTokens, family: SharedString, cx: &mut App) {
    let Some(registry) = cx.try_global::<HostViewRegistry>() else {
        return;
    };
    let Some(service) = &registry.service else {
        return;
    };
    let environment = Environment {
        palette,
        locale: netcatty_ui::i18n::Messages::current(cx).locale(),
        family,
        reduced_motion: cx.reduce_motion(),
    };
    if registry.environment.as_ref() == Some(&environment) {
        return;
    }
    let locale_changed = registry.environment.as_ref().is_some_and(|old| old.locale != environment.locale);
    service.update_plugin_environment(
        environment.locale,
        palette.is_dark,
        environment.reduced_motion,
        theme_tokens(&palette, &environment.family),
    );
    cx.global_mut::<HostViewRegistry>().environment = Some(environment);
    if locale_changed {
        super::sync_vault_pages(cx);
    }
}

// Electron exposes HSL components for use in hsl(var(--background) / alpha).
fn hsl(color: Hsla) -> String {
    let percent = |v: f32| (v * 10000.).round() / 100.;
    format!(
        "{} {}% {}%",
        (color.h * 36000.).round() / 100.,
        percent(color.s),
        percent(color.l)
    )
}

fn theme_tokens(t: &UiTokens, family: &str) -> BTreeMap<&'static str, String> {
    BTreeMap::from([
        ("--background", hsl(t.background)),
        ("--foreground", hsl(t.foreground)),
        ("--card", hsl(t.card)),
        ("--card-foreground", hsl(t.card_foreground)),
        ("--popover", hsl(t.popover)),
        ("--popover-foreground", hsl(t.popover_foreground)),
        ("--primary", hsl(t.primary)),
        ("--primary-foreground", hsl(t.primary_foreground)),
        ("--secondary", hsl(t.secondary)),
        ("--secondary-foreground", hsl(t.secondary_foreground)),
        ("--muted", hsl(t.muted)),
        ("--muted-foreground", hsl(t.muted_foreground)),
        ("--accent", hsl(t.accent)),
        ("--accent-foreground", hsl(t.accent_foreground)),
        ("--destructive", hsl(t.destructive)),
        ("--destructive-foreground", hsl(t.destructive_foreground)),
        ("--border", hsl(t.border)),
        ("--input", hsl(t.input)),
        ("--ring", hsl(t.ring)),
        ("--radius", format!("{RADIUS_BASE}px")),
        (
            "--font-sans",
            if family == ".SystemUIFont" {
                "-apple-system".into()
            } else {
                family.to_owned()
            },
        ),
        ("--font-mono", format!("\"{MONO_FONT_FAMILY}\", monospace")),
    ])
}

#[test]
fn plugin_palette_uses_css_hsl_and_includes_custom_accent() {
    let mut palette = UiTokens::light_snow();
    let light = theme_tokens(&palette, ".SystemUIFont");
    assert_eq!(light.len(), 22);
    assert_eq!(light["--background"], "216 33% 96%");
    assert_eq!(light["--font-sans"], "-apple-system");
    palette.accent = gpui_kit::hsla(0.5, 0.25, 0.75, 1.);
    let custom = theme_tokens(&palette, "Example");
    assert_eq!(custom["--accent"], "180 25% 75%");
    assert_eq!(custom["--font-sans"], "Example");
}
