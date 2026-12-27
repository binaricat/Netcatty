//! Desktop-only opacity history. The active value can be fully opaque while
//! the shortcut still needs to restore the user's last slider position.
use crate::models::AppSettings;
use serde_json::Value;

const PREFERRED: &str = "preferredWindowOpacity";

fn number(value: &Value) -> Option<f32> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.trim().parse().ok())
        .filter(|n| n.is_finite())
        .map(|n| n.clamp(0.5, 1.) as f32)
}

pub(crate) fn import(raw: &str, settings: &mut AppSettings) {
    let raw = raw.trim();
    let value =
        serde_json::from_str::<Value>(raw).unwrap_or_else(|_| Value::String(raw.to_owned()));
    if let Some(active) = number(value.get("opacity").unwrap_or(&value)) {
        settings.window_opacity = active;
    }
    if let Some(previous) = value
        .get("preferredOpacity")
        .and_then(number)
        .filter(|v| *v < 1.)
    {
        settings.extras.insert(PREFERRED.into(), previous.into());
    }
}

pub fn preferred(settings: &AppSettings) -> f32 {
    if (0.5..1.).contains(&settings.window_opacity) {
        return settings.window_opacity;
    }
    settings
        .extras
        .get(PREFERRED)
        .and_then(number)
        .filter(|v| *v < 1.)
        .unwrap_or(0.85)
}

pub fn remember_change(previous: f32, next: &mut AppSettings) {
    if previous == next.window_opacity {
        return;
    }
    let translucent = if next.window_opacity < 1. {
        next.window_opacity
    } else {
        previous
    };
    if (0.5..1.).contains(&translucent) {
        next.extras.insert(PREFERRED.into(), translucent.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_opacity_legacy_and_versioned_values_restore_slider_position() {
        for (raw, active, resume) in [
            ("0.71", 0.71, 0.71),
            ("0.2", 0.5, 0.5),
            (
                r#"{"opacity":1,"preferredOpacity":"0.62","version":3}"#,
                1.,
                0.62,
            ),
            (r#"{"opacity":0.72,"preferredOpacity":0.65}"#, 0.72, 0.72),
            ("invalid", 1., 0.85),
        ] {
            let mut settings = AppSettings::default();
            import(raw, &mut settings);
            assert_eq!(settings.window_opacity, active);
            assert_eq!(preferred(&settings), resume);
            settings.window_opacity = 1.;
            remember_change(active, &mut settings);
            assert_eq!(preferred(&settings), resume);
        }
    }
}
