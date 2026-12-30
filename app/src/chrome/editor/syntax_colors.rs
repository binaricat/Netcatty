//! Map semantic captures to the light and dark Monaco base themes inherited by Netcatty.
//! Unknown captures keep the toolkit's language-specific styling.
use gpui_kit::{HighlightStyle, component::input::HighlightStyleResolver, rgb};

pub(super) struct SyntaxColors<'a> {
    language: &'a str,
    dark: bool,
    fallback: &'a dyn HighlightStyleResolver,
}

impl<'a> SyntaxColors<'a> {
    pub(super) fn new(
        language: &'a str,
        dark: bool,
        fallback: &'a dyn HighlightStyleResolver,
    ) -> Self {
        Self {
            language,
            dark,
            fallback,
        }
    }
}

impl HighlightStyleResolver for SyntaxColors<'_> {
    fn style(&self, name: &str) -> Option<HighlightStyle> {
        let root = name.split('.').next().unwrap_or(name);
        let pair = match (self.language, root) {
            ("json" | "jsonc", "property" | "key") => (0xa31515, 0x9cdcfe),
            ("json" | "jsonc", "string" | "boolean" | "constant" | "keyword") => {
                (0x0451a5, 0xce9178)
            }
            ("javascript", "function" | "method" | "property") => {
                return Some(HighlightStyle::default());
            }
            ("javascript", "constant") if name == "constant.builtin" => (0x0000ff, 0x569cd6),
            ("yaml", "string") => (0x0451a5, 0xce9178),
            ("html", "string") => (0x0000ff, 0xce9178),
            ("sql", "string") => (0xff0000, 0xff0000),
            (_, "string" | "character") => (0xa31515, 0xce9178),
            (_, "keyword" | "boolean") => (0x0000ff, 0x569cd6),
            (_, "comment") => (0x008000, 0x608b4e),
            (_, "type") => (0x008080, 0x3dc9b0),
            (_, "number" | "float") => (0x098658, 0xb5cea8),
            (_, "regexp" | "regex") => (0x800000, 0xb46695),
            (_, "tag") => (0x800000, 0x569cd6),
            (_, "attribute") => (0xff0000, 0x9cdcfe),
            _ => return self.fallback.style(name),
        };
        Some(HighlightStyle {
            color: Some(rgb(if self.dark { pair.1 } else { pair.0 }).into()),
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::component::highlighter::HighlightTheme;

    #[test]
    fn syntax_colors_distinguish_json_keys_values_and_language_switches() {
        let fallback = HighlightTheme::default_light();
        for (dark, key, value) in [(false, 0xa31515, 0x0451a5), (true, 0x9cdcfe, 0xce9178)] {
            let json = SyntaxColors::new("json", dark, fallback.as_ref());
            assert_eq!(json.style("property").unwrap().color, Some(rgb(key).into()));
            for name in ["string", "boolean", "constant.builtin"] {
                assert_eq!(json.style(name).unwrap().color, Some(rgb(value).into()));
            }
        }
        let rust = SyntaxColors::new("rust", false, fallback.as_ref());
        assert_eq!(
            rust.style("string").unwrap().color,
            Some(rgb(0xa31515).into())
        );
        assert_eq!(
            rust.style("function").and_then(|s| s.color),
            fallback.style("function").and_then(|s| s.color)
        );
    }

    #[::core::prelude::v1::test]
    fn snippet_draft_script_colors_distinguish_keywords_and_numbers() {
        let fallback = HighlightTheme::default_light();
        for (dark, keyword, number) in [(false, 0x0000ff, 0x098658), (true, 0x569cd6, 0xb5cea8)] {
            let palette = SyntaxColors::new("javascript", dark, fallback.as_ref());
            assert_eq!(
                palette.style("keyword.return").unwrap().color,
                Some(rgb(keyword).into())
            );
            assert_eq!(
                palette.style("number").unwrap().color,
                Some(rgb(number).into())
            );
            assert_eq!(
                palette.style("variable").and_then(|s| s.color),
                fallback.style("variable").and_then(|s| s.color)
            );
        }
    }
}
