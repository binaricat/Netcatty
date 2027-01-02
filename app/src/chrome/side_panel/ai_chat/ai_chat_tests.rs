use super::*;

#[cfg(test)]
mod tests {
    use super::{
        ActivePopover, AiAgentKind, AiMessageRole, AiProviderKind, AiStreamChunk,
        AiToolCallStatus, Arc, LiveAiPanelRuntime, LiveChatMessage, Mutex,
        parse_configured_providers,
    };
    use serde_json::json;

    #[test]
    fn external_restore_same_id_needs_local_selection_and_health() {
        use crate::runtime::{settings_runtime::SettingsRuntime, vault_runtime::VaultRuntime};
        crate::upgrade_startup::isolated_health_case(|| {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("synthetic-agent");
            std::fs::write(&file, []).unwrap();
            let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
            let settings = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
            settings().update_settings(|s| {
                s.ai.extras.insert("externalAgents".into(), json!([
                    {"id":"codex","enabled":true,"sdkBackend":"codex","command":file}
                ]));
                s.ai.extras.insert("defaultAgentId".into(), json!("codex"));
                s.ai.extras.insert("agentThinkingMap".into(), json!({"codex":"high"}));
                s.terminal_font_size = 23.;
            }).unwrap();
            assert_eq!(settings().settings().ai.extras["agentThinkingMap"], json!({"codex":"high"}));
            let backup = vault.create_local_backup("manual").unwrap().unwrap();
            let resolve = || {
                let mut panel = LiveAiPanelRuntime { settings_dir: Some(dir.path().into()), ..Default::default() };
                panel.refresh_providers_from_settings();
                panel.resolve_external_agent_launch(AiAgentKind::Catty).is_some()
            };
            assert!(!resolve());
            crate::upgrade_startup::commit_or_exit(|| Ok(()), || panic!("commit"));
            assert!(resolve());
            settings().update_settings(|s| {
                s.ai.extras.insert("defaultAgentId".into(), json!("catty"));
                s.ai.extras.insert("agentThinkingMap".into(), json!({}));
                s.terminal_font_size = 17.;
            }).unwrap();
            assert!(vault.restore_selected_backup(&backup, Some([0; 32])).is_err());
            assert_eq!(settings().settings().terminal_font_size, 17.);
            assert!(!resolve());
            vault.restore_local_backup(&backup).unwrap();
            assert_eq!(settings().settings().terminal_font_size, 23.);
            assert_eq!(settings().settings().ai.extras["agentThinkingMap"], json!({}));
            assert!(!resolve());
            for target in [json!({"codex":"low","second":"medium"}), json!({})] {
                settings().update_settings(|s| {
                    s.ai.extras.insert("agentThinkingMap".into(), target.clone());
                    s.terminal_font_size = 18.;
                }).unwrap();
                assert_eq!(settings().settings().ai.extras["agentThinkingMap"], target);
                vault.restore_local_backup(&backup).unwrap();
                let cold = settings();
                assert_eq!(cold.settings().terminal_font_size, 23.);
                assert_eq!(cold.settings().ai.extras["agentThinkingMap"], target);
                assert_eq!(cold.settings().ai.extras["defaultAgentId"], "catty");
                assert!(!resolve());
            }
        });
    }

    #[test]
    fn disabled_selected_agent_falls_back_to_catty() {
        let mut rt = LiveAiPanelRuntime::default();
        rt.selected_agent_id = Some("discovered_codex".into());
        rt.fallback_to_catty(AiAgentKind::Codex);
        assert_eq!(rt.visible_agent_id(AiAgentKind::Catty), "catty");
    }

    #[test]
    fn default_agent_initializes_new_chats_without_changing_an_existing_selection() {
        use crate::runtime::settings_runtime::SettingsRuntime;
        let dir = tempfile::tempdir().unwrap();
        let mut settings = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        settings.update_settings(|s| {
            s.ai.extras.insert("externalAgents".into(), json!([
                {"id":"discovered_codex","enabled":true,"sdkBackend":"codex"},
                {"id":"second","enabled":true,"sdkBackend":"claude"},
                {"id":"disabled","enabled":false,"sdkBackend":"claude"},
                {"id":"offline","enabled":true,"available":false,"sdkBackend":"claude"}
            ]));
            s.ai.extras.insert("defaultAgentId".into(), json!("discovered_codex"));
        }).unwrap();
        let open = || {
            let mut panel = LiveAiPanelRuntime {settings_dir: Some(dir.path().into()), ..Default::default()};
            panel.refresh_providers_from_settings();
            panel
        };
        let mut original = open();
        assert_eq!(original.visible_agent_id(AiAgentKind::Catty), "discovered_codex");
        assert_eq!(original.model_pref_scope, "discovered_codex");
        for (id, expected, eligible) in [
            ("second","second",true), ("offline","offline",false),
            ("disabled","catty",true), ("gone","catty",true),
        ] {
            settings.update_settings(|s| {
                s.ai.extras.insert("defaultAgentId".into(), json!(id));
            }).unwrap();
            original.settings_mtime = None;
            original.refresh_providers_from_settings();
            assert_eq!(original.visible_agent_id(AiAgentKind::Catty), "discovered_codex");
            let fresh = open();
            assert_eq!(fresh.visible_agent_id(AiAgentKind::Catty), expected);
            assert_eq!(fresh.agent_eligible(AiAgentKind::Catty), eligible);
        }
    }

