//! Lexical rules for languages without a bundled Tree-sitter parser. Compile
//! only the active language and tokenize the requested viewport, not a 10 MB
//! document on every keystroke.
use super::*;
use gpui_kit::base::input::RopeExt;
use regex::Regex;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ContextKind {
    #[default]
    Code,
    Comment,
    Cdata,
    HereSingle,
    HereDouble,
}
type Span = (Range<usize>, &'static str);

pub(super) struct LexicalHighlighter {
    language: SharedString,
    tokens: Regex,
    markers: Option<(Regex, Regex)>,
    text: Rope,
    block: Option<(&'static str, &'static str)>,
    // End state for each scanned line. Never retain the document's token list.
    states: RefCell<Vec<ContextKind>>,
}

impl LexicalHighlighter {
    pub(super) fn new(language: &str) -> Option<Self> {
        let (comments, keywords, names) = match language {
            "powershell" => (
                r#"<#|@["']|#[^\n]*"#,
                r"(?i:function|param|if|elseif|else|while|do|foreach|in|return|try|catch|finally|throw|switch|class|filter|begin|process|end|[a-z]+-[a-z]+)",
                r"\$(?:\{[^}\n]+\}|[\w:]+)",
            ),
            "batch" => (
                r"(?im:^\s*@?(?:rem\b|::)[^\n]*)",
                r"(?i:echo|set|call|exit|if|not|else|for|do|goto|shift|pause|off|on|setlocal|endlocal|exist|errorlevel|start)",
                r"%[^%\n]+%|!\w+!|%[0-9*]|%%\w",
            ),
            "dockerfile" => (
                r"(?m:^[ \t]*#[^\n]*)",
                r"(?i:from|as|run|cmd|label|maintainer|expose|env|add|copy|entrypoint|volume|user|workdir|arg|onbuild|stopsignal|healthcheck|shell)",
                r"\$(?:\{[^}\n]+\}|\w+)",
            ),
            "perl" => (
                r"#[^\n]*",
                r"sub|my|our|local|use|require|package|print|say|if|else|elsif|for|foreach|while|unless|until|return|die|warn|next|last|undef|defined|open|close",
                r"[$@%][\w:]+",
            ),
            "r" => (
                r"#[^\n]*",
                r"if|else|repeat|while|function|for|in|next|break|return|TRUE|FALSE|NULL|Inf|NaN|NA|library|require",
                r"[\w.]+[ \t]*<-",
            ),
            "swift" => (
                r"//[^\n]*|/\*",
                r"actor|associatedtype|async|await|break|case|catch|class|continue|default|defer|do|else|enum|extension|fallthrough|false|fileprivate|for|func|guard|if|import|in|init|inout|internal|is|let|mutating|nil|open|override|private|protocol|public|repeat|return|self|static|struct|subscript|super|switch|throw|throws|true|try|typealias|var|where|while|as|some|any",
                r"@\w+|\$\w+|\b[A-Z]\w*",
            ),
            "dart" => (
                r"//[^\n]*|/\*",
                r"class|abstract|extends|implements|with|final|var|const|if|else|for|in|while|return|switch|case|break|default|import|export|void|int|bool|double|String|async|await|new|this|super|true|false|null|static|factory|enum|mixin",
                r"@\w+",
            ),
            "fsharp" => (
                r"//[^\n]*|\(\*",
                r"let|in|rec|type|match|with|fun|function|module|namespace|open|mutable|if|then|else|for|do|while|yield|return|member|and|true|false|abstract|interface",
                r"'\w+",
            ),
            "vb" => (
                r"'[^\n]*|(?im:^[ \t]*rem\b[^\n]*)",
                r"(?i:dim|as|new|class|sub|end|function|return|if|then|else|elseif|public|private|protected|shared|for|each|next|in|to|while|do|loop|true|false|nothing|module|imports|select|case|integer|string|boolean)",
                r"\b\w+\$",
            ),
            "xml" => (
                r"<!--|<!\[CDATA\[",
                r"[\w:.-]+[ \t]*=",
                r"</?[\w:.-]+|<\?xml|<!DOCTYPE|&[\w#]+;",
            ),
            "scss" | "sass" | "less" => (
                r"//[^\n]*|/\*",
                r"[\w-]+[ \t]*:",
                r"[$@][\w-]+|#[\w-]+|\.[\w-]+",
            ),
            _ => return None,
        };
        let end = if matches!(language, "xml" | "scss" | "sass" | "less") {
            ""
        } else {
            r"\b"
        };
        // PowerShell escapes quotes with a backtick. A Windows path ending
        // in a backslash must not swallow the next statement.
        let strings = if language == "powershell" {
            r#""(?:`.|[^"`\r\n])*"?|'(?:`.|[^'`\r\n])*'?"#
        } else {
            r#""(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'"#
        };
        let pattern = format!(
            r#"(?P<comment>{comments})|(?P<string>{strings})|(?P<variable>{names})|(?P<keyword>\b(?:{keywords}){end})|(?P<number>\b\d+(?:\.\d+)?\b)"#
        );
        Some(Self {
            language: language.to_owned().into(),
            tokens: Regex::new(&pattern).ok()?,
            markers: folding::markers(language),
            text: Rope::new(),
            block: match language {
                "powershell" => Some(("<#", "#>")),
                "xml" => Some(("<!--", "-->")),
                "dart" | "swift" | "scss" | "sass" | "less" => Some(("/*", "*/")),
                "fsharp" => Some(("(*", "*)")),
                _ => None,
            },
            states: RefCell::default(),
        })
    }

    fn spans(&self, text: &str, offset: usize) -> Vec<Span> {
        self.tokens
            .captures_iter(text)
            .filter_map(|matched| {
                ["comment", "string", "variable", "keyword", "number"]
                    .into_iter()
                    .find_map(|kind| {
                        matched
                            .name(kind)
                            .map(|m| (offset + m.start()..offset + m.end(), kind))
                    })
            })
            .collect()
    }
}

#[path = "multiline_lexer.rs"]
mod multiline;

impl InputHighlighter for LexicalHighlighter {
    fn language(&self) -> SharedString {
        self.language.clone()
    }
    fn update(
        &mut self,
        edit: Option<InputEdit>,
        text: &Rope,
        _: bool,
        _: &mut Window,
        _: &mut Context<EditorState>,
    ) {
        self.set_document(text, edit.map_or(0, |e| e.start_position.row));
    }
    fn styles(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        if range.is_empty() || range.end > self.text.len() {
            return vec![];
        }
        if let Some((open, close)) = self.block {
            return spans_to_styles(&self.multiline(range, open, close), range, resolver);
        }
        let Ok(slice) = self.text.try_slice(range.clone()) else {
            return vec![];
        };
        let content = slice.to_string();
        spans_to_styles(&self.spans(&content, range.start), range, resolver)
    }
    fn fold_ranges(&self, text: &Rope) -> Vec<FoldRange> {
        let content = text.to_string();
        if matches!(self.language.as_ref(), "scss" | "less") {
            return folding::stylesheet(&content);
        }
        folding::ranges(&content, self.markers.as_ref())
    }
}

#[path = "lexical_folding.rs"]
mod folding;

#[cfg(test)]
mod tests {
    use super::LexicalHighlighter;
    #[test]
    fn keywords_have_boundaries() {
        let parser = LexicalHighlighter::new("dart").unwrap();
        assert_eq!(parser.spans("integer int", 0), vec![(8..11, "keyword")]);
    }

    #[test]
    fn extra_languages_have_dedicated_lexical_rules() {
        for (lang, sample) in [
            ("dockerfile", "FROM ubuntu"),
            ("batch", "@echo off"),
            ("powershell", "$env:Path"),
            ("fsharp", "let rec sum"),
            ("dart", "final name"),
            ("r", "function(x)"),
            ("vb", "Dim x"),
            ("perl", "my $value"),
            ("xml", "<app:item>"),
            ("scss", "$color: red"),
            ("sass", "$color"),
            ("less", "@color"),
        ] {
            let parser = LexicalHighlighter::new(lang).unwrap();
            assert!(!parser.spans(sample, 0).is_empty(), "{lang}");
        }
    }
}
