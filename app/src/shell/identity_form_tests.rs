use super::super::ui_test_support::{click, menu, window};
use super::*;
use crate::chrome::vault::notes::NotesAction;
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn pending_generation_escape_dismisses_menu_before_form() {
    use crate::chrome::vault::keychain::KeychainAside;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    ui.update(|_, cx| crate::shell::bind_global_keybindings(cx));
    click(&mut ui, "vault-nav-keys");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let page = &mut s.vault_subpages.keychain;
            page.apply(KeychainAction::OpenAside(KeychainAside::Generate));
            page.begin_software_generation().unwrap();
            page.apply(KeychainAction::ToggleNewKeyMenu);
            s.focus_handle.focus(w, cx);
            cx.notify();
        });
        w.render_frame(cx);
    });
    ui.simulate_keystrokes("escape");
    ui.read(|cx| {
        let page = &shell.read(cx).vault_subpages.keychain;
        assert!(!page.new_key_menu_open);
        assert!(page.software_request.is_some());
    });
    ui.simulate_keystrokes("escape");
    ui.read(|cx| {
        let page = &shell.read(cx).vault_subpages.keychain;
        assert!(page.aside.is_none() && page.software_request.is_none());
    });
}

#[::core::prelude::v1::test]
fn cancelling_security_key_forms_never_adds_a_key() {
    use crate::chrome::vault::keychain::KeychainAside;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    click(&mut ui, "vault-nav-keys");
    for algo in ["ED25519-SK", "ECDSA-SK"] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                for action in [
                    KeychainAction::OpenAside(KeychainAside::Generate),
                    KeychainAction::SelectGenerateAlgo(algo),
                ] {
                    s.handle_vault_action(
                        VaultAction::Subpage(VaultSubpageAction::Keychain(action)),
                        w,
                        cx,
                    );
                }
                assert_eq!(s.vault_subpages.keychain.generate_algo, algo);
                s.handle_vault_action(
                    VaultAction::Subpage(VaultSubpageAction::Keychain(
                        KeychainAction::CloseAside,
                    )),
                    w,
                    cx,
                );
                let page = &s.vault_subpages.keychain;
                assert!(page.aside.is_none() && !page.is_generating && page.keys.is_empty());
                assert!(
                    s.vault_runtime
                        .as_ref()
                        .unwrap()
                        .reopen()
                        .unwrap()
                        .payload()
                        .keys
                        .is_empty()
                );
            })
        });
    }
}

#[::core::prelude::v1::test]
fn generated_key_draft_survives_failed_write_and_retries_once() {
    use crate::chrome::vault::keychain::KeychainAside;
    use std::fs;

    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    click(&mut ui, "vault-nav-keys");
    let open = |ui: &mut VisualTestContext, label: &str| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_vault_action(
                    VaultAction::Subpage(VaultSubpageAction::Keychain(
                        KeychainAction::OpenAside(KeychainAside::Generate),
                    )),
                    w,
                    cx,
                );
            });
            w.render_frame(cx);
            let rev = shell.read(cx).vault_subpages.keychain.form_rev;
            let field = format!("vault.keychain.form.{rev}.gen.label");
            UiInputRegistry::set_value(&field, label, w, cx);
            w.render_frame(cx);
            field
        })
    };
    open(&mut ui, "Original");
    click(&mut ui, "keychain-confirm-generate");
    let file = root.path().join("vault.json");
    let rows = || {
        VaultRuntime::open_in_dir(root.path().into(), true)
            .unwrap()
            .to_ui_subpages()
            .keychain
            .keys
    };
    let kept = ui.read(|cx| shell.read(cx).vault_subpages.keychain.keys.clone());
    assert_eq!(kept.len(), 1);
    assert!(kept[0].public_key.starts_with("ssh-ed25519 "));

    let field = open(&mut ui, "Retry");
    let original = fs::read(&file).unwrap();
    let lock = root.path().join("vault.lock");
    let held = root.path().join("held");
    fs::rename(&lock, &held).unwrap();
    fs::create_dir(&lock).unwrap();
    click(&mut ui, "keychain-confirm-generate");
    fs::remove_dir(&lock).unwrap();
    fs::rename(&held, &lock).unwrap();
    assert!(original == fs::read(&file).unwrap());
    ui.update(|w, cx| {
        let page = &shell.read(cx).vault_subpages.keychain;
        assert!(matches!(page.aside, Some(KeychainAside::Generate)));
        assert!(page.status_banner.as_deref().is_some_and(|s| s.contains("vault lock")));
        assert_eq!(page.keys.len(), 1);
        assert_eq!(page.keys[0].id, kept[0].id);
        assert_eq!(page.keys[0].public_key, kept[0].public_key);
        assert_eq!(
            UiInputRegistry::value(w.window_handle().window_id(), &field, cx),
            "Retry"
        );
    });
    // The error toast can occlude the footer until dismissed.
    let hub = crate::chrome::overlays::ToastHub::global();
    let notice = hub.snapshot().into_iter()
        .find(|t| t.message.contains("vault lock")).unwrap();
    ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(250));
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    let button = "keychain-confirm-generate";
    let item = Box::leak(format!("toast-item-{}", notice.id).into_boxed_str());
    eprintln!("button {:?}, toast {:?}", ui.debug_bounds(button), ui.debug_bounds(item));
    click(&mut ui, Box::leak(format!("toast-close-{}", notice.id).into_boxed_str()));
    assert!(!hub.snapshot().iter().any(|t| t.id == notice.id));
    ui.update(|w, cx| w.render_frame(cx));
    ui.read(|cx| assert!(!shell.read(cx).vault_subpages.keychain.is_generating));
    eprintln!("retry {:?}", ui.debug_bounds(button));
    click(&mut ui, button);
    let saved = rows();
    assert_eq!(saved.len(), 2);
    ui.read(|cx| {
        let page = &shell.read(cx).vault_subpages.keychain;
        assert!(page.aside.is_none());
        assert!(page.status_banner.is_none());
        assert_eq!(page.keys.len(), 2);
        let new = page.keys.iter().find(|k| k.label == "Retry").unwrap();
        assert!(new.public_key.starts_with("ssh-ed25519 "));
        assert_ne!(new.public_key, kept[0].public_key);
        assert!(
            saved
                .iter()
                .any(|k| k.id == new.id && k.public_key == new.public_key)
        );
        assert!(
            saved
                .iter()
                .any(|k| k.id == kept[0].id && k.public_key == kept[0].public_key)
        );
    });
}

