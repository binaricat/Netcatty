// A synced family may be unavailable on Windows or macOS. GPUI can then resolve
// the primary face to a proportional UI font before glyph fallbacks are applied.
// Compare design advances before device-pixel rounding, never ink bounds.
const WINDOWS_CANDIDATES: &[&str] = &["Consolas", "JetBrains Mono"];
const MACOS_CANDIDATES: &[&str] = &["Menlo", "Monaco", "JetBrains Mono"];

fn fallback_from_candidates(
    requested: &str,
    candidates: &[&'static str],
    mut advances: impl FnMut(&str) -> [Option<f32>; 3],
) -> Option<&'static str> {
    let mut fixed = |family: &str| {
        let [Some(m), Some(i), Some(zero)] = advances(family) else {
            return false;
        };
        m.is_finite() && m > 0. && m == i && m == zero
    };
    if fixed(requested) {
        return None;
    }
    candidates
        .iter()
        .copied()
        .find(|family| !family.eq_ignore_ascii_case(requested) && fixed(family))
}

pub(crate) fn windows_fallback(
    requested: &str,
    advances: impl FnMut(&str) -> [Option<f32>; 3],
) -> Option<&'static str> {
    fallback_from_candidates(requested, WINDOWS_CANDIDATES, advances)
}

pub(crate) fn macos_fallback(
    requested: &str,
    advances: impl FnMut(&str) -> [Option<f32>; 3],
) -> Option<&'static str> {
    fallback_from_candidates(requested, MACOS_CANDIDATES, advances)
}

pub(crate) fn platform_fallback(
    requested: &str,
    advances: impl FnMut(&str) -> [Option<f32>; 3],
) -> Option<&'static str> {
    if cfg!(target_os = "windows") {
        windows_fallback(requested, advances)
    } else if cfg!(target_os = "macos") {
        macos_fallback(requested, advances)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_keeps_fixed_pitch_at_fractional_sizes() {
        for width in [7.697, 8.4, 10.5, 12.0] {
            assert_eq!(
                windows_fallback("Custom Mono", |family| {
                    assert_eq!(family, "Custom Mono");
                    [Some(width); 3]
                }),
                None
            );
        }
    }

    #[test]
    fn windows_rejects_ui_fallback_and_missing_ascii() {
        // Bundled Mona Sans at 14 px would produce a 12 px cell at 1x.
        let proportional = [Some(12.516), Some(3.262), Some(8.596)];
        assert_eq!(
            windows_fallback("Menlo", |family| match family {
                "Menlo" => proportional,
                "Consolas" => [Some(7.7); 3],
                _ => unreachable!(),
            }),
            Some("Consolas")
        );
        assert_eq!(
            windows_fallback("Other", |family| match family {
                "Other" => [Some(8.), None, Some(8.)],
                "Consolas" => proportional,
                "JetBrains Mono" => [Some(8.4); 3],
                _ => unreachable!(),
            }),
            Some("JetBrains Mono")
        );
        assert_eq!(windows_fallback("Consolas", |_| proportional), None);
    }

    #[test]
    fn macos_keeps_fixed_pitch_at_fractional_sizes() {
        for width in [7.697, 8.4, 10.5, 12.0] {
            assert_eq!(
                macos_fallback("Custom Mono", |family| {
                    assert_eq!(family, "Custom Mono");
                    [Some(width); 3]
                }),
                None
            );
        }
    }

    #[test]
    fn macos_falls_back_through_fixed_pitch_candidates() {
        // Missing families on macOS fall back to Helvetica (proportional).
        let proportional = [Some(11.662), Some(3.111), Some(7.784)];

        // Missing Cascadia Mono -> Menlo.
        assert_eq!(
            macos_fallback("Cascadia Mono", |family| match family {
                "Cascadia Mono" => proportional,
                "Menlo" => [Some(8.429); 3],
                _ => unreachable!(),
            }),
            Some("Menlo")
        );

        // Missing Menlo -> Monaco.
        assert_eq!(
            macos_fallback("Menlo", |family| match family {
                "Menlo" => proportional,
                "Monaco" => [Some(8.401); 3],
                _ => unreachable!(),
            }),
            Some("Monaco")
        );

        // Missing Cascadia Mono and Menlo -> Monaco.
        assert_eq!(
            macos_fallback("Cascadia Mono", |family| match family {
                "Cascadia Mono" | "Menlo" => proportional,
                "Monaco" => [Some(8.401); 3],
                _ => unreachable!(),
            }),
            Some("Monaco")
        );

        // Missing both Menlo and Monaco -> JetBrains Mono.
        assert_eq!(
            macos_fallback("Cascadia Mono", |family| match family {
                "Cascadia Mono" => [Some(8.4), None, Some(8.4)],
                "Menlo" | "Monaco" => proportional,
                "JetBrains Mono" => [Some(8.4); 3],
                _ => unreachable!(),
            }),
            Some("JetBrains Mono")
        );
    }

    #[test]
    fn macos_returns_none_without_usable_fallback() {
        let proportional = [Some(11.662), Some(3.111), Some(7.784)];
        assert_eq!(macos_fallback("Cascadia Mono", |_| proportional), None);
        assert_eq!(
            macos_fallback("menlo", |family| match family {
                "menlo" => [Some(0.0); 3],
                "Monaco" => [Some(f32::NAN); 3],
                "JetBrains Mono" => proportional,
                _ => unreachable!(),
            }),
            None
        );
    }
}
