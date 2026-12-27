use super::*;

fn fixture() -> (tempfile::TempDir, VaultRuntime) {
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    vault.snapshot.payload.snippets = vec![serde_json::from_value(json!({
        "id":"item","label":"Disk","command":"df -h","tags":["tag"],"package":"ops",
        "shortkey":"Ctrl+F8","shortcut":"Plugin F8","targets":["host-a"],
        "description":"not shared","trigger":"onConnect","kind":"script","other":"unrecognized"
    }))
    .unwrap()];
    vault.snapshot.payload.hosts = vec![Host {
        id: "host-a".into(),
        label: "test".into(),
        hostname: "example.invalid".into(),
        login_script_id: Some("item".into()),
        connect_script_ids: Some(vec!["another".into(), "item".into()]),
        ..Default::default()
    }];
    vault.save().unwrap();
    (root, vault)
}

fn run(vault: &mut VaultRuntime, method: &str, params: Value) -> Value {
    vault
        .plugin_snippet_request(method, &params, || false)
        .unwrap()
        .0
}

#[test]
fn filter_reads_match_electron_and_do_not_expose_targets_or_triggers() {
    let (_root, mut vault) = fixture();
    let expected = json!({"id":"item","label":"Disk","command":"df -h","tags":["tag"],"package":"ops","shortcut":"Plugin F8"});
    for query in ["  DiSK  ", "\u{feff}DF -h", "TaG"] {
        assert_eq!(
            run(
                &mut vault,
                "snippets.list",
                json!({"query":query,"package":"ops","tag":"tag"})
            ),
            json!({"snippets":[expected]})
        );
    }
    for params in [
        json!({"package":"OPS"}),
        json!({"tag":"TAG"}),
        json!({"query":"ops"}),
        json!({"query":"host-a"}),
    ] {
        assert_eq!(
            run(&mut vault, "snippets.list", params),
            json!({"snippets":[]})
        );
    }
    assert_eq!(
        run(&mut vault, "snippets.get", json!({"id":"item"})),
        json!({"found":true,"snippet":expected})
    );
    assert_eq!(
        run(&mut vault, "snippets.get", json!({"id":"missing"})),
        json!({"found":false})
    );
}

#[test]
fn patch_and_clear_optional_fields_preserve_nonpublic_values_after_reopen() {
    let (_root, mut vault) = fixture();
    let mut expected = vault.payload().snippets[0].clone();
    let patch = json!({"id":"item","label":"New","command":"echo ok"});
    let saved = run(&mut vault, "snippets.save", patch.clone());
    expected.label = "New".into();
    expected.command = "echo ok".into();
    assert_eq!(saved["snippet"], summary(&expected));
    assert_eq!(
        vault.reopen().unwrap().payload().snippets,
        [expected.clone()]
    );
    let cleared = run(
        &mut vault,
        "snippets.save",
        json!({"id":"item","label":"New","command":"echo ok","tags":[],"package":"","shortcut":""}),
    );
    assert_eq!(cleared, json!({"snippet":patch}));
    expected.tags = Some(vec![]);
    expected.package = Some(String::new());
    expected.extras.insert("shortcut".into(), json!(""));
    assert_eq!(vault.reopen().unwrap().payload().snippets, [expected]);
}

#[test]
fn canceled_and_stale_commands_leave_memory_and_the_current_library_unchanged() {
    let (_root, mut old) = fixture();
    let before = old.snapshot().clone();
    let mut current = old.reopen().unwrap();
    let delete = json!({"id":"item"});
    let update = json!({"id":"item","label":"Now","command":"echo new"});
    for (method, params) in [("snippets.delete", &delete), ("snippets.save", &update)] {
        assert!(old.plugin_snippet_request(method, params, || true).is_err());
    }
    assert_eq!(old.snapshot(), &before);
    assert_eq!(
        old.reopen().unwrap().payload().snippets,
        before.payload.snippets
    );
    run(&mut current, "snippets.save", update.clone());
    for (method, params) in [("snippets.delete", &delete), ("snippets.save", &update)] {
        assert!(old
            .plugin_snippet_request(method, params, || false)
            .is_err());
    }
    assert_eq!(old.snapshot(), &before);
    let saved = run(
        &mut old,
        "snippets.save",
        json!({"label":"Late","command":"echo friend","package":"new"}),
    );
    assert!(Uuid::parse_str(saved["snippet"]["id"].as_str().unwrap()).is_ok());
    old.save().unwrap();
    let latest = old.reopen().unwrap();
    assert_eq!(latest.payload().snippets.len(), 2);
    assert_eq!(latest.payload().snippets[0].command, "echo new");
    assert_eq!(summary(&latest.payload().snippets[1]), saved["snippet"]);
}

#[test]
fn deletion_prunes_login_and_connect_references_and_only_the_selected_row() {
    let (_root, mut vault) = fixture();
    let mut rows = vault.to_ui_subpages().snippets;
    rows.selected_item_ids.insert("item".into());
    rows.search_query = "unrelated draft".into();
    for deleted in [true, false] {
        assert_eq!(
            run(&mut vault, "snippets.delete", json!({"id":"item"})),
            json!({"deleted":deleted})
        );
    }
    vault.refresh_snippet_row(&mut rows, "item");
    assert!(
        rows.items.is_empty() && rows.item_options.is_empty() && rows.selected_item_ids.is_empty()
    );
    assert_eq!(rows.search_query, "unrelated draft");
    let latest = vault.reopen().unwrap();
    assert!(latest.payload().snippets.is_empty());
    let h = &latest.payload().hosts[0];
    assert!(h.login_script_id.is_none());
    assert_eq!(h.connect_script_ids, Some(vec!["another".to_string()]));
}

#[test]
fn list_stops_at_one_thousand_and_rejects_oversized_escaped_commands() {
    let row: Snippet =
        serde_json::from_value(json!({"id":"x","label":"test","command":"x"})).unwrap();
    let mut rows = vec![row; 1001];
    assert_eq!(
        list(&rows, &json!({})).unwrap()["snippets"]
            .as_array()
            .unwrap()
            .len(),
        1000
    );
    for row in rows.iter_mut().take(65) {
        row.command = "\n".repeat(65536);
    }
    assert_eq!(list(&rows, &json!({})).unwrap_err(), TOO_LARGE);
}

#[test]
fn truncation_matches_utf16_units_without_splitting_a_scalar() {
    let params = json!({"label":"😎".repeat(140),"command":"echo 😎"});
    let row = update_row("id", None, &params).unwrap();
    assert_eq!(row.label, "😎".repeat(128));
    assert_eq!(row.command, "echo 😎");
    assert!(sliced(&json!("echo 😎"), 6).is_err());
}
