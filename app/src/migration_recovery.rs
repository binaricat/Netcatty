//! Keep storage out of the shell until the installed profile is authorized.
use crate::runtime::{settings_runtime::SettingsRuntime, vault_runtime::VaultRuntime};
use gpui_kit::*;
use netcatty_domain::{FileVaultStore, profile_directory::{probe_profile, set_profile_detached}};
use std::time::Duration;

pub(super) type Boot = Box<dyn FnOnce(Option<crate::MainWindow>, Option<crate::StartupUnlock>, &mut App)>;
pub(crate) struct Prepared(pub Option<(VaultRuntime, SettingsRuntime)>);
impl Global for Prepared {}

enum Route {
    Ready(Prepared),
    #[cfg(any(windows, target_os = "linux"))]
    Locked,
}

#[cfg(any(windows, target_os = "linux"))]
fn check(authorized: Option<Recheck>) -> Result<Route, netcatty_domain::DomainError> {
    // Reject a changed lock record before attaching LevelDB, even if Hello succeeded.
    if let Some(recheck) = &authorized {
        recheck()?;
    } else if FileVaultStore::desktop_password_required()? {
        return Ok(Route::Locked);
    }
    FileVaultStore::connect_installed_desktop()?;
    // The Chromium writer may have held the database while the lock changed.
    if let Some(recheck) = authorized {
        recheck()?;
    } else if FileVaultStore::desktop_password_required()? {
        return Ok(Route::Locked);
    }
    open_profile().map(Route::Ready)
}

#[cfg(target_os = "macos")]
fn check() -> Result<Route, crate::upgrade_macos::LaunchFailure> {
    use crate::upgrade_macos::{self, LaunchFailure};
    if upgrade_macos::check_application()? {
        crate::upgrade_startup::begin();
    }
    open_profile().map(Route::Ready).map_err(|error| match error {
        _ if crate::upgrade_pending() => LaunchFailure::Update,
        netcatty_domain::DomainError::InterruptedVaultApply => LaunchFailure::InterruptedRestore,
        _ => LaunchFailure::Storage,
    })
}

fn open_profile() -> Result<Prepared, netcatty_domain::DomainError> {
    #[cfg(target_os = "macos")]
    FileVaultStore::connect_installed_desktop()?;
    let settings = SettingsRuntime::open_default()?;
    let vault = VaultRuntime::open_default()?;
    Ok(Prepared(Some((vault, settings))))
}

pub(super) fn start(boot: impl FnOnce(Option<crate::MainWindow>, Option<crate::StartupUnlock>, &mut App) + 'static, hidden: bool, cx: &mut App) {
    set_profile_detached(true);
    load(Box::new(boot), None, None, None, hidden, cx);
}

type Recheck = Box<dyn Fn() -> Result<(), netcatty_domain::DomainError> + Send>;

pub(super) fn load(boot: Boot, authorized: Option<(crate::StartupUnlock, Recheck)>, previous: Option<AnyWindowHandle>, mut fallback: Option<crate::MainWindow>, hidden: bool, cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut lock = previous;
        let (unlock, recheck) = authorized.unzip();
        if fallback.is_some() && recheck.is_some() {
            if let Some(previous) = lock.take() {
                let _ = cx.update(|cx| previous.update(cx, |_, window, _| window.remove_window()));
            }
        }
        let (send, frame) = std::sync::mpsc::channel();
        let task = cx.background_executor().spawn(async move {
            // Only pass geometry to the detached shell, never the profile path or store.
            if !hidden {
                let _ = send.send(probe_profile(crate::main_window::saved_bounds));
            }
            // Stay detached until CURRENT's descriptor is back. The ordinary
            // startup check then verifies the lock and reads the database anew.
            #[cfg(target_os = "linux")]
            FileVaultStore::wait_for_desktop_manifest().await?;
            #[cfg(any(windows, target_os = "linux"))]
            return probe_profile(|| check(recheck));
            #[cfg(target_os = "macos")]
            probe_profile(check)
        });
        let result = if hidden || fallback.is_some() { task.await } else {
            use futures::future::{select, Either};
            let timer = cx.background_executor().timer(Duration::from_millis(450));
            match select(task, timer).await {
                Either::Left((route, _)) => route,
                Either::Right((_, task)) => {
                    if let Ok(saved) = frame.try_recv() {
                        fallback = cx.update(|cx| {
                            if let Some(bounds) = saved { cx.set_global(bounds); }
                            replace_lock(lock.take(), cx)
                        });
                    }
                    task.await
                }
            }
        };
        cx.update(move |cx| {
            match result {
                Ok(Route::Ready(prepared)) => {
                    set_profile_detached(false);
                    cx.set_global(prepared);
                    boot(fallback, unlock, cx);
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
fn first_launch_reads_original_hosts_without_consuming_update_markers() {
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
    use std::os::unix::fs::MetadataExt;
    let root = base.join("netcatty");
    let original = root.metadata().unwrap().ino();
    launch();
    let state = base.join(".netcatty-upgrade");
    assert!(!state.exists());
    assert!(!base.join(".netcatty-signed-build").exists());
    fs::create_dir_all(state.join("prepared/netcatty")).unwrap();
    fs::create_dir_all(state.join("prepared/netcatty-gpui")).unwrap();
    for phase in ["prepared", "pending", "failed", "committing", "healthy"] {
        if phase != "prepared" {
            fs::rename(state.join("prepared"), state.join(phase)).unwrap();
        }
        launch();
        assert_eq!(root.metadata().unwrap().ino(), original);
        assert!(!base.join("netcatty-gpui").exists());
        if phase != "prepared" {
            fs::rename(state.join(phase), state.join("prepared")).unwrap();
        }
    }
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
        let Prepared(Some((vault, settings))) = open_profile().unwrap() else { panic!("missing profile") };
        assert!(vault.shares_desktop());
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