#[::core::prelude::v1::test]
fn keychain_identity_create_edit_reload_and_confirm_delete() {
    let root =
        std::env::temp_dir().join(format!("netcatty-keychain-id-{}", uuid::Uuid::new_v4()));
    let (mut app, shell, mut ui) = super::super::ui_test_support::offline_window(&root);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let action =
                |idx, username: &str, password: &str| KeychainAction::ConfirmSaveIdentityFull {
                    edit_idx: idx,
                    label: "Desk".into(),
                    username: username.into(),
                    domain: "LAB".into(),
                    password: password.into(),
                    auth_kind: "Password".into(),
                    linked_key_id: None,
                };
            let dispatch =
                |s: &mut NetcattyShell, a, w: &mut Window, cx: &mut Context<NetcattyShell>| {
                    s.handle_vault_action(
                        VaultAction::Subpage(VaultSubpageAction::Keychain(a)),
                        w,
                        cx,
                    )
                };
            dispatch(s, action(None, "first", "identity-fixture-one"), w, cx);
            let row = s
                .vault_subpages
                .keychain
                .identities
                .iter()
                .position(|i| i.label == "Desk")
                .unwrap();
            let id = s.vault_subpages.keychain.identities[row].id.clone();
            dispatch(
                s,
                action(Some(row), "second", "identity-fixture-two"),
                w,
                cx,
            );
            let vault = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
            let record = vault
                .payload()
                .identities
                .iter()
                .find(|i| i.id == id)
                .unwrap();
            assert_eq!(record.username, "second");
            assert_eq!(record.domain.as_deref(), Some("LAB"));
            assert!(record.password.is_none());
            assert_eq!(
                vault.identity_password(record).unwrap().as_deref(),
                Some("identity-fixture-two")
            );
            assert!(!std::fs::read_to_string(root.join("vault.json"))
                .unwrap()
                .contains("identity-fixture"));
            assert_eq!(
                vault
                    .portable_payload()
                    .unwrap()
                    .identities
                    .iter()
                    .find(|i| i.id == id)
                    .unwrap()
                    .password
                    .as_deref(),
                Some("identity-fixture-two")
            );
            dispatch(s, KeychainAction::RequestDeleteIdentity(id.clone()), w, cx);
            dispatch(s, KeychainAction::CancelDelete, w, cx);
            assert!(s
                .vault_runtime
                .as_ref()
                .unwrap()
                .payload()
                .identities
                .iter()
                .any(|i| i.id == id));
            dispatch(s, KeychainAction::RequestDeleteIdentity(id.clone()), w, cx);
            dispatch(s, KeychainAction::ConfirmPendingDelete, w, cx);
            let vault = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
            assert!(vault.payload().identities.iter().all(|i| i.id != id));
            assert!(vault
                .load_secret(&format!("identity:password:{id}"))
                .unwrap()
                .is_none());
        })
    });
    app.quit();
    std::fs::remove_dir_all(root).unwrap();
}

#[::core::prelude::v1::test]
fn notes_import_zero_preserves_selection_and_reports_localized_error() {
    use crate::chrome::overlays::{ToastHub, ToastKind};
    use crate::chrome::vault::notes::NotesAction;
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::super::ui_test_support::offline_window(dir.path());
    for (locale, expected) in [
        ("en", "No Markdown files were imported."),
        ("zh-CN", "没有导入任何 Markdown 文件。"),
    ] {
        ui.update(|w, cx| shell.update(cx, |s, cx| {
            s.appearance.update(cx, |store, cx| store.set_ui_language(locale, cx));
            s.vault_subpages.notes.selected_group = Some("Keep".into());
            assert!(s.apply_notes_io_action(&NotesAction::ImportMarkdown, w, cx));
        }));
        app.simulate_path_prompt_response(|_| Some(vec![dir.path().join("bad.zip")]));
        ui.run_until_parked();
        ui.read(|cx| {
            let notes = &shell.read(cx).vault_subpages.notes;
            assert_eq!(notes.selected_group.as_deref(), Some("Keep"));
            assert_eq!(notes.status_notice.as_deref(), Some(expected));
        });
        let toasts = ToastHub::global().snapshot();
        let toast = toasts.last().unwrap();
        assert_eq!(toast.kind, ToastKind::Error);
        assert_eq!(toast.message, expected);
    }
}

#[::core::prelude::v1::test]
fn notes_import_read_failure_preserves_view_and_releases_picker() {
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::super::ui_test_support::offline_window(dir.path());
    let path = dir.path().join("first.md");
    std::fs::write(&path, "# Test").unwrap();
    for attempt in 0..3 {
        ui.update(|w, cx| shell.update(cx, |s, cx| {
            assert!(!s.vault_subpages.notes.importing_markdown);
            if attempt == 0 {
                assert!(s.apply_notes_io_action(&NotesAction::SetCodeFontSize(19.), w, cx));
            }
            assert!(s.apply_notes_io_action(&NotesAction::ImportMarkdown, w, cx));
            assert!(s.apply_notes_io_action(&NotesAction::ImportMarkdown, w, cx));
            let messages = netcatty_ui::i18n::Messages::current(cx);
            let toasts = crate::chrome::overlays::ToastHub::global().snapshot();
            assert_eq!(toasts.last().unwrap().message, messages.text("notes.import.toast.inProgress"));
        }));
        app.simulate_path_prompt_response(|_| match attempt {
            0 => Some(vec![path.clone(), dir.path().join("missing.md")]),
            1 => None,
            _ => Some(vec![path.clone()]),
        });
        ui.run_until_parked();
        ui.read(|cx| {
            let page = &shell.read(cx).vault_subpages.notes;
            assert!(!page.importing_markdown);
            assert_eq!(page.notes.len(), usize::from(attempt == 2));
            assert_eq!(page.code_font_size_px, 19.);
            if attempt == 0 {
                let messages = netcatty_ui::i18n::Messages::current(cx);
                assert_eq!(page.status_notice.as_deref(), Some(messages.text("notes.import.toast.failed")));
            }
        });
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn notes_import_sidebar_opens_last_file_and_exports_pending_text() {
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::super::ui_test_support::offline_window(dir.path());
    let paths = ["one.md", "two.md"].map(|name| {
        let path = dir.path().join(name);
        std::fs::write(&path, name).unwrap();
        path
    });
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.side_panel_state.active_tab_id = "terminal-a".into();
        s.handle_sidebar_notes_action(NotesAction::ImportMarkdown, w, cx);
    }));
    app.simulate_path_prompt_response(|_| Some(paths.to_vec()));
    ui.run_until_parked();
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        let id = s.side_panel_state.notes.open_by_tab["terminal-a"].clone();
        assert_eq!(id, s.vault_subpages.notes.notes[1].id);
        assert_eq!(s.side_panel_state.notes.selected_note_id, id);
        s.side_panel_state.notes.drafts.insert(id.clone(), (1, "updated before debounce".into()));
        assert!(s.apply_notes_io_action(&NotesAction::ExportSingleNote(id), w, cx));
    }));
    let output = dir.path().join("export.md");
    app.simulate_new_path_selection(|_| Some(output.clone()));
    ui.run_until_parked();
    assert_eq!(std::fs::read_to_string(output).unwrap(), "updated before debounce");
    app.quit();
}

