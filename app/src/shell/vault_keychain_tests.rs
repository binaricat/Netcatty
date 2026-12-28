use super::*;
use crate::shell::ui_test_support::{click, drag, offline_window, offline_window_with_vault};
use gpui_kit::test::TestWindowExt;

fn fixture(dir: &std::path::Path) {
    let mut v = VaultRuntime::open_in_dir(dir.into(), true).unwrap();
    let mut p = v.payload().clone();
    p.keys=serde_json::from_value(serde_json::json!([
        {"id":"second","label":"Équipe","type":"RSA","privateKey":"","publicKey":"synthetic-public","source":"imported","category":"key","created":1,"keySize":4096,"order":3000},
        {"id":"first","label":"Équipe","type":"RSA","privateKey":"","source":"imported","category":"key","created":2,"keySize":2048,"order":1000},
        {"id":"certificate","label":"Office","type":"RSA","privateKey":"","certificate":"synthetic-certificate","publicKey":"synthetic-ca-public","source":"imported","category":"certificate","created":3,"order":2000}
    ])).unwrap();
    p.identities=serde_json::from_value(serde_json::json!([
        {"id":"two","label":"Lab","username":"Éva","authMethod":"password","created":4,"order":2000},
        {"id":"one","label":"Other","username":"test","authMethod":"password","created":5,"order":1000}
    ])).unwrap();
    v.replace_payload(p).unwrap();
}
fn frame(ui: &mut VisualTestContext) {
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}
#[::core::prelude::v1::test]
fn vault_keychain_reorder_and_unicode_search_respect_distinct_sections() {
    let root = tempfile::tempdir().unwrap();
    fixture(root.path());
    let (app, _shell, mut ui) = offline_window(root.path());
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "keychain-view-mode");
    click(&mut ui, "keychain-view-mode-list");
    let y = |u: &mut VisualTestContext, id| u.debug_bounds(id).unwrap().origin.y;
    assert!(y(&mut ui, "kc-key-first") < y(&mut ui, "kc-key-certificate"));
    assert!(y(&mut ui, "kc-key-certificate") < y(&mut ui, "kc-key-second"));
    drag(&mut ui, "kc-key-second", "kc-key-first", Some(false));
    drag(&mut ui, "kc-identity-one", "kc-identity-two", Some(true));
    drag(&mut ui, "kc-identity-two", "kc-key-certificate", Some(true));
    assert!(y(&mut ui, "kc-key-second") < y(&mut ui, "kc-key-first"));
    assert!(y(&mut ui, "kc-identity-two") < y(&mut ui, "kc-identity-one"));
    click(&mut ui, "keychain-search-filter");
    ui.simulate_input(" \u{feff} ");
    frame(&mut ui);
    assert!(ui.debug_bounds("kc-key-certificate").is_some());
    assert!(ui.debug_bounds("kc-identity-one").is_some());
    ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
    ui.simulate_input("é");
    frame(&mut ui);
    assert!(ui.debug_bounds("kc-identity-one").is_none());
    assert!(ui.debug_bounds("kc-identity-two").is_some());
    assert!(ui.debug_bounds("kc-key-certificate").is_none());
    drag(&mut ui, "kc-key-second", "kc-key-first", Some(true));
    click(&mut ui, "keychain-search-filter");
    let select_all = if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" };
    ui.simulate_keystrokes(select_all);
    ui.simulate_input("ca-public");
    frame(&mut ui);
    assert!(ui.debug_bounds("kc-key-certificate").is_some());
    assert!(ui.debug_bounds("kc-key-first").is_none());
    ui.simulate_keystrokes(select_all);
    ui.simulate_input("not-found");
    frame(&mut ui);
    assert!(ui.debug_bounds("keychain-no-results").is_some());
    let v = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let p = v.payload();
    assert_eq!(
        p.keys.iter().map(|k| k.id.as_str()).collect::<Vec<_>>(),
        ["second", "first", "certificate"]
    );
    assert_eq!(p.identities[0].id, "two");
    app.quit();
}

#[::core::prelude::v1::test]
fn vault_keychain_searches_key_size_and_saves_exact_link_then_chooses_certificate() {
    let root = tempfile::tempdir().unwrap();
    fixture(root.path());
    // Editing an ordinary key can attach a certificate without changing its category.
    {
        let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
        let mut payload = vault.payload().clone();
        let key = payload.keys.iter_mut().find(|k| k.id == "certificate").unwrap();
        key.category = netcatty_domain::models::KeyCategory::Key;
        vault.replace_payload(payload).unwrap();
    }
    let (app, shell, mut ui) = offline_window(root.path());
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "kc-identity-two");
    ui.read(|cx| {
        let page = &shell.read(cx).vault_subpages.keychain;
        let key = page.keys.iter().find(|key| key.id == "second").unwrap();
        assert_eq!(key.key_type, "RSA");
        assert_eq!(page.key_sizes.get(&key.id), Some(&4096));
    });
    ui.update(|w, cx| {
        let rev = shell.read(cx).vault_subpages.keychain.form_rev;
        let prefix = format!("vault.keychain.form.{rev}.ident.");
        UiInputRegistry::set_value(&format!("{prefix}pass"), " fixture password ", w, cx);
        UiInputRegistry::set_value(&format!("{prefix}domain"), " LAB ", w, cx);
        w.render_frame(cx);
    });
    let save = ui.debug_bounds("keychain-ident-save").unwrap();
    assert_eq!(save.size.height, px(44.));
    click(&mut ui, "kc-ident-add-cred-btn");
    assert_eq!(ui.debug_bounds("keychain-ident-save").unwrap(), save);
    click(&mut ui, "kc-ident-opt-key");
    assert_eq!(ui.debug_bounds("kc-ident-cancel-pick").unwrap().size.height, px(32.));
    click(&mut ui, "kc-ident-key-trigger");
    ui.simulate_input("4096");
    frame(&mut ui);
    assert!(ui.debug_bounds("kc-ident-key-opt-1").is_none());
    click(&mut ui, "kc-ident-key-opt-0");
    ui.read(|cx| {
        assert_eq!(
            shell
                .read(cx)
                .vault_subpages
                .keychain
                .draft_identity_linked_key_id
                .as_deref(),
            Some("second")
        )
    });
    click(&mut ui, "keychain-ident-save");
    let read = || {
        VaultRuntime::open_in_dir(root.path().into(), true)
            .unwrap()
            .payload()
            .identities
            .iter()
            .find(|i| i.id == "two")
            .unwrap()
            .clone()
    };
    assert_eq!(read().key_id.as_deref(), Some("second"));
    click(&mut ui, "kc-identity-two");
    assert_eq!(ui.debug_bounds("kc-ident-clear-cred").unwrap().size.height, px(24.));
    click(&mut ui, "kc-ident-clear-cred");
    click(&mut ui, "kc-ident-add-cred-btn");
    click(&mut ui, "kc-ident-opt-cert");
    click(&mut ui, "kc-ident-cert-trigger");
    assert!(ui.debug_bounds("kc-ident-cert-opt-1").is_none());
    ui.simulate_keystrokes("down enter");
    frame(&mut ui);
    click(&mut ui, "keychain-ident-save");
    assert_eq!(read().key_id.as_deref(), Some("certificate"));
    assert_eq!(read().auth_method, IdentityAuthMethod::Certificate);
    click(&mut ui, "kc-identity-two");
    assert_eq!(ui.debug_bounds("kc-ident-clear-cred").unwrap().size.height, px(24.));
    click(&mut ui, "kc-ident-clear-cred");
    click(&mut ui, "keychain-ident-save");
    let identity = read();
    assert_eq!(identity.auth_method, IdentityAuthMethod::Password);
    assert!(identity.key_id.is_none());
    assert_eq!(identity.domain.as_deref(), Some("LAB"));
    assert!(identity.password.is_none());
    let reopened = ui.read(|cx| shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap());
    assert_eq!(reopened.identity_password(&identity).unwrap().as_deref(), Some(" fixture password "));
    app.quit();
}

#[::core::prelude::v1::test]
fn vault_keychain_copy_feedback_expires_after_the_latest_copy() {
    let root = tempfile::tempdir().unwrap();
    fixture(root.path());
    let (app, shell, mut ui) = offline_window(root.path());
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "kc-key-second");
    let copied = |ui: &mut VisualTestContext| {
        ui.read(|cx| shell.read(cx).vault_subpages.keychain.copied_key_id.clone())
    };
    click(&mut ui, "keychain-actions-trigger");
    click(&mut ui, "keychain-aside-copy-key");
    assert!(ui.debug_bounds("keychain-aside-copy-key").is_none());
    let clipboard = ui.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(clipboard.as_deref(), Some("synthetic-public"));
    assert_eq!(copied(&mut ui), None, "menu copy must not change the inline button");
    for _ in 0..2 {
        click(&mut ui, "keychain-view-copy-pubkey");
        ui.cx
            .background_executor
            .advance_clock(std::time::Duration::from_millis(1200));
        frame(&mut ui);
        assert_eq!(copied(&mut ui).as_deref(), Some("second"));
    }
    ui.cx
        .background_executor
        .advance_clock(std::time::Duration::from_millis(850));
    frame(&mut ui);
    assert_eq!(copied(&mut ui), None);
    app.quit();
}

