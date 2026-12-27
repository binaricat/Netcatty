use super::*;
use crate::shell::ui_test_support::{click, offline_window};
use gpui_kit::{*, test::TestWindowExt};
use netcatty_domain::models::Host;

#[::core::prelude::v1::test]
fn tree_keeps_manual_collapse_until_the_effective_host_filter_changes() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.hosts = vec![Host {
                id: "target".into(),
                label: "Target".into(),
                hostname: "target.invalid".into(),
                group: Some("Ops/West".into()),
                ..Default::default()
            }];
            data.custom_groups = vec!["Empty".into()];
            vault.replace_payload(data).unwrap();
            s.groups = vault.to_ui_host_groups();
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::Tree), w, cx);
        });
    });
    let search = |ui: &mut VisualTestContext, value: &'static str| {
        ui.update(|w, cx| {
            let field = shell.read(cx).vault_search_input.clone();
            field.update(cx, |i, cx| i.set_value(value, w, cx));
            w.render_frame(cx);
        });
    };
    search(&mut ui, "tar");
    assert!(ui.debug_bounds("vault-tree-host-target").is_some());
    click(&mut ui, "vault-tree-group-Ops");
    for text in ["tar ", "  tar", "\u{feff}tar\u{a0}"] {
        search(&mut ui, text);
        assert!(ui.debug_bounds("vault-tree-group-Ops").is_some());
        assert!(ui.debug_bounds("vault-tree-host-target").is_none(), "{text:?}");
    }
    search(&mut ui, "target");
    assert!(ui.debug_bounds("vault-tree-host-target").is_some());
    assert!(ui.debug_bounds("vault-tree-group-Empty").is_none());
    search(&mut ui, "\u{feff}");
    assert!(ui.debug_bounds("vault-tree-group-Empty").is_some());
    assert!(ui.debug_bounds("vault-tree-host-target").is_none());
    ui.read(|cx| assert!(shell.read(cx).vault_tree_filter.is_none()));
    app.quit();
}
