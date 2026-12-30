use super::super::ui_test_support::{click, drag, menu, offline_window};
use super::*;
use crate::chrome::vault::{keychain::KeychainAside, proxies::ProxiesAction as P};
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn generated_key_group_and_size_dropdowns_follow_algorithm_and_cancel() {
    let temp = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(temp.path());
    click(&mut ui, "vault-nav-keys");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(
                VaultAction::Subpage(VaultSubpageAction::Keychain(KeychainAction::OpenAside(
                    KeychainAside::Generate,
                ))),
                w,
                cx,
            )
        });
        w.render_frame(cx);
    });
    let algo_field = ui.debug_bounds("gen-algo").unwrap();
    let save = ui.debug_bounds("keychain-confirm-generate").unwrap();
    let remember = ui.debug_bounds("gen-save-passphrase").unwrap();
    assert_eq!(remember.size, gpui_kit::size(px(44.), px(24.)));
    assert_eq!(save.top() - remember.bottom(), px(20.));
    assert_eq!(remember.top() - algo_field.bottom(), px(100.));
    let eye = ui.debug_bounds("keychain-toggle-passphrase").unwrap();
    assert_eq!(eye.size, gpui_kit::size(px(32.), px(32.)));
    assert_eq!(eye.right(), algo_field.right() - px(4.));
    let input = ui.update(|w, cx| {
        let rev = shell.read(cx).vault_subpages.keychain.form_rev;
        let key = format!("vault.keychain.form.{rev}.gen.pass");
        UiInputRegistry::set_value(&key, "temporary draft", w, cx);
        UiInputRegistry::input(w.window_handle().window_id(), &key, cx).unwrap()
    });
    for expected in [false, true] {
        click(&mut ui, "keychain-toggle-passphrase");
        ui.read(|cx| {
            assert_eq!(input.read(cx).context_menu_capabilities().is_masked(), expected);
            assert_eq!(input.read(cx).value().as_ref(), "temporary draft");
        });
    }
    click(&mut ui, "gen-algo");
    ui.simulate_keystrokes("r enter");
    ui.run_until_parked();
    assert_eq!(ui.read(|cx| shell.read(cx).vault_subpages.keychain.generate_algo), "RSA");
    click(&mut ui, "gen-size");
    ui.simulate_keystrokes("2 enter");
    ui.run_until_parked();
    assert_eq!(ui.read(|cx| shell.read(cx).vault_subpages.keychain.generate_key_size), Some(2048));
    click(&mut ui, "gen-algo");
    ui.simulate_keystrokes("home enter");
    ui.run_until_parked();
    for (item, algo, size) in [
        ("gen-algo-list-option-2", "RSA", Some(4096)),
        ("gen-algo-list-option-1", "ECDSA", Some(256)),
        ("gen-algo-list-option-3", "ED25519-SK", None),
        ("gen-algo-list-option-4", "ECDSA-SK", None),
        ("gen-algo-list-option-0", "ED25519", None),
    ] {
        click(&mut ui, "gen-algo");
        click(&mut ui, item);
        ui.read(|cx| {
            let k = &shell.read(cx).vault_subpages.keychain;
            assert_eq!(k.generate_algo, algo);
            assert_eq!(k.generate_key_size, size);
        });
        assert_eq!(ui.debug_bounds("gen-size").is_some(), size.is_some());
        if size.is_some() {
            click(&mut ui, "gen-size");
            click(&mut ui, "gen-size-list-option-1");
            let bits = ui.read(|cx| shell.read(cx).vault_subpages.keychain.generate_key_size);
            assert_eq!(bits, Some(if algo == "RSA" { 2048 } else { 384 }));
            click(&mut ui, "gen-algo");
            click(&mut ui, item);
            assert!(ui.debug_bounds(item).is_none());
            assert_eq!(ui.read(|cx| shell.read(cx).vault_subpages.keychain.generate_key_size), bits);
            click(&mut ui, "gen-algo");
            ui.simulate_keystrokes("enter");
            ui.run_until_parked();
            assert_eq!(ui.read(|cx| shell.read(cx).vault_subpages.keychain.generate_key_size), bits);
        }
    }
    click(&mut ui, "keychain-aside-close");
    assert!(ui.read(|cx| shell
        .read(cx)
        .vault_runtime
        .as_ref()
        .unwrap()
        .payload()
        .keys
        .is_empty()));
}