#[::core::prelude::v1::test]
fn vault_keychain_reference_path_stays_on_one_line_and_survives_edit() {
    let root = tempfile::tempdir().unwrap();
    let path = format!("/offline/{}id_ed25519", "long-directory-name/".repeat(20));
    {
        let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
        let mut payload = vault.payload().clone();
        payload.keys.push(serde_json::from_value(serde_json::json!({
            "id": "ref", "label": "Reference", "type": "ED25519", "privateKey": "",
            "filePath": path, "source": "reference", "category": "key", "created": 1
        })).unwrap());
        vault.replace_payload(payload).unwrap();
    }
    let (_app, _shell, mut ui) = offline_window(root.path());
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "kc-key-ref");
    click(&mut ui, "keychain-actions-trigger");
    click(&mut ui, "keychain-aside-edit-key");
    let row = ui.debug_bounds("keychain-reference-row").unwrap();
    let text = ui.debug_bounds("keychain-reference-path").unwrap();
    assert_eq!(text.size.height, px(16.));
    assert!(text.left() >= row.left() + px(30.));
    assert!(text.right() <= row.right() - px(8.));
    assert!(ui.debug_bounds("keychain-edit-private").is_none());
    assert!(ui.debug_bounds("keychain-edit-export").is_none());
    click(&mut ui, "keychain-edit-save");
    assert!(ui.debug_bounds("keychain-reference-row").is_none());
    let vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    assert_eq!(vault.payload().keys[0].file_path.as_deref(), Some(path.as_str()));
}

#[::core::prelude::v1::test]
fn vault_keychain_details_and_edit_use_the_full_content_width() {
    let root = tempfile::tempdir().unwrap();
    fixture(root.path());
    let (_app, _shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(gpui_kit::size(px(1250.), px(900.)));
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "kc-key-second");
    let details = ui.debug_bounds("keychain-open-export").unwrap();
    assert!(ui.debug_bounds("keychain-view-copy-pubkey").is_some());
    assert_eq!(details.size.height, px(44.));
    let key_type = ui.debug_bounds("keychain-details-type").unwrap();
    assert_eq!(key_type.size.height, px(20.));
    assert_eq!(key_type.left(), details.left());
    assert!(ui.debug_bounds("keychain-aside-edit-key").is_none());
    click(&mut ui, "keychain-actions-trigger");
    assert!(ui.debug_bounds("keychain-aside-copy-key").is_some());
    click(&mut ui, "keychain-aside-edit-key");
    assert!(ui.debug_bounds("keychain-aside-back").is_none());
    let private = ui.debug_bounds("keychain-edit-private").unwrap();
    assert_eq!(private.size.height, px(204.));
    assert_eq!(private.size.width, details.size.width);
    for id in ["keychain-edit-save", "keychain-edit-export"] {
        let button = ui.debug_bounds(id).unwrap();
        assert_eq!(button.size.height, px(44.));
        assert_eq!(button.size.width, private.size.width);
        assert_eq!(button.left(), private.left());
    }
    let start = ui.debug_bounds("keychain-edit-private-resize").unwrap().center();
    let end = start + gpui_kit::point(px(0.), px(35.));
    ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
    ui.simulate_mouse_move(end, Some(MouseButton::Left), Default::default());
    ui.simulate_mouse_up(end, MouseButton::Left, Default::default());
    frame(&mut ui);
    assert_eq!(ui.debug_bounds("keychain-edit-private").unwrap().size.height, px(239.));
    click(&mut ui, "keychain-aside-close");
    assert!(ui.debug_bounds("keychain-edit-private").is_none());
}

#[::core::prelude::v1::test]
fn vault_keychain_export_keeps_long_key_names_in_one_line() {
    let root = tempfile::tempdir().unwrap();
    fixture(root.path());
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let mut payload = vault.payload().clone();
    payload.keys.iter_mut().find(|k| k.id == "second").unwrap().label =
        "Long key name with several words ".repeat(20);
    vault.replace_payload(payload).unwrap();
    let (_app, _shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(gpui_kit::size(px(1250.), px(900.)));
    click(&mut ui, "vault-nav-keys");
    export_card(&mut ui, "kc-key-second");
    let label = ui.debug_bounds("keychain-export-label").unwrap();
    let button = ui.debug_bounds("keychain-confirm-export").unwrap();
    assert_eq!(label.size.height, px(20.));
    assert!(label.left() > button.left() && label.right() < button.right());
}

fn export_card(ui: &mut VisualTestContext, card: &'static str) {
    let pos = ui.debug_bounds(card).unwrap().center();
    ui.simulate_mouse_down(pos, MouseButton::Right, Default::default());
    ui.simulate_mouse_up(pos, MouseButton::Right, Default::default());
    frame(ui);
    click(ui, "kc-ctx-export");
    assert!(ui.debug_bounds("keychain-confirm-export").is_some());
}

#[::core::prelude::v1::test]
fn vault_keychain_pencil_and_context_edit_replace_suspended_draft() {
    let root = tempfile::tempdir().unwrap();
    fixture(root.path());
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(gpui_kit::size(px(1250.), px(1200.)));
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "kc-edit-key-second");
    for pencil in [true, false] {
        let old = ui.update(|w, cx| {
            let rev = shell.read(cx).vault_subpages.keychain.form_rev;
            let name = format!("vault.keychain.form.{rev}.edit.label");
            UiInputRegistry::set_value(&name, "Draft", w, cx);
            w.render_frame(cx);
            name
        });
        click(&mut ui, "edit-save-passphrase");
        ui.read(|cx| assert!(shell.read(cx).vault_subpages.keychain.draft_edit_save_passphrase));
        export_card(&mut ui, "kc-key-first");
        if pencil {
            click(&mut ui, "kc-edit-key-second");
        } else {
            let pos = ui.debug_bounds("kc-key-second").unwrap().center();
            ui.simulate_mouse_down(pos, MouseButton::Right, Default::default());
            ui.simulate_mouse_up(pos, MouseButton::Right, Default::default());
            frame(&mut ui);
            click(&mut ui, "kc-ctx-edit");
        }
        assert!(ui.debug_bounds("keychain-edit-private").is_some());
        ui.update(|w, cx| {
            let page = &shell.read(cx).vault_subpages.keychain;
            let owner = w.window_handle().window_id();
            assert!(page.export_history.is_empty());
            assert!(!page.draft_edit_save_passphrase);
            assert!(!UiInputRegistry::contains(owner, &old, cx));
            let (id, rev) = page.edit_origin.as_ref().unwrap();
            assert_eq!(id, "second");
            assert_eq!(*rev, page.form_rev);
            let name = format!("vault.keychain.form.{rev}.edit.label");
            assert_eq!(UiInputRegistry::value(owner, &name, cx), "Équipe");
        });
    }
}

#[::core::prelude::v1::test]
fn vault_keychain_export_back_keeps_new_forms_but_close_discards_them() {
    let root = tempfile::tempdir().unwrap();
    fixture(root.path());
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(gpui_kit::size(px(1250.), px(1150.)));
    click(&mut ui, "vault-nav-keys");
    for (button, field, save) in [
        ("keychain-import-btn", "imp.label", "keychain-confirm-import"),
        ("keychain-new-identity-btn", "ident.user", "keychain-ident-save"),
    ] {
        click(&mut ui, button);
        if field == "imp.label" {
            click(&mut ui, "import-save-passphrase");
        }
        let name = ui.update(|w, cx| {
            let rev = shell.read(cx).vault_subpages.keychain.form_rev;
            let name = format!("vault.keychain.form.{rev}.{field}");
            UiInputRegistry::set_value(&name, "Draft", w, cx);
            w.render_frame(cx);
            name
        });
        export_card(&mut ui, "kc-key-second");
        export_card(&mut ui, "kc-key-first");
        click(&mut ui, "keychain-aside-back");
        click(&mut ui, "keychain-aside-back");
        assert!(ui.debug_bounds(save).is_some());
        ui.update(|w, cx| {
            let page = &shell.read(cx).vault_subpages.keychain;
            assert_eq!(page.draft_import_save_passphrase, field == "imp.label");
            assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), &name, cx), "Draft");
        });
        export_card(&mut ui, "kc-key-second");
        click(&mut ui, "keychain-aside-close");
        ui.update(|w, cx| {
            let page = &shell.read(cx).vault_subpages.keychain;
            assert!(page.export_history.is_empty());
            assert!(!page.draft_import_save_passphrase);
            assert!(UiInputRegistry::value(w.window_handle().window_id(), &name, cx).is_empty());
        });
    }
}

