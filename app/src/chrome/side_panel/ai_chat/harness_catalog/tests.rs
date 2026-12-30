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
        version: "1.0".into(), cursor_cli: false,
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
    let entry = Entry { fetched_at: now, models: vec!["gpt-6.2-sol".into()] };
    save(&file, "first", &entry).unwrap();
    assert!(load(&file, "other").is_none());
    let cached = load(&file, "first").unwrap();
    assert!(cached.fresh(now + TTL - 1));
    assert!(!cached.fresh(now + TTL));
    assert!(!cached.fresh(now - 1));
    assert!(!valid(&[]));
    assert!(!valid(&["unexpected message".into()]));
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
fn harness_catalog_electron_cache_requires_exact_identity() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(LEGACY);
    let raw = serde_json::json!({"version":1,"entries":{"match":{"backend":"grok",
        "fetchedAt":"2026-12-30T02:31:58.928Z","models":[{"id":"grok-4.7","name":"Grok"}]}}});
    std::fs::write(&file, raw.to_string()).unwrap();
    assert!(legacy(&file,"grok","wrong").is_none());
    assert!(legacy(&file,"claude","match").is_none());
    assert_eq!(legacy(&file,"grok","match").unwrap().models, ["grok-4.7"]);
    assert_eq!(legacy(&file,"grok","match").unwrap().fetched_at, 1798597918928);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), raw.to_string());
}
