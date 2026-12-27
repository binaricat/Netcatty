use netcatty_domain::models::{Snippet, SnippetKind};
use serde_json::{Value, json};

use netcatty_domain::catty_vault_tools::snippet_summary as summary;

pub(super) fn read(snippets: &[Snippet], tool: &str, args: &Value) -> Value {
    let scripts = matches!(tool, "scripts_list" | "scripts_get");
    let mut eligible = snippets
        .iter()
        .filter(|item| !scripts || item.kind == Some(SnippetKind::Script));
    let (singular, plural) = if scripts {
        ("script", "scripts")
    } else {
        ("snippet", "snippets")
    };
    if matches!(tool, "snippets_list" | "scripts_list") {
        return json!({"ok":true,(plural):eligible.map(summary).collect::<Vec<_>>()});
    }
    let id = scripts
        .then(|| args["scriptId"].as_str())
        .flatten()
        .filter(|id| !id.is_empty())
        .or_else(|| args["snippetId"].as_str())
        .unwrap_or_default();
    let Some(snippet) = eligible.find(|item| item.id == id) else {
        let label = if scripts { "Script" } else { "Snippet" };
        return json!({"ok":false,"error":format!("{label} \"{id}\" was not found.")});
    };
    let mut row = summary(snippet);
    row["command"] = json!(snippet.command);
    json!({"ok":true,(singular):row})
}
