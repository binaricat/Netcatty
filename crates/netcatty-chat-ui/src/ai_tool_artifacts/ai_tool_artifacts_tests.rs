use super::*;

#[cfg(test)]
mod tests {
    use super::VaultArtifactNavigation;
    use super::{
        infer_artifact_tool_name_from_cli_args, normalize_artifact_tool_name,
        parse_vault_tool_artifact, partition_hoisted_plugin_artifacts, route_tool_result_artifact,
        vault_artifact_navigation, vault_artifact_presentation, PluginToolArtifact,
        RemoteDesktopToolArtifact, RoutedToolArtifact, TerminalToolArtifact, VaultArtifactVisual,
        VaultToolArtifact,
    };
    use serde_json::json;

    #[test]
    fn normalizes_mcp_opencode_and_copilot_tool_names() {
        assert_eq!(
            normalize_artifact_tool_name(Some("mcp__netcatty__vault_notes_get")).as_deref(),
            Some("vault_notes_get")
        );
        assert_eq!(
            normalize_artifact_tool_name(Some("netcatty_terminal_read_context")).as_deref(),
            Some("terminal_read_context")
        );
        assert_eq!(
            normalize_artifact_tool_name(Some("netcatty-vault_hosts_list")).as_deref(),
            Some("vault_hosts_list")
        );
        assert_eq!(
            normalize_artifact_tool_name(Some("  custom_tool  ")).as_deref(),
            Some("custom_tool")
        );
    }

    #[test]
    fn infers_artifact_tool_name_from_netcatty_tool_cli_args() {
        assert_eq!(
            infer_artifact_tool_name_from_cli_args(Some(&json!({
                "command": "/bin/zsh -lc 'netcatty-tool-cli --json --group \"ops team\" notes list'"
            })))
            .as_deref(),
            Some("vault_notes_list")
        );
        assert_eq!(
            infer_artifact_tool_name_from_cli_args(Some(&json!({
                "command": ["bash", "-c", "netcatty-tool-cli.cjs vault host get --id h1"]
            })))
            .as_deref(),
            Some("host_get")
        );
        assert_eq!(
            infer_artifact_tool_name_from_cli_args(Some(&json!({
                "command": "netcatty-tool-cli --content-stdin notes create --title Demo"
            })))
            .as_deref(),
            Some("vault_notes_create")
        );
    }

    #[test]
    fn routes_plugin_remote_desktop_terminal_vault_and_fallback_with_anti_spoofing() {
        // Valid qualified plugin tool -> Plugin
        let plugin_json = json!({
            "_netcattyArtifact": {
                "_netcattyPluginId": "com.netcatty.db",
                "_netcattyToolName": "query_chart",
                "kind": "bi-chart",
                "title": "Latency",
                "chartSpec": { "type": "bar", "series": [{"name": "p95", "data": [1, 2]}] }
            }
        })
        .to_string();
        assert!(matches!(
            route_tool_result_artifact(
                Some("plugin_a1b2c3_query_chart"),
                None,
                None,
                &plugin_json,
                false
            ),
            RoutedToolArtifact::Plugin(PluginToolArtifact::BiChart { .. })
        ));
        // Spoofed tool name -> rejected, falls back to ToolCall
        assert_eq!(
            route_tool_result_artifact(Some("terminal_execute"), None, None, &plugin_json, false),
            RoutedToolArtifact::ToolCall
        );

        // Remote desktop -> RemoteDesktop
        let rd_json = json!({
            "sessionId": "rd-1",
            "protocol": "vnc",
            "width": 1280,
            "height": 720
        })
        .to_string();
        assert!(matches!(
            route_tool_result_artifact(
                Some("mcp__netcatty__remote_desktop_read_screen"),
                None,
                None,
                &rd_json,
                false
            ),
            RoutedToolArtifact::RemoteDesktop(RemoteDesktopToolArtifact::Screen { .. })
        ));

        // Terminal read context -> Terminal
        let term_json = json!({
            "sessionId": "s-1",
            "range": "viewport",
            "totalLines": 120,
            "startLine": 40,
            "endLine": 120,
            "returnedLines": 80,
            "content": "$ ls\nREADME.md"
        })
        .to_string();
        assert!(matches!(
            route_tool_result_artifact(
                Some("terminal_read_context"),
                None,
                None,
                &term_json,
                false
            ),
            RoutedToolArtifact::Terminal(TerminalToolArtifact::Context { .. })
        ));

        // Vault notes via CLI inference -> Vault
        let note_json = json!({
            "content": [{
                "type": "text",
                "text": "{\"note\":{\"id\":\"n1\",\"title\":\"Runbook\",\"group\":\"ops\"}}"
            }]
        })
        .to_string();
        assert!(matches!(
            route_tool_result_artifact(
                Some("terminal_execute"),
                None,
                Some(&json!({ "command": "netcatty-tool-cli notes get --id n1" })),
                &note_json,
                false
            ),
            RoutedToolArtifact::Vault(VaultToolArtifact::Note { .. })
        ));
    }