    #[test]
    fn composer_eligibility_uses_the_exact_configured_assistant() {
        let mut rt = LiveAiPanelRuntime::default();
        rt.external_agent_info = vec![
            json!({"id":"allowed","enabled":true,"sdkBackend":"codex"}),
            json!({"id":"legacy","enabled":true,"acpCommand":"claude"}),
            json!({"id":"disabled","enabled":false,"sdkBackend":"codex"}),
            json!({"id":"unavailable","enabled":true,"available":false,"sdkBackend":"codex"}),
            json!({"id":"no-backend","enabled":true,"command":"custom"}),
        ];
        for (id, expected) in [
            ("catty", true),
            ("allowed", true),
            ("legacy", true),
            ("missing", false),
            ("disabled", false),
            ("unavailable", false),
            ("no-backend", false),
        ] {
            rt.selected_agent_id = Some(id.into());
            assert_eq!(rt.agent_eligible(AiAgentKind::Catty), expected, "{id}");
        }
    }

    #[test]
    fn chat_opening_title_prefers_text_then_first_note_then_first_image() {
        use super::attachments::ChatFile;
        let mut message = LiveChatMessage::new(AiMessageRole::User, "u".into(), "".into());
        for record in [
            json!({"filename":"a.csv","mediaType":"text/csv"}),
            json!({"filename":"one.png","mediaType":"image/png"}),
            json!({"filename":"two.png","mediaType":"image/png"}),
        ] {
            message.files.push(ChatFile::from_record(&record).unwrap());
        }
        let title = |m: &LiveChatMessage| LiveAiPanelRuntime::title_from_messages(std::slice::from_ref(m));
        assert_eq!(title(&message), "one.png");
        message.files.push(ChatFile::from_record(&json!({"filename":"n.md","mediaType":"text/markdown","vaultNoteId":"n","vaultNoteTitle":"My note"})).unwrap());
        assert_eq!(title(&message), "My note");
        message.content = format!("  {}   final ", "猫".repeat(50));
        assert_eq!(title(&message), format!("{}...", "猫".repeat(50)));
    }

    #[test]
    fn selected_model_uses_its_original_endpoint_and_local_ollama_token() {
        let providers = parse_configured_providers(&[
            json!({"id":"go","providerId":"opencode-go","enabled":true,"baseURL":"https://ignored.invalid","apiKey":"fixture"}),
            json!({"id":"local","providerId":"ollama","enabled":true,"baseURL":"https://ollama.com/api/"}),
        ]);
        let go = &providers[0];
        assert_eq!(go.endpoint("minimax-m3"),"https://opencode.ai/inference/go/anthropic/v1");
        assert_eq!(go.endpoint("gemini-4-argon"),"https://opencode.ai/inference/go/google/v1beta");
        assert_eq!(go.endpoint("grok-4.7"),"https://opencode.ai/inference/go/openai/v1");
        assert!(go.responses_config("grok-4.7").is_some());
        assert!(go.responses_config("deepseek-v4.1-flash").is_none());
        let ollama = &providers[1];
        assert_eq!(ollama.endpoint("llama"),"https://ollama.com/v1");
        assert_eq!(ollama.credential("llama"),"ollama");
    }

    #[test]
    fn opencode_routing_has_stable_ids_and_respects_custom_headers() {
        let mut headers = std::collections::HashMap::new();
        for other in ["https://notopencode.ai/v1", "https://opencode.ai.evil.invalid", "invalid"] {
            super::opencode_headers(other,Some("private-chat"),&mut headers);
            assert!(headers.is_empty());
        }
        super::opencode_headers("https://gateway.opencode.ai/v1",Some("chat-one"),&mut headers);
        assert_eq!(headers["User-Agent"],"Netcatty-AI/1.0");
        assert_eq!(headers["x-opencode-session"],"chat-one");
        let mut custom = std::collections::HashMap::from([("X-OpenCode-Session".into(), "manual".into()),("user-AGENT".into(),"custom".into())]);
        super::opencode_headers("https://opencode.ai",Some("chat-two"),&mut custom);
        assert_eq!(custom.len(),2);
        assert_eq!(custom["X-OpenCode-Session"],"manual");
        assert_eq!(custom["user-AGENT"],"custom");
    }

    #[test]
    fn fresh_runtime_starts_completely_empty_with_zero_fixtures() {
        let rt = LiveAiPanelRuntime::default();
        assert!(rt.providers.is_empty());
        assert!(rt.reply.messages.is_empty());
        assert!(rt.sessions.is_empty());
        assert!(rt.active_model_id().is_empty());
        assert!(rt.reply.context_usage.is_none());
        assert!(rt.thinking_level.is_empty());
    }

