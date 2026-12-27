use super::*;

#[test]
fn shell_history_preserves_nested_extension_fields_without_shadowing_commands() {
    let mut wire = serde_json::json!({
        "id":"row", "command":"echo original", "hostId":"h", "hostLabel":"server",
        "sessionId":"s", "timestamp":123, "host_id":"extension",
        "extras":{"command":"nested", "hostId":[null, false, 0, "测试🐈"]}
    });
    let mut row: ShellHistoryEntry = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(row.command, "echo original");
    assert!(!row.extras.contains_key("command"));
    row.command = "echo edited".into();
    wire["command"] = row.command.clone().into();
    let encoded = serde_json::to_string(&row).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&encoded).unwrap(), wire);
    assert_eq!(serde_json::from_str::<ShellHistoryEntry>(&encoded).unwrap(), row);
}

fn mk_note(id: &str, title: &str, content: &str, group: Option<&str>, order: Option<i64>) -> Note {
    Note {
        id: id.into(),
        title: title.into(),
        content: content.into(),
        group: group.map(ToOwned::to_owned),
        tags: None,
        linked_host_ids: None,
        created_at: 100,
        updated_at: 200,
        order,
        is_pinned: None,
        extras: BTreeMap::new(),
    }
}

#[test]
fn notes_sanitize_export_import_and_3way_reconcile_match_official() {
    let raw = Note {
        id: "".into(),
        title: "  Runbook  ".into(),
        content: "hello".into(),
        group: Some("  Ops ".into()),
        tags: Some(vec![" prod ".into(), "prod".into(), "".into()]),
        linked_host_ids: Some(vec!["h1".into(), "h1".into()]),
        created_at: 0,
        updated_at: 0,
        order: None,
        is_pinned: Some(false),
        extras: BTreeMap::new(),
    };
    let norm = normalize_vault_notes(vec![raw], 5000);
    assert!(!norm[0].id.is_empty());
    assert_eq!(norm[0].title, "Runbook");
    assert_eq!(norm[0].group.as_deref(), Some("Ops"));
    assert_eq!(norm[0].tags.as_deref(), Some(&["prod".to_string()][..]));
    assert_eq!(norm[0].linked_host_ids.as_deref(), Some(&["h1".to_string()][..]));
    assert_eq!(norm[0].created_at, 5000);
    assert_eq!(norm[0].updated_at, 5000);
    assert_eq!(norm[0].order, Some(1000));
    assert_eq!(norm[0].is_pinned, None);

    let export_notes = vec![
        mk_note("n1", "Deploy", "one", Some("Prod:A"), Some(0)),
        mk_note("n2", "deploy", "two", Some("Prod:A"), Some(1)),
        mk_note("n3", "CON", "three", Some("Prod*A"), Some(2)),
    ];
    let files = build_vault_note_markdown_export_files(
        &export_notes,
        &VaultNotesExportScope::All,
        5000,
    );
    assert_eq!(files.len(), 3);
    assert_eq!(files[0].name, "Prod-A/Deploy.md");
    assert_eq!(files[1].name, "Prod-A/deploy-2.md");
    assert_eq!(files[2].name, "Prod-A-2/CON_.md");

    let (imported, count, skipped) = import_markdown_files_to_vault_notes(
        &[
            "guide.md".into(),
            "image.png".into(),
            "notes.txt".into(),
        ],
        &[],
        Some("Docs"),
        6000,
        |name| {
            if name == "guide.md" {
                Some("# My Guide\nBody".into())
            } else {
                Some("Plain text".into())
            }
        },
    );
    assert_eq!(count, 2);
    assert_eq!(skipped, 1);
    assert_eq!(imported[0].title, "My Guide");
    assert_eq!(imported[0].group.as_deref(), Some("Docs"));
    assert_eq!(imported[1].title, "notes");

    let base_a = mk_note("a", "Alpha", "v0", Some("Ops"), Some(0));
    let base_b = mk_note("b", "Beta", "v0", None, Some(1));
    let mut ours_a = base_a.clone();
    ours_a.content = "local-edit".into();
    let mut theirs_a = base_a.clone();
    theirs_a.content = "remote-edit".into();
    theirs_a.tags = Some(vec!["tag1".into()]);
    let mut theirs_b = base_b.clone();
    theirs_b.content = "remote-b".into();
    let theirs_c = mk_note("c", "Gamma", "added", None, Some(2));

    let rebased = rebase_pending_vault_notes(
        &[base_a.clone(), base_b.clone()],
        &[ours_a.clone(), base_b.clone()],
        &[theirs_a.clone(), theirs_b.clone(), theirs_c.clone()],
        7000,
    );
    assert_eq!(rebased.len(), 4);
    assert_eq!(rebased.iter().find(|n| n.id == "a").unwrap().content, "local-edit");
    assert_eq!(rebased.iter().find(|n| n.id == "b").unwrap().content, "remote-b");
    assert!(rebased.iter().any(|n| n.id == "c"));
    let copy = rebased
        .iter()
        .find(|n| n.title == "Alpha (conflict copy)")
        .expect("conflict copy created");
    assert_ne!(copy.id, "a");
    assert_eq!(copy.content, "remote-edit");
    assert_eq!(copy.group.as_deref(), Some("Ops"));
    assert_eq!(copy.tags.as_deref(), Some(&["tag1".to_string()][..]));

    let same_rebased = rebase_pending_vault_notes(
        &[base_a],
        &[ours_a.clone()],
        &[ours_a],
        7000,
    );
    assert_eq!(same_rebased.len(), 1);
}

