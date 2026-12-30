//! Native access to the dictionaries used by the Electron application.
use std::collections::HashMap;

use gpui_kit::{App, Global};

use netcatty_domain::locale::resolve_supported_locale;

type Dictionary = &'static [(&'static str, &'static str)];

include!(concat!(env!("OUT_DIR"), "/i18n_tables.rs"));

#[inline]
fn dict_get(dictionary: Dictionary, key: &str) -> Option<&'static str> {
    dictionary
        .binary_search_by_key(&key, |&(k, _)| k)
        .ok()
        .map(|idx| dictionary[idx].1)
        .filter(|s| !s.is_empty())
}

#[derive(Clone, Copy)]
pub struct Messages(&'static str);

/// Formatting follows the selected application language, independently of the system language.
pub struct LocalizedNumbers {
    decimal: icu_decimal::DecimalFormatter,
    plural: icu_plurals::PluralRules,
}
impl LocalizedNumbers {
    pub fn integer(&self, n:usize) -> String {
        self.decimal.format(&icu_decimal::input::Decimal::from(n)).to_string()
    }
    pub fn tenths(&self, n: u64) -> String {
        let mut value = icu_decimal::input::Decimal::from(n);
        value.multiply_pow10(-1);
        value.trim_end();
        self.decimal.format(&value).to_string()
    }
    pub fn cardinal(&self,n:usize) -> icu_plurals::PluralCategory {
        self.plural.category_for(n)
    }
}
pub use icu_plurals::PluralCategory;

impl Global for Messages {}

impl Messages {
    pub fn for_locale(locale: &str) -> Self {
        Self(resolve_supported_locale(locale))
    }

    pub fn current(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or(Self("en"))
    }

    pub fn locale(self)->&'static str { self.0 }

    /// UI direction after locale resolution. Terminal and code grids remain LTR.
    pub fn is_rtl(self) -> bool {
        self.0 == "ar"
    }

    pub fn with_numbers<T>(self, render:impl FnOnce(&LocalizedNumbers)->T)->T {
        thread_local! {
            static FORMATS:std::cell::RefCell<HashMap<&'static str,LocalizedNumbers>>=Default::default();
        }
        FORMATS.with_borrow_mut(|entries| {
            let format=entries.entry(self.0).or_insert_with(||{
                let locale:icu_locale_core::Locale=self.0.parse().expect("supported locale");
                LocalizedNumbers {
                    decimal:icu_decimal::DecimalFormatter::try_new(locale.clone().into(),Default::default()).expect("bundled number data"),
                    plural:icu_plurals::PluralRules::try_new_cardinal(locale.into()).expect("bundled plural data"),
                }
            });
            render(format)
        })
    }
    pub fn text(self, key: &'static str) -> &'static str {
        self.lookup(key).unwrap_or(key)
    }

    pub fn lookup(self, key: &str) -> Option<&'static str> {
        let direct = match self.0 {
            "ar" => AR,
            "es" => ES,
            "ko" => KO,
            "ru" => RU,
            "zh-CN" => ZH_CN,
            "zh-TW" => ZH_TW,
            _ => EN,
        };
        dict_get(direct, key)
            .or_else(|| (self.0 == "zh-TW").then(|| dict_get(ZH_CN, key)).flatten())
            .or_else(|| dict_get(EN, key))
    }

    pub fn format(self, key: &'static str, values: &[(&str, &str)]) -> String {
        let find = |k: &str| values.iter().find(|(name, _)| *name == k).map(|(_, v)| *v);
        let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
        let src = self.text(key);
        let bytes = src.as_bytes();
        // Pass 1: replace `{{ident}}` (unmatched keys stay literal, matching DOUBLE regex).
        let mut mid = String::with_capacity(src.len());
        let mut i = 0;
        while i < bytes.len() {
            if i + 4 < bytes.len() && bytes[i] == b'{' && bytes[i + 1] == b'{' {
                let start = i + 2;
                let mut j = start;
                while j < bytes.len() && is_ident(bytes[j]) {
                    j += 1;
                }
                if j > start && j + 1 < bytes.len() && bytes[j] == b'}' && bytes[j + 1] == b'}' {
                    let name = &src[start..j];
                    mid.push_str(find(name).unwrap_or(&src[i..j + 2]));
                    i = j + 2;
                    continue;
                }
            }
            let ch = src[i..].chars().next().unwrap();
            mid.push(ch);
            i += ch.len_utf8();
        }
        // Pass 2: replace `{ident}` (unmatched keys become empty, matching SINGLE regex).
        let mbytes = mid.as_bytes();
        let mut out = String::with_capacity(mid.len());
        let mut k = 0;
        while k < mbytes.len() {
            if k + 2 < mbytes.len() && mbytes[k] == b'{' {
                let start = k + 1;
                let mut j = start;
                while j < mbytes.len() && is_ident(mbytes[j]) {
                    j += 1;
                }
                if j > start && j < mbytes.len() && mbytes[j] == b'}' {
                    let name = &mid[start..j];
                    if let Some(val) = find(name) {
                        out.push_str(val);
                    }
                    k = j + 1;
                    continue;
                }
            }
            let ch = mid[k..].chars().next().unwrap();
            out.push(ch);
            k += ch.len_utf8();
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_dictionaries_contain_every_reference_key() {
        // Arabic also has distinct zero and dual plural forms.
        assert!(EN.iter().all(|&(key, value)| if value.is_empty() { AR.binary_search_by_key(&key, |&(k, _)| k).is_ok() } else { dict_get(AR, key).is_some() }));
        assert_eq!(Messages::for_locale("ar-EG").text("action.copy"), "نسخ");
        for dict in [ES, KO, RU, ZH_CN, ZH_TW] {
            assert_eq!(dict.len(), EN.len());
            assert!(EN.iter().all(|&(key, _)| dict.binary_search_by_key(&key, |&(k, _)| k).is_ok()));
        }
        assert_eq!(
            Messages::for_locale("zh_HK").text("common.close"),
            dict_get(ZH_TW, "common.close").unwrap()
        );
        assert_eq!(Messages::for_locale("es-MX").text("common.close"), "Cerrar");
        assert_eq!(
            Messages::for_locale("ko-KR").text("common.close"),
            dict_get(KO, "common.close").unwrap()
        );
        assert_eq!(Messages::for_locale("de").text("common.close"), "Close");
        assert_eq!(
            Messages::for_locale("ru").text("missing.example"),
            "missing.example"
        );
        assert_eq!(
            Messages::for_locale("en")
                .format("terminal.hostKey.changedDescription", &[("host", "office")]),
            "The saved key for office no longer matches this server."
        );
    }
}