#[::core::prelude::v1::test]
fn vault_keychain_card_export_returns_to_the_open_key_and_preserves_edits() {
    use crate::chrome::vault::keychain::KeychainAside;
    let root = tempfile::tempdir().unwrap();
    fixture(root.path());
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(gpui_kit::size(px(1250.), px(1050.)));
    click(&mut ui, "vault-nav-keys");
    export_card(&mut ui, "kc-key-second");
    assert!(ui.debug_bounds("keychain-aside-back").is_none());
    click(&mut ui, "keychain-export-advanced-toggle");
    export_card(&mut ui, "kc-key-first");
    assert!(ui.debug_bounds("keychain-export-script-resize").is_some());
    click(&mut ui, "keychain-aside-back");
    ui.read(|cx| {
        let page = &shell.read(cx).vault_subpages.keychain;
        let Some(KeychainAside::ExportToHost(i)) = page.aside else { panic!("expected previous export") };
        assert_eq!(page.keys[i].id, "second");
    });
    assert!(ui.debug_bounds("keychain-aside-back").is_none());
    click(&mut ui, "keychain-aside-close");
    click(&mut ui, "kc-key-first");
    export_card(&mut ui, "kc-key-second");
    click(&mut ui, "keychain-aside-back");
    ui.read(|cx| {
        let page = &shell.read(cx).vault_subpages.keychain;
        let Some(KeychainAside::ViewPublic(i)) = page.aside else { panic!("expected details") };
        assert_eq!(page.keys[i].id, "first");
    });
    click(&mut ui, "keychain-actions-trigger");
    click(&mut ui, "keychain-aside-edit-key");
    let prefix = ui.update(|w, cx| {
        let rev = shell.read(cx).vault_subpages.keychain.form_rev;
        let prefix = format!("vault.keychain.form.{rev}.edit.");
        UiInputRegistry::set_value(&format!("{prefix}label"), "Draft", w, cx);
        UiInputRegistry::set_value(&format!("{prefix}pass"), "synthetic", w, cx);
        w.render_frame(cx);
        prefix
    });
    for card in ["kc-key-first", "kc-key-second"] {
        export_card(&mut ui, card);
        export_card(&mut ui, "kc-key-second");
        click(&mut ui, "keychain-aside-back");
        assert!(ui.debug_bounds("keychain-confirm-export").is_some());
        click(&mut ui, "keychain-aside-back");
        ui.update(|w, cx| {
            let page = &shell.read(cx).vault_subpages.keychain;
            let Some(KeychainAside::Edit(i)) = page.aside else { panic!("expected editor") };
            assert_eq!(page.keys[i].id, "first");
            let owner = w.window_handle().window_id();
            assert_eq!(UiInputRegistry::value(owner, &format!("{prefix}label"), cx), "Draft");
            assert_eq!(UiInputRegistry::value(owner, &format!("{prefix}pass"), cx), "synthetic");
        });
    }
}

#[::core::prelude::v1::test]
fn vault_keychain_menu_and_export_return_to_the_originating_draft() {
    let root = tempfile::tempdir().unwrap();
    fixture(root.path());
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| crate::shell::bind_global_keybindings(cx));
    ui.simulate_resize(gpui_kit::size(px(1250.), px(900.)));
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "kc-key-first");
    click(&mut ui, "keychain-actions-trigger");
    assert!(ui.debug_bounds("keychain-aside-copy-key").is_none());
    assert!(ui.debug_bounds("keychain-aside-delete-key").is_some());
    ui.simulate_keystrokes("escape");
    frame(&mut ui);
    assert!(ui.debug_bounds("keychain-aside-delete-key").is_none());
    assert!(ui.debug_bounds("keychain-open-export").is_some());
    click(&mut ui, "keychain-actions-trigger");
    click(&mut ui, "keychain-aside-export-key");
    assert_eq!(ui.debug_bounds("keychain-confirm-export").unwrap().size.height, px(44.));
    click(&mut ui, "keychain-export-advanced-toggle");
    assert!(ui.debug_bounds("keychain-export-script-resize").is_some());
    click(&mut ui, "keychain-aside-back");
    click(&mut ui, "keychain-actions-trigger");
    click(&mut ui, "keychain-aside-edit-key");
    let label = ui.update(|w, cx| {
        let rev = shell.read(cx).vault_subpages.keychain.form_rev;
        let label = format!("vault.keychain.form.{rev}.edit.label");
        UiInputRegistry::set_value(&label, "Unsaved label", w, cx);
        w.render_frame(cx);
        label
    });
    for _ in 0..2 {
        click(&mut ui, "keychain-edit-export");
        click(&mut ui, "keychain-aside-back");
        assert!(ui.debug_bounds("keychain-edit-private").is_some());
        ui.update(|w, cx| {
            assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), &label, cx), "Unsaved label");
        });
    }
    click(&mut ui, "keychain-aside-close");
    ui.update(|w, cx| assert!(!UiInputRegistry::contains(w.window_handle().window_id(), &label, cx)));
    click(&mut ui, "kc-identity-one");
    click(&mut ui, "keychain-actions-trigger");
    assert!(ui.debug_bounds("keychain-aside-edit-key").is_none());
    click(&mut ui, "keychain-aside-delete-ident");
    assert!(ui.read(|cx| shell.read(cx).vault_subpages.keychain.pending_delete.is_some()));
    click(&mut ui, "vault-delete-confirm-cancel");
    assert!(ui.read(|cx| shell.read(cx).vault_subpages.keychain.pending_delete.is_none()));
    assert!(ui.debug_bounds("keychain-ident-save").is_some());
}

#[::core::prelude::v1::test]
fn paired_certificate_keeps_its_edit_target_after_merge_and_closes_on_removal() {
    use crate::chrome::settings::sync_overview::VaultSyncApplied;
    use crate::chrome::vault::keychain::KeychainAside;
    let root = tempfile::tempdir().unwrap();
    fixture(root.path());
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let mut data = vault.payload().clone();
    let paired = data.keys.iter_mut().find(|k| k.id == "certificate").unwrap();
    paired.private_key = "synthetic-paired".into();
    vault.replace_payload(data.clone()).unwrap();
    let (_app, shell, mut ui) = offline_window_with_vault(root.path(), vault.reopen().unwrap());
    ui.simulate_resize(gpui_kit::size(px(1250.), px(1050.)));
    click(&mut ui, "vault-nav-keys");
    let edit = |ui: &mut VisualTestContext| {
        click(ui, "kc-key-certificate");
        click(ui, "keychain-actions-trigger");
        assert!(ui.debug_bounds("keychain-aside-export-key").is_some());
        click(ui, "keychain-aside-edit-key");
        assert!(ui.debug_bounds("keychain-edit-cert-resize").is_some());
        ui.update(|w, cx| {
            let page = &shell.read(cx).vault_subpages.keychain;
            let label = format!("vault.keychain.form.{}.edit.label", page.form_rev);
            UiInputRegistry::set_value(&label, "Draft", w, cx);
            w.render_frame(cx);
            label
        })
    };
    let merge = |ui: &mut VisualTestContext| {
        ui.update(|_, cx| cx.set_global(VaultSyncApplied(root.path().into())));
        frame(ui);
    };
    let label = edit(&mut ui);
    data.keys.reverse();
    vault.replace_payload(data).unwrap();
    merge(&mut ui);
    ui.update(|w, cx| {
        let page = &shell.read(cx).vault_subpages.keychain;
        let Some(KeychainAside::Edit(index)) = page.aside else { panic!("editor closed") };
        assert_eq!(page.keys[index].id, "certificate");
        assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), &label, cx), "Draft");
    });
    click(&mut ui, "keychain-edit-save");
    let mut saved = vault.reopen().unwrap();
    let paired = saved.payload().keys.iter().find(|k| k.id == "certificate").unwrap();
    assert_eq!(paired.label, "Draft");
    assert_eq!(paired.certificate.as_deref(), Some("synthetic-certificate"));
    assert_eq!(paired.private_key, "synthetic-paired");
    assert!(saved.payload().keys.iter().filter(|k| k.id != "certificate").all(|k| k.label == "Équipe"));
    let label = edit(&mut ui);
    // A second merge changes the material, even though the record id and
    // passphrase are unchanged. The old editor must not write the old PEM back.
    let mut changed = saved.payload().clone();
    changed.keys.iter_mut().find(|k| k.id == "certificate").unwrap().private_key = "replacement".into();
    saved.replace_payload(changed).unwrap();
    merge(&mut ui);
    merge(&mut ui);
    click(&mut ui, "keychain-edit-save");
    assert!(ui.read(|cx| shell.read(cx).vault_subpages.keychain.draft_conflict));
    let latest = saved.reopen().unwrap();
    assert_eq!(latest.payload().keys.iter().find(|k| k.id == "certificate").unwrap().private_key, "replacement");
    saved.delete_ssh_key("certificate").unwrap();
    merge(&mut ui);
    assert!(ui.debug_bounds("keychain-edit-save").is_none());
    ui.update(|w,cx| {
        assert!(!UiInputRegistry::contains(w.window_handle().window_id(), &label, cx));
        assert!(shell.read(cx).vault_subpages.keychain.key_private_pems.is_empty());
    });
}

#[::core::prelude::v1::test]
fn arabic_keychain_grid_drop_edges_and_import_dock() {
    let root = tempfile::tempdir().unwrap();
    fixture(root.path());
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(gpui_kit::size(px(1250.), px(900.)));
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.appearance.update(cx, |store, cx| store.set_ui_language("ar", cx));
        });
    });
    frame(&mut ui);
    click(&mut ui, "vault-nav-keys");
    let bounds = |ui: &mut VisualTestContext, id| ui.debug_bounds(id).unwrap();
    assert!(bounds(&mut ui, "kc-key-first").left() > bounds(&mut ui, "kc-key-certificate").right());
    let first = "kc-identity-one";
    let second = "kc-identity-two";
    for left in [false, true] {
        let start = bounds(&mut ui, second).center();
        let target = bounds(&mut ui, first);
        let x = if left { target.left() + px(10.) } else { target.right() - px(10.) };
        crate::shell::ui_test_support::drag_points(
            &mut ui, start, gpui_kit::point(x, target.center().y),
        );
        frame(&mut ui);
        assert_eq!(bounds(&mut ui, second).left() < bounds(&mut ui, first).left(), left);
    }
    click(&mut ui, "keychain-import-btn");
    let save = bounds(&mut ui, "keychain-confirm-import");
    assert!(save.left() > bounds(&mut ui, "vault-surface").center().x);
    assert!(save.right() <= bounds(&mut ui, "vault-sidebar").left());
    assert_eq!(save.left(), bounds(&mut ui, "keychain.field.privateKeyRequired").left());
    click(&mut ui, "keychain-aside-close");
    assert!(ui.debug_bounds("keychain-confirm-import").is_none());
}

