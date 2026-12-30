use super::*;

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
