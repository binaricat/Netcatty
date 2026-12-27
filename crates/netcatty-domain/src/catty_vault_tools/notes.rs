//! Vault note mutations exposed by vaultAgentBridgeClient.
use super::*;
use crate::models::{next_note_order, normalize_vault_notes, sanitize_vault_note};

pub(super) fn strings(args: &Value, key: &str) -> Result<Option<Vec<String>>, String> {
    let Some(value) = args.get(key).filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let values = match value {
        Value::Array(items) => items.iter().map(text).collect(),
        Value::String(raw) => {
            let raw = raw.trim();
            if raw.is_empty() {
                return Ok(None);
            }
            if raw.starts_with('[') {
                let items = serde_json::from_str::<Vec<Value>>(raw)
                    .map_err(|_| format!("{key} must be valid JSON array."))?;
                items.iter().map(text).collect()
            } else {
                raw.split(',').map(str::to_owned).collect()
            }
        }
        _ => return Err(format!("{key} must be a string or array.")),
    };
    // Keep [] distinct from an omitted field until sanitize_vault_note trims and deduplicates.
    Ok(Some(values))
}

fn id(args: &Value) -> String {
    match args.get("noteId") {
        None | Some(Value::Null | Value::Bool(false)) => String::new(),
        Some(v) if v.as_f64() == Some(0.) => String::new(),
        Some(v) => text(v),
    }
}

fn save(
    payload: &mut SyncPayload,
    args: &Value,
    mut note: Note,
    creating: bool,
) -> Result<Value, String> {
    if let Some(ids) = strings(args, "linkedHostIds")? {
        note.linked_host_ids = Some(ids);
    }
    if let Some(tags) = strings(args, "tags")? {
        note.tags = Some(tags);
    }
    if !creating && args.get("title").is_some() {
        note.title = str_field(args, "title").unwrap_or_default().into();
    }
    if let Some(body) = args.get("content").and_then(Value::as_str) {
        note.content = body.to_owned();
    }
    if args.get("group").is_some() {
        note.group = str_field(args, "group").map(str::to_owned);
    }
    let now = if creating { note.created_at } else { now_ms() };
    note.updated_at = now;
    let note = sanitize_vault_note(note, now);
    if note.title.is_empty() {
        return Err("title cannot be empty.".into());
    }
    let mut response = json!({
        "id":note.id, "title":note.title, "content":note.content, "group":note.group,
        "tags":note.tags, "linkedHostIds":note.linked_host_ids,
        "createdAt":note.created_at, "updatedAt":note.updated_at
    });
    response
        .as_object_mut()
        .unwrap()
        .retain(|_, v| !v.is_null());
    if creating {
        payload.notes.push(note);
    } else {
        for existing in &mut payload.notes {
            if existing.id == note.id {
                existing.clone_from(&note);
            }
        }
    }
    payload.notes = normalize_vault_notes(std::mem::take(&mut payload.notes), now);
    Ok(json!({"ok":true,"note":response}))
}

pub(super) fn create(payload: &mut SyncPayload, args: &Value) -> Result<Value, String> {
    let title = str_field(args, "title")
        .ok_or("title is required.")?
        .to_owned();
    let now = now_ms();
    let note = Note {
        id: new_id(),
        title,
        content: String::new(),
        group: None,
        tags: None,
        linked_host_ids: None,
        created_at: now,
        updated_at: now,
        order: Some(next_note_order(&payload.notes)),
        is_pinned: None,
        extras: Default::default(),
    };
    save(payload, args, note, true)
}

pub(super) fn update(payload: &mut SyncPayload, args: &Value) -> Result<Value, String> {
    let id = id(args);
    let note = payload
        .notes
        .iter()
        .find(|n| n.id == id)
        .cloned()
        .ok_or_else(|| format!("Vault note \"{id}\" was not found."))?;
    save(payload, args, note, false)
}

