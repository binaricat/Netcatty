use super::*;

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use std::prelude::v1::test;

    // -----------------------------------------------------------------------

    #[test]
    fn nginx_modal_language_uses_the_complete_path_and_build_files_require_extensions() {
        for (path, expected) in [
            ("nginx/conf.d/.conf", "plaintext"),
            ("nginx/conf.d/group/.conf", "nginx"),
            (r"C:\NGINX\conf\snippets\group\.CONF", "nginx"),
            ("nginx/conf.d/a\nb.conf", "ini"),
            ("nginx/sites-enabled/a\nb.conf", "nginx"),
            ("nginx/sites-enabled/a/b.conf", "ini"),
            ("Dockerfile", "plaintext"),
            ("Makefile", "plaintext"),
            ("GNUmakefile", "plaintext"),
            ("build.DOCKERFILE", "dockerfile"),
            ("build.makefile", "makefile"),
            ("app.Kt", "kotlin"),
        ] {
            let mut editor = CodeEditorState::default();
            let name = path.rsplit(['/', '\\']).next().unwrap();
            editor.open_modal("remote", "pane", "host", "lab", name, path, "", None).unwrap();
            assert_eq!(editor.modal.as_ref().unwrap().language_id, expected, "{path:?}");
        }
    }

    #[test]
    fn nginx_directives_follow_monarch_unicode_whitespace_rules() {
        let text = "\u{feff}server\u{a0}main {\n\u{3000}listen\u{b}80;\u{202f}set $name value;\nfoo\u{85}bar arg;\n}";
        let keywords: Vec<_> = tokenize_nginx(text).into_iter()
            .filter(|token| token.kind == NginxTokenKind::Keyword)
            .map(|token| &text[token.range])
            .collect();
        assert_eq!(keywords, ["server", "listen", "set", "foo\u{85}bar"]);
    }

    #[test]
    fn nginx_incomplete_escapes_advance_without_consuming_the_next_line() {
        for text in ["\\", "set $x \\", "set $x \"\\", "set $x '\\"] {
            for token in tokenize_nginx(text) {
                assert!(!token.range.is_empty() && text.get(token.range).is_some());
            }
        }
        let text = "set $x \\\r\n\\猫\\🐾;";
        let escapes: Vec<_> = tokenize_nginx(text).into_iter()
            .filter(|token| token.kind == NginxTokenKind::StringEscape)
            .map(|token| &text[token.range])
            .collect();
        assert_eq!(escapes, [r"\猫", r"\🐾"]);
    }

    #[test]
    fn editor_format_survives_promotion_and_cannot_change_while_saving() {
        let mut state = CodeEditorState::default();
        state.open_modal("local", "left", "local", "Local", "a.txt", "/a.txt",
            "\u{FEFF}café\r\n", None).unwrap();
        state.apply(EditorAction::SetModalEncoding("ISO-8859-1".into()));
        let id = state.promote_modal_to_tab().unwrap().unwrap();
        let tab = state.active_tab().unwrap();
        assert!(tab.is_dirty());
        assert_eq!(tab.reload_encoding(), "UTF-8");
        state.apply(EditorAction::RevertActive);
        assert!(state.active_tab().unwrap().has_bom);
        assert!(!state.has_unsaved_editors());
        state.apply(EditorAction::ToggleBom);
        assert!(state.has_unsaved_editors());
        state.apply(EditorAction::ToggleBom);
        assert!(!state.has_unsaved_editors());
        state.apply(EditorAction::SetEncoding("ISO-8859-1".into()));
        let ticket = state.begin_save_active().unwrap();
        assert_eq!(ticket.content, "café\r\n");
        state.apply(EditorAction::SetEncoding("UTF-8".into()));
        state.apply(EditorAction::CycleEncoding);
        state.complete_save_success(&id, ticket.generation, None);
        assert_eq!(state.active_tab().unwrap().reload_encoding(), "ISO-8859-1");
        assert!(!state.has_unsaved_editors());
    }

    #[test]
    fn editor_save_preserves_original_mixed_newlines_and_explicit_conversion() {
        let mut state = CodeEditorState::default();
        let original = "one\r\ntwo\nthree";
        state.open_file("a.txt".into(), "/a.txt".into(), "local".into(), original.into());
        let id = state.active_tab().unwrap().id.clone();
        let ticket = state.begin_save_active().unwrap();
        assert_eq!(ticket.content, original);
        state.complete_save_success(&id, ticket.generation, None);
        state.apply(EditorAction::SetLineEnding(LineEnding::Lf));
        assert_eq!(state.begin_save_active().unwrap().content, "one\ntwo\nthree");
    }

    #[test]
    fn modal_format_changes_do_not_edit_the_background_tab() {
        let mut state = CodeEditorState::default();
        state.open_file(
            "background.txt".into(),
            "/background.txt".into(),
            "local".into(),
            "first\n".into(),
        );
        let before = state.active_tab().unwrap().encoding.clone();
        state
            .open_modal(
                "local",
                "left",
                "local",
                "Local",
                "config.txt",
                "/config.txt",
                "second\n",
                None,
            )
            .unwrap();
        state.apply(EditorAction::SetModalLineEnding(LineEnding::CrLf));
        state.apply(EditorAction::SetModalEncoding("ISO-8859-1".into()));
        let ticket = state.begin_save_modal().unwrap();
        assert_eq!(ticket.content, "second\r\n");
        assert_eq!(ticket.encoding, "ISO-8859-1");
        state.apply(EditorAction::SetModalLineEnding(LineEnding::Lf));
        state.apply(EditorAction::SetModalEncoding("UTF-8".into()));
        let modal = state.modal.as_ref().unwrap();
        assert_eq!(modal.content, ticket.content);
        assert_eq!(modal.encoding, ticket.encoding);
        let background = state.active_tab().unwrap();
        assert_eq!(background.content, "first\n");
        assert_eq!(background.encoding, before);
        assert!(!background.is_dirty());
    }

    #[test]
    fn default_opener_excludes_binary_and_yields_to_extension_rules() {
        let path = std::env::temp_dir().join("viewer");
        let mut prefs = std::collections::BTreeMap::from([
            (
                "sftpExtras".to_owned(),
                serde_json::json!({"defaultOpener":"Built-in Editor"}),
            ),
            (
                "fileAssociations".to_owned(),
                serde_json::json!([{"extension":"png","opener":path}, {"extension":"","opener":path}]),
            ),
        ]);
        use super::file_utils::saved_file_opener;
        assert_eq!(
            saved_file_opener("main.txt", &prefs),
            Some("builtin-editor")
        );
        assert_eq!(saved_file_opener("main.zip", &prefs), None);
        assert_eq!(saved_file_opener("main.PNG", &prefs), path.to_str());
        assert_eq!(saved_file_opener("report.", &prefs), path.to_str());
        assert_eq!(saved_file_opener("README", &prefs), Some("builtin-editor"));
        prefs.insert(
            "sftpExtras".into(),
            serde_json::json!({"defaultOpener":"System Application","defaultAppPath":path}),
        );
        assert_eq!(saved_file_opener("main.zip", &prefs), path.to_str());
    }

    // 1. sftpEditorFileLimits.test.ts (`sftp-757`, `sftp-758`)
    // -----------------------------------------------------------------------
    #[test]
    fn builtin_editor_rejects_oversized_files_before_reading_them() {
        assert_eq!(MAX_BUILTIN_SFTP_EDITOR_BYTES, 10 * 1024 * 1024);
        assert!(assert_sftp_file_fits_builtin_editor(None).is_ok());
        assert!(assert_sftp_file_fits_builtin_editor(Some(0)).is_ok());
        assert!(assert_sftp_file_fits_builtin_editor(Some(MAX_BUILTIN_SFTP_EDITOR_BYTES)).is_ok());
        let err = assert_sftp_file_fits_builtin_editor(Some(MAX_BUILTIN_SFTP_EDITOR_BYTES + 1))
            .expect_err("10 MB + 1 must be rejected before reading");
        assert!(
            err.to_ascii_lowercase().contains("too large") && err.contains("10 MB"),
            "unexpected error: {err}"
        );

        // open_tab_loading & open_modal also reject >10 MB before touching state
        let mut editor = CodeEditorState::default();
        assert!(
            editor
                .open_tab_loading(
                    "s1".into(),
                    "t1".into(),
                    "h1".into(),
                    "host".into(),
                    "huge.log".into(),
                    "/var/log/huge.log".into(),
                    Some(MAX_BUILTIN_SFTP_EDITOR_BYTES + 1),
                )
                .is_err()
        );
        assert!(!editor.is_open());
    }

    // -----------------------------------------------------------------------
    // 2. FileOpenerDialog & binary guard (`sftp-001..sftp-014`)
    // -----------------------------------------------------------------------
    #[test]
    fn file_opener_dialog_extension_binary_guard_and_associations() {
        // hasFileExtension: true for real ext, false for dotfiles & extensionless
        assert!(has_file_extension("foo.txt"));
        assert!(has_file_extension("archive.tar.gz"));
        assert!(!has_file_extension(".git"));
        assert!(!has_file_extension(".env"));
        assert!(!has_file_extension("Makefile"));

        assert_eq!(get_file_extension("foo.TXT"), "txt");
        assert_eq!(get_file_extension(".git"), "file");
        assert_eq!(get_file_extension("Makefile"), "file");

        // Binary guard across categories
        for bin in [
            "photo.png",
            "music.mp3",
            "clip.mp4",
            "bundle.zip",
            "app.exe",
            "doc.pdf",
            "font.woff2",
            "data.sqlite3",
            "mod.pyc",
            "scene.blend",
        ] {
            assert!(is_known_binary_file(bin), "{bin} must be binary");
        }
        assert!(!is_known_binary_file("nginx.conf"));
        assert!(!is_known_binary_file("README.md"));
        assert!(!is_known_binary_file("Dockerfile"));

        // Dialog state resets remember_choice to has_file_extension
        let dlg_txt = FileOpenerDialogState::open("notes.txt", "/notes.txt", "s1", "Local");
        assert!(dlg_txt.remember_choice);
        assert!(dlg_txt.can_edit());
        assert_eq!(dlg_txt.display_extension(netcatty_ui::i18n::Messages::for_locale("en")), ".txt");

        let dlg_dot = FileOpenerDialogState::open(".git", "/.git", "s1", "Local");
        assert!(!dlg_dot.remember_choice);
        assert!(dlg_dot.can_edit());
        assert_eq!(dlg_dot.display_extension(netcatty_ui::i18n::Messages::for_locale("en")), "files without extension");
        assert_eq!(dlg_dot.display_extension(netcatty_ui::i18n::Messages::for_locale("zh-CN")), "无扩展名文件");

        let dlg_png = FileOpenerDialogState::open("logo.png", "/logo.png", "s1", "Local");
        assert!(!dlg_png.can_edit());

        // Blocks dismiss while selecting system app (`sftp-005`)
        let mut editor = CodeEditorState::default();
        editor.open_file_opener_dialog("notes.txt", "/notes.txt", "s1", "Local");
        editor.apply(EditorAction::FileOpener(
            FileOpenerAction::RequestSelectSystemApp,
        ));
        let first = editor.file_opener.as_ref().unwrap().pending_picker.unwrap();
        for action in [
            FileOpenerAction::RequestSelectSystemApp,
            FileOpenerAction::SelectBuiltinEditor,
            FileOpenerAction::ToggleRememberChoice,
        ] {
            editor.apply(EditorAction::FileOpener(action));
            let dialog = editor.file_opener.as_ref().unwrap();
            assert_eq!(dialog.pending_picker, Some(first));
            assert!(dialog.remember_choice);
        }
        editor.apply(EditorAction::FileOpener(FileOpenerAction::Close));
        assert!(
            editor.file_opener.is_some(),
            "dialog must not close while isSelectingApp is true"
        );

        // Cancelling OS app picker keeps dialog open and clears isSelectingApp
        editor.apply(EditorAction::FileOpener(
            FileOpenerAction::CompleteSystemAppSelection(first, None),
        ));
        assert!(editor.file_opener.as_ref().unwrap().can_dismiss());
        editor.apply(EditorAction::FileOpener(FileOpenerAction::RequestSelectSystemApp));
        let retry = editor.file_opener.as_ref().unwrap().pending_picker.unwrap();
        assert_ne!(first, retry);
        editor.apply(EditorAction::FileOpener(
            FileOpenerAction::CompleteSystemAppSelection(first, Some(SystemAppInfo {
                path: "/stale".into(),
                name: "Stale".into(),
            })),
        ));
        assert_eq!(editor.file_opener.as_ref().unwrap().pending_picker, Some(retry));
        assert!(editor.last_file_opener_selection.is_none());

        // Selecting system app persists FileAssociation when rememberChoice is true
        editor.apply(EditorAction::FileOpener(
            FileOpenerAction::CompleteSystemAppSelection(retry, Some(SystemAppInfo {
                path: "/Applications/Visual Studio Code.app".into(),
                name: "VS Code".into(),
            })),
        ));
        assert!(editor.file_opener.is_none());
        let assoc = editor
            .file_associations
            .get_opener_for_file("other.txt")
            .expect("persisted .txt association");
        assert_eq!(assoc.opener_type, FileOpenerType::SystemApp);
        assert_eq!(assoc.system_app.as_ref().unwrap().name, "VS Code");
    }

    // -----------------------------------------------------------------------
    // 3. TextEditorModal.test.tsx (`sftp-015`, `sftp-021`, `sftp-022`)
    // -----------------------------------------------------------------------
    #[test]
    fn promotion_snapshot_uses_latest_saved_baseline_and_blocks_while_saving() {
        let mut coordinator = TextEditorSaveCoordinator::new();
        let mut baseline = "old".to_string();
        let content = "saved".to_string();

        let SaveRequestDecision::Start { generation, .. } = coordinator.request_save(content.clone())
        else {
            panic!("expected Start");
        };
        assert!(coordinator.is_saving());

        // Blocked while saving (`TextEditorModal.test.tsx:33-45`)
        let blocked = create_text_editor_modal_snapshot(TextEditorModalSnapshotSource {
            file_name: "file.txt",
            baseline_content: &baseline,
            content: &content,
            language_id: "plaintext",
            word_wrap: false,
            view_state: None,
            saving: coordinator.is_saving(),
        });
        assert!(blocked.is_none());

        // Complete save -> baseline updates
        let SaveFinishDecision::SucceededIdle { saved_content } =
            coordinator.complete_success(generation)
        else {
            panic!("expected SucceededIdle");
        };
        baseline = saved_content;

        let snapshot = create_text_editor_modal_snapshot(TextEditorModalSnapshotSource {
            file_name: "file.txt",
            baseline_content: &baseline,
            content: &content,
            language_id: "plaintext",
            word_wrap: false,
            view_state: None,
            saving: coordinator.is_saving(),
        })
        .expect("snapshot allowed when idle");
        assert_eq!(snapshot.baseline_content, "saved");
        assert_eq!(snapshot.content, "saved");
    }

    // -----------------------------------------------------------------------
    // 5. TextEditorPane.test.tsx (`sftp-062`, `sftp-067`, `sftp-068`, `sftp-069`)
    // -----------------------------------------------------------------------
    #[test]
    fn text_editor_pane_language_readonly_stats_and_cmd_w_specs() {
        // Maps manual Nginx & INI selection (`TextEditorPane.test.tsx:20-23`)
        assert_eq!(language_id_to_monaco("nginx"), "nginx");
        assert_eq!(language_id_to_monaco("ini"), "ini");
        assert_eq!(language_id_to_gpui_slug("nginx"), "nginx");
        assert_eq!(language_id_to_gpui_slug("ini"), "ini");
        let languages = get_supported_languages();
        assert_eq!(languages.len(), 44);
        assert_eq!(languages, SUPPORTED_LANGUAGE_TABLE);
        for language in &languages {
            assert_eq!(resolve_language_id(language.name), language.id);
        }
        assert_eq!(detect_language("/src/App.SWIFT"), ("Swift", "SWIFT"));
        assert_eq!(language_id_to_monaco("swift"), "swift");
        assert_eq!(language_id_to_gpui_slug("Swift"), "swift");

        // Read-only & promote guards (`TextEditorPane.test.tsx:25-30`)
        assert!(!can_promote_text_editor(true));
        assert!(can_promote_text_editor(false));
        assert!(is_text_editor_read_only(true));
        assert!(!is_text_editor_read_only(false));

        // Exact line/char stats (`TextEditorPane.test.tsx:56-59`)
        assert_eq!(
            get_text_editor_content_stats(""),
            TextEditorContentStats {
                line_count: 1,
                char_count: 0
            }
        );
        assert_eq!(
            get_text_editor_content_stats("one\ntwo\n"),
            TextEditorContentStats {
                line_count: 3,
                char_count: 8
            }
        );

        // Cmd+W follows current close-tab binding (`TextEditorPane.test.tsx:61-83`)
        let default_close = vec![EditorKeyBinding::default()];
        assert!(is_text_editor_command_w_enabled(
            EditorHotkeyScheme::Mac,
            &default_close,
            true
        ));
        assert!(is_text_editor_command_w_enabled(
            EditorHotkeyScheme::Pc,
            &default_close,
            false
        ));
        assert!(!is_text_editor_command_w_enabled(
            EditorHotkeyScheme::Pc,
            &default_close,
            true
        ));
        assert!(!is_text_editor_command_w_enabled(
            EditorHotkeyScheme::Mac,
            &default_close,
            false
        ));
        assert!(!is_text_editor_command_w_enabled(
            EditorHotkeyScheme::Disabled,
            &default_close,
            true
        ));
        let rebound_e = vec![EditorKeyBinding {
            mac: "⌘ + E".into(),
            ..EditorKeyBinding::default()
        }];
        assert!(!is_text_editor_command_w_enabled(
            EditorHotkeyScheme::Mac,
            &rebound_e,
            true
        ));
        let with_extra = vec![
            EditorKeyBinding {
                mac: "⌘ + E".into(),
                ..EditorKeyBinding::default()
            },
            EditorKeyBinding {
                id: "close-tab::extra-0".into(),
                action: "closeTab".into(),
                mac: "⌘ + W".into(),
                pc: "Ctrl + W".into(),
                extra_of: Some("close-tab".into()),
            },
        ];
        assert!(is_text_editor_command_w_enabled(
            EditorHotkeyScheme::Mac,
            &with_extra,
            true
        ));
    }

    // -----------------------------------------------------------------------
    // 6. TextEditorPane.shortcuts.test.ts (`sftp-066`, `sftp-072`)
    // -----------------------------------------------------------------------
    #[test]
    fn scoped_editor_actions_resolve_to_focused_editor_and_dispose_with_zero_leaks() {
        let mut reg = TextEditorActionRegistry::default();
        let calls: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));

        for editor_id in ["editor:beta", "editor:alpha"] {
            for (kb, name) in [(1, "save"), (2, "close"), (3, "find"), (4, "paste")] {
                let c = Rc::clone(&calls);
                let msg = format!("{editor_id}:{name}");
                reg.register(
                    editor_id,
                    TextEditorActionConfig {
                        id: format!("netcatty.textEditor.{name}"),
                        label: name.to_string(),
                        keybinding: kb,
                        run: Rc::new(move || c.borrow_mut().push(msg.clone())),
                    },
                );
            }
        }
        assert_eq!(reg.len(), 8);

        assert!(reg.press(Some("editor:alpha"), 1));
        assert!(reg.press(Some("editor:beta"), 3));
        assert!(!reg.press(None, 1));
        assert_eq!(
            *calls.borrow(),
            vec!["editor:alpha:save".to_string(), "editor:beta:find".to_string()]
        );

        // Dispose alpha -> 4 remaining
        assert_eq!(reg.dispose_editor("editor:alpha"), 4);
        assert_eq!(reg.len(), 4);
        assert!(!reg.press(Some("editor:alpha"), 1));

        // 20 mount/unmount cycles leak zero bindings
        for i in 0..20 {
            let eid = format!("editor:cycle-{i}");
            for kb in 1..=4 {
                reg.register(
                    &eid,
                    TextEditorActionConfig {
                        id: format!("act-{kb}"),
                        label: "Action".into(),
                        keybinding: kb,
                        run: Rc::new(|| {}),
                    },
                );
            }
            let first = format!("{eid}:act-1");
            assert!(reg.unregister(&first));
            assert!(!reg.unregister(&first));
            assert!(!reg.press(Some(&eid), 1));
            assert_eq!(reg.dispose_editor(&eid), 3);
        }
        assert_eq!(reg.dispose_editor("editor:beta"), 4);
        assert!(reg.is_empty());

        // Multicursor spread paste (`monacoClipboardPaste.ts:23-37`)
        let ranges = [
            EditorPasteRange {
                start_line: 1,
                start_col: 1,
                end_line: 1,
                end_col: 1,
            },
            EditorPasteRange {
                start_line: 2,
                start_col: 1,
                end_line: 2,
                end_col: 1,
            },
        ];
        let spread = build_monaco_paste_edits("alpha\r\nbeta", &ranges);
        assert_eq!(spread[0].text, "alpha");
        assert_eq!(spread[1].text, "beta");
    }

    // -----------------------------------------------------------------------
    // 7. nginxEditorLanguage.test.ts (`sftp-063`, `sftp-064`, `sftp-744..sftp-746`)
    // -----------------------------------------------------------------------
    #[test]
    fn nginx_path_contextual_detection_manual_override_and_monarch_tokenizer() {
        assert_eq!(get_language_id("/etc/nginx/conf.d/site.conf"), "nginx");
        assert_eq!(get_language_id("/etc/nginx/conf/snippets/ssl.conf"), "nginx");
        assert_eq!(get_language_id("/etc/nginx/sites-enabled/example.com"), "nginx");
        assert_eq!(get_language_id("/etc/nginx/sites-available/default"), "nginx");
        assert_eq!(get_language_id("nginx.conf"), "nginx");
        assert_eq!(get_language_id("/etc/other/site.conf"), "ini");
        assert_eq!(get_language_id("app.conf"), "ini");

        // Full modal -> save CRLF -> manual override -> promote -> fallback inference
        let original = "# fixture\r\nserver { proxy_pass http://$host; }\r\n";
        let mut editor = CodeEditorState::default();
        editor
            .open_modal(
                "nginx-fixture",
                "nginx-pane",
                "nginx-host",
                "prod",
                "site.conf",
                "/etc/nginx/conf.d/site.conf",
                original,
                Some(original.len() as u64),
            )
            .unwrap();
        assert_eq!(editor.modal.as_ref().unwrap().language_id, "nginx");

        // Manual override to INI preserved across save & promote
        editor.apply(EditorAction::SetModalLanguageId("ini".into()));
        let ticket = editor.begin_save_modal().expect("save ticket");
        assert_eq!(ticket.content, original);
        editor.complete_modal_save_success(ticket.generation);

        let tab_id = editor.promote_modal_to_tab().unwrap().expect("promoted tab");
        let tab = editor.tabs.iter().find(|t| t.id == tab_id).unwrap();
        assert_eq!(tab.language_id, "ini");
        assert_eq!(tab.content, original);
        editor.force_close_tab(&tab_id);

        // Legacy snapshot with empty language_id still infers nginx from full remote_path on promote & pop-out
        let promoted_id = editor
            .promote_snapshot_to_tab(
                "nginx-fixture".into(),
                "nginx-pane".into(),
                "nginx-host".into(),
                "prod".into(),
                "/etc/nginx/conf.d/fallback.conf".into(),
                "UTF-8".into(),
                LineEnding::CrLf,
                false,
                TextEditorModalSnapshot {
                    file_name: "fallback.conf".into(),
                    baseline_content: original.into(),
                    content: original.into(),
                    language_id: String::new(),
                    word_wrap: false,
                    view_state: None,
                },
                EditorTabPlacement::Tab,
            )
            .unwrap();
        assert_eq!(
            editor.tabs.iter().find(|t| t.id == promoted_id).unwrap().language_id,
            "nginx"
        );

        let popped_id = editor
            .promote_snapshot_to_tab(
                "nginx-fixture".into(),
                "nginx-pane".into(),
                "nginx-host".into(),
                "prod".into(),
                "/etc/nginx/sites-enabled/example.com".into(),
                "UTF-8".into(),
                LineEnding::CrLf,
                false,
                TextEditorModalSnapshot {
                    file_name: "example.com".into(),
                    baseline_content: original.into(),
                    content: original.into(),
                    language_id: String::new(),
                    word_wrap: false,
                    view_state: None,
                },
                EditorTabPlacement::Window,
            )
            .unwrap();
        assert_eq!(
            editor.tabs.iter().find(|t| t.id == popped_id).unwrap().language_id,
            "nginx"
        );

        // Verify Nginx Monarch tokenizer & fold ranges (`sftp-063`)
        let tokens = tokenize_nginx("# comment\nserver {\n  proxy_pass \"http://${host}/\\n\";\n}\n");
        assert!(tokens.iter().any(|t| t.kind == NginxTokenKind::Comment));
        assert!(tokens.iter().any(|t| t.kind == NginxTokenKind::Keyword));
        assert!(tokens.iter().any(|t| t.kind == NginxTokenKind::Variable));
        assert!(tokens.iter().any(|t| t.kind == NginxTokenKind::StringEscape));
        assert!(tokens.iter().any(|t| t.kind == NginxTokenKind::CurlyBrace));
        assert!(tokens.iter().any(|t| t.kind == NginxTokenKind::Delimiter));

        let folds = compute_nginx_fold_ranges("server {\n  listen 80;\n}\n");
        assert_eq!(folds.len(), 1);
        assert_eq!(folds[0].start_line, 0);
        assert_eq!(folds[0].end_line, 2);
    }

    // -----------------------------------------------------------------------
    // 8. TextEditorTabView.test.ts (`sftp-105`)
    // -----------------------------------------------------------------------
    #[test]
    fn text_editor_tab_shell_style_leaves_room_for_host_sidebar() {
        let vis = get_text_editor_tab_shell_style(true, 280.0, false);
        assert!(!vis.hidden);
        assert!(!vis.pointer_events_none);
        assert_eq!(vis.z_index, 20);
        assert_eq!(vis.left_px, 280.0);

        let hid = get_text_editor_tab_shell_style(false, 280.0, false);
        assert!(hid.hidden);
        assert!(hid.pointer_events_none);
        assert_eq!(hid.z_index, 20);
        assert_eq!(hid.left_px, 280.0);
    }

    // -----------------------------------------------------------------------
    // 9. EditorWindowPage.performance.test.ts & EditorWindowTabBar (`sftp-031..061`)
    // -----------------------------------------------------------------------
    #[test]
    fn editor_menu_transfers_pending_draft_and_serializes_window_saves() {
        for fail_first in [false, true] {
            let mut editor = CodeEditorState::default();
            let id = editor.open_file_scoped("ssh".into(), "pane".into(), "host".into(),
                "test".into(), "notes".into(), "/notes".into(), "original".into());
            let update = |text: &str| EditorAction::UpdateContent {
                tab_id: id.clone(), content: text.into(),
            };
            editor.apply(update("first"));
            let first = editor.begin_save_tab(&id).unwrap();
            editor.apply(EditorAction::PopOutTab(id.clone()));
            assert!(editor.active_detached_tab().is_none());
            editor.apply(EditorAction::PopOutTabFromMenu(id.clone()));
            assert!(!editor.active_detached_tab().unwrap().is_read_only());
            editor.apply(update("second"));
            assert!(editor.begin_save_tab(&id).is_none());
            assert!(editor.active_detached_tab().unwrap().is_read_only());
            assert_eq!(editor.drain_save_tickets().len(), 1);

            if fail_first {
                editor.complete_save_error(&id, first.generation, "permission denied".into());
                let tab = editor.active_detached_tab().unwrap();
                assert_eq!((&*tab.content, &*tab.saved_content), ("second", "original"));
                assert_eq!(tab.save_error.as_deref(), Some("permission denied"));
                assert!(tab.is_dirty() && !tab.is_read_only());
                assert!(editor.drain_save_tickets().is_empty());
                assert!(matches!(editor.request_close_tab(&id), CloseRequestOutcome::PromptOpened { .. }));
                editor.resolve_detached_unsaved_prompt(UnsavedChoice::Cancel);
                assert!(editor.begin_save_tab(&id).is_some());
            } else {
                editor.complete_save_success(&id, first.generation, None);
                let tab = editor.active_detached_tab().unwrap();
                assert_eq!((&*tab.content, &*tab.saved_content), ("second", "first"));
                assert!(tab.is_read_only());
            }
            let pending = editor.drain_save_tickets();
            assert_eq!(pending.len(), 1);
            assert_eq!(pending[0].content, "second");
            editor.complete_save_success(&id, pending[0].generation, None);
            assert!(!editor.active_detached_tab().unwrap().is_dirty());
            assert!(matches!(editor.request_close_tab(&id), CloseRequestOutcome::Closed));
        }
    }

    #[test]
    fn detached_editor_window_title_dock_no_focus_steal_and_tab_bar_formatting() {
        let mut editor = CodeEditorState::default();
        let mut ids = Vec::new();
        for i in 0..3 {
            let id = editor.open_file_scoped(
                "sess-1".into(),
                "sftp-1".into(),
                "host-1".into(),
                "prod".into(),
                format!("file-{i}.txt"),
                format!("/file-{i}.txt"),
                "original".into(),
            );
            editor.pop_out_tab(&id);
            ids.push(id);
        }

        let messages = netcatty_ui::i18n::Messages::for_locale("zh-CN");
        assert_eq!(compute_editor_window_title(None, messages), "编辑器");
        let mut unnamed = editor.active_detached_tab().unwrap().clone();
        unnamed.title.clear();
        unnamed.window_dirty = true;
        assert_eq!(compute_editor_window_title(Some(&unnamed), messages), "编辑器");

        // A dirty background document does not affect the active window title.
        editor.apply(EditorAction::UpdateContent {
            tab_id: ids[1].clone(),
            content: "background".into(),
        });
        // Active detached tab is file-2.txt
        assert_eq!(
            compute_editor_window_title(editor.active_detached_tab(), messages),
            "file-2.txt"
        );
        editor.apply(EditorAction::UpdateContent {
            tab_id: ids[2].clone(),
            content: "updated".into(),
        });
        assert_eq!(
            compute_editor_window_title(editor.active_detached_tab(), messages),
            "* file-2.txt"
        );

        // Save clears dirty and title prefix
        let ticket = editor.begin_save_tab(&ids[2]).expect("save ticket");
        editor.complete_save_success(&ids[2], ticket.generation, None);
        assert_eq!(
            compute_editor_window_title(editor.active_detached_tab(), messages),
            "file-2.txt"
        );

        // Dock completion must NOT steal focus if user switched to file-0.txt while ack pending
        let _snap = editor.begin_dock_detached_tab(&ids[2]).unwrap();
        editor.apply(EditorAction::SelectDetachedTab(ids[0].clone()));
        editor.finish_dock_detached_tab(&ids[2], true, None);
        assert_eq!(
            compute_editor_window_title(editor.active_detached_tab(), messages),
            "file-0.txt"
        );
        assert_eq!(editor.active_tab().unwrap().id, ids[2]);

        // Duplicate filename disambiguation uses middle-dot ` · ` (`sftp-054`) & CODE_EXTENSIONS_RE (`sftp-053`)
        let tab = editor.active_tab().unwrap();
        assert_eq!(format_editor_window_tab_label(tab, 2), "file-2.txt \u{00B7} prod");
        assert!(is_code_file_name("main.rs"));
        assert!(is_code_file_name("infra.tf"));
        assert!(is_code_file_name("schema.graphql"));
        assert!(!is_code_file_name("notes.txt"));
    }

    // -----------------------------------------------------------------------
    // 10. UnsavedChangesDialog + Dirty Close Guard + Owner Lifecycle (`sftp-019`, `sftp-113..125`)
    // -----------------------------------------------------------------------
    #[test]
    fn unsaved_changes_dialog_cancel_discard_save_and_owner_lifecycle() {
        let mut editor = CodeEditorState::default();
        let tab_id = editor.open_file_scoped(
            "conn-1".into(),
            "pane-1".into(),
            "host-1".into(),
            "prod".into(),
            "service.toml".into(),
            "/etc//app/./service.toml/".into(),
            "workers = 8".into(),
        );

        // Path normalization deduplicates `//` and `/./` (`sftp-113`)
        let same_id = editor.open_file_scoped(
            "conn-1".into(),
            "pane-1".into(),
            "host-1".into(),
            "prod".into(),
            "service.toml".into(),
            "/etc/app/service.toml".into(),
            "workers = 8".into(),
        );
        assert_eq!(same_id, tab_id);
        assert_eq!(editor.tabs.len(), 1);

        // Edit marks dirty
        editor.apply(EditorAction::UpdateContent {
            tab_id: tab_id.clone(),
            content: "workers = 16".into(),
        });
        assert!(editor.active_tab().unwrap().is_dirty());

        // Closing dirty tab opens UnsavedChangesDialog instead of discarding (`sftp-125`)
        editor.apply(EditorAction::CloseTab(tab_id.clone()));
        assert!(editor.unsaved_prompt.is_open());
        assert_eq!(editor.tabs.len(), 1);

        // Cancel keeps tab open (`sftp-121`)
        editor.apply(EditorAction::ResolveUnsavedPrompt(UnsavedChoice::Cancel));
        assert!(!editor.unsaved_prompt.is_open());
        assert_eq!(editor.tabs.len(), 1);

        // Save & Close waits for async save; failure keeps tab open!
        editor.apply(EditorAction::CloseTab(tab_id.clone()));
        let res = editor.resolve_unsaved_prompt(UnsavedChoice::Save);
        let UnsavedPromptResolution::SavingBeforeClose { ticket } = res else {
            panic!("expected SavingBeforeClose");
        };
        assert!(editor.active_tab().unwrap().is_saving());
        assert!(editor.active_tab().unwrap().is_dirty());

        // Simulate save failure -> tab stays open with inline save_error
        editor.complete_save_error(&tab_id, ticket.generation, "disk full".into());
        assert_eq!(editor.tabs.len(), 1);
        assert_eq!(
            editor.active_tab().unwrap().save_error.as_deref(),
            Some("disk full")
        );

        // Retry Save & Close -> success closes tab and releases save coordinator (`sftp-115`)
        editor.apply(EditorAction::CloseTab(tab_id.clone()));
        let UnsavedPromptResolution::SavingBeforeClose { ticket: t2 } =
            editor.resolve_unsaved_prompt(UnsavedChoice::Save)
        else {
            panic!("expected SavingBeforeClose");
        };
        let done = editor.complete_save_success(&tab_id, t2.generation, Some((t2.session_id, "conn-2".into())));
        assert_eq!(
            done,
            SaveCompletionOutcome::SavedIdle {
                closed_after_save: true
            }
        );
        assert!(editor.tabs.is_empty());
        assert!(editor.save_registry.is_empty());

        // Re-entrance prompt cancels prior prompt cleanly (`sftp-118`)
        let mut prompts = UnsavedChangesPromptState::default();
        let (p1, prior1) = prompts.open("a.txt", PendingCloseTarget::Modal);
        assert!(prior1.is_none());
        let (_p2, prior2) = prompts.open("b.txt", PendingCloseTarget::Modal);
        assert_eq!(prior2.unwrap().id, p1);
        assert_eq!(prompts.cancelled_prior_ids, vec![p1]);
    }

    // -----------------------------------------------------------------------
    // 11. Promote into already-detached window with dirty edits throws (`sftp-114`)
    // -----------------------------------------------------------------------
    #[test]
    fn promote_modal_rejects_overwriting_detached_window_with_dirty_edits() {
        let mut editor = CodeEditorState::default();
        let id = editor.open_file_scoped(
            "sess-1".into(),
            "pane-1".into(),
            "host-1".into(),
            "prod".into(),
            "app.yaml".into(),
            "/etc/app.yaml".into(),
            "a: 1".into(),
        );
        editor.pop_out_tab(&id);

        editor
            .open_modal(
                "sess-1",
                "pane-1",
                "host-1",
                "prod",
                "app.yaml",
                "/etc/app.yaml",
                "a: 1",
                None,
            )
            .unwrap();
        editor.apply(EditorAction::UpdateModalContent {
            content: "a: 2".into(),
            view_state: None,
        });
        let err = editor
            .promote_modal_to_tab()
            .expect_err("dirty modal must not silently overwrite detached editor window");
        assert!(err.contains("already open in the editor window"));
        assert!(editor.modal.is_some(), "modal edits must be preserved");
    }

    // -----------------------------------------------------------------------
    // 12. Find/Replace (regex, whole word, case) + Line Ending + BOM + Existing tests
    // -----------------------------------------------------------------------
    #[test]
    fn find_replace_regex_whole_word_line_endings_and_bom() {
        let mut editor = CodeEditorState::default();
        editor.open_file(
            "config.yaml".into(),
            "/etc/app/config.yaml".into(),
            "prod-eu-01".into(),
            "\u{FEFF}host: alpha\r\nbackup: alphabet\r\nmode: ALPHA\r\n".into(),
        );
        let tab = editor.active_tab().unwrap();
        assert!(tab.has_bom);
        assert_eq!(tab.line_ending, LineEnding::CrLf);
        assert!(!tab.content.starts_with('\u{FEFF}'));
        assert!(tab.content_for_save().starts_with('\u{FEFF}'));

        // Whole-word match excludes `alphabet`
        editor.apply(EditorAction::SetFindQuery("alpha".into()));
        assert_eq!(editor.find_matching_lines(), vec![1, 2, 3]);
        editor.apply(EditorAction::ToggleFindWholeWord);
        assert_eq!(editor.find_matching_lines(), vec![1, 3]);

        // Case sensitive + whole word matches only line 1
        editor.apply(EditorAction::ToggleFindCaseSensitive);
        assert_eq!(editor.find_matching_lines(), vec![1]);

        // Regex search
        editor.apply(EditorAction::ToggleFindWholeWord);
        editor.apply(EditorAction::ToggleFindCaseSensitive);
        editor.apply(EditorAction::ToggleFindRegex);
        editor.apply(EditorAction::SetFindQuery(r"^(host|mode):".into()));
        assert_eq!(editor.find_matching_lines(), vec![1, 3]);

        // ReplaceAll preserves CRLF and updates matches
        editor.apply(EditorAction::ToggleFindRegex);
        editor.apply(EditorAction::ToggleFindWholeWord);
        editor.apply(EditorAction::SetFindQuery("alpha".into()));
        editor.apply(EditorAction::SetReplaceQuery("beta".into()));
        editor.apply(EditorAction::ReplaceAll);
        assert_eq!(
            editor.active_tab().unwrap().content,
            "host: beta\r\nbackup: alphabet\r\nmode: beta\r\n"
        );

        // Convert CRLF -> LF
        editor.apply(EditorAction::SetLineEnding(LineEnding::Lf));
        assert_eq!(editor.active_tab().unwrap().line_ending, LineEnding::Lf);
        assert!(!editor.active_tab().unwrap().content.contains("\r\n"));
    }

    #[test]
    fn open_file_creates_deduplicates_and_updates_loading_content_without_discarding() {
        let mut editor = CodeEditorState::default();
        assert!(!editor.is_open());

        // Async loading path: no fake placeholder, then real content populates cleanly (`sftp-016`)
        let id = editor
            .open_tab_loading(
                "s1".into(),
                "p1".into(),
                "h1".into(),
                "prod-eu-01".into(),
                "nginx.conf".into(),
                "/etc/nginx/nginx.conf".into(),
                Some(24),
            )
            .unwrap();
        assert!(editor.active_tab().unwrap().loading);
        assert!(editor.active_tab().unwrap().is_read_only());

        // Edits while loading are ignored so placeholder/empty buffer cannot become dirty
        editor.apply(EditorAction::UpdateContent {
            tab_id: id.clone(),
            content: "premature".into(),
        });
        assert_eq!(editor.active_tab().unwrap().content, "");

        editor.finish_open_tab_loaded(&id, "worker_processes auto;\n".into());
        let tab = editor.active_tab().unwrap();
        assert!(!tab.loading);
        assert!(!tab.dirty);
        assert_eq!(tab.content, "worker_processes auto;\n");
        assert_eq!(tab.language_id, "nginx");
        assert_eq!(tab.language, "Nginx");
        assert_eq!(tab.language_badge, "CONF");

        let other = editor.open_tab_loading(
            "s2".into(), "p2".into(), "h2".into(), "prod-eu-01".into(), "nginx.conf".into(),
            "/etc/nginx/nginx.conf".into(), Some(24),
        ).unwrap();
        assert_ne!(id, other, "different hosts can share both the label and the file path");
        editor.force_close_tab(&other);
        editor.finish_open_tab_loaded(&other, "old read completed after close".into());
        assert!(editor.tabs.iter().all(|tab|tab.id!=other));
        assert_eq!(editor.tabs[0].content,"worker_processes auto;\n");
    }

    #[test]
    fn session_remap_and_force_close_by_owners() {
        let mut editor = CodeEditorState::default();
        let t1 = editor.open_file_scoped(
            "conn-old".into(),
            "pane-a".into(),
            "h1".into(),
            "prod".into(),
            "a.rs".into(),
            "/a.rs".into(),
            "fn a() {}".into(),
        );
        let t2 = editor.open_file_scoped(
            "conn-other".into(),
            "pane-b".into(),
            "h2".into(),
            "stg".into(),
            "b.rs".into(),
            "/b.rs".into(),
            "fn b() {}".into(),
        );

        assert_eq!(editor.remap_session_id("conn-old", "conn-new"), 1);
        assert_eq!(
            editor.tabs.iter().find(|t| t.id == t1).unwrap().session_id,
            "conn-new"
        );

        let closed = editor.force_close_by_owners(&["conn-new"], &[]);
        assert_eq!(closed, vec![t1]);
        assert_eq!(editor.tabs.len(), 1);
        assert_eq!(editor.tabs[0].id, t2);
    }

    #[test]
    fn quit_dirty_check_emits_warning_when_any_editor_is_dirty() {
        let mut editor = CodeEditorState::default();
        let t1 = editor.open_file_scoped(
            "s1".into(),
            "p1".into(),
            "h1".into(),
            "prod".into(),
            "x.txt".into(),
            "/x.txt".into(),
            "clean".into(),
        );
        let messages = netcatty_ui::i18n::Messages::for_locale("zh-CN");
        assert!(!editor.check_dirty_editors_for_quit(messages));
        assert!(editor.drain_toasts().is_empty());

        editor.apply(EditorAction::UpdateContent {
            tab_id: t1.clone(),
            content: "dirty".into(),
        });
        editor.pop_out_tab(&t1);
        assert!(editor.has_detached_tabs());
        assert!(editor.check_dirty_editors_for_quit(messages));
        let toasts = editor.drain_toasts();
        assert_eq!(toasts.len(), 1);
        assert!(matches!(&toasts[0], EditorToast::Warning { title, message }
            if title == "SFTP" && message == "存在未保存的编辑器，请先处理后再退出"));
    }

    #[::core::prelude::v1::test]
    fn modal_loading_blocks_edits_and_open_modal_initializes_fetched_baseline() {
        let mut editor = CodeEditorState::default();
        editor
            .begin_open_modal_loading(
                "host:p1",
                "sftp-tab-1",
                "p1",
                "prod",
                "nginx.conf",
                "/etc/nginx/nginx.conf",
                Some(24),
            )
            .unwrap();
        // While loading, edits and save attempts must be rejected.
        editor.apply(EditorAction::UpdateModalContent {
            content: "corrupt".into(),
            view_state: None,
        });
        assert!(editor.modal.as_ref().unwrap().content.is_empty());
        assert!(editor.begin_save_modal().is_none());

        // Completing the read initializes baseline, content, and language cleanly (`sftp-016`).
        editor.finish_open_modal_loaded("worker_processes auto;\n".into());
        let modal = editor.modal.as_ref().unwrap();
        assert!(!modal.loading);
        assert!(!modal.is_dirty());
        assert_eq!(modal.content, "worker_processes auto;\n");
        assert_eq!(modal.baseline_content, "worker_processes auto;\n");
    }
}
