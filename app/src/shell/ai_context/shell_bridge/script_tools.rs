use super::*;
use crate::runtime::vault_runtime::VaultRuntime;

impl NetcattyShell {
    pub(super) fn apply_script_tool(
        &mut self,
        name: &str,
        args: &Value,
        cx: &mut Context<Self>,
    ) -> Value {
        let Some(vault) = self.vault_runtime.as_mut() else {
            return json!({"ok":false,"error":"Vault is unavailable."});
        };
        let rows = &mut self.vault_subpages.snippets;
        if !name.ends_with("_create") && !name.starts_with("host_") {
            let id = args["scriptId"]
                .as_str()
                .filter(|id| !id.is_empty() && name.starts_with("scripts"))
                .or_else(|| args["snippetId"].as_str())
                .unwrap_or_default()
                .trim();
            if rows.editing_id.as_deref() == Some(id)
                || rows.run_modal_item_id.as_deref() == Some(id)
                || self
                    .quick_script_editor
                    .as_ref()
                    .is_some_and(|edit| edit.original.id == id)
                || self.script_library.editing_command(id)
            {
                return json!({"ok":false,"error":"Snippet is being edited or run"});
            }
        }
        let Ok(reply) = vault.edit_agent_script(name, args) else {
            return json!({"ok":false,"error":"Could not save the snippet library"});
        };
        if reply["ok"] == true && name != "host_connect_scripts_list" {
            if let Some(id) = VaultRuntime::agent_script_id(&reply) {
                vault.refresh_snippet_row(rows, id);
                Self::refresh_compose_snippets(rows, cx);
                if name.ends_with("_delete") {
                    self.side_panel_state
                        .scripts
                        .selected_snippet_ids
                        .remove(id);
                }
                self.sync_script_library();
            }
            self.refresh_fresh_shell_hosts();
            cx.notify();
        }
        reply
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn catty_script_changes_reach_live_library_and_saved_host_queues() {
    use crate::shell::ui_test_support::{offline_window, wait};
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let v = s.vault_runtime.as_mut().unwrap();
            let mut p = v.payload().clone();
            p.hosts.push(netcatty_domain::models::Host {
                id: "h".into(),
                label: "host".into(),
                hostname: "demo.invalid".into(),
                ..Default::default()
            });
            v.replace_payload(p).unwrap();
        })
    });
    let call = |ui: &mut gpui_kit::VisualTestContext, name: &str, args: Value| {
        let rx = ui.read(|cx| shell.read(cx).catalog_tool_request(name, args));
        wait(ui, name, |_| !rx.is_empty() || rx.is_closed());
        rx.try_recv().unwrap()
    };
    let original = call(&mut ui, "snippets_list", json!({}));
    let guide = call(&mut ui, "scripts_reference", json!({}));
    assert!(guide["reference"]
        .as_str()
        .unwrap()
        .contains("nct.screen.waitForRegex"));
    let create = call(
        &mut ui,
        "scripts_create",
        json!({"label":"Login","trigger":"onConnect","targets":["h"],"command":"  nct.log('ok')  ","language":"python","tags":"test,prod"}),
    );
    assert_eq!(create["ok"], true, "{create}");
    let id = create["script"]["id"].as_str().unwrap();
    let list = call(&mut ui, "host_connect_scripts_list", json!({"hostId":"h"}));
    assert_eq!(list["connectScriptIds"], json!([id]), "{list}");
    assert!(list["resolvedScripts"][0].get("command").is_none());
    assert_eq!(call(&mut ui, "scripts_get", json!({"scriptId":id})), create);
    let changed = call(
        &mut ui,
        "scripts_targets_set",
        json!({"scriptId":id,"targets":[],"targetGroups":[],"command":"ignored"}),
    );
    assert_eq!(changed["script"]["command"], create["script"]["command"]);
    assert_eq!(changed["script"]["targetGroups"], json!([]));
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            assert!(s.vault_subpages.snippets.items.iter().any(|r| r.id == id));
            let v = s.vault_runtime.as_mut().unwrap();
            v.sync_from_ui_subpages(&s.vault_subpages).unwrap();
            let disk = v.reopen().unwrap();
            assert_eq!(
                disk.payload()
                    .snippets
                    .iter()
                    .find(|r| r.id == id)
                    .unwrap()
                    .target_groups,
                Some(vec![])
            );
            assert_eq!(disk.payload().hosts[0].connect_script_ids, Some(vec![]));
        })
    });
    let deleted = call(&mut ui, "scripts_delete", json!({"snippetId":id}));
    assert_eq!(deleted["scriptId"], id, "{deleted}");
    ui.read(|cx| {
        let s = shell.read(cx);
        assert!(s.vault_subpages.snippets.items.iter().all(|r| r.id != id));
        assert!(s
            .vault_runtime
            .as_ref()
            .unwrap()
            .reopen()
            .unwrap()
            .payload()
            .snippets
            .iter()
            .all(|r| r.id != id));
    });
    assert_eq!(call(&mut ui, "snippets_list", json!({})), original);
}
