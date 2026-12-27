//! Native equivalents of localeCompare and domain/hostAddressSort.ts.

use std::cmp::Ordering;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use icu_collator::{
    Collator, CollatorBorrowed, CollatorPreferences,
    options::{CollatorOptions, Strength},
    preferences::CollationNumericOrdering,
};

fn system_locale() -> icu_locale_core::Locale {
    sys_locale::get_locale().and_then(|l| l.parse().ok())
        .unwrap_or(icu_locale_core::locale!("en"))
}

thread_local! {
    static BASE: CollatorBorrowed<'static> = {
        let mut options = CollatorOptions::default();
        options.strength = Some(Strength::Primary);
        Collator::try_new(system_locale().into(), options).expect("bundled locale data")
    };

    static COLLATION: (CollatorBorrowed<'static>, CollatorBorrowed<'static>) = {
        let locale = system_locale();
        let mut numeric: CollatorPreferences = locale.clone().into();
        numeric.numeric_ordering = Some(CollationNumericOrdering::True);
        let mut options = CollatorOptions::default();
        options.strength = Some(Strength::Primary);
        (Collator::try_new(locale.into(), Default::default()).expect("bundled locale data"),
         Collator::try_new(numeric, options).expect("bundled numeric locale data"))
    };
}

pub fn compare(a: &str, b: &str) -> Ordering {
    COLLATION.with(|(collator, _)| collator.compare(a, b))
}

/// localeCompare with sensitivity "base" and lexical digit ordering.
pub fn compare_base(a: &str, b: &str) -> Ordering {
    BASE.with(|collator| collator.compare(a, b))
}

pub fn compare_numeric(a: &str, b: &str) -> Ordering {
    COLLATION.with(|(_, collator)| collator.compare(a, b))
}

fn parse_address(address: &str) -> Option<IpAddr> {
    if let Ok(v4) = address.parse::<Ipv4Addr>() {
        return Some(v4.into());
    }
    let unwrapped = address
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(address);
    unwrapped
        .split('%')
        .next()?
        .parse::<Ipv6Addr>()
        .ok()
        .map(Into::into)
}

pub use netcatty_vault_core::js_whitespace;

pub fn compare_host_addresses(a: &str, b: &str) -> Ordering {
    let a = a.trim_matches(js_whitespace);
    let b = b.trim_matches(js_whitespace);
    match (parse_address(a), parse_address(b)) {
        (Some(left), Some(right)) => left.cmp(&right),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => compare_numeric(a, b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_address_sort_preserves_electron_address_families_after_paste() {
        for (left, right, expected) in [
            ("\u{feff}10.0.0.1", "::1", Ordering::Less),
            ("\u{feff}[fe80::1%eth0]\u{feff}", "fe80::1", Ordering::Equal),
            ("\u{85}10.0.0.1", "::1", Ordering::Greater),
            ("::ffff:192.0.2.1", "::ffff:c000:201", Ordering::Equal),
            ("10.0.0.01", "::1", Ordering::Greater),
            ("Host2", "host10", Ordering::Less),
        ] {
            assert_eq!(compare_host_addresses(left, right), expected, "{left:?}");
            assert_eq!(compare_host_addresses(right, left), expected.reverse());
        }
    }
}