#[::core::prelude::v1::test]
fn keychain_external_drop_copies_first_file_only_and_escape_discards_the_draft() {
    let root = tempfile::tempdir().unwrap();
    let first = root.path().join("工程.PEM");
    let second = root.path().join("other.pem");
    std::fs::write(&first, "\u{feff}synthetic-first").unwrap();
    std::fs::write(&second, "synthetic-second").unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(gpui_kit::size(px(1400.), px(1320.)));
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "keychain-import-btn");
    ui.update(|w, _cx| w.activate_window());
    frame(&mut ui);
    let position = ui.debug_bounds("keychain-import-drop").unwrap().center();
    ui.simulate_event(FileDropEvent::Entered {
        position,
        paths: ExternalPaths(vec![first, second].into()),
    });
    ui.simulate_event(FileDropEvent::Pending { position });
    ui.simulate_event(FileDropEvent::Submit { position });
    ui.simulate_event(FileDropEvent::Ended);
    frame(&mut ui);
    ui.update(|w, cx| {
        let page = &shell.read(cx).vault_subpages.keychain;
        assert_eq!(page.draft_import_private_key, "synthetic-first");
        assert_eq!(page.draft_import_label, "工程");
        let label = format!("vault.keychain.form.{}.imp.label", page.form_rev);
        let input = UiInputRegistry::input(w.window_handle().window_id(), &label, cx).unwrap();
        input.read(cx).focus_handle(cx).focus(w, cx);
    });
    ui.simulate_keystrokes("escape");
    frame(&mut ui);
    assert!(ui.debug_bounds("keychain-confirm-import").is_none());
    ui.read(|cx| assert!(shell.read(cx).vault_subpages.keychain.draft_import_private_key.is_empty()));
    click(&mut ui, "keychain-import-btn");
    ui.read(|cx| {
        let page = &shell.read(cx).vault_subpages.keychain;
        assert!(page.draft_import_private_key.is_empty() && page.draft_import_label.is_empty());
        assert!(page.keys.is_empty());
    });
}

#[::core::prelude::v1::test]
fn keychain_identity_keyboard_tab_popup_esc_and_enter() {
    let root = tempfile::tempdir().unwrap();
    fixture(root.path());
    let (_app, shell, mut ui) = offline_window(root.path());
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "keychain-new-identity-btn");
    ui.update(|w, cx| {
        w.activate_window();
        let rev = shell.read(cx).vault_subpages.keychain.form_rev;
        let name = format!("vault.keychain.form.{rev}.ident.name");
        let input = UiInputRegistry::input(w.window_handle().window_id(), &name, cx).unwrap();
        input.read(cx).focus_handle(cx).focus(w, cx);
    });
    frame(&mut ui);
    for (field, value) in [("name", "Keyboard"), ("user", "synthetic"), ("domain", "LAB"), ("pass", "mock")] {
        ui.simulate_input(value);
        frame(&mut ui);
        ui.update(|w, cx| {
            let rev = shell.read(cx).vault_subpages.keychain.form_rev;
            let key = format!("vault.keychain.form.{rev}.ident.{field}");
            assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), &key, cx), value, "{field}");
        });
        ui.simulate_keystrokes("tab");
        frame(&mut ui);
    }
    // Password visibility button, then the credential picker.
    ui.simulate_keystrokes("tab enter");
    frame(&mut ui);
    assert!(ui.debug_bounds("kc-ident-opt-key").is_some(), "credential menu");
    ui.simulate_keystrokes("escape");
    frame(&mut ui);
    assert!(ui.debug_bounds("kc-ident-opt-key").is_none());
    assert!(ui.debug_bounds("keychain-ident-save").is_some());
    ui.simulate_keystrokes("space");
    frame(&mut ui);
    assert!(ui.debug_bounds("kc-ident-opt-key").is_some(), "reopen");
    ui.simulate_keystrokes("enter");
    frame(&mut ui);
    assert!(ui.debug_bounds("kc-ident-key-trigger").is_some(), "pick key");
    ui.simulate_keystrokes("down");
    frame(&mut ui);
    assert!(ui.debug_bounds("kc-ident-key-opt-0").is_some(), "focused picker");
    ui.simulate_keystrokes("escape");
    frame(&mut ui);
    assert!(ui.debug_bounds("kc-ident-key-opt-0").is_none());
    assert!(ui.debug_bounds("keychain-ident-save").is_some());
    ui.simulate_keystrokes("down enter");
    frame(&mut ui);
    assert!(ui.debug_bounds("kc-ident-clear-cred").is_some());
    click(&mut ui, "keychain-ident-save");
    let vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let saved = vault.payload().identities.iter().find(|i| i.label == "Keyboard").unwrap();
    assert_eq!(saved.auth_method, IdentityAuthMethod::Key);
    assert_eq!(saved.username, "synthetic");
    assert_eq!(saved.domain.as_deref(), Some("LAB"));
}

#[::core::prelude::v1::test]
fn keychain_import_keyboard_moves_through_material_without_submitting_on_enter() {
    exercise_import_keyboard(1320.);
}

#[::core::prelude::v1::test]
fn keychain_import_keyboard_reveals_active_controls_in_a_short_window() {
    exercise_import_keyboard(560.);
}

fn exercise_import_keyboard(height: f32) {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(gpui_kit::size(px(1040.), px(height)));
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "keychain-import-btn");
    ui.update(|w, cx| {
        w.activate_window();
        let rev = shell.read(cx).vault_subpages.keychain.form_rev;
        let name = format!("vault.keychain.form.{rev}.imp.label");
        let input = UiInputRegistry::input(w.window_handle().window_id(), &name, cx).unwrap();
        input.read(cx).focus_handle(cx).focus(w, cx);
    });
    frame(&mut ui);
    ui.simulate_input("Keyboard fixture");
    ui.simulate_keystrokes("tab");
    frame(&mut ui);
    ui.simulate_input("line-one");
    ui.simulate_keystrokes("enter");
    ui.simulate_keystrokes("tab shift-tab");
    ui.simulate_input("line-two");
    frame(&mut ui);
    for text in ["synthetic-public", "synthetic-cert", "synthetic-pass"] {
        ui.simulate_keystrokes("tab");
        frame(&mut ui);
        ui.simulate_input(text);
        frame(&mut ui);
    }
    ui.update(|w, cx| {
        let rev = shell.read(cx).vault_subpages.keychain.form_rev;
        let pass = format!("vault.keychain.form.{rev}.imp.pass");
        assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), &pass, cx), "synthetic-pass");
    });
    let visible = |ui: &mut VisualTestContext, id: &'static str| {
        frame(ui);
        let bounds = ui.debug_bounds(id).unwrap();
        eprintln!("{id} {bounds:?}");
        assert!(bounds.top() >= px(90.) && bounds.bottom() <= px(height), "{id} {bounds:?}");
    };
    visible(&mut ui, "terminal.auth.passphrase");
    // Native GPUI controls activate on key-up. Use a complete key press.
    ui.simulate_keystrokes("tab");
    visible(&mut ui, "keychain-toggle-passphrase");
    ui.simulate_keystrokes("tab");
    visible(&mut ui, "import-save-passphrase");
    ui.update(|w, cx| w.press("space", cx));
    frame(&mut ui);
    ui.read(|cx| assert!(shell.read(cx).vault_subpages.keychain.draft_import_save_passphrase));
    ui.simulate_keystrokes("tab");
    visible(&mut ui, "keychain-import-from-file");
    ui.update(|w, cx| w.press("enter", cx));
    frame(&mut ui);
    assert!(app.did_prompt_for_paths());
    app.simulate_path_prompt_response(|_| None);
    frame(&mut ui);
    ui.simulate_keystrokes("tab");
    visible(&mut ui, "keychain-confirm-import");
    for id in [
        "keychain-import-from-file", "import-save-passphrase", "keychain-toggle-passphrase",
        "terminal.auth.passphrase", "terminal.auth.certificate", "keychain.field.publicKey",
        "keychain.field.privateKeyRequired", "keychain.field.label",
    ] {
        ui.simulate_keystrokes("shift-tab");
        visible(&mut ui, id);
    }
    for _ in 0..8 {
        ui.simulate_keystrokes("tab");
        frame(&mut ui);
    }
    visible(&mut ui, "keychain-confirm-import");
    ui.update(|w, cx| w.press("enter", cx));
    frame(&mut ui);
    let vault = ui.read(|cx| shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap());
    let key = vault.payload().keys.iter().find(|k| k.label == "Keyboard fixture").unwrap();
    assert_eq!(key.private_key, "line-one\nline-two");
    assert_eq!(key.public_key.as_deref(), Some("synthetic-public"));
    assert_eq!(key.certificate.as_deref(), Some("synthetic-cert"));
}