#[::core::prelude::v1::test]
fn proxy_order_persists_and_default_is_retained_until_confirmed_delete() {
    let temp = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(temp.path());
    let reopen = || VaultRuntime::open_in_dir(temp.path().into(), true).unwrap();
    ui.update(|w,cx|shell.update(cx,|s,cx|{
        let vault=s.vault_runtime.as_mut().unwrap();
        let mut payload=vault.payload().clone();
        payload.proxy_profiles=serde_json::from_value(serde_json::json!([
            {"id":"p","label":"Alpha","createdAt":1,"order":2000,"config":{"type":"http","host":"proxy.invalid","port":8080}},
            {"id":"q","label":"Beta","createdAt":2,"order":1000,"config":{"type":"socks5","host":"test.invalid","port":1080}}
        ])).unwrap();
        payload.group_configs.push(serde_json::from_value(serde_json::json!({"path":"Lab","proxyProfileId":"p"})).unwrap());
        payload.hosts.push(netcatty_domain::models::Host{id:"h".into(),label:"Host".into(),hostname:"demo.invalid".into(),proxy_profile_id:Some("p".into()),..Default::default()});
        payload.identities.push(serde_json::from_value(serde_json::json!({"id":"i","label":"Demo","username":"user","authMethod":"password","created":1})).unwrap());
        vault.replace_payload(payload).unwrap();
        s.vault_subpages.proxies=vault.proxy_state();
        s.vault_subpages.proxies.list_mode=true;
        s.refresh_named_rows();
        s.handle_vault_action(VaultAction::Subpage(VaultSubpageAction::Proxies(P::SetGlobalDefault("p".into()))),w,cx);
    }));
    click(&mut ui, "vault-nav-proxies");
    assert!(
        ui.debug_bounds("proxy-row-q").unwrap().top()
            < ui.debug_bounds("proxy-row-p").unwrap().top()
    );
    drag(&mut ui, "proxy-row-p", "proxy-row-q", Some(false));
    let check = reopen();
    let saved = &check.payload().proxy_profiles;
    assert_eq!(saved[0].id, "p");
    assert_eq!(saved[0].order, Some(1000));
    assert_eq!(saved[1].order, Some(2000));
    click(&mut ui, "proxy-row-p");
    assert!(ui.debug_bounds("proxies-aside-global-default").is_none());
    let prefix = ui.update(|w, cx| {
        let rev = shell.read(cx).vault_subpages.proxies.form_rev;
        let prefix = format!("vault.proxies.form.{rev}.");
        UiInputRegistry::set_value(&format!("{prefix}pass"), "fixture-only", w, cx);
        prefix
    });
    click(&mut ui, "proxy-identity-select");
    click(&mut ui, "proxy-identity-select-list-option-0");
    ui.update(|w, cx| {
        assert!(UiInputRegistry::value(w.window_handle().window_id(), &format!("{prefix}pass"), cx) == "fixture-only");
    });
    click(&mut ui, "proxy-identity-select");
    ui.simulate_keystrokes("d e enter");
    assert_eq!(ui.read(|cx| shell.read(cx).vault_subpages.proxies.draft_identity_id.clone()).as_deref(), Some("i"));
    click(&mut ui, "proxy-identity-select");
    click(&mut ui, "proxy-identity-select-list-option-0");
    ui.update(|w, cx| {
        assert_eq!(
            UiInputRegistry::value(w.window_handle().window_id(), &format!("{prefix}pass"), cx),
            ""
        );
        UiInputRegistry::set_value(&format!("{prefix}pass"), "fixture-only", w, cx);
    });
    click(&mut ui, "proxies-kind-select");
    click(&mut ui, "proxies-kind-select-list-option-2");
    click(&mut ui, "proxies-kind-select");
    click(&mut ui, "proxies-kind-select-list-option-0");
    ui.update(|w, cx| {
        assert_eq!(
            UiInputRegistry::value(w.window_handle().window_id(), &format!("{prefix}pass"), cx),
            ""
        )
    });
    click(&mut ui, "proxies-aside-save");
    assert_eq!(
        ui.read(|cx| shell
            .read(cx)
            .effective_default_proxy_profile_id()
            .map(str::to_owned))
            .as_deref(),
        Some("p")
    );
    for confirm in [false, true] {
        menu(&mut ui, "proxy-row-p");
        click(&mut ui, "proxy-ctx-delete");
        click(
            &mut ui,
            if confirm {
                "proxies-delete-confirm-confirm"
            } else {
                "proxies-delete-confirm-cancel"
            },
        );
        let expected = (!confirm).then_some("p");
        let reopened = reopen();
        let data = reopened.payload();
        assert_eq!(data.hosts[0].proxy_profile_id.as_deref(), expected);
        assert_eq!(data.group_configs[0].proxy_profile_id.as_deref(), expected);
        assert_eq!(
            data.settings
                .as_ref()
                .unwrap()
                .default_proxy_profile_id
                .as_deref(),
            expected
        );
        assert_eq!(
            ui.read(|cx| shell
                .read(cx)
                .effective_default_proxy_profile_id()
                .map(str::to_owned))
                .as_deref(),
            expected
        );
    }
}

