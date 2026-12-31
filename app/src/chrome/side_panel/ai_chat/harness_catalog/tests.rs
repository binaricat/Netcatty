use super::*;

#[cfg(unix)]
#[::core::prelude::v1::test]
fn harness_catalog_recovers_after_restart_and_failed_probe() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let cli = dir.path().join("grok");
    std::fs::write(&cli, "#!/bin/sh\necho '* grok-4.7'\n").unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700)).unwrap();
    let scope = Scope {
        root: dir.path().to_owned(), agent: "fixture".into(), backend: "grok".into(),
        kind: ExternalAgentKind::Grok, runtime: "grok".into(), command: cli.to_str().unwrap().into(),
        version: "1.0".into(), cursor_cli: false, revision: None,
    };
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let get = |probe| runtime.block_on(fetch(scope.clone(), probe));
    assert!(get(false).is_none());
    assert_eq!(get(true).unwrap().models, ["grok-4.7"]);
    let file = dir.path().join(CACHE);
    let original = std::fs::read(&file).unwrap();
    assert!(!String::from_utf8_lossy(&original).contains(&scope.command));
    assert_eq!(get(false).unwrap().models, ["grok-4.7"]);
    for body in ["exit 1", "exit 0", "echo 'bad output'"] {
        std::fs::write(&cli, format!("#!/bin/sh\n{body}\n")).unwrap();
        assert!(get(true).is_none());
        assert_eq!(std::fs::read(&file).unwrap(), original);
    }
    let other = Scope { agent: "other".into(), ..scope };
    assert!(runtime.block_on(fetch(other, false)).is_none());
}

#[::core::prelude::v1::test]
fn harness_catalog_retry_and_manual_refresh_preserve_last_success() {
    let mut state = State::default();
    let entry = Entry { fetched_at: TTL, models: vec!["grok-4.7".into()] };
    state.finish(false, Some(entry.clone()), TTL);
    assert!(!state.needs_probe(TTL + 1));
    assert!(state.needs_probe(TTL * 2));
    state.finish(true, None, TTL * 2);
    assert!(state.failed());
    assert_eq!(state.rows(), ["grok-4.7"]);
    assert!(!state.needs_probe(TTL * 2 + RETRY - 1));
    assert!(state.needs_probe(TTL * 2 + RETRY));
    state.force = true;
    assert!(state.needs_probe(TTL * 2 + 1));
    state.finish(true, Some(entry), TTL * 2);
    assert!(!state.failed());
    assert_eq!(state.source(), "ai.chat.modelCatalogSourceLive");
}

#[::core::prelude::v1::test]
fn harness_catalog_bundled_defaults_are_consistent() {
    let presets: serde_json::Value = serde_json::from_str(include_str!("../external_model_presets.json")).unwrap();
    for rows in presets.as_object().unwrap().values() {
        let mut ids = std::collections::HashSet::new();
        for row in rows.as_array().unwrap() {
            assert!(ids.insert(row["id"].as_str().unwrap()));
            if let Some(level) = row.get("defaultThinkingLevel") {
                assert!(row["thinkingLevels"].as_array().unwrap().contains(level));
            }
        }
    }
}

#[::core::prelude::v1::test]
fn harness_catalog_previous_success_is_scoped_and_expires_at_twelve_hours() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(CACHE);
    let now = TTL * 3;
    let entry = Entry { fetched_at: now, models: vec![
        "default".into(), "sonnet[1m]".into(), "opus[1m]".into(), "haiku".into(),
    ] };
    save(&file, "first", &entry).unwrap();
    assert!(load(&file, "other").is_none());
    let cached = load(&file, "first").unwrap();
    assert!(cached.fresh(now + TTL - 1));
    assert!(!cached.fresh(now + TTL));
    assert!(!cached.fresh(now - 1));
    assert!(!valid(&[]));
    assert!(!valid(&["unexpected message".into()]));
    assert!(!valid(&["[1m]".into()]));
    assert!(!valid(&["sonnet[other]".into()]));
    assert!(valid(&["opencode-go/qwen4-max".into()]));
    assert_eq!(load(&file, "first").unwrap().models, entry.models);
}

#[::core::prelude::v1::test]
fn harness_catalog_fallback_keeps_selection_and_thinking() {
    let agent = serde_json::json!({"sdkBackend":"codex","cliVersion":"0.180.0"});
    let prefs = model_prefs::Prefs::default();
    let (rows, selected) = external_models::resolve(Some(&agent), &prefs, "gpt-6.2-sol/high", &[]);
    assert!(rows.iter().any(|row| row.id == "gpt-6.3-astra"));
    assert_eq!(selected, "gpt-6.2-sol/high");
    let live = vec!["new-visible-model".into()];
    let (rows, selected) = external_models::resolve(Some(&agent), &prefs, &selected, &live);
    assert_eq!(rows[0].id, "new-visible-model");
    assert_eq!(selected, "gpt-6.2-sol/high");
    assert_eq!(rows.len(), 2);
}