#[::core::prelude::v1::test]
fn notes_import_picker_keeps_target_and_skips_only_unsupported_files() {
    use crate::chrome::vault::notes::NotesAction;
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::super::ui_test_support::offline_window(dir.path());
    let first = "~~~sh\n# comment\n~~~\n**Über**\n===";
    let third = "# über";
    for (action, target, file, body) in [
        (NotesAction::ImportMarkdown, "Selected", "first.md", first),
        (NotesAction::ImportMarkdownInGroup("Ops/West".into()), "Ops/West", "second.txt", "second.txt"),
        (NotesAction::ImportMarkdown, "Selected", "third.md", third),
    ] {
        let path = dir.path().join(file);
        std::fs::write(&path, body).unwrap();
        ui.update(|w, cx| shell.update(cx, |s, cx| {
            s.vault_subpages.notes.apply(NotesAction::SelectGroup("Selected".into()));
            assert!(s.apply_notes_io_action(&action, w, cx));
            s.vault_subpages.notes.selected_group = Some("Changed".into());
        }));
        app.simulate_path_prompt_response(|opts| {
            assert!(opts.files && opts.multiple && !opts.directories);
            Some(vec![path.clone(), dir.path().join("bad.zip")])
        });
        ui.run_until_parked();
        ui.read(|cx| {
            let notes = &shell.read(cx).vault_subpages.notes;
            let messages = netcatty_ui::i18n::Messages::current(cx);
            assert_eq!(notes.status_notice, Some(messages.format("notes.import.toast.success", &[("count", "1")])));
            let toasts = crate::chrome::overlays::ToastHub::global().snapshot();
            assert_eq!(toasts.last().unwrap().message, messages.format("notes.import.toast.skipped", &[("count", "1")]));
            let note = notes.notes.iter().find(|n| n.id == notes.selected_note_id).unwrap();
            assert_eq!(note.markdown, body);
            assert_eq!(note.group, target);
        });
    }

    let output = dir.path().join("notes.zip");
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        assert!(s.apply_notes_io_action(&NotesAction::ExportNotes, w, cx));
    }));
    app.simulate_new_path_selection(|_| Some(output.clone()));
    ui.run_until_parked();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(output).unwrap()).unwrap();
    assert_eq!(archive.len(), 3);
    for (name, body) in [
        ("Selected/Über.md", first),
        ("Ops/West/second.md", "second.txt"),
        ("Selected/über-2.md", third),
    ] {
        let entry = archive.by_name(name).unwrap();
        assert_eq!(std::io::read_to_string(entry).unwrap(), body);
    }
}

