//! The native command bar uses the upstream Electron color-mix weights.
use gpui_kit::Hsla;
use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Weights {
    border_color: f32,
    muted_fg: f32,
    hover_bg: f32,
    chip_bg: f32,
    chip_hover_bg: f32,
}

static WEIGHTS: LazyLock<Weights> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../shared/terminal-compose-theme.json"
    ))
    .expect("valid generated terminal command bar palette")
});

pub(super) struct ComposePalette {
    pub border: Hsla,
    pub muted: Hsla,
    pub hover: Hsla,
    pub chip: Hsla,
    pub chip_hover: Hsla,
}

impl ComposePalette {
    pub fn new(foreground: Hsla, background: Hsla) -> Self {
        let mix = |weight| crate::themes::mix_srgb_hsla(foreground, background, weight);
        Self {
            border: mix(WEIGHTS.border_color),
            muted: mix(WEIGHTS.muted_fg),
            hover: mix(WEIGHTS.hover_bg),
            chip: mix(WEIGHTS.chip_bg),
            chip_hover: mix(WEIGHTS.chip_hover_bg),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::themes::parse_hex_hsla;
    use gpui_kit::Rgba;
    use std::collections::BTreeMap;

    #[derive(Deserialize)]
    struct Sample {
        name: String,
        foreground: String,
        background: String,
        expected: BTreeMap<String, String>,
    }

    #[test]
    fn compose_tokens_match_original_electron_computed_colors() {
        let samples: Vec<Sample> = serde_json::from_str(include_str!(
            "../../../../shared/testdata/terminal-compose-colors.json"
        ))
        .unwrap();
        for sample in samples {
            let palette = ComposePalette::new(
                parse_hex_hsla(&sample.foreground).unwrap(),
                parse_hex_hsla(&sample.background).unwrap(),
            );
            for (key, actual) in [
                ("borderColor", palette.border),
                ("mutedFg", palette.muted),
                ("hoverBg", palette.hover),
                ("chipBg", palette.chip),
                ("chipHoverBg", palette.chip_hover),
            ] {
                let want: Rgba = parse_hex_hsla(&sample.expected[key]).unwrap().into();
                let got: Rgba = actual.into();
                for (a, b) in [got.r, got.g, got.b, got.a]
                    .into_iter()
                    .zip([want.r, want.g, want.b, want.a])
                {
                    assert!(
                        (255.0 * (a - b)).abs() <= 1.0,
                        "{} {key}: {got:?} vs {want:?}",
                        sample.name
                    );
                }
            }
        }
    }
}