#[::core::prelude::v1::test]
fn harness_catalog_presets_are_unique_and_claude_effort_is_opt_in() {
    let presets: serde_json::Value = serde_json::from_str(include_str!("../external_model_presets.json")).unwrap();
    for (backend, entries) in presets.as_object().unwrap() {
        let mut seen = std::collections::HashSet::new();
        for row in entries.as_array().unwrap() {
            assert!(seen.insert(row["id"].as_str().unwrap()), "duplicate in {backend}");
        }
    }
    let agent = serde_json::json!({"sdkBackend":"claude","cliVersion":"2.1.400"});
    let (rows, selected) = external_models::resolve(Some(&agent), &Default::default(), "claude-sonnet-4-6", &[]);
    assert_eq!(selected, "claude-sonnet-4-6");
    assert_eq!(rows.iter().find(|p| p.id == selected).unwrap().select(Some("high")), "claude-sonnet-4-6/high");
}

#[::core::prelude::v1::test]
fn harness_catalog_matches_only_the_selected_windows_npm_package() {
    let dir = tempfile::tempdir().unwrap();
    for (backend, entry) in [
        ("claude", "@anthropic-ai/claude-code/cli.js"),
        ("copilot", "@github/copilot/npm-loader.js"),
    ] {
        let cli = dir.path().join("node_modules").join(entry);
        std::fs::create_dir_all(cli.parent().unwrap()).unwrap();
        std::fs::write(&cli, "").unwrap();
        let mut panel = LiveAiPanelRuntime::default();
        panel.settings_dir = Some(dir.path().into());
        panel.selected_agent_id = Some(backend.into());
        panel.model_pref_scope = backend.into();
        panel.external_agent_info = vec![serde_json::json!({
            "id":backend, "enabled":true, "sdkBackend":backend, "command":cli
        })];
        assert!(scope(&panel).is_some(), "{backend}");
        let unrelated = dir.path().join(cli.file_name().unwrap());
        std::fs::write(&unrelated, "").unwrap();
        panel.external_agent_info[0]["command"] = serde_json::json!(unrelated);
        assert!(scope(&panel).is_none());
        panel.external_agent_info[0]["command"] = serde_json::json!(cli);
        let other = if backend == "claude" { "copilot" } else { "claude" };
        panel.external_agent_info[0]["sdkBackend"] = other.into();
        assert!(scope(&panel).is_none());
    }
}

#[::core::prelude::v1::test]
fn harness_catalog_codex_offline_choices_do_not_override_live_or_saved_models() {
    let agent = serde_json::json!({"sdkBackend":"codex","cliVersion":"0.180.0"});
    let prefs = model_prefs::Prefs::default();
    let resolve = |saved: &str, live: &[String]| external_models::resolve(Some(&agent), &prefs, saved, live);
    let (rows, _) = resolve("", &[]);
    assert_eq!(rows.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), [
        "gpt-6.3-astra", "gpt-6.2-astra", "gpt-6.2-sol", "gpt-6.1-terra", "gpt-6.1-sol",
        "gpt-6-astra", "gpt-6-sol", "gpt-6-luna", "gpt-5.6-luna",
    ]);
    let (saved, selected) = resolve("gpt-5.5/high", &[]);
    assert_eq!(selected, "gpt-5.5/high");
    assert!(saved.iter().any(|p| p.id == "gpt-5.5" && p.level(&selected) == Some("high")));
    let (live, _) = resolve("", &["gpt-5.6-sol".into()]);
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].id, "gpt-5.6-sol");
}

#[::core::prelude::v1::test]
fn harness_catalog_uses_launch_eligibility_and_profile_revision() {
    let dir = tempfile::tempdir().unwrap();
    let cli = dir.path().join("claude");
    std::fs::write(&cli, "").unwrap();
    let mut rt = LiveAiPanelRuntime::default();
    rt.settings_dir = Some(dir.path().into());
    rt.selected_agent_id = Some("claude".into());
    rt.model_pref_scope = "claude".into();
    rt.external_agent_info = vec![serde_json::json!({"id":"claude","enabled":true,"sdkBackend":"claude","command":cli})];
    let first = scope(&rt).unwrap();
    let edited = Scope { revision: Some(uuid::Uuid::new_v4()), ..first.clone() };
    assert_ne!(first.key(), edited.key());
    let mut state = State::default();
    state.bind(Some(first));
    state.force = true;
    let request = state.request.clone();
    state.bind(Some(edited));
    assert!(state.force);
    assert!(!Arc::ptr_eq(&state.request, &request));
    rt.external_agent_info[0]["available"] = false.into();
    assert!(scope(&rt).is_none());
}