#[::core::prelude::v1::test]
fn notes_empty_folder_and_group_context_menu_subfolder_and_inline_rename() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(dir.path());
    ui.update(|w, cx| {
        w.activate_window();
        shell.update(cx, |s, cx| {
            s.handle_vault_action(
                VaultAction::SelectNavSection(VaultNavSection::Notes),
                w,
                cx,
            );
            s.handle_vault_action(
                VaultAction::Subpage(VaultSubpageAction::Notes(
                    NotesAction::CreateGroupWithName("EmptyOps".into()),
                )),
                w,
                cx,
            );
            cx.notify();
        });
        w.render_frame(cx);
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));

    // 1. Selecting an empty folder & clicking New Note creates inside that folder.
    click(&mut ui, "note-group-EmptyOps");
    ui.read(|cx| {
        let notes = &shell.read(cx).vault_subpages.notes;
        assert!(notes.selected_note_id.is_empty());
        assert_eq!(notes.selected_group.as_deref(), Some("EmptyOps"));
    });
    click(&mut ui, "notes-new");
    ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.vault_subpages.notes.notes.len(), 1);
        assert_eq!(s.vault_subpages.notes.notes[0].group, "EmptyOps");
        let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        assert_eq!(reopened.payload().notes[0].group.as_deref(), Some("EmptyOps"));
    });

    click(&mut ui, "notes-group-more-EmptyOps");
    assert!(ui.debug_bounds("notes-group-context").is_some());
    click(&mut ui, "notes-group-more-EmptyOps");
    assert!(ui.debug_bounds("notes-group-context").is_none());
    // 2. Folder context menu exposes all 6 items; New Folder creates a nested subfolder.
    menu(&mut ui, "note-group-EmptyOps");
    for item_id in [
        "notes-group-context",
        "notes-group-new-note",
        "notes-group-new-folder",
        "notes-group-import",
        "notes-group-export",
        "notes-group-rename",
        "notes-group-delete",
    ] {
        assert!(
            ui.debug_bounds(item_id).is_some(),
            "missing context menu item {item_id}"
        );
    }
    click(&mut ui, "notes-group-new-folder");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("notes-new-folder-row").is_some());
    ui.simulate_input("Runbooks");
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("note-group-EmptyOps/Runbooks").is_some());

    // 3. Context-menu New Note inside nested subfolder targets that subfolder.
    menu(&mut ui, "note-group-EmptyOps/Runbooks");
    click(&mut ui, "notes-group-new-note");
    ui.read(|cx| {
        let notes = &shell.read(cx).vault_subpages.notes;
        assert_eq!(notes.notes.len(), 2);
        assert_eq!(notes.notes[1].group, "EmptyOps/Runbooks");
    });

    // 4. Inline folder rename cascades subtree paths and persists to disk.
    menu(&mut ui, "note-group-EmptyOps");
    click(&mut ui, "notes-group-rename");
    assert!(ui.debug_bounds("notes-group-inline-rename").is_some());
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    ui.simulate_input("Infra");
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));

    assert!(ui.debug_bounds("note-group-Infra").is_some());
    assert!(ui.debug_bounds("note-group-Infra/Runbooks").is_some());
    assert!(ui.debug_bounds("note-group-EmptyOps").is_none());

    ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.vault_subpages.notes.notes[0].group, "Infra");
        assert_eq!(s.vault_subpages.notes.notes[1].group, "Infra/Runbooks");
        let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        let p = reopened.payload();
        assert!(p.note_groups.iter().any(|g| g == "Infra"));
        assert!(p.note_groups.iter().any(|g| g == "Infra/Runbooks"));
        assert_eq!(p.notes[0].group.as_deref(), Some("Infra"));
        assert_eq!(p.notes[1].group.as_deref(), Some("Infra/Runbooks"));
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn notes_outline_click_tracks_active_heading_and_scrolls_editor() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(dir.path());
    let mut md = String::from("# Top Heading\n\n");
    for i in 1..=55 {
        md.push_str(&format!("Paragraph line {i} with operational details.\n\n"));
    }
    md.push_str("Target Heading\n--------------\n\nTarget paragraph body.\n\n");
    for i in 56..=80 {
        md.push_str(&format!("Tail line {i} after target.\n\n"));
    }

    let (note_id, target_line) = ui.update(|w, cx| {
        w.activate_window();
        let res = shell.update(cx, |s, cx| {
            s.handle_vault_action(
                VaultAction::SelectNavSection(VaultNavSection::Notes),
                w,
                cx,
            );
            s.handle_vault_action(
                VaultAction::Subpage(VaultSubpageAction::Notes(NotesAction::CreateNote)),
                w,
                cx,
            );
            let nid = s.vault_subpages.notes.selected_note_id.clone();
            s.handle_vault_action(
                VaultAction::Subpage(VaultSubpageAction::Notes(
                    NotesAction::UpdateNoteMarkdown(nid.clone(), md.clone()),
                )),
                w,
                cx,
            );
            let headings = netcatty_notes_core::extract_note_headings(&md);
            assert_eq!(headings.len(), 2);
            (nid, headings[1].line)
        });
        w.render_frame(cx);
        res
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));

    click(&mut ui, "note-outline-toggle");
    assert!(ui.debug_bounds("note-outline-item-0").is_some());
    let first = ui.debug_bounds("note-outline-item-0").unwrap();
    let second = ui.debug_bounds("note-outline-item-1").unwrap();
    assert_eq!(second.size.height, px(32.));
    assert_eq!(second.top() - first.bottom(), px(2.));
    click(&mut ui, "note-outline-item-0");
    click(&mut ui, "note-outline-close");
    click(&mut ui, "note-outline-toggle");
    assert!(ui.read(|cx| shell.read(cx).vault_subpages.notes.active_heading_id.is_none()));

    click(&mut ui, "note-outline-item-1");
    for _ in 0..4 {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    }

    ui.update(|w, cx| {
        let s = shell.read(cx);
        let active_id = s.vault_subpages.notes.active_heading_id.as_deref();
        assert!(active_id.is_some_and(|id| id.contains("target-heading")));
        let scroll_y = crate::chrome::vault::notes::note_block_editor_scroll_y(
            w.window_handle().window_id(),
            &note_id,
            s.vault_subpages.notes.editor_rev,
            "live",
            cx,
        )
        .unwrap();
        assert!(
            scroll_y < -20.0,
            "expected LivePreview editor to scroll down to target heading, got scroll_y={scroll_y}"
        );
    });

    let saved_mode = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap()
        .local_ui::<String>(crate::chrome::vault::notes::NoteEditorMode::STORAGE_KEY);
    // The source outline scrolls independently of the current text selection.
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(
                VaultAction::Subpage(VaultSubpageAction::Notes(
                    NotesAction::SetEditorMode(
                        crate::chrome::vault::notes::NoteEditorMode::Source,
                    ),
                )),
                w,
                cx,
            );
            assert_eq!(saved_mode().as_deref(), Some("source"));
        });
        w.render_frame(cx);
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));

    let source = ui.update(|w, cx| {
        let s = shell.read(cx);
        crate::chrome::vault::notes::note_source_editor_entity(
            w.window_handle().window_id(),
            &note_id,
            s.vault_subpages.notes.editor_rev,
            cx,
        )
        .unwrap()
    });
    ui.update(|w, cx| {
        source.update(cx, |ed, cx| ed.set_selected_range(2..7, cx));
        w.render_frame(cx);
    });
    ui.update(|_, cx| cx.set_reduce_motion(false));
    click(&mut ui, "note-outline-item-1");
    let target = -((target_line - 1) as f64 * 24.0 - 12.0);
    let during = ui.read(|cx| source.read(cx).scroll_y_f64());
    assert!(target < during && during < 0.0, "expected an intermediate offset, got {during}");
    // Redirect while the first animation still has callbacks pending.
    click(&mut ui, "note-outline-item-0");
    ui.update(|w, cx| {
        for _ in 0..12 {
            w.simulate_next_frame(cx);
            w.render_frame(cx);
        }
        assert_eq!(source.read(cx).scroll_y_f64(), 0.0);
    });
    for (item, offset) in [
        ("note-outline-item-1", target),
        ("note-outline-item-0", 0.0),
    ] {
        click(&mut ui, item);
        ui.run_until_parked();
        ui.update(|w, cx| {
            for _ in 0..12 {
                w.simulate_next_frame(cx);
                w.render_frame(cx);
            }
            let ed = source.read(cx);
            assert_eq!(ed.selected_range(), 2..7);
            assert_eq!(ed.scroll_y_f64(), offset);
        });
    }

    ui.update(|_, cx| cx.set_reduce_motion(true));
    click(&mut ui, "note-outline-item-1");
    ui.read(|cx| {
        assert_eq!(source.read(cx).scroll_y_f64(), target);
        assert_eq!(source.read(cx).selected_range(), 2..7);
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn notes_first_checkbox_press_routes_undo_to_body() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(dir.path());
    let source = "Intro beta\n\n- [ ] first\n- [X] second\n\n\nEnd\n";
    let id = ui.update(|w, cx| {
        w.activate_window();
        shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Notes), w, cx);
            s.handle_vault_action(VaultAction::Subpage(VaultSubpageAction::Notes(NotesAction::CreateNote)), w, cx);
            let id = s.vault_subpages.notes.selected_note_id.clone();
            s.handle_vault_action(VaultAction::Subpage(VaultSubpageAction::Notes(
                NotesAction::UpdateNoteMarkdown(id.clone(), source.into()),
            )), w, cx);
            id
        })
    });
    for _ in 0..2 {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    }
    let start = ui.update(|w, cx| {
        w.blur(cx);
        let rev = shell.read(cx).vault_subpages.notes.editor_rev;
        crate::chrome::vault::notes::note_block_editor_text_point(
            w.window_handle().window_id(), &id, rev, "live", "f", w, cx,
        ).unwrap()
    });
    let content = |ui: &mut VisualTestContext| ui.read(|cx| shell.read(cx).vault_subpages.notes.notes[0].markdown.clone());
    ui.simulate_click(point(start.x - px(14.), start.y), Modifiers::default());
    ui.run_until_parked();
    assert_eq!(content(&mut ui), source.replace("[ ]", "[x]"));
    ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-z" } else { "ctrl-z" });
    ui.run_until_parked();
    assert_eq!(content(&mut ui), source);
    let intro = ui.update(|w, cx| {
        let rev = shell.read(cx).vault_subpages.notes.editor_rev;
        crate::chrome::vault::notes::note_block_editor_text_point(
            w.window_handle().window_id(), &id, rev, "live", "Intro", w, cx,
        ).unwrap()
    });
    ui.simulate_click(intro, Modifiers::default());
    ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-right" } else { "end" });
    ui.simulate_input("z");
    ui.run_until_parked();
    let expected = source.replace("beta", "betaz");
    assert_eq!(content(&mut ui), expected);
    app.quit();
    let reopened = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    assert_eq!(reopened.payload().notes.iter().find(|n| n.id == id).unwrap().content, expected);
}