#[::core::prelude::v1::test]
fn keychain_edit_secret_masked_export_back_cancel_clear_and_reopen() {
    let root = tempfile::tempdir().unwrap();
    fixture(root.path());
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(gpui_kit::size(px(1300.), px(1200.)));
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let v = s.vault_runtime.as_mut().unwrap();
            v.update_ssh_key("second", "Editable", "synthetic-material", "synthetic-public",
                "", " saved fixture ", true).unwrap();
            s.vault_subpages.keychain.replace_key_rows(v.to_ui_subpages().keychain);
        });
    });
    click(&mut ui, "vault-nav-keys");
    let edit = |ui: &mut VisualTestContext| {
        click(ui, "kc-key-second");
        click(ui, "keychain-actions-trigger");
        click(ui, "keychain-aside-edit-key");
        ui.update(|w, cx| {
            let page = &shell.read(cx).vault_subpages.keychain;
            let field = format!("vault.keychain.form.{}.edit.pass", page.form_rev);
            let input = UiInputRegistry::input(w.window_handle().window_id(), &field, cx).unwrap();
            assert!(input.read(cx).context_menu_capabilities().is_masked());
            assert!(!format!("{:?}", page.edit_passphrase).contains("saved fixture"));
            field
        })
    };
    let current = |ui: &mut VisualTestContext| {
        ui.read(|cx| shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap())
    };
    let field = edit(&mut ui);
    ui.simulate_resize(gpui_kit::size(px(1040.), px(560.)));
    frame(&mut ui);
    ui.update(|w, cx| {
        w.activate_window();
        let label = field.strip_suffix("pass").unwrap().to_owned() + "label";
        UiInputRegistry::focus(&label, w, cx);
    });
    for _ in 0..4 {
        ui.simulate_keystrokes("tab");
        frame(&mut ui);
    }
    ui.update(|w, cx| {
        let input = UiInputRegistry::input(w.window_handle().window_id(), &field, cx).unwrap();
        assert!(input.read(cx).focus_handle(cx).is_focused(w));
    });
    let eye = ui.debug_bounds("keychain-toggle-passphrase").unwrap();
    assert!(eye.top() >= px(90.) && eye.bottom() <= px(560.), "{eye:?}");
    ui.simulate_resize(gpui_kit::size(px(1300.), px(1200.)));
    frame(&mut ui);
    ui.update(|w, cx| {
        assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), &field, cx), " saved fixture ");
        UiInputRegistry::set_value(&field, "cancel this", w, cx);
    });
    click(&mut ui, "keychain-edit-export");
    click(&mut ui, "keychain-aside-back");
    ui.update(|w, cx| {
        assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), &field, cx), "cancel this");
    });
    click(&mut ui, "keychain-aside-close");
    ui.update(|w, cx| {
        assert!(shell.read(cx).vault_subpages.keychain.edit_passphrase.is_none());
        assert!(!UiInputRegistry::contains(w.window_handle().window_id(), &field, cx));
    });
    assert_eq!(current(&mut ui).load_secret("key:second:passphrase").unwrap().as_deref(), Some(" saved fixture "));
    let field = edit(&mut ui);
    ui.update(|w, cx| {
        assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), &field, cx), " saved fixture ");
        UiInputRegistry::set_value(&field, "", w, cx);
        w.render_frame(cx);
    });
    click(&mut ui, "keychain-edit-save");
    ui.read(|cx| assert!(shell.read(cx).vault_subpages.keychain.edit_passphrase.is_none()));
    let vault = current(&mut ui);
    assert!(vault.load_secret("key:second:passphrase").unwrap().is_none());
    let row = vault.payload().keys.iter().find(|k| k.id == "second").unwrap();
    assert_eq!(row.save_passphrase, Some(false));
    assert_eq!(row.private_key, "synthetic-material");
    let field = edit(&mut ui);
    ui.update(|w, cx| assert!(UiInputRegistry::value(w.window_handle().window_id(), &field, cx).is_empty()));
    assert!(!std::fs::read_to_string(root.path().join("vault.json")).unwrap().contains("saved fixture"));
}

#[::core::prelude::v1::test]
fn keychain_edit_secret_rejects_stale_window_and_leaves_reference_path_cache_alone() {
    let root = tempfile::tempdir().unwrap();
    let mut v = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let path = "/synthetic/keychain-only";
    v.save_default_key_passphrase(path, "reference-fixture").unwrap();
    let k = v.create_keychain_entry("Copy", "synthetic-material", None, None,
        Some(path.into()), Some("initial"), true).unwrap();
    let mut peer = v.reopen().unwrap();
    let key = format!("key:{}:passphrase", k.id);
    peer.update_ssh_key_checked(&k.id, "Copy", "synthetic-material", "", "", "peer", true, Some("initial")).unwrap();
    for (next, remember) in [("initial", true), ("", false), ("other", true)] {
        assert!(v.update_ssh_key_checked(&k.id, "Stale", "synthetic-material", "", "", next, remember, Some("initial")).is_err());
        assert_eq!(v.load_secret(&key).unwrap().as_deref(), Some("peer"));
    }
    assert_eq!(v.reopen().unwrap().payload().keys[0].label, "Copy");
    peer.update_ssh_key_checked(&k.id, "Copy", "synthetic-material", "", "", "", false, Some("peer")).unwrap();
    assert!(peer.load_secret(&key).unwrap().is_none());
    assert_eq!(v.load_default_key_passphrase(path).unwrap().as_deref(), Some("reference-fixture"));
    v.store_secret(&key, "stale").unwrap();
    assert!(v.key_passphrase_for_edit(&peer.payload().keys[0]).unwrap().is_empty());
}

#[::core::prelude::v1::test]
fn keychain_grid_tracks_wrapped_actions_and_selection_without_reflow() {
    let root = tempfile::tempdir().unwrap();
    fixture(root.path());
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(gpui_kit::size(px(1040.), px(560.)));
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.appearance.update(cx, |store, cx| store.set_ui_language("en", cx));
        });
    });
    frame(&mut ui);
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "kc-key-first");
    frame(&mut ui);
    let selected = ui.debug_bounds("kc-key-first").unwrap();
    click(&mut ui, "keychain-import-btn");
    for (width, y, card_width) in [
        (1040., 233., 131.33),
        (1250., 141., 201.33),
        (1280., 141., 155.5),
        (980., 233., 173.),
    ] {
        ui.simulate_resize(gpui_kit::size(px(width), px(560.)));
        frame(&mut ui);
        let key = ui.debug_bounds("kc-key-first").unwrap();
        let cert = ui.debug_bounds("keychain-import-cert-btn").unwrap();
        let identity = ui.debug_bounds("keychain-new-identity-btn").unwrap();
        eprintln!("width {width} key {key:?} cert {cert:?} identity {identity:?}");
        if width == 1040. {
            assert_eq!(selected, key);
        }
        assert_eq!(key.size.height, px(68.));
        assert!((key.top() - px(y)).abs() <= px(1.));
        assert!((key.size.width - px(card_width)).abs() <= px(1.));
        assert_eq!(identity.top(), px(if y == 233. { 89. } else { 45. }));
    }
    let handle = "keychain-aside-resize-handle";
    let start = ui.debug_bounds(handle).unwrap().center();
    let end = start - gpui_kit::point(px(32.), px(0.));
    crate::shell::ui_test_support::drag_points(&mut ui, start, end);
    frame(&mut ui);
    assert_eq!(ui.debug_bounds(handle).unwrap().center().x, end.x);
    assert_eq!(ui.debug_bounds("kc-key-first").unwrap().size.width, px(157.));
}

#[::core::prelude::v1::test]
fn keychain_empty_actions_open_import_and_generate_and_keep_their_order() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(gpui_kit::size(px(1250.), px(900.)));
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.appearance.update(cx, |store, cx| store.set_ui_language("en", cx));
        });
    });
    frame(&mut ui);
    click(&mut ui, "vault-nav-keys");
    let bounds = |ui: &mut VisualTestContext, id| ui.debug_bounds(id).unwrap();
    let empty = bounds(&mut ui, "keychain-empty");
    assert_eq!(empty.size.height, px(256.));
    let import = bounds(&mut ui, "kc-empty-imp");
    let generate = bounds(&mut ui, "kc-empty-gen");
    assert_eq!(generate.left() - import.right(), px(8.));
    assert_eq!(generate.size.height, px(40.));
    assert_eq!(import.size.height, generate.size.height);
    assert_eq!(import.top(), generate.top());
    click(&mut ui, "kc-empty-imp");
    assert!(ui.debug_bounds("keychain-confirm-import").is_some());
    assert_eq!(bounds(&mut ui, "keychain-empty").size.width, empty.size.width - px(380.));
    ui.update(|w, cx| {
        w.activate_window();
        let rev = shell.read(cx).vault_subpages.keychain.form_rev;
        let name = format!("vault.keychain.form.{rev}.imp.label");
        let input = UiInputRegistry::input(w.window_handle().window_id(), &name, cx).unwrap();
        input.read(cx).focus_handle(cx).focus(w, cx);
    });
    frame(&mut ui);
    ui.simulate_keystrokes("shift-tab");
    frame(&mut ui);
    ui.update(|w, cx| w.press("enter", cx));
    frame(&mut ui);
    assert!(ui.debug_bounds("keychain-ca-principals").is_some());
    click(&mut ui, "kc-empty-gen");
    assert!(ui.debug_bounds("keychain-confirm-generate").is_some());
    assert!(ui.debug_bounds("keychain-confirm-import").is_none());
    click(&mut ui, "keychain-aside-close");
    assert_eq!(bounds(&mut ui, "keychain-empty"), empty);
}

