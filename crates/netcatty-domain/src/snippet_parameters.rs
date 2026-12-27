//! Electron's snippetVariables.ts grammar. Go templates embedded in shell commands remain literal.
use regex::Regex;
use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;

#[derive(Clone, Debug)]
pub struct Parameter {
    pub name: String,
    pub default: Option<String>,
}
#[derive(Clone, Debug)]
pub struct Template {
    pub command: String,
    pub parameters: Vec<Parameter>,
    tokens: Vec<(std::ops::Range<usize>, usize)>,
}
impl Template {
    pub fn parse(command: &str) -> Self {
        static TOKEN: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\{\{([^}:]+)(?::([^}]*))?\}\}").unwrap());
        static FIELD: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
                r"(?:^|[\s(])(?:\.[A-Za-z_]|\.(?:$|[\s),|])|\$[A-Za-z_][A-Za-z0-9_]*\.[A-Za-z_])",
            )
            .unwrap()
        });
        static BIND: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(\$[A-Za-z_][A-Za-z0-9_]*)\s*(?:,|:?=)").unwrap());
        static REF: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\$[A-Za-z_][A-Za-z0-9_]*").unwrap());
        let mut result = Self {
            command: command.to_owned(),
            parameters: vec![],
            tokens: vec![],
        };
        let mut block_depth = 0;
        let mut variables = HashSet::new();
        for matched in TOKEN.captures_iter(command) {
            let token = matched.get(0).unwrap();
            let action = token.as_str()[2..token.as_str().len() - 2]
                .trim()
                .trim_matches('-')
                .trim();
            let first = action.split_whitespace().next().unwrap_or("");
            let reference = FIELD.is_match(action)
                || REF.find_iter(action).any(|v| {
                    let previous = action[..v.start()].as_bytes().last();
                    !previous.is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
                        && variables.contains(v.as_str())
                });
            let start = matches!(first, "if" | "range" | "with") && reference;
            let inside_control = block_depth > 0
                && (matches!(action, "break" | "continue" | "else" | "end")
                    || (matches!(
                        first,
                        "if" | "range" | "with" | "break" | "continue" | "else" | "end"
                    ) && action
                        .strip_prefix(first)
                        .is_some_and(|rest| rest.starts_with(' '))));
            if reference || inside_control {
                for v in BIND.captures_iter(action) {
                    variables.insert(v[1].to_owned());
                }
                if start {
                    block_depth += 1;
                } else if action == "end" && block_depth > 0 {
                    block_depth -= 1;
                }
                continue;
            }
            let name = matched[1].trim();
            if name.is_empty() {
                continue;
            }
            let index = result
                .parameters
                .iter()
                .position(|v| v.name == name)
                .unwrap_or_else(|| {
                    result.parameters.push(Parameter {
                        name: name.into(),
                        default: matched.get(2).map(|v| v.as_str().into()),
                    });
                    result.parameters.len() - 1
                });
            result.tokens.push((token.range(), index));
        }
        result
    }
    /// All recognized occurrences in source order, including repeated parameters.
    /// Byte ranges include the delimiters. Literal Go template actions are excluded.
    pub fn parameter_ranges(&self) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
        self.tokens.iter().map(|(range, _)| range.clone())
    }

    pub fn preview(&self, values: &BTreeMap<String, String>) -> (String, bool) {
        let mut text = String::new();
        let mut previous = 0;
        let mut valid = true;
        for (span, index) in &self.tokens {
            let def = &self.parameters[*index];
            text.push_str(&self.command[previous..span.start]);
            if let Some(value) = values
                .get(&def.name)
                .filter(|v| !v.trim().is_empty())
                .or(def.default.as_ref())
            {
                text.push_str(value);
            } else {
                valid = false;
                text.push_str(&format!("{{{{{}}}}}", def.name));
            }
            previous = span.end;
        }
        text.push_str(&self.command[previous..]);
        (text, valid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quick_snippet_parameters_preserve_go_blocks_and_first_default() {
        let source = "{{range $i, $v := .Items}}{{$v}}:{{.Name}}{{else}}none{{end}} {{ req }} {{name:hello}} / {{name:fallback}} {{has spaces}}";
        let form = Template::parse(source);
        assert_eq!(
            form.parameters
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>(),
            ["req", "name", "has spaces"]
        );
        let values = BTreeMap::from([
            ("req".to_string(), "   ".into()),
            ("name".into(), "  ".into()),
            ("has spaces".into(), "v".into()),
        ]);
        let (preview, valid) = form.preview(&values);
        assert!(!valid);
        assert_eq!(
            preview,
            "{{range $i, $v := .Items}}{{$v}}:{{.Name}}{{else}}none{{end}} {{req}} hello / hello v"
        );
    }
}