#[::core::prelude::v1::test]
fn notes_language_menu_preserves_mixed_fences_and_requires_refocus() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(dir.path());
    let source = "```rust\nalpha\n```\n\nMiddle\n\n```js\nsecond β\n```\n\n> ```sql\n> quoted\n> ```";
    let id = ui.update(|w, cx| {
        w.activate_window();
        shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Notes), w, cx);
            s.handle_vault_action(VaultAction::Subpage(VaultSubpageAction::Notes(NotesAction::CreateNote)), w, cx);
            let id = s.vault_subpages.notes.selected_note_id.clone();
            s.handle_vault_action(VaultAction::Subpage(VaultSubpageAction::Notes(
                NotesAction::UpdateNoteMarkdown(id.clone(), source.into()),
            )), w, cx);
            id
        })
    });
    let draw = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    draw(&mut ui);
    draw(&mut ui);
    let (target, caret) = ui.update(|w, cx| {
        let rev = shell.read(cx).vault_subpages.notes.editor_rev;
        let mut position = |text| crate::chrome::vault::notes::note_block_editor_text_point(
            w.window_handle().window_id(), &id, rev, "live", text, w, cx,
        ).unwrap();
        (position("second"), position("alpha"))
    });
    let content = |ui: &mut VisualTestContext| ui.read(|cx| shell.read(cx).vault_subpages.notes.notes[0].markdown.clone());
    for keys in ["escape", "down enter"] {
        ui.simulate_click(caret, Modifiers::default());
        ui.simulate_mouse_move(target, None, Modifiers::default());
        draw(&mut ui);
        let copy = ui.debug_bounds("note-fence-copy").unwrap();
        // The focused and hovered fences can both have visible copy buttons.
        let trigger = point(copy.center().x - px(32.), target.y + px(12.));
        ui.simulate_mouse_move(trigger, None, Modifiers::default());
        ui.simulate_click(trigger, Modifiers::default());
        draw(&mut ui);
        ui.simulate_keystrokes(keys);
        draw(&mut ui);
        ui.simulate_keystrokes("x");
        draw(&mut ui);
        if keys == "escape" {
            assert_eq!(content(&mut ui), source);
        }
    }
    let changed = content(&mut ui);
    assert_eq!(changed, source.replace("```js", "```bash"));
    ui.simulate_mouse_move(caret, None, Modifiers::default());
    ui.simulate_click(caret, Modifiers::default());
    draw(&mut ui);
    ui.simulate_input("Z");
    draw(&mut ui);
    let edited = content(&mut ui);
    assert!(edited.starts_with("```rust\n") && edited.split('\n').nth(1).unwrap().contains('Z'), "{edited:?}");
    assert_eq!(edited.replace('Z', ""), changed);
    app.quit();
    let reopened = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let note = reopened.payload().notes.iter().find(|n| n.id == id).unwrap();
    assert_eq!(note.content, edited);
}

