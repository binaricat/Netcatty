use super::*;

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{
        ScriptTrigger, SnippetItem, SnippetKind, SnippetsAction, SnippetsKindFilter,
        SnippetsSortMode, SnippetsState, SnippetsViewMode, extract_template_vars,
        substitute_template_vars,
    };

    #[test]
    fn snippets_recreate_after_delete_preserves_other_ids() {
        let mut state = SnippetsState::default();
        let add = |state: &mut SnippetsState| {
            state.apply(SnippetsAction::CreateNew(SnippetKind::Snippet));
            let d = state.draft.as_mut().unwrap();
            d.item.name = "Test".into();
            d.item.code = "pwd".into();
            state.apply(SnippetsAction::SaveEditor);
        };
        add(&mut state);
        let first = state.items[0].id.clone();
        add(&mut state);
        state.apply(SnippetsAction::DeleteItem(first));
        add(&mut state);
        assert_ne!(state.items[0].id, state.items[1].id);
    }

    #[test]
    fn snippets_package_scope_search_and_select_visible_replace_hidden_ids() {
        let mut state = SnippetsState::default();
        for (id, path, name) in [("1", "", "Disk"), ("2", "Ops", "Logs"), ("3", "Ops/Web", "État")] {
            state.items.push(SnippetItem {
                id: id.into(),
                package_path: path.into(),
                name: name.into(),
                kind: SnippetKind::Snippet,
                trigger: ScriptTrigger::Manual,
                code: format!("echo {id}"),
                variables: vec![],
            });
        }
        let ids = |state: &SnippetsState| state.visible_items().into_iter()
            .map(|s| s.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&state), ["1"]);
        state.apply(SnippetsAction::SelectPackage(Some("Ops".into())));
        assert_eq!(ids(&state), ["2"]);
        state.apply(SnippetsAction::SetSearchQuery("\u{feff} ".into()));
        assert_eq!(ids(&state), ["2"]);
        state.apply(SnippetsAction::SetSearchQuery("\u{0085}".into()));
        assert!(ids(&state).is_empty());
        state.apply(SnippetsAction::SetSearchQuery(" éTAT".into()));
        assert!(ids(&state).is_empty());
        state.apply(SnippetsAction::SetSearchQuery("Ops".into()));
        assert!(ids(&state).is_empty());
        state.apply(SnippetsAction::SetSearchQuery("éTAT".into()));
        assert_eq!(ids(&state), ["3"]);
        state.apply(SnippetsAction::SelectAllVisible);
        state.apply(SnippetsAction::SetSearchQuery("ECHO 1".into()));
        state.apply(SnippetsAction::SelectAllVisible);
        assert_eq!(state.selected_item_ids.len(), 1);
        assert!(state.selected_item_ids.contains("1"));
        state.apply(SnippetsAction::DeleteSelected);
        assert_eq!(state.items.len(), 2);
        assert!(state.items.iter().any(|i| i.id == "3"));
    }

    #[test]
    fn snippets_automation_run_ignores_literal_braces() {
        let mut state = SnippetsState::default();
        state.apply(SnippetsAction::CreateNew(SnippetKind::ScriptJs));
        let item = &mut state.draft.as_mut().unwrap().item;
        item.name = "Test".into();
        item.code = "return '{{literal}}'".into();
        let id = item.id.clone();
        state.apply(SnippetsAction::SaveEditor);
        state.apply(SnippetsAction::OpenRunModal(id));
        assert!(state.run_var_values.is_empty());
    }

    #[test]
    fn snippets_default_has_zero_demo_fixtures_and_zero_python() {
        let state = SnippetsState::default();
        assert!(state.packages.is_empty());
        assert!(state.items.is_empty());
        assert!(state.item_options.is_empty());
        assert!(state.shell_history.is_empty());
        assert!(state.items.iter().all(|i| i.kind != SnippetKind::ScriptPy));
    }

    #[test]
    fn snippets_new_menu_toggles_and_closes_on_dismiss() {
        let mut state = SnippetsState::default();
        assert!(!state.new_menu_open);
        state.apply(SnippetsAction::ToggleNewMenu);
        assert!(state.new_menu_open);
        state.apply(SnippetsAction::ToggleNewMenu);
        assert!(!state.new_menu_open);
        state.apply(SnippetsAction::ToggleNewMenu);
        state.apply(SnippetsAction::ClosePopovers);
        assert!(!state.new_menu_open);
    }

    #[test]
    fn snippets_create_trigger_cycle_and_run() {
        let mut state = SnippetsState::default();
        state.apply(SnippetsAction::CreateNew(SnippetKind::ScriptJs));
        assert!(state.items.is_empty());
        let id = state.editing_id.clone().unwrap();
        state.apply(SnippetsAction::SetItemName(id.clone(), "Start".into()));
        state.apply(SnippetsAction::CycleItemTrigger(id.clone()));
        state.apply(SnippetsAction::SaveEditor);
        assert_eq!(state.items.last().unwrap().trigger, ScriptTrigger::OnConnect);
        state.apply(SnippetsAction::ConfirmMultiHostRun(id));
        assert!(state.last_run_notice.is_some());
    }

    #[test]
    fn snippets_packages_hierarchy_view_sort_and_options() {
        let mut state = SnippetsState::default();
        state.apply(SnippetsAction::CreatePackageWithName("Ops".into()));
        state.apply(SnippetsAction::CreatePackageWithName("Ops/Web".into()));
        state.items.push(SnippetItem {
            id: "s-1".into(),
            package_path: "Ops/Web".into(),
            name: "Check status".into(),
            kind: SnippetKind::Snippet,
            trigger: ScriptTrigger::Manual,
            code: "uptime".into(),
            variables: vec![],
        });

        let root_pkgs = state.displayed_packages();
        assert!(root_pkgs.iter().any(|(name, _, count)| name == "Ops" && *count == 1));

        state.apply(SnippetsAction::SelectPackage(Some("Ops".into())));
        let child_pkgs = state.displayed_packages();
        assert_eq!(child_pkgs.len(), 1);
        assert_eq!(child_pkgs[0].0, "Web");
        assert_eq!(child_pkgs[0].2, 1);

        state.apply(SnippetsAction::SelectPackage(None));
        state.apply(SnippetsAction::SelectView(SnippetsViewMode::List));
        assert_eq!(state.view_mode, SnippetsViewMode::List);

        state.apply(SnippetsAction::SelectSort(SnippetsSortMode::Az));
        assert_eq!(state.sort_mode, SnippetsSortMode::Az);

        state.apply(SnippetsAction::CycleKindFilter);
        assert_eq!(state.kind_filter, SnippetsKindFilter::SnippetsOnly);
    }

    #[test]
    fn snippets_template_var_extraction_and_substitution_and_editing() {
        let vars = extract_template_vars("kubectl -n {{ns:default}} logs {{pod}} --tail={{lines:100}} {{ns}}");
        assert_eq!(
            vars,
            vec![
                ("ns".into(), "default".into()),
                ("pod".into(), "".into()),
                ("lines".into(), "100".into()),
            ]
        );

        let mut values = BTreeMap::new();
        values.insert("pod".into(), "api-7f9d".into());
        let rendered = substitute_template_vars(
            "kubectl -n {{ns:default}} logs {{pod}} --tail={{lines:100}}",
            &values,
        );
        assert_eq!(rendered, "kubectl -n default logs api-7f9d --tail=100");

        let mut state = SnippetsState::default();
        state.apply(SnippetsAction::CreatePackageWithName("K8s".into()));
        assert!(state.packages.iter().any(|p| p == "K8s"));

        state.apply(SnippetsAction::CreateNew(SnippetKind::Snippet));
        let id = state.editing_id.clone().unwrap();
        state.apply(SnippetsAction::SetItemCode(
            id.clone(),
            "du -sh {{dir:/var/log}}".into(),
        ));
        let item = &state.draft_for(&id).unwrap().item;
        assert_eq!(item.variables, vec!["dir".to_string()]);
    }

    #[test]
    fn snippet_transfer_export_import_samples_and_conflicts_match_electron() {
        use super::{
            SnippetDeleteTarget, SnippetImportConflictAction, build_snippet_export_payload,
            build_snippet_import_samples_zip, combine_snippet_import_payloads,
            merge_snippet_import_payload, parse_snippet_import_payload, RenamePackageError,
        };
        use netcatty_domain::models::{MultiLineRunMode, ScriptTrigger as DomainTrigger, Snippet, SnippetKind as DomainKind};

        let existing = vec![Snippet {
            id: "local-1".into(),
            label: "Local uptime".into(),
            command: "uptime".into(),
            tags: Some(vec![]),
            package: Some(String::new()),
            targets: Some(vec!["host-1".into()]),
            target_groups: None,
            targets_all_hosts: None,
            shortkey: None,
            no_auto_run: None,
            multi_line_run_mode: None,
            order: Some(1000),
            kind: None,
            language: None,
            description: None,
            trigger: None,
            trigger_pattern: None,
            extras: Default::default(),
        }];

        let exported = build_snippet_export_payload(
            &[Snippet {
                id: "s-exp".into(),
                label: "Watch prod".into(),
                command: "nct.log('ok')".into(),
                tags: Some(vec!["ops".into()]),
                package: Some("ops/web".into()),
                targets: Some(vec!["host-secret-id".into()]),
                target_groups: Some(vec!["Production".into()]),
                targets_all_hosts: Some(true),
                shortkey: Some("F8".into()),
                no_auto_run: Some(true),
                multi_line_run_mode: Some(MultiLineRunMode::LineDelay),
                order: Some(1000),
                kind: Some(DomainKind::Script),
                language: None,
                description: None,
                trigger: Some(DomainTrigger::OnOutput),
                trigger_pattern: Some("ERROR".into()),
                extras: Default::default(),
            }],
            &["ops".into(), "ops/web".into(), "unused".into()],
            "2026-06-23T00:00:00.000Z",
        );
        assert_eq!(exported.kind, "netcatty.snippets");
        assert_eq!(exported.version, 3);
        assert_eq!(exported.snippet_packages, vec!["ops", "ops/web"]);
        assert_eq!(exported.snippets[0].targets_all_hosts, Some(true));
        assert_eq!(exported.snippets[0].target_groups, None);

        let payload_a = parse_snippet_import_payload(
            &serde_json::json!({
                "kind": "netcatty.snippets",
                "version": 1,
                "exportedAt": "2026-06-23T00:00:00.000Z",
                "snippetPackages": ["ops"],
                "snippets": [
                    { "label": "Remote uptime", "command": "uptime", "package": "ops", "targets": ["bad"] },
                    { "label": "Disk free", "command": "df -h", "package": "ops/linux" }
                ]
            })
            .to_string(),
        )
        .unwrap();
        let payload_b = parse_snippet_import_payload(
            &serde_json::json!([{ "command": "pwd", "package": "basics" }]).to_string(),
        )
        .unwrap();
        let combined = combine_snippet_import_payloads(vec![payload_a, payload_b]);

        let mut seq = 0;
        let skip_res = merge_snippet_import_payload(
            &existing,
            &[],
            &combined,
            SnippetImportConflictAction::Skip,
            || {
                seq += 1;
                format!("imp-{seq}")
            },
        );
        assert_eq!(skip_res.stats.imported, 2);
        assert_eq!(skip_res.stats.skipped, 1);
        assert_eq!(skip_res.stats.overwritten, 0);
        assert_eq!(skip_res.snippets[0].label, "Local uptime");
        assert_eq!(skip_res.snippets[1].targets, Some(vec![]));
        assert_eq!(skip_res.snippets[2].label, "pwd");
        assert!(skip_res.snippet_packages.contains(&"ops".to_string()));
        assert!(skip_res.snippet_packages.contains(&"ops/linux".to_string()));
        assert!(skip_res.snippet_packages.contains(&"basics".to_string()));

        let overwrite_res = merge_snippet_import_payload(
            &existing,
            &[],
            &combined,
            SnippetImportConflictAction::Overwrite,
            || "unused".into(),
        );
        assert_eq!(overwrite_res.stats.overwritten, 1);
        assert_eq!(overwrite_res.snippets[0].id, "local-1");
        assert_eq!(overwrite_res.snippets[0].label, "Remote uptime");
        assert_eq!(overwrite_res.snippets[0].targets, Some(vec![]));

        let zip_bytes = build_snippet_import_samples_zip().unwrap();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes)).unwrap();
        assert_eq!(archive.len(), 5);
        let mut names = Vec::new();
        for i in 0..archive.len() {
            names.push(archive.by_index(i).unwrap().name().to_owned());
        }
        assert!(names.contains(&"02-plain-snippet-array.json".to_string()));
        assert!(names.contains(&"05-host-bindings-ignored.json".to_string()));

        // Package rename validation & descendant path rewrite + package delete keeping snippets
        let mut state = SnippetsState::default();
        state.packages = vec!["ops".into(), "ops/linux".into(), "db".into()];
        state.items = vec![
            SnippetItem {
                id: "s1".into(),
                package_path: "ops".into(),
                name: "One".into(),
                kind: SnippetKind::Snippet,
                trigger: ScriptTrigger::Manual,
                code: "uptime".into(),
                variables: vec![],
            },
            SnippetItem {
                id: "s2".into(),
                package_path: "ops/linux".into(),
                name: "Two".into(),
                kind: SnippetKind::Snippet,
                trigger: ScriptTrigger::Manual,
                code: "df -h".into(),
                variables: vec![],
            },
        ];
        state.apply(SnippetsAction::SelectPackage(Some("ops/linux".into())));
        state.apply(SnippetsAction::OpenRenamePackageDialog("ops".into()));
        state.apply(SnippetsAction::ConfirmRenamePackage("   ".into()));
        assert_eq!(state.rename_package_error, Some(RenamePackageError::Empty));
        state.apply(SnippetsAction::ConfirmRenamePackage("bad/name".into()));
        assert_eq!(state.rename_package_error, Some(RenamePackageError::InvalidChars));
        state.apply(SnippetsAction::ConfirmRenamePackage("DB".into()));
        assert_eq!(state.rename_package_error, Some(RenamePackageError::Duplicate));
        state.apply(SnippetsAction::ConfirmRenamePackage("platform".into()));
        assert!(state.rename_package_path.is_none());
        assert_eq!(state.packages, vec!["platform", "platform/linux", "db"]);
        assert_eq!(state.items[0].package_path, "platform");
        assert_eq!(state.items[1].package_path, "platform/linux");
        assert_eq!(state.selected_package.as_deref(), Some("platform/linux"));

        state.apply(SnippetsAction::RequestDeletePackage("platform".into()));
        assert_eq!(
            state.delete_target,
            Some(SnippetDeleteTarget::Package { path: "platform".into() })
        );
        state.apply(SnippetsAction::ConfirmDelete);
        assert_eq!(state.packages, vec!["db"]);
        assert_eq!(state.items.len(), 2);
        assert_eq!(state.items[0].package_path, "");
        assert_eq!(state.items[1].package_path, "");
        assert!(state.selected_package.is_none());
    }
}

