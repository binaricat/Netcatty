use super::super::tests::open_host;
use super::*;
use crate::shell::ui_test_support::{click, offline_window, wait};
use netcatty_domain::{FileVaultStore, Host};
use std::{env, fs, process::Command};

mod standalone_lock;

const UNLOCKED: &str = r#"{"enabled":false,"timeoutMinutes":15,"systemUnlockEnabled":false,"systemUnlockAutoPromptEnabled":false,"passwordVerifier":null}"#;

#[::core::prelude::v1::test]
fn bookmark_recovery_toasts_withhold_private_fields_when_lock_is_unavailable() {
    for mode in ["missing", "invalid", "deleted-details", "deleted-confirm"] {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().canonicalize().unwrap();
        let local = base.join("native");
        let source = base.join("netcatty");
        fs::create_dir(&source).unwrap();
        let lock = source.join("app-lock-settings.json");
        fs::write(
            source.join("host-browser-bookmarks.json"),
            r#"[{"id":"one","hostId":"west","title":"private-title","url":"https://private.invalid"}]"#,
        )
        .unwrap();
        if mode == "invalid" {
            fs::write(&lock, r#"{"enabled":"no"}"#).unwrap();
        } else if mode.starts_with("deleted") {
            fs::write(&lock, UNLOCKED).unwrap();
        }
        let (app, shell, mut ui) = offline_window(&local);
        app.background_executor.allow_parking();
        open_host(&shell, &mut ui, "west");
        click(&mut ui, "hb-bookmarks-toggle");
        let before = fs::read(local.join("vault.json")).unwrap();
        let before_toasts = crate::chrome::overlays::ToastHub::global()
            .snapshot()
            .len();
        click(&mut ui, "hb-recover-bookmarks");
        if mode.starts_with("deleted") {
            wait(&mut ui, "review", |_| app.has_pending_prompt());
            fs::remove_file(&lock).unwrap();
            let zh = ui.read(|cx| Messages::current(cx).locale().starts_with("zh"));
            app.simulate_prompt_answer(if mode == "deleted-details" {
                if zh { "查看详情" } else { "View details" }
            } else if zh {
                "追加书签"
            } else {
                "Add bookmarks"
            });
        }
        wait(&mut ui, "source toast", |_| {
            crate::chrome::overlays::ToastHub::global()
                .snapshot()
                .len()
                > before_toasts
        });
        assert!(!app.has_pending_prompt(), "{mode}");
        assert_eq!(fs::read(local.join("vault.json")).unwrap(), before, "{mode}");
        let toasts = crate::chrome::overlays::ToastHub::global().snapshot();
        for toast in &toasts[before_toasts..] {
            let text = format!("{:?} {}", toast.title, toast.message);
            assert!(!text.contains("private"), "{mode}: {text}");
            assert!(!text.contains("hidden"), "{mode}: {text}");
        }
        app.quit();
    }
}

#[::core::prelude::v1::test]
fn bookmark_recovery_native_prompts_withhold_private_fields() {
    use gpui_kit::test::TestWindowExt;
    let mut exposed = Vec::new();
    for event in ["source", "switch", "idle"] {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().canonicalize().unwrap();
        let local = base.join("native");
        let source = base.join("netcatty");
        fs::create_dir(&source).unwrap();
        let (app, shell, mut ui) = offline_window(&local);
        app.background_executor.allow_parking();
        open_host(&shell, &mut ui, "private-owner");
        click(&mut ui, "hb-bookmarks-toggle");
        let lock = source.join("app-lock-settings.json");
        fs::write(&lock, UNLOCKED).unwrap();
        fs::write(source.join("host-browser-bookmarks.json"),r#"[{"id":"one","hostId":"private-owner","title":"private-title","url":"https://private.invalid"}]"#).unwrap();
        let before = fs::read(local.join("vault.json")).unwrap();
        click(&mut ui, "hb-recover-bookmarks");
        wait(&mut ui, "review", |_| app.has_pending_prompt());
        let zh = ui.read(|cx| Messages::current(cx).locale().starts_with("zh"));
        let review = app.pending_prompt().unwrap();
        app.simulate_prompt_answer(if zh { "查看详情" } else { "View details" });
        wait(&mut ui, "details", |_| app.has_pending_prompt());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| match event {
                "source" => fs::write(&lock, r#"{"enabled":true}"#).unwrap(),
                "switch" => {
                    s.vault_runtime =
                        Some(VaultRuntime::open_in_dir(base.join("other"), true).unwrap())
                }
                _ => {
                    s.settings_runtime
                        .as_mut()
                        .unwrap()
                        .set_app_lock_password_with_iterations("test-only", 100000)
                        .unwrap();
                    s.app_lock_state.idle_timeout_minutes = 1;
                    s.app_lock_runtime.update(cx, |rt, _| {
                        rt.record_activity(app_lock_runtime::now_epoch_ms() - 60_001);
                    });
                    s.record_lock_activity(cx);
                    assert!(s.app_locked);
                }
            });
            w.render_frame(cx);
        });
        let details = app.pending_prompt().unwrap();
        if [&review.0, &review.1, &details.0, &details.1]
            .iter()
            .any(|text| text.contains("private"))
        {
            exposed.push(event);
        }
        app.simulate_prompt_answer(if zh { "关闭" } else { "Close" });
        ui.run_until_parked();
        assert_eq!(before, fs::read(local.join("vault.json")).unwrap());
        app.quit();
    }
    assert!(exposed.is_empty(), "private fields visible: {exposed:?}");
}