#[::core::prelude::v1::test]
fn keychain_generate_keyboard_reveals_size_passphrase_and_save() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(gpui_kit::size(px(1040.), px(480.)));
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "kc-empty-gen");
    ui.update(|w, cx| {
        w.activate_window();
        let rev = shell.read(cx).vault_subpages.keychain.form_rev;
        UiInputRegistry::focus(&format!("vault.keychain.form.{rev}.gen.label"), w, cx);
    });
    frame(&mut ui);
    ui.simulate_input("Keyboard fixture");
    for stroke in ["tab", "space", "down", "down", "enter"] {
        ui.update(|w, cx| w.press(stroke, cx));
        frame(&mut ui);
    }
    assert_eq!(
        ui.read(|cx| shell.read(cx).vault_subpages.keychain.generate_algo),
        "RSA"
    );
    for target in [
        "gen-size",
        "terminal.auth.passphrase",
        "keychain-toggle-passphrase",
        "gen-save-passphrase",
        "keychain-confirm-generate",
    ] {
        ui.simulate_keystrokes("tab");
        frame(&mut ui);
        let b = ui.debug_bounds(target).unwrap();
        eprintln!("forward {target} {b:?}");
        assert!(
            b.top() >= px(88.) && b.bottom() <= px(480.),
            "{target} {b:?}"
        );
        if target == "gen-save-passphrase" {
            ui.update(|w, cx| {
                assert!(
                    shell
                        .read(cx)
                        .vault_subpages
                        .keychain
                        .generate_save_passphrase_focus
                        .as_ref()
                        .unwrap()
                        .is_focused(w)
                )
            });
        }
        if target == "terminal.auth.passphrase" {
            ui.simulate_input("temporary draft");
            frame(&mut ui);
        }
    }
    for target in [
        "gen-save-passphrase",
        "keychain-toggle-passphrase",
        "terminal.auth.passphrase",
        "gen-size",
        "gen-algo",
        "keychain.field.label",
    ] {
        ui.simulate_keystrokes("shift-tab");
        frame(&mut ui);
        let b = ui.debug_bounds(target).unwrap();
        if target == "keychain.field.label" {
            assert_eq!(b.top() + px(24.), px(92.));
            continue;
        }
        assert!(
            b.top() >= px(88.) && b.bottom() <= px(480.),
            "{target} {b:?}"
        );
    }
    ui.update(|w, cx| {
        let page = &shell.read(cx).vault_subpages.keychain;
        let field = format!("vault.keychain.form.{}.gen", page.form_rev);
        let owner = w.window_handle().window_id();
        assert!(
            UiInputRegistry::input(owner, &format!("{field}.label"), cx)
                .unwrap()
                .read(cx)
                .focus_handle(cx)
                .is_focused(w)
        );
        assert_eq!(
            UiInputRegistry::value(owner, &format!("{field}.pass"), cx),
            "temporary draft"
        );
        assert!(page.keys.is_empty() && !page.is_generating);
    });
    for stroke in ["tab", "space", "down", "enter"] {
        ui.update(|w, cx| w.press(stroke, cx));
        frame(&mut ui);
    }
    assert_eq!(
        ui.read(|cx| shell.read(cx).vault_subpages.keychain.generate_algo),
        "ED25519-SK"
    );
    for (index, target) in [
        "gen-fido2-resident",
        "gen-fido2-verify",
        "keychain-confirm-generate",
    ]
    .into_iter()
    .enumerate()
    {
        ui.simulate_keystrokes("tab");
        frame(&mut ui);
        let b = ui.debug_bounds(target).unwrap();
        eprintln!("hardware {target} {b:?}");
        assert!(
            b.top() >= px(88.) && b.bottom() <= px(480.),
            "{target} {b:?}"
        );
        if index < 2 {
            ui.update(|w, cx| {
                let page = &shell.read(cx).vault_subpages.keychain;
                assert!(page.fido_option_focus.as_ref().unwrap()[index].is_focused(w));
            });
        }
    }
}

#[::core::prelude::v1::test]
fn keychain_identity_keyboard_reveals_save_and_returns_to_name() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(gpui_kit::size(px(1040.), px(480.)));
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "keychain-new-identity-btn");
    let name = ui.update(|w, cx| {
        w.activate_window();
        let rev = shell.read(cx).vault_subpages.keychain.form_rev;
        let input = UiInputRegistry::input(
            w.window_handle().window_id(),
            &format!("vault.keychain.form.{rev}.ident.name"),
            cx,
        )
        .unwrap();
        let focus = input.read(cx).focus_handle(cx);
        focus.focus(w, cx);
        focus
    });
    frame(&mut ui);
    for text in ["Offline", "Fixture", "LAB", "mock", "", ""] {
        if !text.is_empty() {
            ui.simulate_input(text);
        }
        ui.simulate_keystrokes("tab");
        frame(&mut ui);
    }
    let save = ui.debug_bounds("keychain-ident-save").unwrap();
    eprintln!("identity save {save:?}");
    assert_eq!(save.size.height, px(44.));
    assert!(
        save.top() >= px(88.) && save.bottom() <= px(480.),
        "{save:?}"
    );
    for _ in 0..6 {
        ui.simulate_keystrokes("shift-tab");
        frame(&mut ui);
    }
    ui.update(|w, _| assert!(name.is_focused(w)));
    for _ in 0..6 {
        ui.simulate_keystrokes("tab");
        frame(&mut ui);
    }
    ui.update(|w, cx| w.press("enter", cx));
    frame(&mut ui);
    let vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let saved = vault
        .payload()
        .identities
        .iter()
        .find(|i| i.label == "Offline")
        .unwrap();
    assert_eq!(saved.username, "Fixture");
    assert_eq!(saved.domain.as_deref(), Some("LAB"));
}

#[::core::prelude::v1::test]
fn keychain_export_keyboard_picker_and_advanced_script() {
    let root = tempfile::tempdir().unwrap();
    fixture(root.path());
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| crate::shell::bind_global_keybindings(cx));
    ui.simulate_resize(gpui_kit::size(px(1040.), px(700.)));
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "kc-key-second");
    click(&mut ui, "keychain-actions-trigger");
    click(&mut ui, "keychain-aside-export-key");
    ui.simulate_resize(gpui_kit::size(px(1040.), px(480.)));
    frame(&mut ui);
    let prefix = ui.update(|w, cx| {
        w.activate_window();
        let rev = shell.read(cx).vault_subpages.keychain.form_rev;
        format!("vault.keychain.form.{rev}.export")
    });
    let press = |ui: &mut VisualTestContext, stroke: &str| {
        ui.update(|w, cx| w.press(stroke, cx));
        frame(ui);
    };
    ui.update(|w, cx| UiInputRegistry::focus(&format!("{prefix}.file"), w, cx));
    frame(&mut ui);
    press(&mut ui, "tab");
    press(&mut ui, "space");
    assert!(ui.read(|cx| shell.read(cx).vault_subpages.keychain.export_advanced_open));
    press(&mut ui, "tab");
    ui.simulate_input("fixture");
    frame(&mut ui);
    let draft = ui.read(|cx| shell.read(cx).vault_subpages.keychain.export_script.clone());
    assert!(draft.contains("fixture"));
    let script = ui.update(|w, cx| w.focused(cx).unwrap());
    ui.update(|w, _| assert!(script.is_focused(w)));
    press(&mut ui, "shift-tab");
    ui.update(|w, _| assert!(!script.is_focused(w)));
    press(&mut ui, "tab");
    ui.update(|w, _| assert!(script.is_focused(w)));
    press(&mut ui, "tab");
    ui.update(|w, _| assert!(!script.is_focused(w)));
    assert_eq!(
        ui.read(|cx| shell.read(cx).vault_subpages.keychain.export_script.clone()),
        draft
    );
    ui.update(|w, cx| UiInputRegistry::focus(&format!("{prefix}.loc"), w, cx));
    frame(&mut ui);
    press(&mut ui, "shift-tab");
    press(&mut ui, "shift-tab");
    press(&mut ui, "enter");
    assert!(ui.read(|cx| {
        shell
            .read(cx)
            .vault_subpages
            .keychain
            .export_picker
            .is_some()
    }));
}

#[::core::prelude::v1::test]
fn keychain_import_scrollbar_drags_independently_of_the_key_list() {
    let root = tempfile::tempdir().unwrap();
    let (_app, _shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(gpui_kit::size(px(1040.), px(480.)));
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "keychain-import-btn");
    frame(&mut ui);
    let original = ui.debug_bounds("keychain-confirm-import").unwrap();
    assert!(original.bottom() > px(480.));
    let list = ui.debug_bounds("kc-empty-gen").unwrap();
    let x = original.right() + px(12.);
    let start = point(x, px(144.));
    let end = point(x, px(450.));
    ui.simulate_mouse_move(start, None, Default::default());
    frame(&mut ui);
    ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
    ui.simulate_mouse_move(end, Some(MouseButton::Left), Default::default());
    ui.simulate_mouse_up(end, MouseButton::Left, Default::default());
    frame(&mut ui);
    let save = ui.debug_bounds("keychain-confirm-import").unwrap();
    assert!(save.bottom() <= px(471.), "{original:?} -> {save:?}");
    assert_eq!(save.size, original.size);
    assert_eq!(list, ui.debug_bounds("kc-empty-gen").unwrap());
}

#[::core::prelude::v1::test]
fn keychain_context_menu_tracks_pointer_and_flips_at_right_edge() {
    let root = tempfile::tempdir().unwrap();
    fixture(root.path());
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(gpui_kit::size(px(980.), px(760.)));
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "keychain-view-mode");
    click(&mut ui, "keychain-view-mode-list");
    for right in [false, true] {
        let row = ui.debug_bounds("kc-key-second").unwrap();
        let mut pos = row.center();
        if right { pos.x = row.right() - px(6.); }
        ui.simulate_mouse_down(pos, MouseButton::Right, Default::default());
        ui.simulate_mouse_up(pos, MouseButton::Right, Default::default());
        frame(&mut ui);
        let panel = ui.debug_bounds("keychain-context-menu").unwrap();
        let anchor = if right { panel.right() + px(2.) } else { panel.left() - px(2.) };
        assert!((anchor - pos.x).abs() <= px(1.), "{panel:?} at {pos:?}");
        assert!((panel.top() - pos.y).abs() <= px(1.));
        let copy = ui.debug_bounds("kc-ctx-copy").unwrap();
        assert_eq!(copy.size.height, px(32.));
        assert_eq!(copy.bottom(), ui.debug_bounds("kc-ctx-export").unwrap().top());
        click(&mut ui, "kc-ctx-copy");
        ui.read(|cx| {
            let page = &shell.read(cx).vault_subpages.keychain;
            assert!(page.context_menu.is_none());
            assert!(page.copied_key_id.is_none());
        });
        let clipboard = ui.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
        assert_eq!(clipboard.as_deref(), Some("synthetic-public"));
    }
}