#[::core::prelude::v1::test]
fn vault_view_menu_opens_without_switching_and_persists_selection() {
    let temp = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(temp.path());
    for (nav, button, list, grid, setting) in [
        (
            "vault-nav-proxies",
            "proxies-view-mode",
            "proxies-view-mode-list",
            "proxies-view-mode-grid",
            "netcatty_proxies_view_mode_v1",
        ),
        (
            "vault-nav-keys",
            "keychain-view-mode",
            "keychain-view-mode-list",
            "keychain-view-mode-grid",
            "netcatty_keychain_view_mode_v1",
        ),
    ] {
        click(&mut ui, nav);
        let mode = |ui: &mut VisualTestContext| {
            ui.read(|cx| {
                let s = shell.read(cx);
                if nav == "vault-nav-proxies" {
                    s.vault_subpages.proxies.list_mode
                } else {
                    s.vault_subpages.keychain.list_mode
                }
            })
        };
        assert!(!mode(&mut ui));
        click(&mut ui, button);
        assert!(!mode(&mut ui));
        let trigger = ui.debug_bounds(button).unwrap();
        let first = ui.debug_bounds(grid).unwrap();
        let second = ui.debug_bounds(list).unwrap();
        assert_eq!(first.top(), trigger.bottom() + px(9.));
        assert_eq!(first.bottom(), second.top());
        assert_eq!(second.right(), trigger.right() - px(5.));
        click(&mut ui, grid);
        assert!(!mode(&mut ui));
        click(&mut ui, button);
        click(&mut ui, list);
        assert!(mode(&mut ui));
        ui.read(|cx| {
            let cfg = shell.read(cx).settings_runtime.as_ref().unwrap().settings();
            assert_eq!(cfg.extras[setting], "list");
        });
    }
}

#[::core::prelude::v1::test]
fn proxy_default_open_settings_updates_choices_and_never_displays_stale_ids() {
    use crate::chrome::settings::SettingsWindowView;
    use crate::shell::ui_test_support::scroll_click;
    let dir = tempfile::tempdir().unwrap();
    SettingsRuntime::open_in_dir(dir.path().into())
        .unwrap()
        .update_settings(|s| {
            s.default_proxy_profile_id = Some("deleted-before-import".into());
        })
        .unwrap();
    let (app, shell, mut main) = offline_window(dir.path());
    let (handle, view) = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        let handle = shell.read(cx).settings_window(cx).unwrap();
        let view = handle
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<SettingsWindowView>()
                    .unwrap()
            })
            .unwrap();
        (handle, view)
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| {
        assert_eq!(view.read(cx).displayed_default_proxy(), "");
        w.render_frame(cx);
    });
    click(&mut settings, "settings-tab-terminal");
    main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            for action in [
                P::OpenCreate,
                P::SaveDraftWith {
                    name: "Shared".into(),
                    host: "proxy.invalid".into(),
                    port: "8080".into(),
                    username: String::new(),
                    password: String::new(),
                    command: String::new(),
                    is_global_default: false,
                },
            ] {
                s.handle_vault_action(
                    VaultAction::Subpage(VaultSubpageAction::Proxies(action)),
                    w,
                    cx,
                );
            }
        })
    });
    settings.run_until_parked();
    let id = settings.read(|cx| {
        let choices = &view.read(cx).proxy_choices;
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].1, "Shared");
        choices[0].0.clone()
    });
    main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(
                VaultAction::Subpage(VaultSubpageAction::Proxies(P::SetGlobalDefault(id.clone()))),
                w,
                cx,
            );
        })
    });
    settings.run_until_parked();
    settings.read(|cx| assert_eq!(view.read(cx).displayed_default_proxy(), id));
    scroll_click(&mut settings, "term-default-proxy-profile");
    click(&mut settings, "term-default-proxy-profile-popover-option-0");
    assert!(SettingsRuntime::open_in_dir(dir.path().into())
        .unwrap()
        .settings()
        .default_proxy_profile_id
        .is_none());
    main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.last_settings_mtime = None;
            s.sync_settings_from_disk(cx);
            assert!(s.effective_default_proxy_profile_id().is_none());
            s.handle_vault_action(
                VaultAction::Subpage(VaultSubpageAction::Proxies(P::Delete(id))),
                w,
                cx,
            );
        })
    });
    settings.run_until_parked();
    settings.read(|cx| assert!(view.read(cx).proxy_choices.is_empty()));
}

