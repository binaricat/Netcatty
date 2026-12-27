//! Apply Catty note edits to the latest saved collection and publish only
//! committed rows. Unrelated vault pages can still contain unsaved form data.
use super::*;
use crate::chrome::vault::notes::{NoteDeleteTarget, NotesAction};
use netcatty_domain::models::{next_note_order, Note, SyncPayload};

impl NetcattyShell {
    pub(super) fn apply_note_tool(
        &mut self,
        name: &str,
        args: &Value,
        cx: &mut Context<Self>,
    ) -> Value {
        let Some(vault) = self.vault_runtime.as_mut() else {
            return json!({"ok":false,"error":"Vault is unavailable."});
        };
        let replaces_body = name == "vault_notes_delete"
            || (name == "vault_notes_update" && args["content"].is_string());
        let drafts = &self.side_panel_state.notes.drafts;
        let result = vault.edit_agent_notes(|payload| {
            let prior = replaces_body
                .then(|| {
                    payload
                        .notes
                        .iter()
                        .find(|n| args["noteId"] == n.id && drafts.contains_key(&n.id))
                        .cloned()
                })
                .flatten();
            let reply = if name == "vault_notes_import" {
                imports::notes_import(payload, args)
            } else {
                netcatty_domain::catty_vault_tools::apply_catalog_tool(payload, name, args)
                    .expect("only registered note mutations reach this path")
            };
            let changed = reply["ok"] == true;
            if let Some(old) = prior.filter(|_| changed) {
                preserve_pending_body(payload, &drafts[&old.id].1, old);
            }
            (changed, reply)
        });
        let reply = match result {
            Ok(v) if v["ok"] == true => v,
            Ok(v) => return v,
            Err(_) => {
                let error = match name {
                    "vault_notes_delete" => "Vault note deletion could not be saved.",
                    "vault_notes_import" => "Imported notes could not be saved.",
                    _ => "Vault note could not be saved.",
                };
                return json!({"ok":false,"error":error});
            }
        };
        if let Some(id) = reply["note"]["id"]
            .as_str()
            .or_else(|| reply["noteId"].as_str())
            .filter(|_| replaces_body)
        {
            self.side_panel_state.notes.drafts.remove(id);
        }
        let mut fresh = vault.to_ui_subpages().notes;
        let side = &mut self.side_panel_state.notes;
        for row in &mut fresh.notes {
            if let Some((_, body)) = side.drafts.get(&row.id) {
                row.markdown.clone_from(body);
            }
        }
        let rows: std::collections::HashMap<_, _> =
            fresh.notes.iter().map(|n| (n.id.as_str(), n)).collect();
        let page = &mut self.vault_subpages.notes;
        let selected = page.selected_note_id.clone();
        for old in &page.notes {
            let new = rows.get(old.id.as_str());
            if new.is_none() {
                side.open_by_tab.retain(|_, id| *id != old.id);
                if side.selected_note_id == old.id {
                    side.selected_note_id.clear();
                    side.edit_mode = false;
                }
                if page.editing_note_id.as_ref() == Some(&old.id) {
                    page.editing_note_id = None;
                }
                if matches!(&page.delete_target,Some(NoteDeleteTarget::Note(id)) if id == &old.id) {
                    page.delete_target = None;
                    page.delete_focus = None;
                }
            }
            if new.is_none_or(|n| n.markdown != old.markdown) {
                page.undo_stacks.remove(&old.id);
                page.redo_stacks.remove(&old.id);
                UiInputRegistry::remove_textarea(
                    self.input_owner,
                    &format!("sp.notes.body.{}", old.id),
                    cx,
                );
                if old.id == selected {
                    page.editor_rev = page.editor_rev.wrapping_add(1);
                    page.active_heading_id = None;
                    page.insert_dialog = None;
                }
            } else if old.id == selected && new.is_some_and(|n| n.title != old.title) {
                page.title_rev = page.title_rev.wrapping_add(1);
            }
        }
        if !rows.contains_key(selected.as_str())
            && (!selected.is_empty() || page.selected_group.is_none())
        {
            page.apply(NotesAction::SelectNote(fresh.selected_note_id));
        }
        page.notes = fresh.notes;
        page.groups = fresh.groups;
        self.refresh_sidebar_note_rows();
        cx.notify();
        reply
    }
}

