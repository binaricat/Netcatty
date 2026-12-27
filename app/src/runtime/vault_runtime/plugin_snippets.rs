//! Boundary for Electron's vault.snippets requests. Only project the fields
//! defined by SnippetSummary, even when a row is an automatic script.
use super::*;
use netcatty_transport::plugin_host::SNIPPETS_REPLY_LIMIT;
use serde_json::{json, Value};

const INVALID: &str = "Invalid snippet request";
const TOO_LARGE: &str = "Response exceeds limit";
const SAVE_FAILED: &str = "Could not save the snippet library";

fn summary(row: &Snippet) -> Value {
    let mut value = json!({"id": row.id, "label": row.label, "command": row.command});
    if let Some(package) = row.package.as_ref().filter(|s| !s.is_empty()) {
        value["package"] = json!(package);
    }
    if let Some(tags) = row.tags.as_ref().filter(|s| !s.is_empty()) {
        value["tags"] = json!(tags);
    }
    // Electron's pluginVaultDataHandlers uses shortcut, not the terminal
    // hotkey field shortkey. The latter is not available via this API.
    if let Some(shortcut) = row
        .extras
        .get("shortcut")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        value["shortcut"] = json!(shortcut);
    }
    value
}

fn list(rows: &[Snippet], params: &Value) -> Result<Value, &'static str> {
    let query = params["query"]
        .as_str()
        .unwrap_or_default()
        .trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}')
        .to_lowercase();
    let tag = params["tag"].as_str().filter(|s| !s.is_empty());
    let package = params["package"].as_str().filter(|s| !s.is_empty());
    let mut out = Vec::new();
    let mut size = r#"{"snippets":[]}"#.len();
    for row in rows {
        let tags = row.tags.as_deref().unwrap_or_default();
        if package.is_some_and(|s| row.package.as_deref() != Some(s))
            || tag.is_some_and(|t| !tags.iter().any(|s| s == t))
        {
            continue;
        }
        if !query.is_empty()
            && !format!("{} {} {}", row.label, row.command, tags.join(" "))
                .to_lowercase()
                .contains(&query)
        {
            continue;
        }
        let item = summary(row);
        // Fail as a whole rather than returning incomplete data or creating a
        // 1000-command response before the shared RPC budget can reject it.
        size +=
            usize::from(!out.is_empty()) + serde_json::to_vec(&item).map_err(|_| INVALID)?.len();
        if size > SNIPPETS_REPLY_LIMIT {
            return Err(TOO_LARGE);
        }
        out.push(item);
        if out.len() == 1000 {
            break;
        }
    }
    let mut value = json!({});
    value["snippets"] = Value::Array(out);
    Ok(value)
}

fn set_row(payload: &mut SyncPayload, id: &String, next: Option<&Snippet>, now: i64) {
    if let Some(next) = next {
        if let Some(group) = next
            .package
            .as_ref()
            .filter(|s| !s.is_empty() && !payload.snippet_packages.contains(s))
        {
            payload.snippet_packages.push(group.clone());
        }
        if let Some(row) = payload.snippets.iter_mut().find(|s| &s.id == id) {
            row.clone_from(next);
        } else {
            payload.snippets.push(next.clone());
        }
    } else {
        persistence::remove_library_rows(payload, std::slice::from_ref(id));
    }
    payload.synced_at = now;
    payload.record_populated_collections();
}

// Electron applies String.slice after validating the schema. Preserve that
// UTF-16 boundary for non-BMP characters, but reject a split surrogate rather
// than persist an invalid character in an executable command.
fn sliced(text: &Value, mut remaining: usize) -> Result<&str, &'static str> {
    let text = text.as_str().ok_or(INVALID)?;
    for (i, ch) in text.char_indices() {
        if remaining == 0 {
            return Ok(&text[..i]);
        }
        remaining = remaining.checked_sub(ch.len_utf16()).ok_or(INVALID)?;
    }
    Ok(text)
}

fn update_row(
    id: &str,
    previous: Option<&Snippet>,
    params: &Value,
) -> Result<Snippet, &'static str> {
    let label = sliced(&params["label"], 256)?;
    let command = sliced(&params["command"], 65536)?;
    let mut row = match previous {
        Some(row) => row.clone(),
        None => {
            serde_json::from_value(json!({"id":id,"label":"","command":""})).map_err(|_| INVALID)?
        }
    };
    row.label = label.into();
    row.command = command.into();
    if let Some(package) = params["package"].as_str() {
        row.package = Some(package.into());
    }
    if let Some(tags) = params.get("tags") {
        row.tags = Some(serde_json::from_value(tags.clone()).map_err(|_| INVALID)?);
    }
    if let Some(shortcut) = params["shortcut"].as_str() {
        row.extras.insert("shortcut".into(), json!(shortcut));
    }
    Ok(row)
}

impl VaultRuntime {
    pub(crate) fn plugin_snippet_request(
        &mut self,
        method: &str,
        params: &Value,
        canceled: impl Fn() -> bool,
    ) -> Result<(Value, Option<String>), &'static str> {
        if method == "snippets.list" {
            return Ok((list(&self.payload().snippets, params)?, None));
        }
        let id = match params["id"].as_str() {
            Some(id) if !id.is_empty() => id.to_owned(),
            _ if method == "snippets.save" => Uuid::new_v4().to_string(),
            _ => return Err(INVALID),
        };
        let previous = self.payload().snippets.iter().find(|s| s.id == id);
        let (next, result) = match method {
            "snippets.get" => {
                let value = match previous {
                    Some(row) => json!({"found":true,"snippet":summary(row)}),
                    None => json!({"found":false}),
                };
                return Ok((value, None));
            }
            "snippets.delete" if previous.is_none() => return Ok((json!({"deleted":false}), None)),
            "snippets.delete" => (None, json!({"deleted":true})),
            "snippets.save" => {
                let row = update_row(&id, previous, params)?;
                let answer = json!({"snippet":summary(&row)});
                (Some(row), answer)
            }
            _ => return Err(INVALID),
        };
        let now = Utc::now().timestamp_millis();
        // Revalidate the target under the same lock as other windows. A stale
        // command must never replace a different script or its private fields.
        self.store
            .edit_snapshot(|latest| {
                let mut matches = latest.payload.snippets.iter().filter(|s| s.id == id);
                if matches.next() != previous || matches.next().is_some() || canceled() {
                    return Err(DomainError::Storage(SAVE_FAILED.into()));
                }
                set_row(&mut latest.payload, &id, next.as_ref(), now);
                Ok(())
            })
            .map_err(|_| SAVE_FAILED)?;
        for view in [&mut self.snapshot, self.last_saved.get_mut()] {
            set_row(&mut view.payload, &id, next.as_ref(), now);
        }
        Ok((result, Some(id)))
    }
}

#[cfg(test)]
mod tests;