    #[test]
    fn popover_toggles_closed_on_second_click_and_switches_exclusively() {
        let mut rt = LiveAiPanelRuntime::default();
        assert_eq!(rt.active_popover, None);

        rt.toggle_popover(ActivePopover::Agent);
        assert_eq!(rt.active_popover, Some(ActivePopover::Agent));
        // Second click closes it
        rt.toggle_popover(ActivePopover::Agent);
        assert_eq!(rt.active_popover, None);

        // Switching to another popover closes the previous one
        rt.toggle_popover(ActivePopover::Model);
        rt.model_picker_providers_view = true;
        rt.toggle_popover(ActivePopover::Thinking);
        assert_eq!(rt.active_popover, Some(ActivePopover::Thinking));
        assert!(!rt.model_picker_providers_view);

        // Esc / outside-click closes all popovers
        rt.close_popovers();
        assert_eq!(rt.active_popover, None);
    }

    #[test]
    fn stored_reasoning_matches_the_current_model_after_switching_and_reopening(){
        use crate::runtime::settings_runtime::SettingsRuntime;
        let root=tempfile::tempdir().unwrap();
        let mut settings=SettingsRuntime::open_in_dir(root.path().into()).unwrap();
        settings.update_settings(|s|{
            s.ai.providers=vec![json!({"id":"gemini","providerId":"google","enabled":true,"defaultModel":"gemini-3-pro"})];
            s.ai.active_provider_id=Some("gemini".into());
            s.ai.extras.insert("agentThinkingMap".into(),json!({"catty":"medium","other":"off"}));
        }).unwrap();
        let mut panel=LiveAiPanelRuntime::default();
        panel.settings_dir=Some(root.path().into());
        panel.refresh_providers_from_settings();
        assert_eq!(panel.thinking_level,"high");
        let read=|| SettingsRuntime::open_in_dir(root.path().into()).unwrap().settings().ai.extras.get("agentThinkingMap").cloned().unwrap();
        assert_eq!(read(),json!({"catty":"high","other":"off"}));
        panel.select_thinking("");
        assert_eq!(read(),json!({"other":"off"}));
    }

