//! `snippets_run` (`vault.snippets.run`): command snippets execute through the scoped
//! terminal executor, script snippets reuse the automation script runner.
//!
//! Ported from `infrastructure/ai/vaultAgentBridgeClient.ts` (`snippets.run`,
//! `executeSnippetOrScriptRun`, `parseSnippetVariableValues`).

use std::collections::BTreeMap;

use netcatty_domain::models::{Snippet, SnippetKind};
use netcatty_domain::snippet_parameters::Template;
use serde_json::Value;

#[derive(Debug)]
pub(super) enum Resolved {
    /// A `kind = script` snippet runs through the automation script runner.
    Script,
    /// A command snippet runs through the scoped terminal executor.
    Command { snippet_id: String, command: String },
}

/// Official `parseSnippetVariableValues` (`vaultAgentBridgeClient.ts:357-378`).
pub(super) fn parse_variables(raw: Option<&Value>) -> Result<BTreeMap<String, String>, String> {
    let entries = match raw {
        None | Some(Value::Null) => return Ok(BTreeMap::new()),
        Some(Value::Object(map)) => map.clone(),
        Some(Value::String(text)) => {
            if text.trim().is_empty() {
                return Ok(BTreeMap::new());
            }
            match serde_json::from_str::<Value>(text) {
                Ok(Value::Object(map)) => map,
                _ => return Err("variables must be a JSON object string.".to_string()),
            }
        }
        Some(_) => return Ok(BTreeMap::new()),
    };
    Ok(entries
        .into_iter()
        .map(|(key, value)| (key, stringify(&value)))
        .collect())
}

fn stringify(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// Official `snippets.run` resolution and variable application
/// (`vaultAgentBridgeClient.ts:1419-1426`, `492-548`).
pub(super) fn resolve(snippets: &[Snippet], args: &Value) -> Result<Resolved, String> {
    let snippet_id = args
        .get("snippetId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    let session_id = args
        .get("sessionId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    let snippet = snippets
        .iter()
        .find(|snippet| snippet.id == snippet_id)
        .ok_or_else(|| format!("Snippet \"{snippet_id}\" was not found."))?;
    if session_id.is_empty() {
        return Err("sessionId is required.".to_string());
    }
    if snippet.kind == Some(SnippetKind::Script) {
        return Ok(Resolved::Script);
    }

    let values = parse_variables(args.get("variables"))?;
    let template = Template::parse(&snippet.command);
    let missing = |name: &str| {
        values
            .get(name)
            .map(|value| value.trim().is_empty())
            .unwrap_or(true)
    };
    for def in &template.parameters {
        if missing(&def.name) && def.default.is_none() {
            return Err(format!("Missing snippet variable \"{}\".", def.name));
        }
    }
    let (command, valid) = template.preview(&values);
    if !valid {
        let names: Vec<&str> = template
            .parameters
            .iter()
            .filter(|def| missing(&def.name) && def.default.is_none())
            .map(|def| def.name.as_str())
            .collect();
        return Err(format!("Missing snippet variable \"{}\".", names.join("\", \"")));
    }
    Ok(Resolved::Command {
        snippet_id: snippet.id.clone(),
        command,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn snippet(id: &str, command: &str, kind: Option<SnippetKind>) -> Snippet {
        serde_json::from_value(json!({
            "id": id,
            "label": id,
            "command": command,
            "kind": kind,
        }))
        .expect("snippet")
    }

    #[test]
    fn missing_snippet_and_session_report_the_official_errors() {
        let snippets = vec![snippet("one", "echo hi", None)];
        assert_eq!(
            resolve(&snippets, &json!({"snippetId": "nope", "sessionId": "s"}))
                .unwrap_err(),
            "Snippet \"nope\" was not found."
        );
        assert_eq!(
            resolve(&snippets, &json!({"snippetId": "one"})).unwrap_err(),
            "sessionId is required."
        );
    }

    #[test]
    fn script_snippets_route_to_the_script_runner() {
        let snippets = vec![snippet("two", "console.log(1)", Some(SnippetKind::Script))];
        assert!(matches!(
            resolve(&snippets, &json!({"snippetId": "two", "sessionId": "s"})).unwrap(),
            Resolved::Script
        ));
    }

    #[test]
    fn command_snippets_apply_variables_and_defaults() {
        let snippets = vec![snippet("three", "echo {{name}} {{greet:hi}}", None)];
        assert_eq!(
            resolve(&snippets, &json!({"snippetId": "three", "sessionId": "s"})).unwrap_err(),
            "Missing snippet variable \"name\"."
        );

        let resolved = resolve(
            &snippets,
            &json!({"snippetId": "three", "sessionId": "s", "variables": "{\"name\":\"world\"}"}),
        )
        .unwrap();
        match resolved {
            Resolved::Command { snippet_id, command } => {
                assert_eq!(snippet_id, "three");
                assert_eq!(command, "echo world hi");
            }
            Resolved::Script => panic!("expected a command snippet"),
        }

        assert_eq!(
            resolve(
                &snippets,
                &json!({"snippetId": "three", "sessionId": "s", "variables": "{\"name\":\"  \"}"})
            )
            .unwrap_err(),
            "Missing snippet variable \"name\"."
        );

        let defaults_only = vec![snippet("four", "echo {{greet:hi}}", None)];
        match resolve(&defaults_only, &json!({"snippetId": "four", "sessionId": "s"})).unwrap() {
            Resolved::Command { command, .. } => assert_eq!(command, "echo hi"),
            Resolved::Script => panic!("expected a command snippet"),
        }
    }

    #[test]
    fn variables_accept_objects_and_reject_non_object_strings() {
        let object = parse_variables(Some(&json!({"a": 1, "b": null}))).unwrap();
        assert_eq!(object.get("a").map(String::as_str), Some("1"));
        assert_eq!(object.get("b").map(String::as_str), Some(""));
        assert!(parse_variables(None).unwrap().is_empty());
        assert!(parse_variables(Some(&json!("  "))).unwrap().is_empty());
        assert!(parse_variables(Some(&json!([1, 2]))).unwrap().is_empty());
        assert_eq!(
            parse_variables(Some(&json!("[1]"))).unwrap_err(),
            "variables must be a JSON object string."
        );
        assert_eq!(
            parse_variables(Some(&json!("nope"))).unwrap_err(),
            "variables must be a JSON object string."
        );
    }
}
