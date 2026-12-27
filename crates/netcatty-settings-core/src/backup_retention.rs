//! Local backup retention follows the Electron number input (min 1, max 100, step 1).
const MIN: f64 = 1.;
const MAX: f64 = 100.;

pub fn parse(raw: &str) -> Option<usize> {
    raw.trim()
        .parse::<f64>()
        .ok()
        .filter(|n| (MIN..=MAX).contains(n) && n.fract() == 0.)
        .map(|n| n as usize)
}

/// Do not silently repair an out-of-range edit when stepping away from the range.
pub fn step(raw: &str, up: bool) -> Option<usize> {
    let Some(n) = raw.trim().parse::<f64>().ok().filter(|n| n.is_finite()) else {
        return Some(MIN as usize);
    };
    let next = if up {
        if n >= MAX {
            return None;
        }
        (n.floor() + 1.).max(MIN)
    } else {
        if n <= MIN {
            return None;
        }
        (n.ceil() - 1.).min(MAX)
    };
    Some(next as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_arrows_match_chromium_and_save_rejects_invalid_drafts() {
        for (draft, up, down, saved) in [
            ("", Some(1), Some(1), None),
            ("0", Some(1), None, None),
            ("1", Some(2), None, Some(1)),
            ("12.5", Some(13), Some(12), None),
            ("100", None, Some(99), Some(100)),
            ("101", None, Some(100), None),
        ] {
            assert_eq!(
                (step(draft, true), step(draft, false), parse(draft)),
                (up, down, saved)
            );
        }
    }
}