#[::core::prelude::v1::test]
fn explicit_new_key_preserves_distinct_labels_material_and_secrets_after_reopening() {
    let temp = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(temp.path());
    ui.simulate_resize(gpui_kit::size(px(1250.), px(1150.)));
    let file = temp.path().join("selected.pem");
    click(&mut ui, "vault-nav-keys");
    let rows = [
        ("Original", "synthetic-a", Some("fixture-only-a")),
        ("Rotated", "synthetic-b", Some("fixture-only-b")),
        ("Same material", "synthetic-b", None),
    ];
    for (index, (name, material, secret)) in rows.iter().copied().enumerate() {
        std::fs::write(&file, material).unwrap();
        click(&mut ui, "keychain-import-btn");
        ui.update(|w, cx| {
            let rev = shell.read(cx).vault_subpages.keychain.form_rev;
            let prefix = format!("vault.keychain.form.{rev}.imp.");
            UiInputRegistry::set_value(&format!("{prefix}label"), name, w, cx);
            if let Some(value) = secret {
                UiInputRegistry::set_value(&format!("{prefix}pass"), value, w, cx);
            }
            w.render_frame(cx);
        });
        if index == 2 {
            click(&mut ui, "keychain-import-advanced");
            ui.update(|w, cx| {
                let rev = shell.read(cx).vault_subpages.keychain.form_rev;
                let field = format!("vault.keychain.form.{rev}.imp.path");
                UiInputRegistry::set_value(&field, "manual.pem", w, cx);
                w.render_frame(cx);
            });
            click(&mut ui, "keychain-import-advanced");
        }
        if secret.is_some() {
            click(&mut ui, "import-save-passphrase");
        }
        super::super::ui_test_support::scroll_click(&mut ui, "keychain-import-from-file");
        app.simulate_path_prompt_response(|_| Some(vec![file.clone()]));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if index == 2 {
            // File selection must preserve the hidden manual draft. Reopen
            // Advanced to explicitly include that path in the saved key.
            click(&mut ui, "keychain-import-advanced");
            ui.update(|w, cx| {
                let rev = shell.read(cx).vault_subpages.keychain.form_rev;
                let field = format!("vault.keychain.form.{rev}.imp.path");
                assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), &field, cx), "manual.pem");
            });
        }
        click(&mut ui, "keychain-confirm-import");
        ui.read(|cx| {
            let page = &shell.read(cx).vault_subpages.keychain;
            assert!(page.aside.is_none());
            assert_eq!(page.keys.len(), index + 1);
        });
    }
    // Reopen the disk snapshot with this window's isolated secret store.
    let vault = ui.read(|cx| shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap());
    let mut ids = std::collections::HashSet::new();
    for (name, material, secret) in rows {
        let key = vault.payload().keys.iter().find(|k| k.label == name).unwrap();
        assert!(ids.insert(&key.id));
        assert_eq!(key.private_key, material);
        assert_eq!(key.file_path.as_deref(), (name == "Same material").then_some("manual.pem"));
        assert!(key.passphrase.is_none());
        assert_eq!(key.save_passphrase, Some(secret.is_some()));
        let stored = vault.load_secret(&format!("key:{}:passphrase", key.id)).unwrap();
        assert_eq!(stored.as_deref(), secret);
    }
    assert!(!std::fs::read_to_string(temp.path().join("vault.json")).unwrap().contains("fixture-only-"));
}

