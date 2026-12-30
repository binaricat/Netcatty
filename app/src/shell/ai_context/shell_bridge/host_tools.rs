use super::*;

impl NetcattyShell {
    pub(super) fn apply_host_tool(
        &mut self,
        name: &str,
        args: &Value,
        cx: &mut Context<Self>,
    ) -> Value {
        let Some(vault) = self.vault_runtime.as_mut() else {
            return json!({"ok":false,"error":"Vault is unavailable."});
        };
        let reply = match vault.edit_agent_host(name, args) {
            Ok(v) if v["ok"] == true && v["dryRun"] != true => v,
            Ok(v) => return v,
            Err(_) => {
                return json!({"ok":false,"error":"The Vault host change could not be saved."})
            }
        };
        if let Some(warning) = reply["warning"].as_str() {
            crate::chrome::overlays::toast_warning(warning.to_string(), None);
        }
        self.refresh_named_rows();
        self.refresh_forward_hosts();
        self.refresh_fresh_shell_hosts();
        cx.notify();
        reply
    }
}
#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn catty_hosts_preview_commit_update_and_delete_through_bridge() {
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
        "vault_hosts_create",
        json!({"hosts":[{"hostname":"test.invalid","group":"Demo","password":"fixture"}],"dryRun":true}),
    );
    assert_eq!(created["validCount"], 1, "{created}");
    assert!(!created.to_string().contains("fixture"));
    let rows = json!([{"host":"test.invalid","group":"Demo"},{"ip":"bad host"}]);
    let saved = call(
        &mut ui,
        "vault_hosts_create",
        json!({"hosts":rows.to_string()}),
    );
    assert_eq!(saved["addedCount"], 1, "{saved}");
    let id = &saved["previewHosts"][0]["id"];
    ui.read(|cx| assert!(shell.read(cx).groups.iter().any(|g| g.path == "Demo")));
    let edited = call(
        &mut ui,
        "vault_hosts_update",
        json!({"hostId":id,"protocol":"rdp","name":"Desktop"}),
    );
    assert_eq!(edited["host"]["port"], 3389, "{edited}");
    let note = call(
        &mut ui,
        "host_notes_set",
        json!({"hostId":id,"notes":"  rack 2 "}),
    );
    assert_eq!(note["ok"], true, "{note}");
    let deleted = call(&mut ui, "vault_hosts_delete", json!({"hostId":id}));
    assert_eq!(deleted["deletedHost"]["label"], "Desktop", "{deleted}");
    assert_eq!(deleted["deletedHost"]["notes"], "  rack 2 ");
}