#[::core::prelude::v1::test]
fn notes_inline_host_picker_and_clickable_host_and_external_links() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(dir.path());
    let external_urls = std::sync::Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let external_rec = std::sync::Arc::clone(&external_urls);

    ui.update(|w, cx| {
        w.activate_window();
        shell.update(cx, |s, cx| {
            s.open_external_url = Some(std::sync::Arc::new(move |url| {
                external_rec.lock().push(url.to_owned());
                Ok(())
            }));
            let vr = s.vault_runtime.as_mut().unwrap();
            let mut payload = vr.payload().clone();
            payload.hosts.push(netcatty_domain::models::Host {
                id: "host-prod-1".into(),
                label: "prod-bastion".into(),
                hostname: "10.2.0.32".into(),
                username: "ops".into(),
                port: Some(2222),
                protocol: Some(netcatty_domain::models::HostProtocol::BuiltIn(
                    netcatty_domain::models::BuiltInHostProtocol::Ssh,
                )),
                ..Default::default()
            });
            vr.replace_payload(payload).unwrap();
            s.refresh_named_rows();

            s.handle_vault_action(
                VaultAction::SelectNavSection(VaultNavSection::Notes),
                w,
                cx,
            );
            s.handle_vault_action(
                VaultAction::Subpage(VaultSubpageAction::Notes(NotesAction::CreateNote)),
                w,
                cx,
            );
        });
        w.render_frame(cx);
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));

    // 1. Typing `@prod` inside LivePreview opens the inline host picker.
    click(&mut ui, "note-live-preview-canvas");
    ui.run_until_parked();
    ui.simulate_input("Check @prod");
    for _ in 0..3 {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    }
    assert!(ui.debug_bounds("note-host-picker").is_some());
    assert!(ui.debug_bounds("note-host-picker-item-0").is_some());

    // 2. Selecting the item replaces `@prod` with a Markdown SSH deep link.
    click(&mut ui, "note-host-picker-item-0");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("note-host-picker").is_none());

    let note_id = ui.read(|cx| {
        let notes = &shell.read(cx).vault_subpages.notes;
        let note = &notes.notes[0];
        assert!(
            note.markdown
                .contains("[prod-bastion](ssh://ops@10.2.0.32:2222)"),
            "unexpected markdown after host pick: {}",
            note.markdown
        );
        note.id.clone()
    });

    // 3. Clicking links in Reading mode opens external URLs and connects to saved hosts.
    let reading_md = "[prod-bastion](ssh://ops@10.2.0.32:2222) and [Docs](https://netcatty.app/docs)";
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(
                VaultAction::Subpage(VaultSubpageAction::Notes(
                    NotesAction::UpdateNoteMarkdown(note_id.clone(), reading_md.into()),
                )),
                w,
                cx,
            );
            s.handle_vault_action(
                VaultAction::Subpage(VaultSubpageAction::Notes(
                    NotesAction::SetEditorMode(
                        crate::chrome::vault::notes::NoteEditorMode::Reading,
                    ),
                )),
                w,
                cx,
            );
            assert_eq!(SettingsRuntime::open_in_dir(dir.path().into()).unwrap()
                .local_ui::<String>(crate::chrome::vault::notes::NoteEditorMode::STORAGE_KEY)
                .as_deref(), Some("preview"));
        });
        w.render_frame(cx);
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));

    let docs_pt = ui.update(|w, cx| {
        let rev = shell.read(cx).vault_subpages.notes.editor_rev;
        crate::chrome::vault::notes::note_block_editor_text_point(
            w.window_handle().window_id(),
            &note_id,
            rev,
            "read",
            "Docs",
            w,
            cx,
        )
        .unwrap()
    });
    ui.simulate_event(MouseDownEvent {
        position: docs_pt,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    ui.simulate_event(MouseUpEvent {
        position: docs_pt,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    ui.run_until_parked();
    assert_eq!(
        external_urls.lock().as_slice(),
        &["https://netcatty.app/docs".to_string()]
    );

    let host_pt = ui.update(|w, cx| {
        let rev = shell.read(cx).vault_subpages.notes.editor_rev;
        crate::chrome::vault::notes::note_block_editor_text_point(
            w.window_handle().window_id(),
            &note_id,
            rev,
            "read",
            "prod-bastion",
            w,
            cx,
        )
        .unwrap()
    });
    ui.simulate_event(MouseDownEvent {
        position: host_pt,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    ui.simulate_event(MouseUpEvent {
        position: host_pt,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    ui.run_until_parked();
    ui.read(|cx| {
        let s = shell.read(cx);
        assert!(
            s.tabs.iter().any(|t| t.host_id.as_deref() == Some("host-prod-1")),
            "expected clicking host link in Reading mode to open terminal tab for host-prod-1"
        );
        assert_eq!(s.side_panel_state.focused_tool(), Some(SidePanelTool::Notes));
        assert_eq!(s.side_panel_state.notes.open_by_tab[&s.active_tab_id], note_id);
    });

    app.quit();
}

#[::core::prelude::v1::test]
fn vault_proxy_roundtrip_click_cancel_validate_and_reopen() {
    let temp = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(temp.path());
    let profiles = || {
        VaultRuntime::open_in_dir(temp.path().into(), true)
            .unwrap().payload().proxy_profiles.clone()
    };
    let fill = |ui: &mut VisualTestContext, port: &str| {
        ui.update(|w, cx| {
            let rev = shell.read(cx).vault_subpages.proxies.form_rev;
            for (key, value) in [("name", "Offline Proxy"), ("host", "proxy.invalid"), ("port", port), ("pass", "   ")] {
                UiInputRegistry::set_value(&format!("vault.proxies.form.{rev}.{key}"), value, w, cx);
            }
            w.render_frame(cx);
        });
    };
    click(&mut ui, "vault-nav-proxies");
    click(&mut ui, "proxies-new-btn");
    fill(&mut ui, "8123");
    click(&mut ui, "proxies-aside-close");
    assert!(profiles().is_empty());
    click(&mut ui, "proxies-new-btn");
    fill(&mut ui, "65536");
    click(&mut ui, "proxies-aside-save");
    assert!(profiles().is_empty());
    assert!(ui.read(|cx| shell.read(cx).vault_subpages.proxies.validation_error.is_some()));
    let port_error = ui.read(|cx| crate::chrome::i18n::Messages::current(cx).text("proxyProfiles.error.port"));
    let hub = crate::chrome::overlays::ToastHub::global();
    let notice = hub.snapshot().into_iter().find(|t| t.message == port_error).unwrap();
    assert!(hub.dismiss(&notice.id));
    ui.update(|w, cx| w.render_frame(cx));
    fill(&mut ui, "8.123e3");
    let pass = ui.read(|cx| {
        let rev = shell.read(cx).vault_subpages.proxies.form_rev;
        format!("vault.proxies.form.{rev}.pass")
    });
    let lock = temp.path().join("vault.lock");
    let held = temp.path().join("held");
    if lock.exists() { std::fs::rename(&lock, &held).unwrap(); }
    std::fs::create_dir(&lock).unwrap();
    click(&mut ui, "proxies-aside-save");
    std::fs::remove_dir(&lock).unwrap();
    if held.exists() { std::fs::rename(&held, &lock).unwrap(); }
    ui.update(|w, cx| {
        let page = &shell.read(cx).vault_subpages.proxies;
        assert!(page.aside_open && page.profiles.is_empty() && page.validation_error.is_none());
        assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), &pass, cx), "   ");
    });
    let notice = hub.snapshot().into_iter().find(|t| t.message.contains("vault lock")).unwrap();
    hub.dismiss(&notice.id);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "proxies-aside-save");
    ui.update(|w, cx| {
        assert!(UiInputRegistry::value(w.window_handle().window_id(), &pass, cx).is_empty());
    });
    let saved = profiles();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].config.host, "proxy.invalid");
    assert_eq!(saved[0].config.port, 8123);
    assert_eq!(saved[0].label, "Offline Proxy");
    ui.read(|cx| {
        let shell = shell.read(cx);
        assert!(shell.vault_subpages.proxies.profiles[0].has_auth);
        let reopened = shell.vault_runtime.as_ref().unwrap().reopen().unwrap();
        let profile = &reopened.payload().proxy_profiles[0];
        assert_eq!(reopened.proxy_profile_password(profile).unwrap().as_deref(), Some("   "));
    });
}

#[::core::prelude::v1::test]
fn identity_and_proxy_choice_reopen_after_cancel_and_save() {
    let temp = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(temp.path());
    let identities = || {
        VaultRuntime::open_in_dir(temp.path().into(), true)
            .unwrap().payload().identities.clone()
    };
    let fill = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            let rev = shell.read(cx).vault_subpages.keychain.form_rev;
            for (key, value) in [("name", "Offline Operator"), ("user", "demo"), ("domain", "LAB")] {
                UiInputRegistry::set_value(&format!("vault.keychain.form.{rev}.ident.{key}"), value, w, cx);
            }
            w.render_frame(cx);
        });
    };
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "keychain-new-identity-btn");
    fill(&mut ui);
    click(&mut ui, "keychain-aside-close");
    assert!(identities().is_empty());
    click(&mut ui, "keychain-new-identity-btn");
    click(&mut ui, "keychain-ident-save");
    assert!(identities().is_empty());
    fill(&mut ui);
    click(&mut ui, "keychain-ident-save");
    let saved = identities();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].domain.as_deref(), Some("LAB"));
    assert_eq!(saved[0].username, "demo");
    click(&mut ui, "vault-nav-proxies");
    click(&mut ui, "proxies-new-btn");
    assert!(ui.debug_bounds("proxy-identity-select").is_some());
}

#[::core::prelude::v1::test]
fn certificate_entry_accepts_key_pair_or_certificate_but_never_an_empty_path() {
    let temp = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(temp.path());
    let vault = ui.read(|cx| shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap());
    let keys = || vault.reopen().unwrap().payload().keys.clone();
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "keychain-import-cert-btn");
    assert!(ui.debug_bounds("keychain-ca-principals").is_none());
    click(&mut ui, "keychain-import-advanced");
    assert!(ui.debug_bounds("keychain-ca-principals").is_some());
    click(&mut ui, "keychain-ca-principals");
    assert!(ui.debug_bounds("keychain-confirm-import-cert").is_some());
    click(&mut ui, "keychain-aside-close");
    assert!(keys().is_empty());
    click(&mut ui, "keychain-import-cert-btn");
    click(&mut ui, "keychain-import-advanced");
    ui.update(|w,cx| {
        let rev = shell.read(cx).vault_subpages.keychain.form_rev;
        for (key, value) in [("label","Offline"), ("path","/offline/nonexistent")] {
            UiInputRegistry::set_value(&format!("vault.keychain.form.{rev}.imp.{key}"), value, w,cx);
        }
        w.render_frame(cx);
    });
    click(&mut ui, "keychain-import-advanced");
    click(&mut ui,"keychain-confirm-import");
    assert!(keys().is_empty());
    assert!(ui.read(|cx|shell.read(cx).vault_subpages.keychain.status_banner.is_none()));
    for with_key in [false, true] {
        ui.update(|w,cx| {
            shell.update(cx,|s,cx|{
                let page = &mut s.vault_subpages.keychain;
                page.draft_import_label = format!("Offline {with_key}");
                page.draft_import_certificate = format!("ssh-ed25519-cert-v01@openssh.com synthetic-{with_key}");
                if with_key { page.draft_import_private_key = "synthetic-placeholder".into(); }
                page.form_rev += 1;
                cx.notify();
            });
            w.render_frame(cx);
        });
        if !with_key {
            click(&mut ui, "keychain-confirm-import");
            assert!(keys().is_empty(), "ordinary Save Key requires a private key");
            click(&mut ui, "keychain-import-advanced");
        }
        let save = ui.debug_bounds("keychain-confirm-import").unwrap();
        assert_eq!(save.size.height, px(44.));
        ui.simulate_event(gpui_kit::ScrollEvent {
            position: gpui_kit::point(save.left() - px(6.), px(420.)),
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-600.))),
            ..Default::default()
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("keychain-confirm-import").unwrap().center().y
            < ui.update(|w, _| w.viewport_size().height));
        click(&mut ui, "keychain-confirm-import");
        assert_eq!(keys().len(), if with_key { 2 } else { 1 });
        if !with_key { click(&mut ui, "keychain-import-cert-btn"); }
    }
    let saved = keys();
    assert_eq!(saved.len(), 2);
    assert!(saved.iter().all(|k| k.certificate.is_some()));
    assert!(saved.iter().any(|k| k.private_key == "synthetic-placeholder"));
}

