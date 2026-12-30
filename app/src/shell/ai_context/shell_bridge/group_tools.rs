use super::*;
use netcatty_domain::host_tree::normalize_group_target_path;

fn rewrite(value: &str, old: &str, next: Option<&str>) -> Option<String> {
    if value == old || value.strip_prefix(old).is_some_and(|v| v.starts_with('/')) {
        next.map(|path| format!("{path}{}", &value[old.len()..]))
    } else {
        Some(value.to_owned())
    }
}

impl NetcattyShell {
    pub(super) fn apply_group_tool(
        &mut self,
        name: &str,
        args: &Value,
        cx: &mut Context<Self>,
    ) -> Value {
        let Some(vault) = self.vault_runtime.as_mut() else {
            return json!({"ok":false,"error":"Vault is unavailable."});
        };
        let reply = match vault.edit_agent_group(name, args) {
            Ok(v) if v["ok"] == true => v,
            Ok(v) => return v,
            Err(_) => {
                return json!({"ok":false,"error":"The Vault group change could not be saved."})
            }
        };
        if let Some(warning) = reply["warning"].as_str() {
            crate::chrome::overlays::toast_warning(warning.to_string(), None);
        }
        let old = normalize_group_target_path(args["path"].as_str().unwrap_or_default());
        let next = reply["group"]["path"].as_str();
        let rows = &mut self.vault_subpages.snippets;
        for s in &vault.payload().snippets {
            if let Some((_, original)) = rows.target_original.as_mut().filter(|(id, _)| id == &s.id)
            {
                original.target_groups.clone_from(&s.target_groups);
                if let Some(groups) = rows
                    .item_options
                    .get_mut(&s.id)
                    .and_then(|o| o.target_groups.as_mut())
                {
                    *groups = groups
                        .iter()
                        .filter_map(|g| rewrite(g, &old, next))
                        .collect();
                }
            } else if let Some(opts) = rows.item_options.get_mut(&s.id) {
                opts.target_groups.clone_from(&s.target_groups);
            }
        }
        self.vault_selected_group_path = self
            .vault_selected_group_path
            .as_deref()
            .and_then(|s| rewrite(s, &old, next));
        self.vault_tree_expanded_paths = self
            .vault_tree_expanded_paths
            .iter()
            .filter_map(|s| rewrite(s, &old, next))
            .collect();
        self.refresh_named_rows();
        self.refresh_forward_hosts();
        self.refresh_fresh_shell_hosts();
        self.sync_script_library();
        cx.notify();
        reply
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn catty_groups_commit_current_tree_and_scopes_before_refreshing_rows() {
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
        "vault_groups_create",
        json!({"path":" Ops ","defaults":{"username":"test","startupCommand":"private","directProxy":true}}),
    );
    assert_eq!(
        created["group"],
        json!({"path":"Ops","username":"test","directProxy":true}),
        "{created}"
    );
    let listed = call(&mut ui, "vault_groups_list", json!({}));
    assert_eq!(listed["groups"][0]["defaults"], created["group"]);
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            assert!(s.groups.iter().any(|g| g.path == "Ops"));
            s.vault_selected_group_path = Some("Ops/West".into());
            s.vault_tree_expanded_paths.insert("Ops".into());
            let mut other = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
            let mut p = other.payload().clone();
            p.custom_groups.push("Ops/West".into());
            p.hosts.push(netcatty_domain::models::Host {
                id: "host".into(),
                hostname: "test.invalid".into(),
                label: "saved".into(),
                group: Some("Ops/West".into()),
                ..Default::default()
            });
            p.snippets[0].target_groups = Some(vec!["Ops/West".into()]);
            other.replace_payload(p).unwrap();
        })
    });
    let bad = call(
        &mut ui,
        "vault_groups_update",
        json!({"path":"Ops","newPath":"Bad","defaults":{"jumpHostIds":["host"]}}),
    );
    assert_eq!(bad["ok"], false, "{bad}");
    let changed = call(
        &mut ui,
        "vault_groups_update",
        json!({"path":"Ops","newPath":"Live"}),
    );
    assert_eq!(changed["group"]["path"], "Live", "{changed}");
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            assert_eq!(s.vault_selected_group_path.as_deref(), Some("Live/West"));
            assert!(s.vault_tree_expanded_paths.contains("Live"));
            assert!(s
                .groups
                .iter()
                .any(|g| g.path == "Live/West" && g.hosts.len() == 1));
            let v = s.vault_runtime.as_mut().unwrap();
            v.sync_from_ui_subpages(&s.vault_subpages).unwrap();
            let disk = v.reopen().unwrap();
            assert_eq!(
                disk.payload().snippets[0].target_groups,
                Some(vec!["Live/West".into()])
            );
            assert_eq!(
                disk.payload().group_configs[0].startup_command.as_deref(),
                Some("private")
            );
        })
    });
    let removed = call(&mut ui, "vault_groups_delete", json!({"path":"Live"}));
    assert_eq!(removed["deletedHosts"], false, "{removed}");
    ui.read(|cx| {
        let s = shell.read(cx);
        assert!(s.vault_selected_group_path.is_none());
        assert_eq!(s.ungrouped_hosts.len(), 1);
        let disk = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        assert!(disk.payload().hosts[0].group.is_none());
        assert_eq!(disk.payload().snippets[0].target_groups, Some(vec![]));
    });
}