#[::core::prelude::v1::test]
fn proxy_failed_move_copy_delete_preserve_visible_order_default_and_pending_confirmation() {
    let temp = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(temp.path());
    let dispatch = |ui: &mut VisualTestContext, action| {
        ui.update(|w, cx| shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::Subpage(VaultSubpageAction::Proxies(action)), w, cx);
        }));
    };
    ui.update(|_, cx| shell.update(cx, |s, _| {
        let vault = s.vault_runtime.as_mut().unwrap();
        let mut payload = vault.payload().clone();
        payload.proxy_profiles = serde_json::from_value(serde_json::json!([
            {"id":"a","label":"Alpha","createdAt":1,"order":1000,"origin":"saved",
             "config":{"type":"http","host":"proxy.invalid","port":8080,"vendor":true}},
            {"id":"b","label":"Beta","createdAt":2,"order":2000,
             "config":{"type":"socks5","host":"test.invalid","port":1080}}
        ])).unwrap();
        vault.replace_payload(payload).unwrap();
        s.vault_subpages.proxies = vault.proxy_state();
        s.vault_subpages.proxies.profile_passwords.insert("a".into(), " fixture ".into());
    }));
    dispatch(&mut ui, P::SetGlobalDefault("a".into()));
    let lock = temp.path().join("vault.lock");
    let held = temp.path().join("held");
    std::fs::rename(&lock, &held).unwrap();
    std::fs::create_dir(&lock).unwrap();
    let duplicate = P::Duplicate { id: "a".into(), copy_name: "Alpha Copy".into() };
    for action in [
        P::Move { source: "b".into(), target: "a".into(), after: false },
        duplicate.clone(),
        P::RequestDelete("a".into()),
        P::ConfirmPendingDelete,
    ] {
        dispatch(&mut ui, action);
        ui.read(|cx| {
            let s = shell.read(cx);
            let page = &s.vault_subpages.proxies;
            assert_eq!(page.profiles.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
            assert!(page.profiles[0].is_global_default && !page.manual_order);
            assert_eq!(s.effective_default_proxy_profile_id(), Some("a"));
            assert_eq!(page.profile_passwords.len(), 1);
        });
    }
    assert!(ui.read(|cx| shell.read(cx).vault_subpages.proxies.pending_delete.is_some()));
    std::fs::remove_dir(&lock).unwrap();
    std::fs::rename(&held, &lock).unwrap();
    dispatch(&mut ui, P::CancelDelete);
    dispatch(&mut ui, duplicate);
    ui.read(|cx| {
        let s = shell.read(cx);
        let page = &s.vault_subpages.proxies;
        let vault = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        let rows = vault.proxy_state();
        assert!(rows.profiles.iter().map(|p| &p.id).eq(page.profiles.iter().map(|p| &p.id)));
        assert_eq!(rows.profiles[1].name, "Alpha Copy");
        assert!(!rows.profiles[1].is_global_default);
        let profiles = &vault.payload().proxy_profiles;
        let copy = profiles.iter().find(|p| p.label == "Alpha Copy").unwrap();
        let source = profiles.iter().find(|p| p.id == "a").unwrap();
        assert_ne!(copy.id, source.id);
        assert_eq!(copy.order, source.order);
        assert_eq!(copy.extras["origin"], "saved");
        assert_eq!(copy.config.extras["vendor"], true);
        assert_ne!(copy.config.extras["gpuiPasswordRef"], source.config.extras["gpuiPasswordRef"]);
        assert_eq!(vault.proxy_profile_password(copy).unwrap().as_deref(), Some(" fixture "));
    });
    dispatch(&mut ui, P::RequestDelete("a".into()));
    dispatch(&mut ui, P::ConfirmPendingDelete);
    ui.read(|cx| {
        let s = shell.read(cx);
        let vault = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        assert_eq!(s.effective_default_proxy_profile_id(), None);
        assert_eq!(vault.payload().proxy_profiles.len(), 2);
        let copy = vault.payload().proxy_profiles.iter().find(|p| p.label == "Alpha Copy").unwrap();
        assert_eq!(vault.proxy_profile_password(copy).unwrap().as_deref(), Some(" fixture "));
    });
}

#[::core::prelude::v1::test]
fn vault_new_key_menu_tracks_the_split_button_and_opens_generate() {
    let temp = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(temp.path());
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "keychain-new-key-chevron");
    let main = ui.debug_bounds("keychain-import-btn").unwrap();
    let row = ui.debug_bounds("keychain-menu-generate").unwrap();
    assert_eq!(row.left(), main.left() + px(5.));
    assert_eq!(row.top(), main.bottom() + px(9.));
    assert_eq!(row.size, gpui_kit::size(px(166.), px(40.)));
    click(&mut ui, "keychain-menu-generate");
    assert!(ui.debug_bounds("keychain-menu-generate").is_none());
    assert_eq!(ui.read(|cx| shell.read(cx).vault_subpages.keychain.aside), Some(KeychainAside::Generate));
}
