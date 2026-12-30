use super::*;

#[cfg(target_os = "linux")]
#[::core::prelude::v1::test]
fn attached_desktop_verification_preserves_sidebar_eligibility() {
    use netcatty_domain::FileVaultStore;
    const CASE: &str = "NETCATTY_5238_VERIFICATION_CASE";
    const TEST: &str = "attached_desktop_verification_preserves_sidebar_eligibility";
    let Ok(source) = std::env::var(CASE) else {
        // Profile attachment is process-wide. Each case gets its own synthetic
        // Chromium database and cannot touch the developer's installed profile.
        for source in ["manual", "auto"] {
            let config = tempfile::tempdir().unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .env("XDG_CONFIG_HOME", config.path())
                .env(CASE, source)
                .arg(TEST).arg("--nocapture")
                .output().unwrap();
            assert!(output.status.success(), "{source}: {}\n{}",
                String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
            eprintln!("{source}: attached profile verification passed");
        }
        return;
    };
    let root = netcatty_domain::profile_directory::profile_directory().unwrap();
    let path = root.join("local codex");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(&path, []).unwrap();
    let rows = json!([{"id":"discovered_codex", "sdkBackend":"codex",
        "commandSource":source, "command":path, "enabled":true, "available":true}]);
    // Build a small Local Storage fixture without Electron or any credentials.
    let options = rusty_leveldb::in_memory();
    let env = options.env.clone();
    let mut db = rusty_leveldb::DB::open("fixture", options).unwrap();
    let key = b"_app://netcatty\0\x01netcatty_ai_external_agents_v1";
    let mut bytes = vec![1];
    bytes.extend(rows.to_string().bytes());
    db.put(key, &bytes).unwrap();
    let mut size = key.len() - b"_app://netcatty\0".len() + bytes.len();
    let mut metadata = vec![8, 1, 16];
    while size >= 128 { metadata.push((size as u8) | 128); size >>= 7; }
    metadata.push(size as u8);
    db.put(b"META:app://netcatty", &metadata).unwrap();
    db.put(b"VERSION", b"1").unwrap();
    db.close().unwrap();
    drop(db);
    let directory = root.join("Local Storage/leveldb");
    std::fs::create_dir_all(&directory).unwrap();
    for file in env.children(Path::new("fixture")).unwrap() {
        use std::io::Read as _;
        let mut bytes = vec![];
        env.open_sequential_file(&Path::new("fixture").join(&file)).unwrap()
            .read_to_end(&mut bytes).unwrap();
        std::fs::write(directory.join(file), bytes).unwrap();
    }
    FileVaultStore::connect_installed_desktop().unwrap();
    assert!(FileVaultStore::desktop_profile_attached(&root));
    let open = || SettingsRuntime::open_in_dir(root.clone()).unwrap();
    let read = || open().settings().ai.extras["externalAgents"][0].clone();
    assert_eq!(read()["available"], false, "imported flags are untrusted");
    if source == "manual" {
        assert_eq!(read()["command"], "");
        assert_eq!(open().local_ui::<Value>("electronAgentPathDrafts").unwrap()["codex"], json!(path));
    }
    let found = Found { command: "codex", name: "Codex CLI", icon: "openai",
        path: path.to_str().unwrap().into(), version: "1.0".into() };
    let verify = || {
        open().update_local_ui_and_settings("electronAgentPathDrafts", |drafts: &mut Value, env| {
            let rows = env.settings.ai.extras.get_mut("externalAgents").unwrap().as_array_mut().unwrap();
            if source == "auto" {
                reconcile(rows, std::slice::from_ref(&found));
            } else {
                rows[0]["command"] = json!(path);
                rows[0]["available"] = true.into();
                rows[0]["cliVersion"] = json!(found.version);
                *drafts = json!({});
            }
        }).unwrap();
        FileVaultStore::remember_verified_desktop_agent(&root, "discovered_codex", path.to_str().unwrap()).unwrap();
    };
    let eligible = || {
        for existing in [false, true] {
            let mut panel = LiveAiPanelRuntime { settings_dir: Some(root.clone()),
                selected_agent_id: Some("discovered_codex".into()), ..Default::default() };
            if existing {
                Arc::make_mut(&mut panel.sessions).push(LiveChatSession::from_record(json!({"id":"existing", "agentId":"discovered_codex"})).unwrap());
                panel.active_session_id = Some("existing".into());
            }
            panel.refresh_providers_from_settings();
            assert!(panel.agent_eligible(AiAgentKind::Codex));
        }
    };
    verify();
    eligible();
    assert_eq!(read()["command"], json!(path));
    assert_eq!(read()["available"], true);
    // Unrelated edits also reopen SettingsRuntime and must keep eligibility.
    open().update_settings(|s| { s.ai.extras.get_mut("externalAgents").unwrap()[0]["codexRuntime"] = json!("app-server"); }).unwrap();
    eligible();
    for field in ["command", "enabled"] {
        open().update_settings(|s| {
            let row = &mut s.ai.extras.get_mut("externalAgents").unwrap()[0];
            row[field] = if field == "command" { json!(root.join("changed codex")) } else { false.into() };
        }).unwrap();
        assert!(!netcatty_domain::models::settings::AiSettings::agent_available(&read()));
        open().update_settings(|s| {
            let row = &mut s.ai.extras.get_mut("externalAgents").unwrap()[0];
            row["command"] = json!(path);
            row["enabled"] = true.into();
            row["available"] = true.into();
        }).unwrap();
        assert_eq!(read()["available"], false, "{field} restored a previous verification");
        verify();
        eligible();
    }
    assert!(!root.join("settings.json").exists());
}

#[::core::prelude::v1::test]
fn imported_managed_agent_waits_for_local_discovery_and_keeps_disabled_state() {
    let mut rows = vec![
        json!({"id":"discovered_codex", "commandSource":"auto", "command":"codex",
            "enabled":true,"available":false,"codexRuntime":"app-server","allowNativeUserQuestions":true}),
        json!({"id":"discovered_claude", "commandSource":"auto", "command":"claude",
            "enabled":false,"available":false}),
        json!({"id":"discovered_copilot", "commandSource":"manual","command":"/custom/copilot",
            "enabled":true,"available":false}),
    ];
    assert!(!reconcile(&mut rows, &[]));
    let found = ["codex", "claude", "copilot"].map(|command| Found {
        name: command,
        command,
        icon: command,
        path: format!("/mock/{command}"),
        version: "1.0".into(),
    });
    assert!(reconcile(&mut rows, &found));
    assert_eq!(rows[0]["command"], "/mock/codex");
    assert_eq!(rows[0]["available"], true);
    assert_eq!(rows[0]["codexRuntime"], "app-server");
    assert_eq!(rows[0]["allowNativeUserQuestions"], true);
    assert_eq!(rows[1]["enabled"], false);
    assert_eq!(rows[1]["env"]["CLAUDE_CODE_EXECUTABLE"], "/mock/claude");
    assert_eq!(rows[2]["command"], "/custom/copilot");
    assert_eq!(rows[2]["available"], false);
    assert!(!reconcile(&mut rows, &found));
}

#[::core::prelude::v1::test]
fn rescan_tracks_moved_and_removed_automatic_commands_only() {
    let mut auto = json!({"id":"discovered_codebuddy","sdkBackend":"codebuddy","commandSource":"auto","command":"/old/codebuddy","cliPath":"/old/codebuddy","enabled":false,"available":true,"env":{"keep":"example"}});
    let manual = json!({"id":"discovered_agy","commandSource":"manual","command":"/custom/agy","available":true,"enabled":true});
    let cursor = json!({"id":"discovered_cursor","commandSource":"auto","command":"/custom/cursor-agent","cursorAuthMode":"api-key","available":true});
    let found = Found {
        command: "codebuddy",
        name: "CodeBuddy",
        icon: "codebuddy",
        path: "/new/codebuddy".into(),
        version: "3.1".into(),
    };
    let mut rows = [auto.clone(), manual.clone(), cursor.clone()];
    assert!(reconcile(&mut rows, &[found]));
    auto = rows[0].clone();
    for k in ["command", "cliPath"] {
        assert_eq!(auto[k], "/new/codebuddy");
    }
    assert_eq!(auto["env"]["CODEBUDDY_CODE_PATH"], "/new/codebuddy");
    assert_eq!(auto["env"]["keep"], "example");
    assert_eq!(auto["enabled"], false);
    assert!(reconcile(&mut rows, &[]));
    assert_eq!(rows[0]["available"], false);
    assert_eq!(rows[1], manual);
    assert_eq!(rows[2], cursor);
    assert!(!reconcile(&mut rows, &[]));
}

#[cfg(all(unix, feature = "ui-tests"))]
#[tokio::test]
async fn bundle_fallback_skips_broken_candidates_and_never_runs_desktop_only_launchers() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("isolated-agent-bin");
    let apps = bin.join("Applications");
    let put = |p: &Path, script: &str| {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
    };
    let chat = paths::bundled(&apps, "codex").pop().unwrap();
    put(&chat, "echo 'codex-cli 0.180.1'");
    put(&bin.join("codex"), "exit 1");
    let dirs = vec![bin.clone()];
    let (result, installed) = resolve_in(&dirs, "codex", "").await;
    assert!(installed);
    assert_eq!(result.unwrap().0, chat.to_str().unwrap());
    assert!(
        resolve_in(&dirs, "codex", bin.join("codex").to_str().unwrap())
            .await
            .0
            .is_none()
    );
    let wb = paths::bundled(&apps, "codebuddy").remove(0);
    assert!(workbuddy(wb.to_str().unwrap()));
    put(&wb, "echo 2.185.0");
    assert!(resolve_in(&dirs, "codebuddy", "").await.0.is_some());
    let dist = wb.parent().unwrap().parent().unwrap().join("dist");
    fs::create_dir_all(&dist).unwrap();
    fs::write(dist.join("codebuddy-lite-wb.mjs"), "").unwrap();
    assert_eq!(resolve_in(&dirs, "codebuddy", "").await, (None, true));
    let alias = bin.join("wb-alias");
    std::os::unix::fs::symlink(&wb, &alias).unwrap();
    assert_eq!(
        resolve_in(&dirs, "codebuddy", alias.to_str().unwrap()).await,
        (None, true)
    );
    put(&bin.join("codebuddy"), "echo 2.191.3");
    assert_eq!(
        resolve_in(&dirs, "codebuddy", "").await.0.unwrap().1,
        "2.191.3"
    );
}
