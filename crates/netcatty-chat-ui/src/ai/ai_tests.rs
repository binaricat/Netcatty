use super::*;

#[cfg(test)]
mod tests {
    use super::{
        AI_SHIMMER_DURATION_MS, AI_SHIMMER_SPREAD, CATTY_REASONING_LEVELS,
        MAX_TOOL_COMMAND_TOOLTIP_CHARS, SYSTEM_SLASH_COMMANDS, ai_shimmer_style,
        extract_display_command, filter_composer_models,
        filter_system_slash_commands, format_composer_thinking_label, format_thinking_duration,
        has_markdown_code_fence, parse_system_slash_command,
        resolve_composer_enter_model_id, should_submit_prompt_input, streaming_dot_offset_px,
        thinking_preview_line, truncate_tool_command_tooltip,
    };
    use netcatty_ui::tokens::UiTokens;

    #[test]
    fn shimmer_constants_match_official_css() {
        assert_eq!(AI_SHIMMER_DURATION_MS, 1500);
        assert!((AI_SHIMMER_SPREAD - 0.28).abs() < 1e-4);
        let _light = ai_shimmer_style(&UiTokens::light_snow());
        let _dark = ai_shimmer_style(&UiTokens::dark_midnight());
    }

    #[test]
    fn streaming_dot_bounce_is_staggered_and_bounded() {
        // At phase = 0.25, dot 0 is at peak (-4px), dot 1 is rising, dot 2 is resting (0px)
        let d0 = streaming_dot_offset_px(0.25, 0);
        let d1 = streaming_dot_offset_px(0.25, 1);
        let d2 = streaming_dot_offset_px(0.25, 2);
        assert!((d0 - (-4.0)).abs() < 1e-3);
        assert!(d1 < 0.0 && d1 > d0);
        assert_eq!(d2, 0.0);

        // Non-finite phase safely resolves to baseline
        assert_eq!(streaming_dot_offset_px(f32::NAN, 0), 0.0);
    }

    #[test]
    fn thinking_preview_truncates_at_60_chars_and_formats_duration() {
        let short = "Inspecting server config\nand ports";
        assert_eq!(thinking_preview_line(short), short);

        let long = "a".repeat(80);
        let preview = thinking_preview_line(&long);
        assert_eq!(preview.len(), 63);
        assert!(preview.ends_with("…"));

        assert_eq!(format_thinking_duration(45), "45s");
        assert_eq!(format_thinking_duration(75), "1m 15s");
    }

    #[test]
    fn ring_thresholds_match_official() {

        let t = UiTokens::dark_midnight();
        assert_eq!(super::context_usage_ring_color(20.0, &t), t.emerald());
        assert_eq!(super::context_usage_ring_color(65.0, &t), t.amber());
        assert_eq!(super::context_usage_ring_color(85.0, &t), t.red());
    }

    // Ported from components/ai-elements/prompt-input.test.tsx
    #[test]
    fn prompt_input_submit_requires_text_unless_attachments_allow_empty() {
        assert!(!should_submit_prompt_input("", false));
        assert!(!should_submit_prompt_input("   ", false));
        assert!(should_submit_prompt_input("continue", false));
        assert!(should_submit_prompt_input("", true));
        assert!(should_submit_prompt_input("   ", true));
    }

    // Ported from components/ai-elements/tool-call.test.tsx
    #[test]
    fn tool_call_unwraps_shell_and_netcatty_cli_wrappers() {
        assert_eq!(
            extract_display_command("/bin/zsh -lc 'echo \"hi\"'").as_deref(),
            Some("echo \"hi\"")
        );
        assert_eq!(
            extract_display_command(
                "/bin/zsh -lc '\"/abs/netcatty-tool-cli\" exec --session X -- \"uptime\"'"
            )
            .as_deref(),
            Some("uptime")
        );
        assert_eq!(
            extract_display_command(
                "/bin/zsh -lc '\"/abs/netcatty-tool-cli\" session --session X'"
            )
            .as_deref(),
            Some("netcatty: inspect session")
        );
        assert_eq!(
            extract_display_command("netcatty-tool-cli env").as_deref(),
            Some("netcatty: list sessions")
        );
        assert_eq!(
            extract_display_command("ls -la /tmp").as_deref(),
            Some("ls -la /tmp")
        );
        assert_eq!(extract_display_command("   "), None);

        let long_cmd = format!("  echo first\n{}  ", "x".repeat(300));
        let tooltip = truncate_tool_command_tooltip(&long_cmd);
        assert_eq!(tooltip.chars().count(), MAX_TOOL_COMMAND_TOOLTIP_CHARS);
        assert!(tooltip.ends_with('\u{2026}'));
        assert!(!tooltip.contains('\n'));
    }