#[::core::prelude::v1::test]
fn imported_groups_and_inferred_packages_keep_electron_order() {
    let payload = super::parse_snippet_import_payload(r#"{
        "kind":"netcatty.snippets","version":3,
        "snippets":[
            {"command":"x","package":"z/c","targetGroups":[" Z\\One ","Z/One","X"]},
            {"command":"y","package":"a/b"}
        ]
    }"#).unwrap();
    assert_eq!(payload.snippet_packages, ["z", "z/c", "a", "a/b"]);
    assert_eq!(payload.snippets[0].target_groups.as_ref().unwrap(), &["Z/One", "X"]);
}

#[::core::prelude::v1::test]
fn absolute_packages_do_not_merge_relative_names_or_synthesize_bad_paths() {
    let mut state = SnippetsState::default();
    state.apply(SnippetsAction::CreatePackageWithName("/Ops/Lab".into()));
    state.apply(SnippetsAction::CreatePackageWithName("Ops".into()));
    state.apply(SnippetsAction::CreatePackageWithName("/Ops/".into()));
    assert_eq!(state.displayed_packages(), [
        ("Ops".into(),"Ops".into(),0),
        ("/Ops".into(),"/Ops".into(),0),
    ]);
    assert_eq!(state.package_choices(), ["Ops", "/Ops", "/Ops/Lab"]);
    state.apply(SnippetsAction::SelectPackage(Some("/Ops".into())));
    state.apply(SnippetsAction::OpenNewPackageDialog);
    for name in ["", " / ", "lab", "foo//bar", "has space", "with.dot", "//bad"] {
        state.apply(SnippetsAction::CreatePackageWithName(name.into()));
        assert!(state.new_package_dialog_open, "{name}");
    }
    state.apply(SnippetsAction::CreatePackageWithName(" /Dev/工具/ ".into()));
    assert_eq!(state.packages.last().unwrap(), "/Ops/Dev/工具");
    assert!(!state.new_package_dialog_open);
}