// A pending sidebar debounce must neither overwrite an approved body edit
// nor silently discard a different draft. Follow the existing conflict-copy
// convention while keeping the tool's response scoped to the requested note.
fn preserve_pending_body(payload: &mut SyncPayload, draft: &str, mut old: Note) {
    if old.content == draft
        || payload
            .notes
            .iter()
            .any(|n| n.id == old.id && n.content == draft)
    {
        return;
    }
    old.id = uuid::Uuid::new_v4().to_string();
    old.title.push_str(" (conflict copy)");
    old.content = draft.to_owned();
    old.updated_at = chrono::Utc::now().timestamp_millis();
    old.order = Some(next_note_order(&payload.notes));
    payload.notes.push(old);
}

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn catty_notes_keep_both_views_and_the_next_save_in_sync() {
    use crate::shell::ui_test_support::{offline_window, wait};
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    let call = |ui: &mut gpui_kit::VisualTestContext, name: &str, args: Value| {
        let rx = ui.read(|cx| shell.read(cx).catalog_tool_request(name, args));
        wait(ui, name, |_| !rx.is_empty() || rx.is_closed());
        rx.try_recv().unwrap()
    };
    let created = call(
        &mut ui,
        "vault_notes_create",
        json!({"title":" First ","content":"alpha"}),
    );
    assert_eq!(created["ok"], true, "{created}");
    let id = created["note"]["id"].as_str().unwrap();
    let rev = ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.vault_subpages.notes.selected_note_id, id);
        assert_eq!(s.side_panel_state.notes.notes[0].content, "alpha");
        let mut other = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        let mut data = other.payload().clone();
        data.notes[0].content = "elsewhere".into();
        other.replace_payload(data).unwrap();
        s.vault_subpages.notes.editor_rev
    });
    let updated = call(
        &mut ui,
        "vault_notes_update",
        json!({"noteId":id,"title":"Second"}),
    );
    assert_eq!(updated["note"]["content"], "elsewhere", "{updated}");
    assert_eq!(
        call(
            &mut ui,
            "vault_notes_update",
            json!({"noteId":id,"title":" "})
        )["ok"],
        false
    );
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            assert_ne!(rev, s.vault_subpages.notes.editor_rev);
            let side = &mut s.side_panel_state.notes;
            assert_eq!(side.notes[0].title, "Second");
            side.drafts.insert(id.into(), (1, "unsaved".into()));
            side.open_by_tab.insert("tab".into(), id.into());
        })
    });
    let file = root.path().join("vault.json");
    let backup = root.path().join("backup.json");
    std::fs::rename(&file, &backup).unwrap();
    std::fs::create_dir(&file).unwrap();
    let rejected = call(
        &mut ui,
        "vault_notes_update",
        json!({"noteId":id,"title":"lost","content":"rejected"}),
    );
    std::fs::remove_dir(&file).unwrap();
    std::fs::rename(backup, file).unwrap();
    assert_eq!(rejected["ok"], false, "{rejected}");
    ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.vault_subpages.notes.notes[0].markdown, "elsewhere");
        assert_eq!(s.side_panel_state.notes.drafts[id].1, "unsaved");
        assert_eq!(
            s.vault_runtime.as_ref().unwrap().payload().notes[0].title,
            "Second"
        );
    });
    let edit = call(
        &mut ui,
        "vault_notes_update",
        json!({"noteId":id,"content":"approved","tags":"a,b"}),
    );
    assert_eq!(edit["note"]["tags"], json!(["a", "b"]), "{edit}");
    assert_eq!(edit["note"]["title"], "Second");
    let read = call(&mut ui, "vault_notes_get", json!({"noteId":id}));
    assert_eq!(read["note"]["content"], "approved", "{read}");
    let list = call(&mut ui, "vault_notes_list", json!({}));
    assert_eq!(list["notes"].as_array().unwrap().len(), 2);
    assert!(list["notes"][0].get("content").is_none());
    let import = call(
        &mut ui,
        "vault_notes_import",
        json!({"documents":[{"fileName":"doc.md","content":"# Doc"}]}),
    );
    assert_eq!(import["importedCount"], 1, "{import}");
    assert!(import["notes"][0].get("content").is_none());
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            assert_eq!(s.vault_subpages.notes.selected_note_id, id);
            assert_eq!(s.side_panel_state.notes.notes.len(), 3);
            assert!(s.side_panel_state.notes.drafts.is_empty());
            let v = s.vault_runtime.as_mut().unwrap();
            v.sync_from_ui_subpages(&s.vault_subpages).unwrap();
            let disk = v.reopen().unwrap();
            assert!(disk
                .payload()
                .notes
                .iter()
                .any(|n| n.id == id && n.content == "approved"));
            assert!(disk
                .payload()
                .notes
                .iter()
                .any(|n| n.id != id && n.content == "unsaved"));
        })
    });
    let deleted = call(&mut ui, "vault_notes_delete", json!({"noteId":id}));
    assert_eq!(deleted["noteId"], id, "{deleted}");
    ui.read(|cx| {
        let s = shell.read(cx);
        assert!(s.side_panel_state.notes.open_by_tab.is_empty());
        assert_ne!(s.vault_subpages.notes.selected_note_id, id);
        assert_eq!(s.side_panel_state.notes.notes.len(), 2);
        assert!(!s
            .vault_runtime
            .as_ref()
            .unwrap()
            .reopen()
            .unwrap()
            .payload()
            .notes
            .iter()
            .any(|n| n.id == id));
    });
}