#[::core::prelude::v1::test]
fn keychain_import_saves_path_only_with_advanced_open() {
    let temp = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(temp.path());
    ui.simulate_resize(gpui_kit::size(px(1250.), px(1150.)));
    click(&mut ui, "vault-nav-keys");
    for reopen in [false, true] {
        click(&mut ui, "keychain-import-btn");
        click(&mut ui, "keychain-import-advanced");
        let label = format!("Offline {reopen}");
        let pem = format!("synthetic-placeholder-{reopen}");
        let path = "/offline/synthetic-key";
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let page = &mut s.vault_subpages.keychain;
                page.draft_import_label = label.clone();
                page.draft_import_private_key = pem.clone();
                page.form_rev += 1;
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.update(|w, cx| {
            let rev = shell.read(cx).vault_subpages.keychain.form_rev;
            let key = format!("vault.keychain.form.{rev}.imp.path");
            UiInputRegistry::set_value(&key, path, w, cx);
            w.render_frame(cx);
            assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), &key, cx), path);
        });
        click(&mut ui, "keychain-import-advanced");
        if reopen {
            click(&mut ui, "keychain-import-advanced");
        }
        click(&mut ui, "keychain-confirm-import");
        let vault = ui.read(|cx| shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap());
        let key = vault.payload().keys.iter().find(|key| key.label == label)
            .unwrap_or_else(|| panic!("missing import for {label}"));
        assert_eq!(key.private_key, pem);
        assert_eq!(key.file_path.as_deref(), reopen.then_some(path));
    }
}

#[::core::prelude::v1::test]
fn keychain_file_picker_preserves_label_and_passphrase_draft() {
    let temp = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::super::ui_test_support::offline_window(temp.path());
    let file = temp.path().join("fixture.pem");
    std::fs::write(&file, "\u{feff}synthetic-placeholder").unwrap();
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "keychain-import-cert-btn");
    let prefix = ui.update(|w, cx| {
        let rev = shell.read(cx).vault_subpages.keychain.form_rev;
        let prefix = format!("vault.keychain.form.{rev}.imp.");
        UiInputRegistry::set_value(&format!("{prefix}label"), "Keep", w, cx);
        UiInputRegistry::set_value(&format!("{prefix}pass"), "fixture-only", w, cx);
        w.render_frame(cx);
        prefix
    });
    super::super::ui_test_support::scroll_click(&mut ui, "keychain-import-from-file");
    app.simulate_path_prompt_response(|_| Some(vec![file.clone()]));
    ui.run_until_parked();
    ui.update(|w, cx| {
        w.render_frame(cx);
        let owner = w.window_handle().window_id();
        assert_eq!(UiInputRegistry::value(owner, &format!("{prefix}label"), cx), "Keep");
        assert_eq!(UiInputRegistry::value(owner, &format!("{prefix}pass"), cx), "fixture-only");
        assert_eq!(shell.read(cx).vault_subpages.keychain.draft_import_private_key, "synthetic-placeholder");
    });
    // The exported copy must not disclose the path of the source file.
    click(&mut ui, "keychain-confirm-import");
    let saved = ui.read(|cx| shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap());
    let key = saved.payload().keys.iter().find(|k| k.label == "Keep").unwrap();
    assert_eq!(key.private_key, "synthetic-placeholder");
    assert!(key.file_path.is_none());
    assert!(!serde_json::to_string(key).unwrap().contains(file.to_str().unwrap()));
}

#[::core::prelude::v1::test]
fn new_key_uses_full_width_fields_without_an_inner_card() {
    let temp = tempfile::tempdir().unwrap();
    let (_app, _shell, mut ui) = super::super::ui_test_support::offline_window(temp.path());
    ui.simulate_resize(gpui_kit::size(px(1250.),px(900.)));
    click(&mut ui, "vault-nav-keys");
    for trigger in ["keychain-import-btn", "keychain-import-cert-btn"] {
        click(&mut ui, trigger);
        let private = ui.debug_bounds("keychain.field.privateKeyRequired").unwrap();
        let public = ui.debug_bounds("keychain.field.publicKey").unwrap();
        let save = ui.debug_bounds("keychain-confirm-import").unwrap();
        assert_eq!(private.size.height, px(144.));
        assert_eq!(public.size.height, px(104.));
        assert_eq!(private.size.width, save.size.width);
        assert_eq!(private.left(), save.left());
        assert_eq!(save.size.height, px(44.));
        assert!(save.bottom() <= px(900.));
        let start=ui.debug_bounds("keychain-private-resize").unwrap().center();
        let end=start+gpui_kit::point(px(0.),px(52.));
        ui.simulate_mouse_down(start,MouseButton::Left,Default::default());
        ui.simulate_mouse_move(end,Some(MouseButton::Left),Default::default());
        ui.simulate_mouse_up(end,MouseButton::Left,Default::default());
        ui.update(|w,cx| w.render_frame(cx));
        assert_eq!(ui.debug_bounds("keychain.field.privateKeyRequired").unwrap().size.height,px(196.));
        assert_eq!(ui.debug_bounds("keychain-confirm-import").unwrap().size.height, px(44.));
        assert_eq!(ui.debug_bounds("keychain.field.publicKey").unwrap().size.height,px(104.));
        assert!(ui.debug_bounds("keychain-ca-principals").is_none());
        // A shorter window must keep the enlarged editor and allow scrolling
        // the form from its gutter without stealing wheel events from the PEM.
        ui.simulate_resize(gpui_kit::size(px(980.), px(640.)));
        ui.update(|w, cx| w.render_frame(cx));
        let editor = ui.debug_bounds("keychain.field.privateKeyRequired").unwrap();
        assert_eq!(editor.size.height, px(196.));
        ui.simulate_event(gpui_kit::ScrollEvent {
            position: gpui_kit::point(editor.left() - px(6.), px(330.)),
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-800.))),
            ..Default::default()
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        let save = ui.debug_bounds("keychain-confirm-import").unwrap();
        assert_eq!(save.left(), editor.left());
        assert_eq!(save.size.width, editor.size.width);
        assert!(save.bottom() <= px(640.) && save.top() > px(40.), "{save:?}");
        ui.simulate_resize(gpui_kit::size(px(1250.), px(900.)));
        ui.update(|w, cx| w.render_frame(cx));
        click(&mut ui, "keychain-aside-close");
    }
}

