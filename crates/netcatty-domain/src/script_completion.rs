//! Completion for the JavaScript automation API. All offsets are UTF-8 bytes.
mod catalog;
use std::ops::Range;

pub struct Method {
    pub label: &'static str,
    pub detail: &'static str,
    pub documentation: &'static str,
    template: &'static str,
}

pub struct Suggestion {
    pub method: &'static Method,
    pub replace_len: usize,
    pub code: String,
    /// Each group contains linked occurrences of one parameter, relative to code.
    pub parameters: Vec<Vec<Range<usize>>>,
}

// Rank direct prefixes before abbreviated method names (wFT -> waitForText).
// A written namespace must still match exactly.
fn rank(label: &str, query: &str) -> Option<u8> {
    if label.to_ascii_lowercase().starts_with(query) {
        return Some(0);
    }
    let (namespace, needle) = query.rsplit_once('.')?;
    let tail = label.strip_prefix(namespace)?.strip_prefix('.')?;
    let method = tail.rsplit('.').next()?;
    if !method.to_ascii_lowercase().starts_with(needle.get(..1)?) {
        return None;
    }
    let initials: String = method
        .chars()
        .enumerate()
        .filter(|(i, ch)| *i == 0 || ch.is_ascii_uppercase())
        .map(|(_, ch)| ch.to_ascii_lowercase())
        .collect();
    if initials.starts_with(needle) {
        return Some(1);
    }
    let mut chars = method.bytes().map(|ch| ch.to_ascii_lowercase());
    needle.bytes().all(|ch| chars.any(|c| c == ch)).then_some(2)
}

pub fn suggestions(prefix: &str, explicit: bool) -> Vec<Suggestion> {
    let start = prefix
        .rfind(|ch: char| !ch.is_alphanumeric() && !matches!(ch, '.' | '_' | '$'))
        .map_or(0, |i| i + prefix[i..].chars().next().unwrap().len_utf8());
    let query = &prefix[start..];
    if !(query == "nct"
        || query.starts_with("nct.")
        || explicit && (prefix.trim().is_empty() || !query.is_empty() && "nct".starts_with(query)))
    {
        return vec![];
    }
    let before = &prefix[..start];
    let indent = &before[..before.len() - before.trim_start().len()];
    let bare = before.trim_end().split_whitespace().last() == Some("await");
    let expression = !before.trim().is_empty();
    let query = query.to_ascii_lowercase();
    let mut methods: Vec<_> = catalog::METHODS
        .iter()
        .filter_map(|method| Some((rank(method.label, &query)?, method)))
        .collect();
    methods.sort_by_key(|&(score, _)| score);
    methods
        .into_iter()
        .map(|(_, method)| {
            let mut template = method.template;
            // Don't duplicate an existing await or insert a declaration inside an expression.
            if expression {
                if let Some((_, rhs)) = template.split_once(" = await ") {
                    template = &template[template.len() - rhs.len() - 6..];
                }
                if bare {
                    template = template.strip_prefix("await ").unwrap_or(template);
                }
            }
            let template = template.replace('\n', &format!("\n{indent}"));
            let mut rest = template.as_str();
            let mut code = String::new();
            let mut parameters: Vec<Vec<Range<usize>>> = Vec::new();
            while let Some((head, field)) = rest.split_once("${") {
                let (placeholder, tail) = field.split_once('}').unwrap();
                let (index, value) = placeholder.split_once(':').unwrap();
                let index = index.parse::<usize>().unwrap();
                code.push_str(head);
                let from = code.len();
                code.push_str(value);
                parameters.resize_with(parameters.len().max(index), Vec::new);
                parameters[index - 1].push(from..code.len());
                rest = tail;
            }
            code.push_str(rest);
            Suggestion {
                method,
                code,
                parameters,
                replace_len: query.len(),
            }
        })
        .collect()
}

/// Resolve the whole qualified name under the pointer, in UTF-8 bytes.
pub fn method_at(line: &str, offset: usize) -> Option<(Range<usize>, &'static Method)> {
    let valid = |c: char| c.is_alphanumeric() || matches!(c, '.' | '_' | '$');
    let left = line.get(..offset)?.rsplit(|c| !valid(c)).next()?;
    let right = line.get(offset..)?.split(|c| !valid(c)).next()?;
    let range = offset - left.len()..offset + right.len();
    let method = catalog::METHODS
        .iter()
        .find(|m| m.label == &line[range.clone()])?;
    Some((range, method))
}