    // Ported from infrastructure/ai/quickMessages.ts & composerPicker.ts & hasMarkdownCodeFence.ts
    #[test]
    fn official_slash_commands_reasoning_and_model_picker_helpers() {
        assert_eq!(CATTY_REASONING_LEVELS, &["off", "low", "medium", "high"]);
        assert_eq!(format_composer_thinking_label(""), "Thinking");
        assert_eq!(format_composer_thinking_label("off"), "Off");
        assert_eq!(format_composer_thinking_label("high"), "High");

        assert_eq!(SYSTEM_SLASH_COMMANDS.len(), 5);
        assert_eq!(parse_system_slash_command("/compact"), Some("compact"));
        assert_eq!(parse_system_slash_command("/stop now"), Some("stop"));
        assert_eq!(parse_system_slash_command("/rename My Chat"), Some("rename"));
        assert_eq!(parse_system_slash_command("/chats"), Some("chats"));
        assert_eq!(parse_system_slash_command("/rebind 2"), Some("rebind"));
        assert_eq!(parse_system_slash_command("hello"), None);

        let filtered = filter_system_slash_commands("/com");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].0, "compact");

        let models = vec!["model-alpha".to_string(), "model-beta".to_string()];
        assert_eq!(filter_composer_models(&models, "BETA"), vec!["model-beta".to_string()]);
        assert_eq!(
            resolve_composer_enter_model_id("custom-id", &models, true).as_deref(),
            Some("custom-id")
        );
        assert_eq!(
            resolve_composer_enter_model_id("custom-id", &models, false),
            None
        );

        assert!(has_markdown_code_fence("```bash\nls\n```"));
        assert!(has_markdown_code_fence("~~~\nfoo\n~~~"));
        assert!(!has_markdown_code_fence("plain inline `code`"));
        assert!(!has_markdown_code_fence("inline ```ignored"));
        assert!(!has_markdown_code_fence("    ~~~ignored"));
        assert!(has_markdown_code_fence("paragraph\n   ~~~text"));
        assert_eq!(super::resolve_composer_enter_selection("BETA", &models, false, Some("visible-pin")).as_deref(), Some("visible-pin"));
        assert_eq!(super::resolve_composer_enter_selection("MODEL-BETA", &models, false, Some("visible-pin")).as_deref(), Some("model-beta"));
        assert_eq!(super::resolve_composer_enter_selection("new", &models, true, Some("visible-pin")).as_deref(), Some("new"));
        assert_eq!(super::resolve_composer_enter_selection(" ", &models, false, Some("visible-pin")), None);
    }

    #[test]
    fn multiline_command_collapses_only_in_the_header() {
        let raw = "echo FIRST\n\necho  row01\r\necho\tFINAL🌱";
        let args = serde_json::json!({ "command": raw }).to_string();
        let review = super::extract_tool_call_display_command(&args).unwrap();
        assert_eq!(super::tool_command_header(&review), "echo FIRST echo row01 echo FINAL🌱");
        assert_eq!(review, raw);
        assert!(super::approval_command_needs_expand(&review));
    }

    #[test]
    fn approval_command_expand_threshold_and_display_extraction() {
        assert_eq!(super::APPROVAL_COMMAND_COLLAPSED_MAX_HEIGHT_PX, 144.0);
        assert_eq!(super::APPROVAL_COMMAND_EXPANDED_MAX_HEIGHT_PX, 384.0);
        assert_eq!(super::APPROVAL_COMMAND_EXPAND_CHAR_THRESHOLD, 180);

        assert!(!super::approval_command_needs_expand(&"a".repeat(180)));
        assert!(super::approval_command_needs_expand(&"a".repeat(181)));
        assert!(super::approval_command_needs_expand("echo line1\necho line2"));
        assert_eq!(
            super::extract_tool_call_display_command(r#"{"command":["zsh","-lc","git status -s"]}"#).as_deref(),
            Some("git status -s")
        );
        assert_eq!(
            super::extract_tool_call_display_command(r#"{"command":"ls -la"}"#).as_deref(),
            Some("ls -la")
        );
    }

    #[test]
    fn plan_review_card_constants_and_construction() {
        assert_eq!(super::AI_PLAN_REVIEW_BODY_MAX_HEIGHT_PX, 256.0);
        let plan = (1..=60).map(|i| format!("Step {i}: verify component")).collect::<Vec<_>>().join("\n");
        let _card = super::ai_plan_review_card(
            super::AiPlanReviewProps {
                id: "plan-1".into(),
                plan_text: plan.into(),
                on_keep_planning: Box::new(|_, _, _| {}),
                on_approve: Box::new(|_, _, _| {}),
            },
            netcatty_ui::i18n::Messages::for_locale("en"),
            &UiTokens::dark_midnight(),
        );
    }

    #[test]
    fn codex_user_input_and_elicitation_cards_validate_and_construct() {
        let mut vals = std::collections::HashMap::new();
        let qs = vec![("env".to_string(), false), ("secret".to_string(), true)];
        assert!(!super::codex_user_input_is_complete(&qs, &vals));
        vals.insert("env".into(), "   ".into());
        vals.insert("secret".into(), " ".into());
        assert!(!super::codex_user_input_is_complete(&qs, &vals));
        vals.insert("env".into(), "prod".into());
        assert!(super::codex_user_input_is_complete(&qs, &vals));

        assert_eq!(super::elicitation_title_key(Some("grok")), "ai.grok.userQuestion.title");
        assert_eq!(super::elicitation_title_key(Some("opencode-native")), "ai.opencode.userQuestion.title");
        assert_eq!(super::elicitation_title_key(None), "ai.codebuddy.elicitation.title");
        assert!(super::elicitation_is_native_question(Some("grok")));
        assert!(!super::elicitation_is_native_question(Some("codebuddy")));

        let labels = netcatty_ui::i18n::Messages::for_locale("en");
        let tokens = UiTokens::dark_midnight();
        let _codex_card = super::ai_codex_user_input_card(
            super::AiCodexUserInputProps {
                interaction_id: "ux-1".into(),
                questions: vec![super::AiCodexUserInputQuestionView {
                    id: "env".into(),
                    header: Some("Target".into()),
                    question: "Choose environment".into(),
                    options: vec![
                        super::AiCodexUserInputOptionView {
                            label: "staging".into(),
                            description: Some("Safe pre-prod".into()),
                        },
                        super::AiCodexUserInputOptionView {
                            label: "prod".into(),
                            description: None,
                        },
                    ],
                    is_other: false,
                    is_secret: false,
                    selected_value: "staging".into(),
                    input_slot: None,
                }],
                auto_resolution_ms: Some(15_000),
                complete: true,
                on_select_option: None,
                on_skip: Box::new(|_, _, _| {}),
                on_submit: Box::new(|_, _, _| {}),
            },
            labels,
            &tokens,
        );
        let _elicit_card = super::ai_codebuddy_elicitation_card(
            super::AiCodebuddyElicitationProps {
                elicitation_id: "el-1".into(),
                source: Some("codebuddy".into()),
                message: Some("Confirm target hosts".into()),
                fields: vec![super::AiElicitationFieldView {
                    id: "hosts".into(),
                    title: "Hosts".into(),
                    description: Some("Select one or more".into()),
                    field_type: "array".into(),
                    required: true,
                    options: vec![super::AiElicitationOptionView {
                        key: "h1".into(),
                        label: "web-01".into(),
                    }],
                    selected_keys: vec!["h1".into()],
                    validation_error: None,
                    control_slot: None,
                }],
                complete: true,
                submitting: false,
                error: None,
                on_toggle_option: None,
                on_cancel: Box::new(|_, _, _| {}),
                on_decline: Some(Box::new(|_, _, _| {})),
                on_accept: Box::new(|_, _, _| {}),
            },
            labels,
            &tokens,
        );
    }

    #[test]
    fn selected_skill_chip_matches_28px_spec() {
        assert_eq!(super::AI_SKILL_CHIP_HEIGHT_PX, 28.0);
        let chip = super::AiSelectedSkillChip {
            id: "skill-1".into(),
            slug: "deploy-check".into(),
            name: "Deploy Check".into(),
            description: "Run pre-deploy checklist".into(),
        };
        assert_eq!(chip.slug.as_ref(), "deploy-check");
    }
}