#[test]
fn notes_import_uses_first_rendered_h1_or_filename() {
    for (body, title) in [
        ("~~~md\n# ignored\n~~~\n# **Ops** [Guide](url)", "Ops Guide"),
        ("````sh\n# comment\n```\n# still code\n````\n# C#", "C#"),
        ("```sh\n# comment\n\n# still code", "runbook"),
        ("    # indented\n\n## Second", "runbook"),
        ("Deploy\n*today*\n===\n# Later", "Deploy today"),
        ("> # 介绍 &amp; `ssh`\n\n# Later", "介绍 & ssh"),
        ("- # ![Logo](logo.svg) Team", "Logo Team"),
        ("#\tTitle ###", "Title"),
        ("# \u{feff}\n# Named", "Named"),
        ("# \u{feff}", "runbook"),
    ] {
        assert_eq!(derive_note_import_title("runbook.MARKDOWN", body), title, "{body}");
    }
}

#[test]
fn notes_export_reserves_unicode_paths_and_counts_utf16_units() {
    let notes = [
        mk_note("a", "Über", "", None, Some(1)),
        mk_note("b", "über", "", None, Some(2)),
        mk_note("c", "One", "", Some("Été"), Some(3)),
        mk_note("d", "Two", "", Some("été"), Some(4)),
        mk_note("e", "Three", "", Some("Ä.md"), Some(5)),
        mk_note("f", "ä", "", None, Some(6)),
    ];
    let files = build_vault_note_markdown_export_files(&notes, &VaultNotesExportScope::All, 1);
    assert_eq!(
        files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
        ["Über.md", "über-2.md", "Été/One.md", "été-2/Two.md", "Ä.md/Three.md", "ä-2.md"]
    );
    assert_eq!(
        sanitize_note_export_file_name_part(Some(&"🚀".repeat(61)), "note"),
        "🚀".repeat(60)
    );
}

#[test]
fn notes_import_orders_match_vault_order_before_and_after_normalization() {
    let files = ["one", "two"].map(|name| MarkdownImportPayload {
        file_name: format!("{name}.md"),
        content: name.into(),
        title: None,
    });
    for (values, expected) in [
        (vec![None, Some(1000), Some(2000), None, Some(9000)], vec![3000, 1000, 2000, 4000, 9000, 10000, 11000]),
        (vec![None, Some(5000)], vec![1000, 5000, 6000, 7000]),
        (vec![Some(9000), Some(2000)], vec![9000, 2000, 10000, 11000]),
        (vec![], vec![1000, 2000]),
        (vec![None, None, Some(1000)], vec![2000, 5000, 1000, 3000, 4000]),
    ] {
        let notes: Vec<_> = values.into_iter().enumerate()
            .map(|(i, value)| mk_note(&format!("n{i}"), "", "", None, value))
            .collect();
        let (result, count) = import_markdown_payloads_to_vault_notes(&files, &notes, None, 100);
        assert_eq!(count, 2);
        assert_eq!(result.iter().map(|n| n.order.unwrap()).collect::<Vec<_>>(), expected);
    }
}