#[::core::prelude::v1::test]
fn bookmark_recovery_preserves_packed_vault_and_rejects_changed_attachment() {
    use netcatty_domain::{MemorySecretStore, VaultStore, storage::Device};
    let root = tempfile::tempdir().unwrap();
    let base = root.path().canonicalize().unwrap();
    let source = base.join("netcatty");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("app-lock-settings.json"), UNLOCKED).unwrap();
    fs::write(
        source.join("host-browser-bookmarks.json"),
        r#"[{"id":"one","hostId":"west","url":"https://lab.invalid"}]"#,
    )
    .unwrap();
    let local = base.join("native");
    let device = Device::new(
        local.clone(),
        std::sync::Arc::new(MemorySecretStore::default()),
    );
    let store = FileVaultStore::with_device(local.clone(), device);
    let mut snapshot = store.initialize_if_absent(Default::default()).unwrap();
    snapshot.payload.hosts.push(Host {
        id: "west".into(),
        label: "West".into(),
        hostname: "west.invalid".into(),
        password: Some("synthetic-only".into()),
        ..Default::default()
    });
    store.save_snapshot(&snapshot).unwrap();
    let saved_hosts = store.load_snapshot().unwrap().payload.hosts;
    assert_eq!(saved_hosts[0].password.as_deref(), Some("synthetic-only"));
    let read = || {
        serde_json::from_slice::<serde_json::Value>(&fs::read(store.vault_file_path()).unwrap())
            .unwrap()
    };
    let mut before = read();
    assert!(!before.to_string().contains("synthetic-only"));
    let plan = store.preview_browser_bookmarks().unwrap();
    let marker = local.join("desktop-selected");
    fs::write(&marker, b"electron\n").unwrap();
    assert!(store.append_browser_bookmarks(plan).is_err());
    assert_eq!(read(), before);
    assert_eq!(fs::read(&marker).unwrap(), b"electron\n");
    fs::remove_file(marker).unwrap();
    store
        .append_browser_bookmarks(store.preview_browser_bookmarks().unwrap())
        .unwrap();
    let mut after = read();
    before["payload"]
        .as_object_mut()
        .unwrap()
        .remove("browserBookmarks");
    after["payload"]
        .as_object_mut()
        .unwrap()
        .remove("browserBookmarks");
    assert_eq!(before, after);
    let cold = store.load_snapshot().unwrap();
    assert_eq!(cold.payload.browser_bookmarks.unwrap()[0].id, "one");
    assert_eq!(cold.payload.hosts, saved_hosts);
}

