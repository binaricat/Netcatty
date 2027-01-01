use super::*;

#[::core::prelude::v1::test]
fn windows_agent_shims_resolve_known_packages_without_running_shells() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("npm prefix");
    let exe = dir.join("node_modules/opencode-ai/bin/opencode.exe");
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, b"fixture").unwrap();
    for suffix in ["cmd", "ps1"] {
        let shim = dir.join(format!("opencode.{suffix}"));
        std::fs::write(&shim, b"not executed").unwrap();
        assert_eq!(paths::windows_candidates(&[dir.clone()], "opencode", ""), vec![exe.clone()]);
        assert_eq!(paths::windows_candidates(&[], "opencode", shim.to_str().unwrap()), vec![exe.clone()]);
        assert!(paths::windows_candidates(&[], "codex", shim.to_str().unwrap()).is_empty());
    }
    let native = dir.join("opencode.exe");
    std::fs::write(&native, b"fixture").unwrap();
    assert_eq!(paths::windows_candidates(&[dir.clone()], "opencode", "")[0], native);
    assert!(paths::windows_candidates(&[dir], "codex", "").is_empty());
}

#[::core::prelude::v1::test]
fn windows_opencode_shims_resolve_v2_and_keep_explicit_v1() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let v1 = root.join("node_modules/opencode-ai/bin/opencode.exe");
    let v2 = root.join("node_modules/@opencode/cli/bin/opencode.exe");
    for exe in [&v1, &v2] {
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(exe, b"fixture").unwrap();
        assert!(paths::matches_npm_entry(exe, "opencode"));
    }

    let v1_shim = root.join("opencode.ps1");
    std::fs::write(&v1_shim, r#"& "$basedir/node_modules/opencode-ai/bin/opencode.exe" $args"#).unwrap();
    let v2_shim = root.join("opencode.cmd");
    std::fs::write(&v2_shim, r#""%dp0%\node_modules\@opencode\cli\bin\opencode.exe" %*"#).unwrap();
    let alias = root.join("opencode2.cmd");
    std::fs::copy(&v2_shim, &alias).unwrap();

    assert_eq!(paths::windows_candidates(std::slice::from_ref(&root), "opencode", ""), vec![v2.clone()]);
    assert_eq!(paths::windows_candidates(&[], "opencode", v1_shim.to_str().unwrap()), vec![v1]);
    assert_eq!(paths::windows_candidates(&[], "opencode", v2_shim.to_str().unwrap()), vec![v2.clone()]);
    assert_eq!(paths::windows_candidates(&[], "opencode", alias.to_str().unwrap()), vec![v2.clone()]);

    std::fs::remove_file(v2_shim).unwrap();
    std::fs::remove_file(v1_shim).unwrap();
    assert_eq!(paths::windows_candidates(&[root], "opencode", ""), vec![v2]);
}

#[cfg(unix)]
#[tokio::test]
async fn scan_publishes_a_fast_cli_before_a_slow_one_finishes() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    for (name, script) in [("codex", "exec /bin/sleep 5"), ("opencode", "echo 1.2.3")] {
        let bin = tmp.path().join(name);
        std::fs::write(&bin, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let (tx, rx) = async_channel::bounded(KNOWN.len());
    let paths = SearchPaths { base: vec![tmp.path().into()], login_shell: None };
    let task = tokio::spawn(scan(paths, tx));
    let fast = tokio::time::timeout(Duration::from_secs(2), async {
        while let Ok((key, found)) = rx.recv().await {
            if key == "opencode" { return found; }
        }
        None
    }).await.unwrap().unwrap();
    assert_eq!(fast.version, "1.2.3");
    assert!(!task.is_finished());
    task.abort();
}

#[cfg(unix)]
#[tokio::test]
async fn slow_version_probe_is_distinct_from_missing_command() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("codex");
    std::fs::write(&bin, "#!/bin/sh\nexec /bin/sleep 5\n").unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700)).unwrap();
    let result = probe_with_timeout(&bin, false, std::ffi::OsStr::new(""), Duration::from_millis(100)).await;
    assert!(result.is_err());
    assert_eq!(resolve_in(&[tmp.path().into()], "opencode", "").await.unwrap(), (None, false));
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
    let (result, installed) = resolve_in(&dirs, "codex", "").await.unwrap();
    assert!(installed);
    assert_eq!(result.unwrap().0, chat.to_str().unwrap());
    assert!(
        resolve_in(&dirs, "codex", bin.join("codex").to_str().unwrap())
            .await
            .unwrap()
            .0
            .is_none()
    );
    let wb = paths::bundled(&apps, "codebuddy").remove(0);
    assert!(workbuddy(wb.to_str().unwrap()));
    put(&wb, "echo 2.185.0");
    assert!(resolve_in(&dirs, "codebuddy", "").await.unwrap().0.is_some());
    let dist = wb.parent().unwrap().parent().unwrap().join("dist");
    fs::create_dir_all(&dist).unwrap();
    fs::write(dist.join("codebuddy-lite-wb.mjs"), "").unwrap();
    assert_eq!(resolve_in(&dirs, "codebuddy", "").await.unwrap(), (None, true));
    let alias = bin.join("wb-alias");
    std::os::unix::fs::symlink(&wb, &alias).unwrap();
    assert_eq!(
        resolve_in(&dirs, "codebuddy", alias.to_str().unwrap()).await.unwrap(),
        (None, true)
    );
    put(&bin.join("codebuddy"), "echo 2.191.3");
    assert_eq!(
        resolve_in(&dirs, "codebuddy", "").await.unwrap().0.unwrap().1,
        "2.191.3"
    );
}
