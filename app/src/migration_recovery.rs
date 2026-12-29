//! Keep storage out of the shell until the old lock and import journal are known.
use crate::runtime::{settings_runtime::SettingsRuntime, vault_runtime::VaultRuntime};
use gpui_kit::*;
use netcatty_domain::{FileVaultStore, profile_directory::{probe_profile, set_profile_detached}};
use std::time::Duration;
use zeroize::Zeroizing;

pub(super) type Boot = Box<dyn FnOnce(Option<crate::MainWindow>, Option<Zeroizing<String>>, &mut App)>;
pub(crate) struct Prepared(pub Option<(VaultRuntime, SettingsRuntime)>);
impl Global for Prepared {}

enum Route {
    Ready(Prepared),
    #[cfg(any(windows, target_os = "linux"))]
    Locked,
}

#[cfg(any(windows, target_os = "linux"))]
fn check() -> Result<Route, netcatty_domain::DomainError> {
    let store = FileVaultStore::default_isolated()?;
    if store.locked_import_required()? { return Ok(Route::Locked); }
    // Keep explicit auto-start choices when upgrading this device's own profile.
    VaultRuntime::import_desktop_snapshot(|_| true)?;
    crate::upgrade_startup::begin(|| Ok(()), || {
        store.desktop_import_pending().map_err(|e| e.to_string())
    }).map_err(netcatty_domain::DomainError::Storage)?;
    open_profile().map(Route::Ready)
}

#[cfg(target_os = "macos")]
fn check() -> Result<Route, crate::upgrade_macos::LaunchFailure> {
    use crate::upgrade_macos::{self, LaunchFailure};
    upgrade_macos::recover_before_open()?;
    crate::upgrade_startup::begin(|| Ok(()), upgrade_macos::is_pending)
        .map_err(|_| LaunchFailure::Update)?;
    open_profile().map(Route::Ready).map_err(|error| match error {
        _ if crate::upgrade_pending() => LaunchFailure::Update,
        netcatty_domain::DomainError::MissingDesktopProfile => LaunchFailure::MissingProfile,
        netcatty_domain::DomainError::InterruptedVaultApply => LaunchFailure::InterruptedRestore,
        _ => LaunchFailure::Storage,
    })
}

fn open_profile() -> Result<Prepared, netcatty_domain::DomainError> {
    #[cfg(target_os = "macos")]
    {
        FileVaultStore::connect_installed_desktop(|| false)?;
        if crate::upgrade_pending() {
            let native = crate::upgrade_macos::native_successor()
                .map_err(netcatty_domain::DomainError::Storage)?;
            FileVaultStore::validate_desktop_upgrade(native)?;
        }
    }
    let mut settings = SettingsRuntime::open_default()?;
    let mut vault = VaultRuntime::open_default()?;
    if crate::upgrade_pending() {
        settings.adopt_history_selections(vault.snapshot())?;
    }
    if !FileVaultStore::desktop_import_incomplete(vault.root_dir()) {
        let _ = vault.ensure_app_version_backup(env!("CARGO_PKG_VERSION"));
    }
    Ok(Prepared(Some((vault, settings))))
}

pub(super) fn start(boot: impl FnOnce(Option<crate::MainWindow>, Option<Zeroizing<String>>, &mut App) + 'static, cx: &mut App) {
    set_profile_detached(true);
    load(Box::new(boot), None, None, None, cx);
}

type AuthorizedImport = (Zeroizing<String>, Box<dyn FnOnce() -> Result<(), netcatty_domain::DomainError> + Send>);

pub(super) fn load(boot: Boot, authorized: Option<AuthorizedImport>, previous: Option<AnyWindowHandle>, mut fallback: Option<crate::MainWindow>, cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut lock = previous;
        let (pass, import) = authorized.unzip();
        if fallback.is_some() && import.is_some() {
            if let Some(previous) = lock.take() {
                let _ = cx.update(|cx| previous.update(cx, |_, window, _| window.remove_window()));
            }
        }
        let task = cx.background_executor().spawn(async move {
            // Stay detached until CURRENT's descriptor is back. The ordinary
            // startup check then verifies the lock and reads the database anew.
            #[cfg(target_os = "linux")]
            probe_profile(FileVaultStore::default_isolated)?.wait_for_desktop_manifest().await?;
            probe_profile(|| {
                #[cfg(any(windows, target_os = "linux"))]
                if let Some(import) = import { import()?; }
                check()
            })
        });
        let result = if fallback.is_some() { task.await } else {
            use futures::future::{select, Either};
            let timer = cx.background_executor().timer(Duration::from_millis(450));
            match select(task, timer).await {
                Either::Left((route, _)) => route,
                Either::Right((_, task)) => {
                    fallback = cx.update(|cx| replace_lock(lock.take(), cx));
                    task.await
                }
            }
        };
        cx.update(move |cx| {
            match result {
                Ok(Route::Ready(prepared)) => {
                    set_profile_detached(false);
                    cx.set_global(prepared);
                    boot(fallback, pass, cx);
                }
                #[cfg(any(windows, target_os = "linux"))]
                Ok(Route::Locked) => crate::locked_import::show(boot, fallback, cx),
                #[cfg(target_os = "macos")]
                Err(reason) => crate::launch_failed(reason),
                #[cfg(any(windows, target_os = "linux"))]
                Err(_) => crate::profile_failed(),
            }
            if let Some(main) = lock {
                let _ = main.update(cx, |_, window, _| window.remove_window());
            }
        });
    }).detach();
}

