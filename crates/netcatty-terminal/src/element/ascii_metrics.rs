// A synced family may be unavailable on Windows. GPUI can then resolve the
// primary face to a proportional UI font before glyph fallbacks are applied.
// Compare design advances before device-pixel rounding, never ink bounds.
pub(crate) fn windows_fallback(
    requested: &str,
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
    ["Consolas", "JetBrains Mono"]
        .into_iter()
        .find(|family| !family.eq_ignore_ascii_case(requested) && fixed(family))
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
}
