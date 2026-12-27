use super::*;
use netcatty_terminal::compose_snippets::Library;

#[::core::prelude::v1::test]
fn snippet_draft_variables_share_cached_values_accept_empty_defaults_and_confirm_on_enter() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = arrange(dir.path());
    // Keep the visible target snapshot but remove the destination from the
    // launch catalog. The test must never attempt a real connection.
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.hosts.clear();
            data.snippets[0].command =
                "show {{service:fallback}} {{suffix:}} {{required}} {{.Name}}".into();
            vault.replace_payload(data).unwrap();
            s.vault_subpages.snippets = vault.to_ui_subpages().snippets;
            cx.global_mut::<Library>()
                .remember(
                    "logs",
                    [
                        ("service".into(), "cached".into()),
                        ("unrelated".into(), "old".into()),
                    ]
                    .into(),
                )
                .unwrap();
            cx.notify();
        });
        w.render_frame(cx);
    });
    let open = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_vault_snippets_action(&SnippetsAction::RunItem("logs".into()), w, cx);
            });
            w.render_frame(cx);
            w.render_frame(cx);
        });
    };
    open(&mut ui);
    assert!(ui.debug_bounds("snippet-run-target-count-1").is_some());
    assert!(ui.debug_bounds("snippet-run-var-suffix").is_some());
    assert!(ui.debug_bounds("snippet-run-var-.Name").is_none());
    ui.update(|_, cx| {
        let values = &shell.read(cx).vault_subpages.snippets.run_var_values;
        assert_eq!(values["service"], "cached");
        assert_eq!(values.len(), 3);
    });
    type_in(&mut ui, "snippet-run-var-service", "discarded");
    click(&mut ui, "snippets-run-cancel");
    open(&mut ui);
    ui.simulate_keystrokes("enter");
    assert!(ui.read(|cx| shell
        .read(cx)
        .vault_subpages
        .snippets
        .last_run_notice
        .is_none()));
    type_in(&mut ui, "snippet-run-var-required", "api");
    ui.simulate_keystrokes("shift-enter");
    assert!(ui.read(|cx| !cx.global::<Library>().variables["logs"].contains_key("required")));
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    ui.update(|_, cx| {
        let s = shell.read(cx);
        assert_eq!(s.active_tab_id, VAULT_TAB_ID);
        assert_eq!(
            s.vault_subpages.snippets.last_run_notice.as_deref(),
            Some("Select at least one target host before running this snippet.")
        );
        let values = &cx.global::<Library>().variables["logs"];
        assert_eq!(values["service"], "cached");
        assert_eq!(values["unrelated"], "old");
        assert_eq!(values["required"], "api");
        assert_eq!(values["suffix"], "");
    });
    let settings = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    assert_eq!(
        settings.settings().extras["netcatty_snippet_var_values_v1"]["logs"]["required"],
        "api"
    );
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
#[ignore = "requires a disposable Electron profile"]
fn desktop_preferences_reach_startup_and_snippet_dialog() {
    let dir = tempfile::tempdir().unwrap();
    let profile = tempfile::tempdir().unwrap();
    let _guard = crate::runtime::vault_runtime::desktop_preferences_fixture(profile.path(), dir.path());
    for _ in 0..2 {
        let (_app, shell, mut ui) = offline_window(dir.path());
        ui.simulate_resize(size(px(1250.), px(900.)));
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                // An expired cache alone would normally trigger a network check.
                assert!(!s.prepare_startup_check("1.0.0", 1_710_010_000_123, cx));
                s.set_active_tab_id(VAULT_TAB_ID.into());
                s.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Scripts), w, cx);
                s.handle_vault_snippets_action(&SnippetsAction::RunItem("deploy".into()), w, cx);
            });
            w.render_frame(cx);
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("snippet-run-var-env").is_some());
        ui.update(|_, cx| {
            let values = &shell.read(cx).vault_subpages.snippets.run_var_values;
            assert_eq!(values["env"], "本机测试");
            assert_eq!(values["branch"], "");
            assert_eq!(values["target"], "  lab  ");
        });
        type_in(&mut ui, "snippet-run-var-env", "discarded");
        click(&mut ui, "snippets-run-cancel");
    }
}