#[::core::prelude::v1::test]
fn keychain_delete_preserves_another_identity_draft_and_rebinds_its_save() {
    use crate::chrome::vault::keychain::KeychainAside;
    let root = tempfile::tempdir().unwrap();
    fixture(root.path());
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(gpui_kit::size(px(1250.), px(900.)));
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "keychain-view-mode");
    click(&mut ui, "keychain-view-mode-list");
    let (remove, keep) = ui.read(|cx| {
        let rows = &shell.read(cx).vault_subpages.keychain.identities;
        (rows[0].id.clone(), rows[1].id.clone())
    });
    let row = |id: &str| if id == "one" { "kc-identity-one" } else { "kc-identity-two" };
    click(&mut ui, row(&keep));
    let field = ui.update(|w, cx| {
        let rev = shell.read(cx).vault_subpages.keychain.form_rev;
        let field = format!("vault.keychain.form.{rev}.ident.user");
        UiInputRegistry::set_value(&field, "draft-user", w, cx);
        w.render_frame(cx);
        field
    });
    for (target, menu) in [
        ("kc-key-first", "kc-ctx-delete"),
        ("kc-key-certificate", "kc-ctx-delete"),
        (row(&remove), "kc-ctx-ident-delete"),
    ] {
        let pos = ui.debug_bounds(target).unwrap().center();
        ui.simulate_mouse_down(pos, MouseButton::Right, Default::default());
        ui.simulate_mouse_up(pos, MouseButton::Right, Default::default());
        frame(&mut ui);
        click(&mut ui, menu);
        click(&mut ui, "vault-delete-confirm-submit");
        ui.read(|cx| {
            let shell = shell.read(cx);
            let page = &shell.vault_subpages.keychain;
            let Some(KeychainAside::Identity(Some(index))) = page.aside else {
                panic!("deleting {target} closed the other identity editor");
            };
            assert!(page.pending_delete.is_none());
            assert_eq!(page.identities[index].id, keep);
            assert_eq!(UiInputRegistry::value(shell.input_owner, &field, cx), "draft-user");
        });
    }
    click(&mut ui, "keychain-ident-save");
    let vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    assert_eq!(vault.payload().identities.len(), 1);
    assert_eq!(vault.payload().identities[0].id, keep);
    assert_eq!(vault.payload().identities[0].username, "draft-user");
    assert_eq!(vault.payload().keys.len(), 1);
    click(&mut ui, row(&keep));
    click(&mut ui, "keychain-actions-trigger");
    click(&mut ui, "keychain-aside-delete-ident");
    click(&mut ui, "vault-delete-confirm-submit");
    assert!(ui.read(|cx| shell.read(cx).vault_subpages.keychain.aside.is_none()));
}

#[::core::prelude::v1::test]
fn keychain_delete_keeps_other_key_edit_and_export_until_its_own_removal() {
    use crate::chrome::vault::keychain::KeychainAside;
    let root = tempfile::tempdir().unwrap();
    fixture(root.path());
    let vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    for aside in [
        KeychainAside::Edit(1),
        KeychainAside::ViewPublic(1),
        KeychainAside::ExportToHost(1),
    ] {
        let mut page = vault.to_ui_subpages().keychain;
        let remove = page.keys[0].id.clone();
        let keep = page.keys[1].id.clone();
        page.apply(KeychainAction::OpenAside(aside));
        let rev = page.form_rev;
        page.apply(KeychainAction::DeleteKey(remove));
        assert_eq!(page.form_rev, rev);
        assert_eq!(page.keys[0].id, keep);
        assert!(matches!(
            page.aside,
            Some(KeychainAside::Edit(0) | KeychainAside::ViewPublic(0) | KeychainAside::ExportToHost(0))
        ));
        page.apply(KeychainAction::DeleteKey(keep));
        assert!(page.aside.is_none());
        assert!(page.edit_origin.is_none());
    }
}

#[::core::prelude::v1::test]
fn keychain_generate_label_click_targets_the_current_form_without_revealing_secrets() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(gpui_kit::size(px(1250.), px(900.)));
    ui.update(|w, _| w.activate_window());
    click(&mut ui, "vault-nav-keys");
    for _ in 0..2 {
        click(&mut ui, "kc-empty-gen");
        for (caption, suffix, value) in [
            ("generate-key-label", "label", "Synthetic name"),
            ("generate-key-passphrase", "pass", "Synthetic phrase"),
        ] {
            click(&mut ui, caption);
            ui.simulate_input(value);
            frame(&mut ui);
            ui.update(|w, cx| {
                let rev = shell.read(cx).vault_subpages.keychain.form_rev;
                let key = format!("vault.keychain.form.{rev}.gen.{suffix}");
                let input = UiInputRegistry::input(w.window_handle().window_id(), &key, cx).unwrap();
                let field = input.read(cx);
                assert!(field.focus_handle(cx).is_focused(w));
                assert_eq!(field.value().as_ref(), value);
                assert_eq!(field.context_menu_capabilities().is_masked(), suffix == "pass");
            });
        }
        click(&mut ui, "generate-key-type");
        click(&mut ui, "gen-algo-list-option-2");
        click(&mut ui, "generate-key-size");
        click(&mut ui, "gen-size-list-option-1");
        ui.read(|cx| {
            let form = &shell.read(cx).vault_subpages.keychain;
            assert_eq!(form.generate_algo, "RSA");
            assert_eq!(form.generate_key_size, Some(2048));
        });
        click(&mut ui, "keychain-aside-close");
    }
    assert!(ui.read(|cx| shell.read(cx).vault_subpages.keychain.keys.is_empty()));
}

#[::core::prelude::v1::test]
fn keychain_import_pasted_bom_is_padding_only_for_material_and_label() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(gpui_kit::size(px(1250.), px(1150.)));
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "keychain-import-btn");
    let pad = " \u{feff} ";
    let pass = format!("{pad}synthetic pass{pad}");
    let fill = |label: &str, pem: &str, ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let page = &mut s.vault_subpages.keychain;
                page.form_rev += 1;
                page.draft_import_label = label.into();
                page.draft_import_private_key = pem.into();
                page.draft_import_public_key = format!("{pad}synthetic public{pad}");
                page.draft_import_certificate = format!("{pad}synthetic certificate{pad}");
                cx.notify();
            });
            w.render_frame(cx);
        });
        frame(ui);
    };
    for (label, pem) in [(pad, "key"), ("Label", pad)] {
        fill(label, pem, &mut ui);
        click(&mut ui, "keychain-confirm-import");
        assert!(ui.read(|cx| shell.read(cx).vault_subpages.keychain.keys.is_empty()));
        assert!(ui.debug_bounds("keychain-confirm-import").is_some());
    }
    fill(&format!("{pad}Example{pad}"), &format!("{pad}synthetic\u{feff}key{pad}"), &mut ui);
    ui.update(|w, cx| {
        let rev = shell.read(cx).vault_subpages.keychain.form_rev;
        UiInputRegistry::set_value(&format!("vault.keychain.form.{rev}.imp.pass"), &pass, w, cx);
    });
    click(&mut ui, "import-save-passphrase");
    click(&mut ui, "keychain-confirm-import");
    let vault = ui.read(|cx| shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap());
    let keys = &vault.payload().keys;
    assert_eq!(keys.len(), 1);
    let key = &keys[0];
    assert_eq!(key.label, "Example");
    assert_eq!(key.private_key, "synthetic\u{feff}key");
    assert_eq!(key.public_key.as_deref(), Some("synthetic public"));
    assert_eq!(key.certificate.as_deref(), Some("synthetic certificate"));
    let stored = vault.load_secret(&format!("key:{}:passphrase", key.id)).unwrap();
    assert_eq!(stored.as_deref(), Some(pass.as_str()));
}

#[::core::prelude::v1::test]
fn keychain_identity_pasted_padding_only_applies_to_non_secret_fields() {
    let root = tempfile::tempdir().unwrap();
    fixture(root.path());
    let (_app, shell, mut ui) = offline_window(root.path());
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "keychain-new-identity-btn");
    let set = |ui: &mut VisualTestContext, field: &str, value: &str| {
        ui.update(|w, cx| {
            let rev = shell.read(cx).vault_subpages.keychain.form_rev;
            UiInputRegistry::set_value(&format!("vault.keychain.form.{rev}.ident.{field}"), value, w, cx);
        });
        frame(ui);
    };
    set(&mut ui, "name", "\u{feff} Desk \u{feff}");
    set(&mut ui, "user", "\u{feff} ");
    click(&mut ui, "keychain-ident-save");
    assert!(ui.debug_bounds("keychain-ident-save").is_some());
    set(&mut ui, "user", " \u{feff}alice\u{feff} ");
    set(&mut ui, "domain", "\u{feff} CORP \u{feff}");
    let password = "\u{feff} fixture \u{feff}";
    set(&mut ui, "pass", password);
    click(&mut ui, "keychain-ident-save");
    // Reopen the persisted vault with the same in-memory test credential store.
    let vault = ui.read(|cx| shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap());
    assert_eq!(vault.payload().identities.len(), 3);
    let saved = vault.payload().identities.iter().find(|i| i.label == "Desk").unwrap();
    assert_eq!(saved.username, "alice");
    assert_eq!(saved.domain.as_deref(), Some("CORP"));
    assert_eq!(vault.identity_password(saved).unwrap().as_deref(), Some(password));
}