pub(super) fn delete(payload: &mut SyncPayload, args: &Value) -> Result<Value, String> {
    let id = id(args);
    let before = payload.notes.len();
    payload.notes.retain(|note| note.id != id);
    if payload.notes.len() == before {
        return Err(format!("Vault note \"{id}\" was not found."));
    }
    payload.notes = normalize_vault_notes(std::mem::take(&mut payload.notes), now_ms());
    Ok(json!({"ok":true,"noteId":id}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(p: &mut SyncPayload, action: &str, args: Value) -> Value {
        apply_catalog_tool(p, &format!("vault_notes_{action}"), &args).unwrap()
    }

    #[test]
    fn notes_parse_agent_arrays_and_distinguish_clearing_from_omission() {
        let mut p = SyncPayload::default();
        let response = call(
            &mut p,
            "create",
            json!({"title":"  Runbook ","content":"  body\n","group":" team ",
            "tags":" prod, ,dev,prod","linkedHostIds":"[\" h \", \"h\", 2]","order":42,"isPinned":true}),
        );
        let note = &response["note"];
        let id = &note["id"];
        assert_eq!(note["title"], "Runbook");
        assert_eq!(note["updatedAt"], note["createdAt"]);
        assert_eq!(note["content"], "  body\n");
        assert_eq!(note["tags"], json!(["prod", "dev"]));
        assert_eq!(note["linkedHostIds"], json!(["h", "2"]));
        assert_eq!(note["group"], "team");
        let original = &mut p.notes[0];
        original.is_pinned = Some(true);
        original.order = Some(5400);
        original
            .extras
            .insert("private".into(), json!("fixture-only"));
        let changed = call(
            &mut p,
            "update",
            json!({"noteId":id,"group":null,"tags":[],"linkedHostIds":" ","content":false}),
        );
        assert_eq!(changed["note"]["content"], note["content"]);
        assert_eq!(changed["note"]["createdAt"], note["createdAt"]);
        assert_eq!(changed["note"]["linkedHostIds"], note["linkedHostIds"]);
        for k in ["tags", "group", "order", "isPinned", "private"] {
            assert!(changed["note"].get(k).is_none());
        }
        assert_eq!(p.notes[0].is_pinned, Some(true));
        assert_eq!(p.notes[0].order, Some(5400));
        let empty = call(
            &mut p,
            "update",
            json!({"noteId":id,"content":"","linkedHostIds":"[]","tags":["new"," new"]}),
        );
        assert_eq!(empty["note"]["content"], "");
        assert!(empty["note"].get("linkedHostIds").is_none());
        assert_eq!(empty["note"]["tags"], json!(["new"]));
        call(&mut p, "create", json!({"title":"Second"}));
        assert_eq!(p.notes[1].order, Some(6400));
        assert_eq!(
            call(&mut p, "delete", json!({"noteId":id})),
            json!({"ok":true,"noteId":id})
        );
        assert_eq!(p.notes.len(), 1);
        assert_eq!(p.notes[0].title, "Second");
    }

    #[test]
    fn note_validation_fails_without_writing_partial_edits() {
        let mut p = SyncPayload::default();
        assert_eq!(
            call(&mut p, "create", json!({"title":"   "}))["error"],
            "title is required."
        );
        let created = call(&mut p, "create", json!({"title":"Original"}));
        let id = &created["note"]["id"];
        let before = p.notes.clone();
        for (args, error) in [
            (json!({"noteId":id,"title":null}), "title cannot be empty."),
            (
                json!({"noteId":id,"linkedHostIds":["h"],"tags":"[bad"}),
                "tags must be valid JSON array.",
            ),
            (
                json!({"noteId":id,"linkedHostIds":3}),
                "linkedHostIds must be a string or array.",
            ),
        ] {
            assert_eq!(
                call(&mut p, "update", args),
                json!({"ok":false,"error":error})
            );
        }
        assert_eq!(
            call(&mut p, "delete", json!({}))["error"],
            "Vault note \"\" was not found."
        );
        assert_eq!(p.notes, before);
    }
}