#[::core::prelude::v1::test]
fn bookmark_recovery_drawer_cancel_and_confirm() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path().canonicalize().unwrap();
    let local = base.join("native");
    let source = base.join("netcatty");
    fs::create_dir(&source).unwrap();
    let (app, shell, mut ui) = offline_window(&local);
    app.background_executor.allow_parking();
    open_host(&shell, &mut ui, "west");
    click(&mut ui, "hb-bookmarks-toggle");
    let file = source.join("host-browser-bookmarks.json");
    let input = r#"[{"id":"one","hostId":"west","url":"https://lab.invalid"}]"#;
    fs::write(&file, input).unwrap();
    fs::write(source.join("app-lock-settings.json"), UNLOCKED).unwrap();
    let target = local.join("vault.json");
    let before = fs::read(&target).unwrap();
    click(&mut ui, "hb-recover-bookmarks");
    wait(&mut ui, "bookmark preview", |_| app.has_pending_prompt());
    let zh = ui.read(|cx| Messages::current(cx).locale().starts_with("zh"));
    app.simulate_prompt_answer(if zh { "查看详情" } else { "View details" });
    wait(&mut ui, "copy rules", |_| app.has_pending_prompt());
    app.simulate_prompt_answer(if zh { "关闭" } else { "Close" });
    ui.run_until_parked();
    assert_eq!(fs::read(&target).unwrap(), before);
    for confirm in [false, true] {
        click(&mut ui, "hb-recover-bookmarks");
        wait(&mut ui, "bookmark preview", |_| app.has_pending_prompt());
        assert_eq!(fs::read(&target).unwrap(), before);
        let labels = ui.read(|cx| Messages::current(cx));
        app.simulate_prompt_answer(if !confirm {
            labels.text("common.cancel")
        } else if labels.locale().starts_with("zh") {
            "追加书签"
        } else {
            "Add bookmarks"
        });
        ui.run_until_parked();
        if !confirm {
            assert_eq!(fs::read(&target).unwrap(), before);
        }
        assert_eq!(
            ui.read(|cx| shell.read(cx).side_panel_state.browser.bookmarks.len()),
            usize::from(confirm)
        );
    }
    assert_eq!(fs::read_to_string(file).unwrap(), input);
    app.quit();
}