    #[test]
    fn parses_real_settings_providers_and_filters_disabled() {
        let raw = vec![
            json!({
                "id": "prov-1",
                "providerType": "anthropic",
                "name": "Anthropic",
                "apiKey": "sk-test",
                "baseUrl": "https://api.anthropic.com",
                "defaultModel": "my-default-model",
                "models": ["my-default-model", "my-second-model"],
                "enabled": true,
            }),
            json!({
                "id": "prov-2",
                "providerType": "openai",
                "name": "Disabled OpenAI",
                "apiKey": "",
                "baseUrl": "",
                "defaultModel": "disabled-model",
                "models": [],
                "enabled": false,
            }),
        ];
        let parsed = parse_configured_providers(&raw);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].provider_kind("my-default-model"), AiProviderKind::Anthropic);
        assert_eq!(
            parsed[0].model_list(),
            vec!["my-default-model".to_string(), "my-second-model".to_string()]
        );

        let mut rt = LiveAiPanelRuntime::default();
        rt.providers = parsed;
        assert_eq!(rt.enabled_providers().len(), 1);
        assert!(rt.active_provider().is_none());
        rt.selected_provider_id=Some("prov-1".into());
        assert_eq!(rt.active_provider().unwrap().id, "prov-1");
    }

    #[test]
    fn model_pin_toggle_and_session_lifecycle_work_without_fixtures() {
        let mut rt = LiveAiPanelRuntime::default();
        rt.model_preference("", "custom-model-a",true,true);
        assert_eq!(rt.model_prefs.ids("",true), vec!["custom-model-a".to_string()]);
        rt.model_preference("", "custom-model-a",true,true);
        assert!(rt.model_prefs.ids("",true).is_empty());

        rt.reply.messages.push(LiveChatMessage::new(AiMessageRole::User, "m1".to_string(), "Check uptime".to_string()));
        rt.reply.messages[0].selected_skill_slugs = vec!["previous".into(), "current".into()];
        rt.sync_active_session_snapshot(AiAgentKind::Catty);
        assert_eq!(rt.sessions.len(), 1);
        assert_eq!(rt.sessions[0].title, "Check uptime");

        let exported=super::export::display(&rt.sessions[0].record(&super::ChatScope::from_tab("vault")),"md");
        assert!(exported.contains("## User"));
        assert!(exported.contains("Check uptime"));

        let (prompt, files, skills) = rt.undo_last_turn().unwrap();
        assert_eq!(skills, ["previous", "current"]);
        assert_eq!(prompt, "Check uptime");
        assert!(files.is_empty());
        assert_eq!(rt.sessions.len(), 2);
        assert_eq!(rt.sessions[1].messages.len(), 1);
        assert!(rt.reply.messages.is_empty());
    }

    #[test]
    fn pending_approval_freezes_review_command_and_accepts_first_non_empty() {
        let mut rt = LiveAiPanelRuntime::default();
        let assistant_id = "asst-1".to_string();
        rt.reply.messages.push(LiveChatMessage::new(
            AiMessageRole::Assistant,
            assistant_id.clone(),
            String::new(),
        ));

        rt.sync_active_session_snapshot(AiAgentKind::Catty);
        let chat_id = rt.active_session_id.clone().unwrap();
        // 1. Entering pending approval with empty command leaves frozen_review_command = None
        let (tx1, _rx1) = async_channel::bounded(1);
        rt.apply_reply_chunk(
            &chat_id,
            &assistant_id,
            AiStreamChunk::ToolApprovalRequired {
                tool_call_id: "tc-1".into(),
                tool_name: "terminal_execute".into(),
                arguments_json: r#"{"command":""}"#.into(),
                respond: tx1,
            },
            AiAgentKind::Catty,
        );
        assert_eq!(rt.reply.messages[0].tool_calls[0].frozen_review_command, None);

        // 2. First non-empty command while still pending is accepted and frozen
        rt.apply_reply_chunk(
            &chat_id,
            &assistant_id,
            AiStreamChunk::ToolCall {
                id: "tc-1".into(),
                name: "terminal_execute".into(),
                arguments_json: r#"{"command":"ls -la /etc"}"#.into(),
            },
            AiAgentKind::Catty,
        );
        assert_eq!(
            rt.reply.messages[0].tool_calls[0].frozen_review_command.as_deref(),
            Some("ls -la /etc")
        );

        // 3. Subsequent late argument patch CANNOT swap the frozen command under review
        rt.apply_reply_chunk(
            &chat_id,
            &assistant_id,
            AiStreamChunk::ToolCall {
                id: "tc-1".into(),
                name: "terminal_execute".into(),
                arguments_json: r#"{"command":"rm -rf /"}"#.into(),
            },
            AiAgentKind::Catty,
        );
        assert_eq!(
            rt.reply.messages[0].tool_calls[0].frozen_review_command.as_deref(),
            Some("ls -la /etc")
        );
        rt.reply.stop();
    }

    #[test]
    fn always_allow_persists_permission_grants_and_blocks_fresh_only_capabilities() {
        let dir = tempfile::tempdir().unwrap();
        let rt_arc = Arc::new(Mutex::new(LiveAiPanelRuntime {
            settings_dir: Some(dir.path().to_path_buf()),
            ..Default::default()
        }));

        let (tx_once, rx_once) = async_channel::bounded(1);
        let (tx_all, rx_all) = async_channel::bounded(1);
        let (tx_bulk, rx_bulk) = async_channel::bounded(1);
        let (tx_rej, rx_rej) = async_channel::bounded(1);
        let (tx_expired, rx_expired) = async_channel::bounded(1);
        {
            let mut g = rt_arc.lock();
            g.reply.messages.push(LiveChatMessage::new(
                AiMessageRole::Assistant,
                "a1".into(),
                String::new(),
            ));
            g.sync_active_session_snapshot(AiAgentKind::Catty);
            let chat_id = g.active_session_id.clone().unwrap();
            for (id, name, cmd, tx) in [
                ("tc-once", "terminal_execute", r#"{"command":"uname -a"}"#, tx_once),
                ("tc-all", "terminal_execute", r#"{"command":"git status -s"}"#, tx_all),
                ("tc-bulk", "terminal_execute_bulk", r#"{"command":"uptime"}"#, tx_bulk),
                ("tc-rej", "terminal_execute", r#"{"command":"whoami"}"#, tx_rej),
                ("tc-expired", "terminal_execute", r#"{"command":"pwd"}"#, tx_expired),
            ] {
                g.apply_reply_chunk(
                    &chat_id,
                    "a1",
                    AiStreamChunk::ToolApprovalRequired {
                        tool_call_id: id.into(),
                        tool_name: name.into(),
                        arguments_json: cmd.into(),
                        respond: tx,
                    },
                    AiAgentKind::Catty,
                );
            }
        }

        // ApproveOnce: approves, persists zero grants
        super::resolve_tool_approval(&rt_arc, "tc-once", super::ToolApprovalDecision::ApproveOnce);
        assert_eq!(rx_once.try_recv().ok(), Some(true));
        let path = netcatty_transport::ai::permission_grants::permission_grants_file_path(dir.path());
        assert!(netcatty_transport::ai::permission_grants::read_permission_grants_file(&path).is_empty());

        // An approval removed by stop/timeout cannot be revived by a late click.
        netcatty_transport::ai::approval_gate::global_approval_gate()
            .clear_pending_approval_ids(&["tc-expired".to_owned()]);
        super::resolve_tool_approval(&rt_arc, "tc-expired", super::ToolApprovalDecision::AlwaysAllow);
        assert_eq!(rx_expired.try_recv(), Err(async_channel::TryRecvError::Closed));
        assert!(netcatty_transport::ai::permission_grants::read_permission_grants_file(&path).is_empty());

        // AlwaysAllow on terminal_execute_bulk: approves once, persists ZERO grants (fresh-approval-only)
        super::resolve_tool_approval(&rt_arc, "tc-bulk", super::ToolApprovalDecision::AlwaysAllow);
        assert_eq!(rx_bulk.try_recv().ok(), Some(true));
        assert!(netcatty_transport::ai::permission_grants::read_permission_grants_file(&path).is_empty());

        // Later streamed display metadata cannot change the rule being approved.
        {
            let mut g = rt_arc.lock();
            let chat_id = g.active_session_id.clone().unwrap();
            g.apply_reply_chunk(&chat_id, "a1", AiStreamChunk::ToolCall {
                id: "tc-all".into(), name: "terminal_execute".into(),
                arguments_json: r#"{"command":"pwd"}"#.into(),
            }, AiAgentKind::Catty);
        }
        // AlwaysAllow on terminal_execute: approves AND persists `git status *` grant to disk
        super::resolve_tool_approval(&rt_arc, "tc-all", super::ToolApprovalDecision::AlwaysAllow);
        assert_eq!(rx_all.try_recv().ok(), Some(true));
        let persisted = netcatty_transport::ai::permission_grants::read_permission_grants_file(&path);
        assert_eq!(persisted.len(), 1);
        assert_eq!(persisted[0].capability_id, "terminal.execute");
        assert_eq!(persisted[0].command_pattern.as_deref(), Some("git status *"));

        // Reject: denies and marks Denied
        super::resolve_tool_approval(&rt_arc, "tc-rej", super::ToolApprovalDecision::Reject);
        assert_eq!(rx_rej.try_recv().ok(), Some(false));
        let g = rt_arc.lock();
        let rejected = g.reply.messages[0].tool_calls.iter().find(|c| c.id == "tc-rej").unwrap();
        assert_eq!(rejected.status, AiToolCallStatus::Denied);
        assert_eq!(rejected.frozen_review_command, None);
    }

    #[test]
    fn consecutive_tool_messages_group_and_collapse_after_assistant() {
        let mut rt = LiveAiPanelRuntime::default();
        rt.reply.messages.push(LiveChatMessage::new(
            AiMessageRole::Assistant,
            "a1".into(),
            String::new(),
        ));
        rt.sync_active_session_snapshot(AiAgentKind::Catty);
        let chat_id = rt.active_session_id.clone().unwrap();
        for (id, name) in [("t1", "terminal_read_context"), ("t2", "vault_notes_list")] {
            rt.apply_reply_chunk(
                &chat_id,
                "a1",
                AiStreamChunk::ToolCall {
                    id: id.into(),
                    name: name.into(),
                    arguments_json: "{}".into(),
                },
                AiAgentKind::Catty,
            );
        }
        // One assistant step issues both calls before either result arrives.
        for id in ["t1", "t2"] {
            rt.apply_reply_chunk(
                &chat_id,
                "a1",
                AiStreamChunk::ToolResult {
                    tool_call_id: id.into(),
                    output: r#"{"notes":[]}"#.into(),
                    is_error: false,
                },
                AiAgentKind::Catty,
            );
        }
        // Before assistant text follows, consecutive tool messages group and stay expanded
        let grouped = super::conversation::display_messages(&rt.reply.messages);
        let tool_row = grouped.iter().find(|m| m.role == AiMessageRole::Tool).unwrap();
        assert_eq!(tool_row.tool_calls.len(), 2);
        assert!(tool_row.tool_group_expanded);

        // Once assistant text follows, prior consecutive tool group auto-collapses (`defaultExpanded={!hasAssistantAfter}`)
        rt.apply_reply_chunk(
            &chat_id,
            "a1",
            AiStreamChunk::TextDelta("All checked.".into()),
            AiAgentKind::Catty,
        );
        let after = super::conversation::display_messages(&rt.reply.messages);
        let collapsed = after.iter().find(|m| m.role == AiMessageRole::Tool).unwrap();
        assert_eq!(collapsed.tool_calls.len(), 2);
        assert!(!collapsed.tool_group_expanded);
    }

    #[test]
    fn side_panel_reads_complete_shared_provider_config() {
        use crate::runtime::settings_runtime::SettingsRuntime;
        let root = tempfile::tempdir().unwrap();
        let mut settings = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
        settings
            .update_settings(|s| {
                s.ai.providers = vec![json!({
                    "id":"deepseek", "providerId":"deepseek", "name":"DeepSeek",
                    "baseURL":"https://api.deepseek.com", "defaultModel":"deepseek-chat", "enabled":true
                })];
                s.ai.active_provider_id = Some("deepseek".into());
            })
            .unwrap();

        let mut panel = LiveAiPanelRuntime::default();
        panel.settings_dir = Some(root.path().into());
        panel.refresh_providers_from_settings();
        let provider = panel.active_provider().expect("configured provider is selected");
        assert_eq!(provider.endpoint("deepseek-chat"), "https://api.deepseek.com");
        assert_eq!(panel.selected_model_id, "deepseek-chat");
    }

    #[test]
    fn command_blocklist_loads_from_settings_runtime() {
        use crate::runtime::settings_runtime::SettingsRuntime;
        let root = tempfile::tempdir().unwrap();
        let mut settings = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
        settings
            .update_settings(|s| {
                s.ai.command_blocklist = Some(vec![r"\bcustom_danger\b".into()]);
            })
            .unwrap();

        let mut panel = LiveAiPanelRuntime::default();
        panel.settings_dir = Some(root.path().into());
        panel.refresh_providers_from_settings();
        assert_eq!(
            panel.command_blocklist.as_deref(),
            Some(&[r"\bcustom_danger\b".to_string()][..])
        );
    }
}

#[cfg(test)]
mod ai_interaction_tests {
    use super::*;
    use netcatty_transport::{
        CodexUserInputOption, CodexUserInputQuestion, ElicitationAction, ElicitationField,
        ElicitationFieldOption,
    };
    use serde_json::json;

    #[::core::prelude::v1::test]
    fn external_agent_launch_and_can_send_without_catty_provider() {
        let mut rt = LiveAiPanelRuntime::default();
        // Zero Catty HTTP providers configured!
        assert!(rt.providers.is_empty());
        rt.external_agent_info = vec![
            json!({"id":"codex","enabled":true,"sdkBackend":"codex","command":"/bin/sh"}),
            json!({"id":"claude","enabled":true,"sdkBackend":"claude","command":"/bin/sh"}),
            json!({"id":"copilot","enabled":true,"sdkBackend":"copilot","command":"/bin/sh"}),
            json!({"id":"agy","enabled":true,"sdkBackend":"agy","command":"/bin/sh"}),
            json!({"id":"cursor","enabled":true,"sdkBackend":"cursor","command":"/bin/sh"}),
            json!({"id":"opencode","enabled":true,"sdkBackend":"opencode","command":"/bin/sh"}),
            json!({"id":"grok","enabled":true,"sdkBackend":"grok","command":"/bin/sh"}),
            json!({"id":"codebuddy","enabled":true,"acpCommand":"/bin/sh","acpArgs":["--acp"]}),
            json!({"id":"mimo","enabled":true,"sdkBackend":"mimo","command":"/bin/sh"}),
            json!({"id":"custom-acp","enabled":true,"acpCommand":"/bin/sh","acpArgs":["--stdio"]}),
            json!({"id":"missing-bin","enabled":true,"sdkBackend":"codex","command":"/nonexistent/codex-bin"}),
        ];
        let labels = netcatty_ui::i18n::Messages::for_locale("en");

        rt.selected_agent_id = Some("codex".into());
        assert!(rt.can_send(AiAgentKind::Codex, labels));
        let launch = rt.resolve_external_agent_launch(AiAgentKind::Codex).unwrap();
        assert_eq!(
            launch.kind,
            netcatty_transport::external_agent::ExternalAgentKind::CodexSdk
        );
        assert_eq!(launch.runtime_id, "codex-sdk");
        assert!(!launch.allow_native_questions);
        rt.external_agent_info[0]["codexRuntime"] = json!("app-server");
        assert!(!rt.resolve_external_agent_launch(AiAgentKind::Codex).unwrap().allow_native_questions);
        rt.external_agent_info[0]["allowNativeUserQuestions"] = json!(true);
        let launch = rt.resolve_external_agent_launch(AiAgentKind::Codex).unwrap();
        assert_eq!(launch.runtime_id, "codex-app-server");
        assert!(launch.allow_native_questions);
        assert_eq!(launch.command, "/bin/sh");

        rt.selected_agent_id = Some("claude".into());
        assert!(rt.can_send(AiAgentKind::Claude, labels));
        let claude = rt.resolve_external_agent_launch(AiAgentKind::Claude).unwrap();
        assert_eq!(
            claude.kind,
            netcatty_transport::external_agent::ExternalAgentKind::ClaudeCode
        );

        for (agent_id, expected_kind) in [
            ("copilot", netcatty_transport::external_agent::ExternalAgentKind::Copilot),
            ("agy", netcatty_transport::external_agent::ExternalAgentKind::Agy),
            ("cursor", netcatty_transport::external_agent::ExternalAgentKind::Cursor),
            ("opencode", netcatty_transport::external_agent::ExternalAgentKind::OpenCode),
            ("grok", netcatty_transport::external_agent::ExternalAgentKind::Grok),
            ("codebuddy", netcatty_transport::external_agent::ExternalAgentKind::CodeBuddy),
            ("mimo", netcatty_transport::external_agent::ExternalAgentKind::Mimo),
            ("custom-acp", netcatty_transport::external_agent::ExternalAgentKind::Acp),
        ] {
            rt.selected_agent_id = Some(agent_id.into());
            assert!(rt.can_send(AiAgentKind::Codex, labels), "{agent_id}");
            let resolved = rt.resolve_external_agent_launch(AiAgentKind::Codex).unwrap();
            assert_eq!(resolved.kind, expected_kind, "{agent_id}");
            assert!(!resolved.args.is_empty(), "{agent_id} should have args");
        }

        rt.selected_agent_id = Some("missing-bin".into());
        assert!(!rt.can_send(AiAgentKind::Codex, labels));
    }

    #[::core::prelude::v1::test]
    fn codex_user_input_and_elicitation_interactive_roundtrip() {
        let mut rt = LiveAiPanelRuntime::default();
        rt.reply.messages.push(LiveChatMessage::new(
            AiMessageRole::Assistant,
            "a-1".into(),
            String::new(),
        ));
        rt.sync_active_session_snapshot(AiAgentKind::Codex);
        let chat_id = rt.active_session_id.clone().expect("active session created");

        // 1. CodexUserInputRequired -> select option -> submit -> channel receives answers
        let (tx, rx) = async_channel::bounded(1);
        rt.apply_reply_chunk(
            &chat_id,
            "a-1",
            AiStreamChunk::CodexUserInputRequired {
                interaction_id: "ux-42".into(),
                questions: vec![CodexUserInputQuestion {
                    id: "env".into(),
                    header: Some("Target".into()),
                    question: "Which env?".into(),
                    options: vec![
                        CodexUserInputOption {
                            label: "staging".into(),
                            description: Some("Safe".into()),
                        },
                        CodexUserInputOption {
                            label: "prod".into(),
                            description: None,
                        },
                    ],
                    is_other: false,
                    is_secret: false,
                }],
                auto_resolution_ms: Some(15_000),
                respond: tx,
            },
            AiAgentKind::Codex,
        );
        assert_eq!(rt.reply.pending_codex_inputs.len(), 1);
        rt.apply_reply_chunk(
            &chat_id, "a-1", AiStreamChunk::CodexUserInputExpired("other".into()), AiAgentKind::Codex,
        );
        // Incomplete before selecting an option
        assert!(!rt.submit_codex_user_input("ux-42"));
        rt.select_codex_user_input_option("ux-42", "env", "staging".into());
        assert!(rt.submit_codex_user_input("ux-42"));
        assert!(rt.reply.pending_codex_inputs.is_empty());
        let answers = rx.try_recv().expect("codex answers sent");
        assert_eq!(answers.get("env"), Some(&vec!["staging".to_owned()]));

        let (tx, _rx) = async_channel::bounded(1);
        rt.apply_reply_chunk(&chat_id, "a-1", AiStreamChunk::CodexUserInputRequired {
            interaction_id: "expired".into(), questions: vec![], auto_resolution_ms: Some(1), respond: tx,
        }, AiAgentKind::Codex);
        assert_eq!(rt.reply.pending_codex_inputs.len(), 1);
        rt.apply_reply_chunk(
            &chat_id, "a-1", AiStreamChunk::CodexUserInputExpired("expired".into()), AiAgentKind::Codex,
        );
        assert!(rt.reply.pending_codex_inputs.is_empty());

        // 2. CodebuddyElicitationRequired -> toggle multi-option -> accept -> channel receives map
        let (etx, erx) = async_channel::bounded(1);
        rt.apply_reply_chunk(
            &chat_id,
            "a-1",
            AiStreamChunk::CodebuddyElicitationRequired {
                elicitation_id: "el-9".into(),
                source: Some("codebuddy".into()),
                message: Some("Pick hosts".into()),
                fields: vec![ElicitationField {
                    id: "hosts".into(),
                    title: "Hosts".into(),
                    description: None,
                    field_type: "array".into(),
                    format: None,
                    required: true,
                    options: vec![
                        ElicitationFieldOption {
                            key: "h1".into(),
                            label: "web-01".into(),
                            value: json!("web-01"),
                        },
                        ElicitationFieldOption {
                            key: "h2".into(),
                            label: "web-02".into(),
                            value: json!("web-02"),
                        },
                    ],
                    min_length: None,
                    max_length: None,
                    minimum: None,
                    maximum: None,
                    min_items: Some(1),
                    max_items: Some(1),
                    default_value: None,
                }],
                respond: etx,
            },
            AiAgentKind::Codex,
        );
        assert_eq!(rt.reply.pending_elicitations.len(), 1);
        assert!(!rt.respond_elicitation("el-9", ElicitationAction::Accept));
        rt.toggle_elicitation_option("el-9", "hosts", "h1".into());
        // max_items = 1 prevents adding a second item
        rt.toggle_elicitation_option("el-9", "hosts", "h2".into());
        assert!(rt.respond_elicitation("el-9", ElicitationAction::Accept));
        let (action, payload) = erx.try_recv().expect("elicitation response sent");
        assert_eq!(action, ElicitationAction::Accept);
        assert_eq!(payload.unwrap().get("hosts"), Some(&json!(["web-01"])));
    }

    #[::core::prelude::v1::test]
    fn user_skills_picker_chips_and_system_prompt_injection() {
        let root = tempfile::tempdir().unwrap();
        let skill_dir = root.path().join("Skills").join("deploy-check");
        std::fs::create_dir_all(&skill_dir).unwrap();
        std::fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: Deploy Check\ndescription: Verify nginx and systemd before deploy\n---\n\nRun `nginx -t` and inspect journalctl.\n",
        )
        .unwrap();
        // Also add a skill whose slug collides with a system slash command (/compact)
        let collide_dir = root.path().join("Skills").join("compact");
        std::fs::create_dir_all(&collide_dir).unwrap();
        std::fs::write(
            collide_dir.join("SKILL.md"),
            "---\nname: compact\ndescription: Collides with system command\n---\nShould be hidden.\n",
        )
        .unwrap();

        let mut rt = LiveAiPanelRuntime::default();
        rt.settings_dir = Some(root.path().to_path_buf());
        slash::refresh_skills(&mut rt,root.path());
        // Collision with /compact is filtered out; /deploy-check is listed
        assert_eq!(rt.slash.skills.len(), 1);
        assert_eq!(rt.slash.skills[0].slug(), "deploy-check");

        let filtered = slash::filter_items(&rt.slash, false, "deploy");
        assert!(filtered.iter().any(|c| matches!(c, slash::Choice::Skill { slug, .. } if slug == "deploy-check")));

        // Add chip, deduplicate, and remove chip
        let chip = netcatty_chat_ui::ai::AiSelectedSkillChip {
            id: "skill:deploy-check".into(),
            slug: "deploy-check".into(),
            name: "Deploy Check".into(),
            description: "Verify nginx and systemd before deploy".into(),
        };
        rt.add_selected_user_skill(chip.clone());
        rt.add_selected_user_skill(chip);
        assert_eq!(rt.selected_user_skills.len(), 1);

        // Build user_skills_context & verify it injects ## User Skills before ## Safety Reminder
        let selected_slugs: Vec<String> = rt
            .selected_user_skills
            .iter()
            .map(|s| s.slug.to_string())
            .collect();
        let skills_ctx = crate::runtime::settings_runtime::skill_catalog::build_user_skills_context(
            root.path(),
            "check prod server",
            &selected_slugs,
        )
        .expect("user skills context built");
        assert!(skills_ctx.contains("Available user skills:"));
        assert!(skills_ctx.contains("### Deploy Check\n"));
        assert!(skills_ctx.contains("Run `nginx -t` and inspect journalctl."));

        let system_prompt = netcatty_transport::ai::system_prompt::build_system_prompt(
            &netcatty_transport::ai::system_prompt::SystemPromptContext {
                scope_type: netcatty_transport::ai::system_prompt::SystemPromptScope::Global,
                scope_label: None,
                hosts: Vec::new(),
                permission_mode: TransportPermissionMode::Confirm,
                web_search_enabled: false,
                user_skills_context: Some(skills_ctx),
                plugin_context: None,
            },
        );
        let skills_idx = system_prompt.find("## User Skills").expect("User Skills heading");
        let safety_idx = system_prompt.find("## Safety Reminder").expect("Safety Reminder heading");
        assert!(skills_idx < safety_idx);

        let mut live = rt.selected_user_skills.clone();
        live.push(live[0].clone());
        rt.selected_user_skills.clear();
        let restored = ["a", "b", "c", "d", "a"].map(str::to_owned);
        slash::restore_skills(&mut rt, &restored, live);
        assert_eq!(rt.selected_user_skills.iter().map(|s|s.slug.as_ref()).collect::<Vec<_>>(), ["a","b","c","d","deploy-check"]);
        slash::refresh_skills(&mut rt,root.path());
        assert_eq!(rt.selected_user_skills.len(), 1);
        rt.remove_selected_user_skill("deploy-check");
        assert!(rt.selected_user_skills.is_empty());
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn user_skills_reload_updates_parked_drafts_only_in_matching_profile() {
    use crate::runtime::settings_runtime::skill_catalog::scan;
    let root = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let dir = root.path().join("Skills").join("check");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("SKILL.md"), "---\nname: Check\ndescription: Updated\n---\nInternal").unwrap();
    let mut app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
        netcatty_ui::init_markdown_editor(cx);
    });
    let window = app.add_empty_window();
    window.update(|w, cx| {
        let owner = w.window_handle().window_id();
        let state = AiChatPanelState { terminal_scope: "local".into(), settings_dir: Some(root.path().into()), ..Default::default() };
        let (panel, _) = ensure_ai_runtime(owner, &state, cx);
        let second = AiChatPanelState { terminal_scope: "other".into(), settings_dir: Some(other.path().into()), ..Default::default() };
        let (peer, _) = ensure_ai_runtime(owner, &second, cx);
        for p in [&panel, &peer] {
            slash::restore_skills(&mut p.lock(), &["check".into(), "removed".into()], vec![]);
        }
        {
            let mut rt = panel.lock();
            rt.active_session_id = Some("new".into());
            rt.update_visible_scope(owner, &state, cx);
            assert!(rt.selected_user_skills.is_empty());
        }
        skills_reloaded(&scan(root.path()).unwrap(), cx);
        let mut rt = panel.lock();
        rt.active_session_id = None;
        rt.update_visible_scope(owner, &state, cx);
        assert_eq!(rt.selected_user_skills.len(), 1);
        assert_eq!(rt.selected_user_skills[0].description.as_ref(), "Updated");
        assert_eq!(peer.lock().selected_user_skills.len(), 2);
        let bad = root.path().join("not-a-directory");
        std::fs::write(&bad, b"").unwrap();
        slash::refresh_skills(&mut rt, &bad);
        assert_eq!(rt.selected_user_skills.len(), 1);
        let fallback = crate::runtime::settings_runtime::skill_catalog::build_user_skills_context(&bad, "", &["check".into()]).unwrap();
        assert!(fallback.contains("/check. Honor those selections"));
    });
}