    #[test]
    fn hoists_plugin_artifacts_outside_mixed_tool_group() {
        let items = vec![
            (
                "t1",
                RoutedToolArtifact::Terminal(TerminalToolArtifact::Context {
                    session_id: "s1".into(),
                    label: None,
                    range: "viewport".into(),
                    start_line: 0,
                    end_line: 10,
                    total_lines: 10,
                    returned_lines: 10,
                }),
            ),
            (
                "p1",
                RoutedToolArtifact::Plugin(PluginToolArtifact::SqlResult {
                    plugin_id: "db".into(),
                    title: Some("Users".into()),
                    sql: "SELECT 1".into(),
                    columns: vec!["id".into()],
                    row_count: 1,
                    total_rows: Some(1),
                    duration_ms: Some(4),
                }),
            ),
        ];
        let (non_plugin, hoisted) = partition_hoisted_plugin_artifacts(items);
        assert_eq!(non_plugin.len(), 1);
        assert_eq!(hoisted.len(), 1);
        assert_eq!(non_plugin[0].0, "t1");
        assert_eq!(hoisted[0].0, "p1");
    }

    #[test]
    fn parses_script_run_lifecycle_results_like_electron() {
        assert_eq!(
            parse_vault_tool_artifact(
                "scripts_run",
                r#"{"ok":true,"sessionId":"s1","snippetId":"qis-1","runId":"run-1","kind":"script","status":"completed"}"#,
            ),
            Some(VaultToolArtifact::ScriptRun {
                script_id: "qis-1".into(),
                run_id: "run-1".into(),
                status: Some("completed".into()),
            })
        );
        assert_eq!(
            parse_vault_tool_artifact(
                "scripts_run",
                r#"{"ok":true,"snippetId":"qis-1","runId":"run-2","kind":"script"}"#,
            ),
            Some(VaultToolArtifact::ScriptRun {
                script_id: "qis-1".into(),
                run_id: "run-2".into(),
                status: None,
            })
        );
        assert_eq!(
            parse_vault_tool_artifact("scripts_run", r#"{"ok":true,"snippetId":"qis-1"}"#),
            None
        );
        assert_eq!(
            parse_vault_tool_artifact(
                "scripts_runs_list",
                r#"{"ok":true,"runs":[{"runId":"a"},{"runId":"b"}]}"#,
            ),
            Some(VaultToolArtifact::ScriptRuns { count: 2 })
        );
        assert_eq!(
            parse_vault_tool_artifact("scripts_runs_list", r#"{"ok":true,"runs":[]}"#),
            Some(VaultToolArtifact::ScriptRuns { count: 0 })
        );
        for (tool, action) in [
            ("scripts_run_stop", "stop"),
            ("scripts_run_pause", "pause"),
            ("scripts_run_resume", "resume"),
        ] {
            assert_eq!(
                parse_vault_tool_artifact(tool, r#"{"ok":true,"runId":"run-1"}"#),
                Some(VaultToolArtifact::ScriptAction {
                    action,
                    run_id: "run-1".into(),
                })
            );
            assert_eq!(parse_vault_tool_artifact(tool, r#"{"ok":true}"#), None);
            assert_eq!(
                parse_vault_tool_artifact(tool, r#"{"ok":false,"error":"Script run not found."}"#),
                Some(VaultToolArtifact::Error {
                    message: "Script run not found.".into(),
                })
            );
        }
    }

    #[test]
    fn script_run_artifacts_match_electron_titles_subtitles_and_clickability() {
        let run = vault_artifact_presentation(&VaultToolArtifact::ScriptRun {
            script_id: "qis-1".into(),
            run_id: "run-1".into(),
            status: Some("cancelled".into()),
        });
        assert_eq!(run.title, "Script run cancelled");
        assert_eq!(run.subtitle.as_deref(), Some("run-1"));
        assert!(run.clickable);
        assert_eq!(run.visual, VaultArtifactVisual::ScriptRun);

        let started = vault_artifact_presentation(&VaultToolArtifact::ScriptRun {
            script_id: "qis-1".into(),
            run_id: "run-2".into(),
            status: None,
        });
        assert_eq!(started.title, "Script run started");

        let runs = vault_artifact_presentation(&VaultToolArtifact::ScriptRuns { count: 0 });
        assert_eq!(runs.title, "0 script runs");
        assert_eq!(runs.subtitle.as_deref(), Some("Open Snippets"));
        assert!(runs.clickable);
        assert_eq!(runs.visual, VaultArtifactVisual::ScriptRuns);

        for (action, title) in [
            ("stop", "Script run stopped"),
            ("pause", "Script run paused"),
            ("resume", "Script run resumed"),
        ] {
            let item = vault_artifact_presentation(&VaultToolArtifact::ScriptAction {
                action,
                run_id: "run-1".into(),
            });
            assert_eq!(item.title, title);
            assert_eq!(item.subtitle.as_deref(), Some("run-1"));
            assert!(!item.clickable);
            assert_eq!(item.visual, VaultArtifactVisual::ScriptAction);
        }

        let error = vault_artifact_presentation(&VaultToolArtifact::Error {
            message: "x".into(),
        });
        assert_eq!(error.title, "Vault operation failed");
        assert_eq!(error.subtitle.as_deref(), Some("x"));
        assert!(!error.clickable);
        assert_eq!(error.visual, VaultArtifactVisual::Error);
    }

    #[test]
    fn vault_artifacts_navigate_like_electron_targets() {
        assert_eq!(
            vault_artifact_navigation(&VaultToolArtifact::ScriptRuns { count: 2 }),
            Some(VaultArtifactNavigation::Snippets)
        );
        assert_eq!(
            vault_artifact_navigation(&VaultToolArtifact::ScriptReference),
            Some(VaultArtifactNavigation::Snippets)
        );
        assert_eq!(
            vault_artifact_navigation(&VaultToolArtifact::Summary {
                section: "scripts",
                count: 1,
                tool_name: "scripts_list".into(),
            }),
            Some(VaultArtifactNavigation::Snippets)
        );
        assert_eq!(
            vault_artifact_navigation(&VaultToolArtifact::ScriptRun {
                script_id: "s-1".into(),
                run_id: "r".into(),
                status: None,
            }),
            Some(VaultArtifactNavigation::Snippet("s-1".into()))
        );
        assert_eq!(
            vault_artifact_navigation(&VaultToolArtifact::SnippetRun {
                snippet_id: "sn-1".into(),
                command: Some("ls".into()),
            }),
            Some(VaultArtifactNavigation::Snippet("sn-1".into()))
        );
        assert_eq!(
            vault_artifact_navigation(&VaultToolArtifact::Summary {
                section: "hosts",
                count: 1,
                tool_name: "vault_hosts_list".into(),
            }),
            Some(VaultArtifactNavigation::Hosts)
        );
        assert_eq!(
            vault_artifact_navigation(&VaultToolArtifact::Summary {
                section: "notes",
                count: 1,
                tool_name: "vault_notes_list".into(),
            }),
            Some(VaultArtifactNavigation::Notes)
        );
        assert_eq!(
            vault_artifact_navigation(&VaultToolArtifact::HostsBatch {
                added_count: 2,
                dry_run: false,
                preview: vec!["web-1".into()],
                tool_name: "vault_hosts_create".into(),
            }),
            Some(VaultArtifactNavigation::Hosts)
        );
        assert_eq!(
            vault_artifact_navigation(&VaultToolArtifact::ScriptAction {
                action: "stop",
                run_id: "r".into(),
            }),
            None
        );
    }

    #[test]
    fn vault_note_and_host_cards_navigate_to_their_item() {
        assert_eq!(
            vault_artifact_navigation(&VaultToolArtifact::Note {
                note_id: "n-1".into(),
                title: "t".into(),
                group: None,
                tool_name: "vault_notes_get".into(),
            }),
            Some(VaultArtifactNavigation::Note("n-1".into()))
        );
        assert_eq!(
            vault_artifact_navigation(&VaultToolArtifact::Host {
                host_id: "h-1".into(),
                label: "db".into(),
                hostname: "10.0.0.5".into(),
                port: None,
            }),
            Some(VaultArtifactNavigation::Host("h-1".into()))
        );
    }

    #[test]
    fn vault_card_visuals_follow_electron_tool_names() {
        let note = |tool: &str| VaultToolArtifact::Note {
            note_id: "n".into(),
            title: "t".into(),
            group: None,
            tool_name: tool.into(),
        };
        assert_eq!(
            vault_artifact_presentation(&note("vault_notes_create")).visual,
            VaultArtifactVisual::NoteCreate
        );
        assert_eq!(
            vault_artifact_presentation(&note("vault_notes_update")).visual,
            VaultArtifactVisual::NoteUpdate
        );
        assert_eq!(
            vault_artifact_presentation(&note("vault_notes_import")).visual,
            VaultArtifactVisual::NoteImport
        );
        assert_eq!(
            vault_artifact_presentation(&note("vault_notes_get")).visual,
            VaultArtifactVisual::NoteRead
        );
        let note_card = vault_artifact_presentation(&note("vault_notes_get"));
        assert_eq!(note_card.subtitle.as_deref(), Some("Vault note"));
        assert_eq!(note_card.selector, "artifact-vault-note");

        let script = |tool: &str| VaultToolArtifact::Script {
            script_id: "s".into(),
            label: "Deploy".into(),
            package: None,
            language: Some("bash".into()),
            tool_name: tool.into(),
        };
        let script_card = vault_artifact_presentation(&script("scripts_create"));
        assert_eq!(script_card.visual, VaultArtifactVisual::ScriptCreate);
        assert_eq!(script_card.subtitle.as_deref(), Some("bash script"));
        assert_eq!(
            vault_artifact_presentation(&script("scripts_targets_set")).visual,
            VaultArtifactVisual::ScriptUpdate
        );
        assert_eq!(
            vault_artifact_presentation(&script("scripts_get")).visual,
            VaultArtifactVisual::Script
        );

        let batch = VaultToolArtifact::HostsBatch {
            added_count: 3,
            dry_run: true,
            preview: vec!["web-1".into(), "web-2".into(), "web-3".into()],
            tool_name: "vault_hosts_import".into(),
        };
        let batch_card = vault_artifact_presentation(&batch);
        assert_eq!(batch_card.title, "Preview 3 hosts");
        assert_eq!(batch_card.subtitle.as_deref(), Some("web-1, web-2"));
        assert_eq!(batch_card.visual, VaultArtifactVisual::HostImport);

        let host = VaultToolArtifact::Host {
            host_id: "h".into(),
            label: "db".into(),
            hostname: "10.0.0.5".into(),
            port: Some(2222),
        };
        assert_eq!(
            vault_artifact_presentation(&host).subtitle.as_deref(),
            Some("10.0.0.5:2222")
        );

        let deleted = VaultToolArtifact::Deleted {
            kind: "snippet",
            id: "sn-1".into(),
        };
        let deleted_card = vault_artifact_presentation(&deleted);
        assert_eq!(deleted_card.title, "Snippet deleted");
        assert_eq!(deleted_card.subtitle.as_deref(), Some("sn-1"));
        assert!(!deleted_card.clickable);
        assert_eq!(deleted_card.visual, VaultArtifactVisual::SnippetDeleted);
    }
}