/// Lightweight word completion for explicit requests and common JS builtins.
pub fn javascript_names(source: &str, word: &str) -> Vec<String> {
    let builtins = "JSON.parse JSON.stringify Math.abs Math.ceil Math.floor Math.max Math.min Math.random Math.round Math.trunc Number.isFinite Number.isInteger Number.isNaN Number.parseFloat Number.parseInt Object.entries Object.keys Object.values Object.assign Object.fromEntries Array.isArray Array.from Array.of Date.now Date.parse Promise.all Promise.allSettled Promise.race Promise.resolve Promise.reject console.log";
    let keywords = "async await break case catch class const continue default delete do else false finally for function if in instanceof let new null of return switch throw true try typeof undefined var void while yield Array Date Error JSON Map Math Number Object Promise RegExp Set String";
    let mut names = std::collections::BTreeSet::new();
    let candidates = if word.contains('.') {
        builtins
    } else {
        keywords
    };
    names.extend(
        candidates
            .split_whitespace()
            .filter(|v| v.starts_with(word) && *v != word),
    );
    if !word.contains('.') {
        let mut declaration = false;
        for token in source
            .split(|ch: char| !ch.is_alphanumeric() && !matches!(ch, '_' | '$'))
            .filter(|s| !s.is_empty())
        {
            if declaration && token.starts_with(word) && token != word {
                names.insert(token);
            }
            declaration = matches!(token, "const" | "let" | "var" | "function" | "class");
        }
    }
    names.into_iter().take(64).map(String::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qualified_hover_and_local_names_preserve_unicode_offsets() {
        let line = "中文 nct.screen.waitForText('ok')";
        let (range, method) = method_at(line, line.find("wait").unwrap()).unwrap();
        assert_eq!(&line[range], method.label);
        assert!(method_at("other.nct.log()", 10).is_none());
        assert_eq!(javascript_names("let 端口 = 22; 端", "端"), ["端口"]);
        assert_eq!(javascript_names("JSON.str", "JSON.str"), ["JSON.stringify"]);
        assert!(javascript_names("other.", "other.").is_empty());
    }

    #[test]
    fn abbreviations_preserve_namespace_and_replace_only_the_typed_query() {
        let list = suggestions("  await nct.screen.wFT", false);
        assert_eq!(list[0].code, "nct.screen.waitForText('text', 30000);");
        assert_eq!(list[0].replace_len, "nct.screen.wFT".len());
        assert_eq!(
            suggestions("nct.wfp", false)[0].method.label,
            "nct.screen.waitForPrompt"
        );
        assert!(suggestions("nct.dialog.wft", true).is_empty());
        assert!(suggestions("nct..wft", true).is_empty());
    }

    #[test]
    fn all_api_templates_have_resolved_linked_fields() {
        let all = suggestions("    ", true);
        assert_eq!(all.len(), 26);
        for item in &all {
            assert!(item.code.contains(item.method.label));
            assert!(!item.code.contains("${"));
            assert!(item.code.ends_with(';'));
            for group in &item.parameters {
                assert!(group
                    .iter()
                    .all(|range| item.code[range.clone()] == item.code[group[0].clone()]));
            }
        }
        let form = all
            .iter()
            .find(|x| x.method.label == "nct.dialog.form")
            .unwrap();
        assert_eq!(form.parameters.len(), 12);
        assert_eq!(form.parameters[2].len(), 2);
        assert!(form.code.contains("\n      title: 'Options'"));
    }

    #[test]
    fn complete_only_nct_and_replace_the_full_qualified_token() {
        for unrelated in [
            "",
            " ",
            "count.",
            "other.nct.",
            "my_nct.",
            "nct.wrong",
            "nct.dialog.alert(",
        ] {
            assert!(suggestions(unrelated, false).is_empty());
        }
        let entries = suggestions("  await nct.screen.waitFor", false);
        assert_eq!(entries.len(), 5);
        assert_eq!(entries[0].code, "nct.screen.waitForPrompt(30000);");
        assert_eq!(entries[1].code, "nct.screen.waitForText('text', 30000);");
        assert_eq!(entries[0].replace_len, "nct.screen.waitFor".len());
        assert_eq!(
            suggestions("const 输出 = nct.screen.get", false)[0].code,
            "await nct.screen.getText();"
        );
    }
}