#[::core::prelude::v1::test]
fn bookmark_recovery_rechecks_and_cold_start() {
    const STEP: &str = "NETCATTY_TEST_BOOKMARK_RECOVERY";
    let Ok(step) = env::var(STEP) else {
        for mode in ["native", "attached"] {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path().canonicalize().unwrap();
            fs::create_dir(root.join("netcatty")).unwrap();
            fs::write(root.join("netcatty/fixture-only"), b"Netcatty").unwrap();
            for phase in ["seed", "cold", "deleted"] {
                let result = Command::new(env::current_exe().unwrap())
                    .args([
                        "--exact",
                        std::thread::current().name().unwrap(),
                        "--nocapture",
                    ])
                    .env("HOME", &root)
                    .env("TMPDIR", &root)
                    .env(STEP, format!("{mode}-{phase}"))
                    .output()
                    .unwrap();
                assert!(
                    result.status.success()
                        && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
                    "{mode}-{phase}: {}",
                    String::from_utf8_lossy(&result.stderr)
                );
            }
        }
        return;
    };
    let root = std::path::PathBuf::from(env::var_os("HOME").unwrap());
    let source = root.join("netcatty");
    assert_eq!(fs::read(source.join("fixture-only")).unwrap(), b"Netcatty");
    let local = root.join("native");
    let file = source.join("host-browser-bookmarks.json");
    let attached = step.starts_with("attached");
    let seed = step.ends_with("seed");
    let hosts = [(
        "netcatty_hosts_v1",
        r#"[{"id":"west","label":"West","hostname":"west.invalid"}]"#,
    )];
    FileVaultStore::connect_update_fixture(
        &source,
        &local,
        (seed && attached).then_some(&hosts[..]),
    )
    .unwrap();
    let mut vault = VaultRuntime::open_in_dir(local.clone(), true).unwrap();
    let store = vault.bookmark_store();
    assert_eq!(store.shares_desktop(), attached);
    if step.ends_with("writer") {
        vault
            .create_snippet_package("Other process".into())
            .unwrap();
        return;
    }
    let data = r#"[{"id":"saved","scope":"all-hosts","url":"https://different.invalid"},
        {"id":"same","scope":"all-hosts","url":"https://LAB.invalid:443/"},
        {"id":"west-only","hostId":"west","url":"https://lab.invalid"},
        {"id":"again","hostId":"west","url":"https://LAB.invalid:443"},
        {"id":"orphan","hostId":"east","url":"https://lab.invalid"},
        {"id":"conflict","scope":"all-hosts","url":"https://one.invalid"},
        {"id":"conflict","scope":"all-hosts","url":"https://two.invalid"},
        {"id":"bad","scope":"all-hosts","url":"file:///tmp/test"}]"#;
    if seed {
        if !attached {
            vault
                .upsert_host(Host {
                    id: "west".into(),
                    label: "West".into(),
                    hostname: "west.invalid".into(),
                    ..Default::default()
                })
                .unwrap();
        }
        let mut saved = netcatty_domain::browser_bookmarks::new_browser_bookmark(
            "",
            true,
            "Keep",
            "https://lab.invalid",
            1,
        )
        .unwrap();
        saved.id = "saved".into();
        vault
            .change_browser_bookmarks("west", Some(saved), None, None)
            .unwrap();
        fs::write(&file, data).unwrap();
        let path = store.vault_file_path();
        let original = fs::read(&path).unwrap();
        let lock = source.join("app-lock-settings.json");
        let preview = || store.preview_browser_bookmarks().unwrap();
        assert!(!lock.exists());
        assert!(store.preview_browser_bookmarks().is_err());
        fs::write(&lock, UNLOCKED).unwrap();
        let stale = preview();
        assert!(stale.source_unlocked());
        fs::remove_file(&lock).unwrap();
        assert!(!stale.source_unlocked());
        assert!(vault.recover_bookmarks(stale).is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        assert!(!lock.exists());
        fs::write(&lock, UNLOCKED).unwrap();
        let plan = preview();
        assert_eq!(
            (plan.additions().len(), plan.skipped, plan.missing_hosts),
            (1, 6, 1)
        );
        assert_eq!(plan.additions()[0].id, "west-only");
        fs::write(&file, format!("{data} ")).unwrap();
        assert!(vault.recover_bookmarks(plan).is_err());
        fs::write(&file, data).unwrap();
        let plan = preview();
        fs::write(&lock, r#"{"enabled":true}"#).unwrap();
        assert!(store.preview_browser_bookmarks().is_err());
        assert!(vault.recover_bookmarks(plan).is_err());
        fs::write(&lock, r#"{"enabled":false}"#).unwrap();
        assert_eq!(fs::read(&path).unwrap(), original);
        let plan = preview();
        let altered = [original.as_slice(), b" "].concat();
        fs::write(&path, &altered).unwrap();
        assert!(vault.recover_bookmarks(plan).is_err());
        assert_eq!(fs::read(&path).unwrap(), altered);
        if !attached {
            let writer = Command::new(env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap()])
                .env(STEP, step.replace("seed", "writer"))
                .output()
                .unwrap();
            assert!(writer.status.success(), "{writer:?}");
            assert!(vault.payload().snippet_packages.is_empty());
        }
        vault.recover_bookmarks(preview()).unwrap();
        vault.create_snippet_package("Local edit".into()).unwrap();
        assert!(preview().additions().is_empty());
    } else {
        if !attached {
            assert!(
                vault
                    .payload()
                    .snippet_packages
                    .iter()
                    .any(|s| s == "Other process")
            );
        }
        assert!(
            vault
                .payload()
                .snippet_packages
                .iter()
                .any(|s| s == "Local edit")
        );
        let items = vault.payload().browser_bookmarks.as_ref().unwrap();
        assert_eq!(items[0].title, "Keep");
        if step.ends_with("cold") {
            assert_eq!(items.len(), 2);
            assert_eq!(items[1].host_id.as_deref(), Some("west"));
            vault
                .change_browser_bookmarks("west", None, Some("west-only"), None)
                .unwrap();
        } else {
            assert_eq!(items.len(), 1);
        }
    }
    assert_eq!(fs::read_to_string(file).unwrap(), data);
}