#[::core::prelude::v1::test]
fn keychain_pending_generation_skips_disabled_choices_in_tab_order() {
    use crate::chrome::vault::keychain::KeychainAside;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    click(&mut ui, "vault-nav-keys");
    ui.update(|w, cx| {
        w.activate_window();
        shell.update(cx, |s, cx| {
            let page = &mut s.vault_subpages.keychain;
            page.apply(KeychainAction::OpenAside(KeychainAside::Generate));
            page.apply(KeychainAction::SelectGenerateAlgo("RSA"));
            cx.notify();
        });
        w.render_frame(cx);
        let rev = shell.read(cx).vault_subpages.keychain.form_rev;
        UiInputRegistry::focus(&format!("vault.keychain.form.{rev}.gen.label"), w, cx);
        w.focus_next(cx);
        let algorithm = w.focused(cx).unwrap();
        w.focus_next(cx);
        let size = w.focused(cx).unwrap();
        assert_ne!(algorithm, size);
        let request = shell.update(cx, |s, cx| {
            let request = s.vault_subpages.keychain.begin_software_generation().unwrap();
            s.focus_handle.focus(w, cx);
            cx.notify();
            request
        });
        w.render_frame(cx);
        for _ in 0..40 {
            w.focus_next(cx);
            assert!(!algorithm.is_focused(w) && !size.is_focused(w), "busy choice remained focusable");
        }
        shell.update(cx, |s, cx| {
            assert!(s.vault_subpages.keychain.finish_software_generation(request));
            cx.notify();
        });
        w.render_frame(cx);
        UiInputRegistry::focus(&format!("vault.keychain.form.{rev}.gen.label"), w, cx);
        w.focus_next(cx);
        w.press("space", cx);
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("gen-algo-list-option-2").is_some());
}

#[::core::prelude::v1::test]
fn keychain_late_file_picker_cannot_replace_a_newer_drop() {
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::super::ui_test_support::offline_window(dir.path());
    let old = dir.path().join("old.key");
    let newer = dir.path().join("new.pem");
    std::fs::write(&old, "older fixture").unwrap();
    std::fs::write(&newer, "latest fixture").unwrap();
    ui.simulate_resize(gpui_kit::size(px(1300.), px(1200.)));
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "keychain-import-btn");
    ui.update(|w, _| w.activate_window());
    click(&mut ui, "keychain-import-from-file");
    let position = ui.debug_bounds("keychain-import-drop").unwrap().center();
    ui.simulate_event(FileDropEvent::Entered {
        position, paths: ExternalPaths(vec![newer].into()),
    });
    ui.simulate_event(FileDropEvent::Pending { position });
    ui.simulate_event(FileDropEvent::Submit { position });
    ui.simulate_event(FileDropEvent::Ended);
    ui.run_until_parked();
    ui.read(|cx| assert_eq!(shell.read(cx).vault_subpages.keychain.draft_import_label, "new"));
    app.simulate_path_prompt_response(|_| Some(vec![old]));
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    ui.read(|cx| {
        let page = &shell.read(cx).vault_subpages.keychain;
        assert_eq!(page.draft_import_label, "new");
        assert_eq!(page.draft_import_private_key, "latest fixture");
    });
}

#[::core::prelude::v1::test]
fn keychain_late_file_picker_preserves_manual_private_key_edits() {
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::super::ui_test_support::offline_window(dir.path());
    let old = dir.path().join("old.key");
    std::fs::write(&old, "older fixture").unwrap();
    ui.simulate_resize(gpui_kit::size(px(1300.), px(1200.)));
    click(&mut ui, "vault-nav-keys");
    click(&mut ui, "keychain-import-btn");
    ui.update(|w, _| w.activate_window());
    click(&mut ui, "keychain-import-from-file");
    click(&mut ui, "keychain.field.privateKeyRequired");
    ui.simulate_input("manual fixture");
    ui.run_until_parked();
    app.simulate_path_prompt_response(|_| Some(vec![old]));
    ui.run_until_parked();
    ui.update(|w, cx| {
        w.render_frame(cx);
        let page = &shell.read(cx).vault_subpages.keychain;
        assert!(page.draft_import_label.is_empty());
        let label = format!("vault.keychain.form.{}.imp.label", page.form_rev);
        UiInputRegistry::set_value(&label, "Manual", w, cx);
        w.render_frame(cx);
    });
    ui.run_until_parked();
    click(&mut ui, "keychain-confirm-import");
    let saved = ui.read(|cx| shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap());
    let key = saved.payload().keys.iter().find(|k| k.label == "Manual").unwrap();
    assert_eq!(key.private_key, "manual fixture");
}

#[::core::prelude::v1::test]
fn keychain_validation_uses_current_locale_without_writing_incomplete_drafts() {
    let profile = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(profile.path());
    ui.update(|w,cx|shell.update(cx,|s,cx|{
        s.appearance.update(cx, |store,cx|store.set_ui_language("zh-CN",cx));
        let actions=[
            (KeychainAction::ConfirmSaveIdentityFull {edit_idx:None,label:"Desk".into(),username:"  ".into(),domain:String::new(),password:String::new(),auth_kind:"Password".into(),linked_key_id:None}, "Label 和用户名为必填项"),
            (KeychainAction::ConfirmGenerateKeyWith {label:"  ".into(),passphrase:String::new(),comment:String::new()},"请填写密钥的 Label"),
            (KeychainAction::ConfirmImportKeyFull {label:"Demo".into(),private_key:String::new(),public_key:String::new(),certificate:String::new(),file_path:String::new(),passphrase:String::new(),save_passphrase:false}, "Label 和私钥为必填项")
        ];
        for (action,message) in actions {
            s.handle_vault_action(VaultAction::Subpage(VaultSubpageAction::Keychain(action)),w,cx);
            assert_eq!(s.vault_subpages.keychain.status_banner.as_deref(),Some(message));
        }
        let vault=s.vault_runtime.as_ref().unwrap().payload();
        assert!(vault.keys.is_empty() && vault.identities.is_empty());
    }));
}