#[::core::prelude::v1::test]
fn keychain_edit_rejects_blank_label_and_preserves_managed_draft_bytes_on_reopen() {
    let root = tempfile::tempdir().unwrap();
    fixture(root.path());
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let mut data = vault.payload().clone();
    let key = data.keys.iter_mut().find(|k| k.id == "second").unwrap();
    let private = "\n  synthetic private\n";
    let public = "  synthetic public  ";
    let certificate = " synthetic cert\n";
    key.private_key = private.into();
    key.public_key = Some(public.into());
    key.certificate = Some(certificate.into());
    vault.replace_payload(data).unwrap();
    let (_app, shell, mut ui) = offline_window_with_vault(root.path(), vault.reopen().unwrap());
    ui.simulate_resize(gpui_kit::size(px(1300.), px(1200.)));
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "kc-key-second");
    click(&mut ui, "keychain-actions-trigger");
    click(&mut ui, "keychain-aside-edit-key");
    for label in [" \u{feff} ", "  Edit  "] {
        ui.update(|w, cx| {
            let rev = shell.read(cx).vault_subpages.keychain.form_rev;
            UiInputRegistry::set_value(&format!("vault.keychain.form.{rev}.edit.label"), label, w, cx);
        });
        frame(&mut ui);
        click(&mut ui, "keychain-edit-save");
        let reopened = vault.reopen().unwrap();
        let row = reopened.payload().keys.iter().find(|k| k.id == "second").unwrap();
        let rejected = label.contains('\u{feff}');
        assert_eq!(ui.debug_bounds("keychain-edit-save").is_some(), rejected);
        assert_eq!(row.label, if rejected { "Équipe" } else { label });
        assert_eq!(row.private_key, private);
        assert_eq!(row.public_key.as_deref(), Some(public));
        assert_eq!(row.certificate.as_deref(), Some(certificate));
    }
    let mut vault = vault.reopen().unwrap();
    let locked = " \u{feff}enc:v1:djEwAAAAAAAAAAAAAAAAAAAAAA==\n";
    for material in [" \u{feff} ", locked] {
        assert!(vault.update_ssh_key("second", "bad", material, "", "", "", false).is_err());
    }
    let unchanged = vault.reopen().unwrap();
    let row = unchanged.payload().keys.iter().find(|k| k.id == "second").unwrap();
    assert_eq!(row.label, "  Edit  ");
    assert_eq!(row.private_key, private);
    vault.update_ssh_key("second", "Revised", " material\n", "", "", "", false).unwrap();
    let revised = vault.reopen().unwrap();
    let row = revised.payload().keys.iter().find(|k| k.id == "second").unwrap();
    assert_eq!(row.private_key, " material\n");
    assert!(row.public_key.is_none() && row.certificate.is_none());
}

#[::core::prelude::v1::test]
fn keychain_identity_stale_password_keeps_the_draft_and_peer_secret() {
    use crate::chrome::vault::keychain::KeychainAside;
    let root = tempfile::tempdir().unwrap();
    fixture(root.path());
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(gpui_kit::size(px(1250.), px(900.)));
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.appearance.update(cx, |store, cx| store.set_ui_language("en", cx));
        let vault = s.vault_runtime.as_mut().unwrap();
        let row = vault.payload().identities.iter().find(|i| i.id == "one").unwrap().clone();
        vault.edit_identity("one", Some(row), Some(Some("before".into()))).unwrap();
        s.vault_subpages.keychain = vault.to_ui_subpages().keychain;
    }));
    click(&mut ui, "vault-nav-keys");
    let path = root.path().join("vault.json");
    let before = std::fs::metadata(&path).unwrap().modified().unwrap();
    click(&mut ui, "kc-identity-one");
    assert_eq!(std::fs::metadata(path).unwrap().modified().unwrap(), before);
    let field = ui.update(|w, cx| {
        let s = shell.read(cx);
        let field = format!("vault.keychain.form.{}.ident.pass", s.vault_subpages.keychain.form_rev);
        let mut peer = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        let row = peer.payload().identities.iter().find(|i| i.id == "one").unwrap().clone();
        peer.edit_identity("one", Some(row), Some(Some("peer".into()))).unwrap();
        UiInputRegistry::set_value(&field, "unsaved", w, cx);
        w.render_frame(cx);
        field
    });
    click(&mut ui, "keychain-ident-save");
    ui.read(|cx| {
        let s = shell.read(cx);
        let page = &s.vault_subpages.keychain;
        assert!(matches!(page.aside, Some(KeychainAside::Identity(Some(_)))));
        assert!(page.status_banner.as_deref().is_some_and(|m| m.contains("another window")));
        assert_eq!(UiInputRegistry::value(s.input_owner, &field, cx), "unsaved");
        let saved = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        let row = saved.payload().identities.iter().find(|i| i.id == "one").unwrap();
        assert_eq!(saved.identity_password(row).unwrap().as_deref(), Some("peer"));
    });
}

#[::core::prelude::v1::test]
fn keychain_refresh_does_not_allow_a_stale_identity_to_overwrite_a_synced_username() {
    use crate::chrome::settings::sync_overview::VaultSyncApplied;
    for merge in [true, false] {
        let root = tempfile::tempdir().unwrap();
        fixture(root.path());
        let (_app, shell, mut ui) = offline_window(root.path());
        ui.simulate_resize(gpui_kit::size(px(1250.), px(900.)));
        click(&mut ui, "vault-nav-keys");
        click(&mut ui, "kc-identity-one");
        let field = ui.update(|w, cx| {
            let s = shell.read(cx);
            let field = format!("vault.keychain.form.{}.ident.name", s.vault_subpages.keychain.form_rev);
            let mut peer = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
            let mut row = peer.payload().identities.iter().find(|i| i.id == "one").unwrap().clone();
            row.username = "remote".into();
            peer.edit_identity("one", Some(row), None).unwrap();
            UiInputRegistry::set_value(&field, "My draft", w, cx);
            w.render_frame(cx);
            field
        });
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            let locale = if merge { "zh-CN" } else { "en" };
            s.appearance.update(cx, |store, cx| store.set_ui_language(locale, cx));
        }));
        if merge {
            ui.update(|_, cx| cx.set_global(VaultSyncApplied(root.path().into())));
        } else {
            ui.update(|_, cx| shell.update(cx, |s, cx| {
                s.apply_keychain_action(&KeychainAction::Reorder {
                    identities: true, source: "one".into(), target: "two".into(), after: true,
                }, cx);
            }));
        }
        frame(&mut ui);
        click(&mut ui, "keychain-ident-save");
        ui.read(|cx| {
            let s = shell.read(cx);
            let saved = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
            let row = saved.payload().identities.iter().find(|i| i.id == "one").unwrap();
            assert_eq!(row.username, "remote");
            assert_eq!(UiInputRegistry::value(s.input_owner, &field, cx), "My draft");
            let message = s.vault_subpages.keychain.status_banner.as_deref().unwrap();
            assert!(message.contains(if merge { "重新打开" } else { "another window" }), "{message}");
        });
        click(&mut ui, "keychain-aside-close");
        click(&mut ui, "kc-identity-one");
        click(&mut ui, "keychain-ident-save");
        assert!(ui.read(|cx| shell.read(cx).vault_subpages.keychain.aside.is_none()));
    }
}

#[::core::prelude::v1::test]
fn standalone_certificate_uses_key_details_export_and_edit_without_duplicating_the_record() {
    let root = tempfile::tempdir().unwrap();
    fixture(root.path());
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(gpui_kit::size(px(1250.), px(1050.)));
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "kc-key-certificate");
    click(&mut ui, "keychain-view-copy-pubkey");
    let copied = ui.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some("synthetic-ca-public"));
    click(&mut ui, "keychain-open-export");
    assert!(ui.debug_bounds("keychain-confirm-export").is_some());
    click(&mut ui, "keychain-aside-back");
    click(&mut ui, "keychain-actions-trigger");
    assert!(ui.debug_bounds("keychain-aside-copy-key").is_some());
    assert!(ui.debug_bounds("keychain-aside-delete-key").is_some());
    click(&mut ui, "keychain-aside-edit-key");
    assert!(ui.debug_bounds("keychain-edit-cert-resize").is_some());
    click(&mut ui, "keychain-edit-private");
    ui.simulate_input("paired-material");
    frame(&mut ui);
    click(&mut ui, "keychain-edit-save");
    ui.read(|cx| {
        let s = shell.read(cx);
        let page = &s.vault_subpages.keychain;
        assert!(page.aside.is_none());
        assert_eq!(page.keys.len(), 3);
        assert_eq!(page.key_certificates.len(), 1);
        let saved = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        let row = saved.payload().keys.iter().find(|k| k.id == "certificate").unwrap();
        assert_eq!(row.private_key, "paired-material");
        assert_eq!(row.certificate.as_deref(), Some("synthetic-certificate"));
        assert_eq!(row.public_key.as_deref(), Some("synthetic-ca-public"));
    });
}