fn replace_lock(lock: Option<AnyWindowHandle>, cx: &mut App) -> Option<crate::MainWindow> {
    let (main, shell) = crate::open_main_window(crate::init_appearance(cx), false, cx).ok()?;
    // There is no tray owner yet. Closing this window must stop startup too.
    let _ = main.update(cx, |_, window, cx| {
        window.on_window_should_close(cx, |_, cx| { cx.quit(); true });
    });
    if let Some(lock) = lock {
        let _ = lock.update(cx, |_, window, _| window.remove_window());
    }
    Some((main, shell))
}

#[cfg(all(test, target_os = "macos"))]
#[::core::prelude::v1::test]
fn first_launch_reads_electron_hosts_and_reopens_after_completed_update() {
    use base64::Engine;
    use std::{env, fs, process::Command};

    // The installed stores are process-wide. Each launch uses a fresh process
    // with an isolated home and a real Electron BrowserWindow storage fixture.
    const CHILD: &str = "NETCATTY_TEST_ELECTRON_HOME";
    if let Some(home) = env::var_os(CHILD) {
        let base = std::path::PathBuf::from(home).join("Library/Application Support");
        assert_eq!(dirs::data_dir().unwrap(), base);
        set_profile_detached(true);
        let Ok(Route::Ready(Prepared(Some((vault, _))))) = probe_profile(check) else {
            panic!("first profile read must succeed");
        };
        assert!(vault.shares_desktop());
        let payload = &vault.snapshot().payload;
        assert_eq!(payload.hosts[0].label, "旧版测试机");
        assert_eq!(payload.hosts[0].extras["extraFixture"], "future-field");
        assert_eq!(payload.custom_groups, ["旧版分组"]);
        return;
    }

    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    let base = home.join("Library/Application Support");
    let db = base.join("netcatty/Local Storage/leveldb");
    fs::create_dir_all(&db).unwrap();
    let files: std::collections::BTreeMap<String, String> =
        serde_json::from_str(include_str!("runtime/electron/fixture.json")).unwrap();
    for (name, encoded) in files {
        fs::write(db.join(name), base64::engine::general_purpose::STANDARD.decode(encoded).unwrap()).unwrap();
    }
    let launch = || {
        let output = Command::new(env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
            .env(CHILD, &home)
            .env("HOME", &home)
            .env("CFFIXED_USER_HOME", &home)
            .output().unwrap();
        assert!(output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "{}", String::from_utf8_lossy(&output.stderr));
    };
    launch();
    let state = base.join(".netcatty-upgrade");
    fs::create_dir_all(state.join("healthy")).unwrap();
    fs::write(state.join("handoff"), "previous installation").unwrap();
    fs::write(state.join(".netcatty-signed-build"), "previous receipt").unwrap();
    launch();
    assert_eq!(fs::read_to_string(state.join(".netcatty-signed-build")).unwrap(), "previous receipt");
}

#[cfg(all(test, target_os = "macos"))]
#[::core::prelude::v1::test]
#[ignore = "requires disposable Electron with mock keychain"]
fn upgrade_reads_preferences_without_an_existing_vault() {
    use std::{env, fs, process::Command};
    const CHILD: &str = "NETCATTY_TEST_SETTINGS_HOME";
    if let Some(home) = env::var_os(CHILD) {
        assert_eq!(dirs::data_dir().unwrap(), std::path::PathBuf::from(home).join("Library/Application Support"));
        crate::upgrade_startup::begin(|| Ok(()), || Ok(true)).unwrap();
        let Prepared(Some((vault, settings))) = open_profile().unwrap() else { panic!("missing profile") };
        assert!(!vault.shares_desktop());
        assert_eq!(settings.settings().theme, "dark");
        assert_eq!(settings.settings().ui_language, "ar");
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    let profile = tempfile::tempdir().unwrap();
    fs::write(profile.path().join("fixture-only"), "Netcatty").unwrap();
    crate::runtime::vault_runtime::desktop_tests::run(profile.path(), "seed-preferences-only", 0);
    let base = home.join("Library/Application Support");
    fs::create_dir_all(&base).unwrap();
    fs::rename(profile.path(), base.join("netcatty")).unwrap();
    let output = Command::new(env::current_exe().unwrap())
        .args(["--ignored", "--exact", std::thread::current().name().unwrap(), "--nocapture"])
        .env(CHILD, &home)
        .env("HOME", &home)
        .env("CFFIXED_USER_HOME", &home)
        .output().unwrap();
    assert!(output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
        "{}", String::from_utf8_lossy(&output.stderr));
}
