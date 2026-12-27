//! `{{variable}}`, `{{variable:default}}`, and legacy `{{variable|default}}` snippet template
//! parser & expander (`domain/snippetVariables.ts`, `10a-244`, `10a-246`).

use std::collections::{BTreeMap, HashSet};

use regex::Regex;

use crate::error::DomainError;
use crate::snippet_parameters::Template;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnippetVariable {
    pub name: String,
    pub default_value: Option<String>,
}

/// Official `snippetHasVariables` (`domain/snippetVariables.ts:5-7,124`).
pub fn snippet_has_variables(template: &str) -> bool {
    !parse_snippet_variables(template).is_empty()
}

/// Official `parseSnippetVariables` (`domain/snippetVariables.ts:124-146`):
/// supports `{{name}}` and `{{name:default}}` with Unicode/CJK names, first-occurrence dedup,
/// and Go-template preservation via `Template::parse`.
pub fn parse_snippet_variables(template: &str) -> Vec<SnippetVariable> {
    Template::parse(template)
        .parameters
        .into_iter()
        .map(|p| SnippetVariable {
            name: p.name,
            default_value: p.default,
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplySnippetVariablesResult {
    pub ok: bool,
    pub output: String,
    pub missing: Vec<String>,
}

/// Official `applySnippetVariables` (`domain/snippetVariables.ts:152-195`):
/// replaces all occurrences, falls back to `default_value` when provided value is empty/whitespace,
/// and reports `{ ok: false, missing }` for unfilled required variables.
pub fn apply_snippet_variables(
    template: &str,
    values: &BTreeMap<String, String>,
) -> ApplySnippetVariablesResult {
    let parsed = Template::parse(template);
    let mut missing = Vec::new();
    for param in &parsed.parameters {
        let provided = values
            .get(&param.name)
            .is_some_and(|v| !v.trim().is_empty());
        if !provided && param.default.is_none() && !missing.iter().any(|m| m == &param.name) {
            missing.push(param.name.clone());
        }
    }
    let (output, valid) = parsed.preview(values);
    ApplySnippetVariablesResult {
        ok: valid && missing.is_empty(),
        output,
        missing,
    }
}

/// Extract ordered unique variables from a snippet command supporting both official `{{name:default}}`
/// (incl. Unicode/CJK) and legacy `{{name|default}}`.
pub fn extract_variables(template: &str) -> Vec<SnippetVariable> {
    // Preserve legacy `{{name|default}}` handling alongside official `{{name:default}}`.
    if template.contains('|') && !template.contains(':') {
        let re = Regex::new(r"\{\{\s*([^}|:]+?)(?:\|([^}]*))?\s*\}\}")
            .expect("valid snippet variable regex");
        let mut seen = HashSet::new();
        let mut vars = Vec::new();
        for cap in re.captures_iter(template) {
            let name = cap[1].trim().to_string();
            if !name.is_empty() && seen.insert(name.clone()) {
                vars.push(SnippetVariable {
                    name,
                    default_value: cap.get(2).map(|m| m.as_str().to_string()),
                });
            }
        }
        return vars;
    }
    parse_snippet_variables(template)
}

/// Expand all `{{variable}}` placeholders using `values` (falling back to inline default when
/// omitted or whitespace-only). Returns `DomainError::Validation` listing any missing required vars.
pub fn expand_snippet(
    template: &str,
    values: &BTreeMap<String, String>,
) -> Result<String, DomainError> {
    if template.contains('|') && !template.contains(':') {
        let re = Regex::new(r"\{\{\s*([^}|:]+?)(?:\|([^}]*))?\s*\}\}")
            .expect("valid snippet variable regex");
        let mut missing = Vec::new();
        let mut out = String::with_capacity(template.len());
        let mut last = 0;
        for cap in re.captures_iter(template) {
            let m = cap.get(0).unwrap();
            out.push_str(&template[last..m.start()]);
            let name = cap[1].trim();
            let default_val = cap.get(2).map(|d| d.as_str());
            if let Some(v) = values.get(name).filter(|v| !v.trim().is_empty()) {
                out.push_str(v);
            } else if let Some(def) = default_val {
                out.push_str(def);
            } else if !missing.iter().any(|x| x == name) {
                missing.push(name.to_string());
            }
            last = m.end();
        }
        out.push_str(&template[last..]);
        if !missing.is_empty() {
            return Err(DomainError::Validation(format!(
                "missing required snippet variables: {}",
                missing.join(", ")
            )));
        }
        return Ok(out);
    }

    let applied = apply_snippet_variables(template, values);
    if !applied.ok {
        return Err(DomainError::Validation(format!(
            "missing required snippet variables: {}",
            applied.missing.join(", ")
        )));
    }
    Ok(applied.output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippet_variables_support_unicode_colon_defaults_and_whitespace_fallback() {
        let cmd = "kubectl -n {{命名空间:default}} logs {{pod}} --tail={{行数:100}} {{pod}}";
        assert!(snippet_has_variables(cmd));
        let vars = parse_snippet_variables(cmd);
        assert_eq!(
            vars,
            vec![
                SnippetVariable {
                    name: "命名空间".into(),
                    default_value: Some("default".into()),
                },
                SnippetVariable {
                    name: "pod".into(),
                    default_value: None,
                },
                SnippetVariable {
                    name: "行数".into(),
                    default_value: Some("100".into()),
                },
            ]
        );

        let missing_res = apply_snippet_variables(
            cmd,
            &BTreeMap::from([("命名空间".into(), "   ".into())]),
        );
        assert!(!missing_res.ok);
        assert_eq!(missing_res.missing, vec!["pod"]);

        let ok_res = apply_snippet_variables(
            cmd,
            &BTreeMap::from([
                ("命名空间".into(), "   ".into()),
                ("pod".into(), "api-0".into()),
            ]),
        );
        assert!(ok_res.ok);
        assert_eq!(
            ok_res.output,
            "kubectl -n default logs api-0 --tail=100 api-0"
        );
        assert_eq!(
            expand_snippet(
                cmd,
                &BTreeMap::from([
                    ("命名空间".into(), "".into()),
                    ("pod".into(), "api-0".into()),
                ])
            )
            .unwrap(),
            "kubectl -n default logs api-0 --tail=100 api-0"
        );
    }
}
