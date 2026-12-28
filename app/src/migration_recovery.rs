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
    #[cfg(target_os = "macos")]
    Untrusted(crate::upgrade_macos::LaunchFailure),
}

fn check() -> Option<Route> {
    #[cfg(any(windows, target_os = "linux"))]
    {
        let store = FileVaultStore::default_isolated().ok()?;
        if store.locked_import_required().ok()? { return Some(Route::Locked); }
        // Import is not consent to open network listeners.
        VaultRuntime::import_desktop_snapshot(|_| false).ok()?;
        crate::upgrade_startup::begin(|| Ok(()), || {
            store.desktop_import_pending().map_err(|e| e.to_string())
        }).ok()?;
    }
    #[cfg(target_os = "macos")]
    {
        use crate::upgrade_macos::{self, LaunchFailure};
        match upgrade_macos::recover_before_open() {
            Ok(()) => (),
            Err(LaunchFailure::Startup | LaunchFailure::Update | LaunchFailure::ExistingProfiles) => return None,
            Err(reason) => return Some(Route::Untrusted(reason)),
        }
        crate::upgrade_startup::begin(|| Ok(()), upgrade_macos::is_pending).ok()?;
        FileVaultStore::connect_installed_desktop(|| false).ok()?;
        if crate::upgrade_pending() {
            FileVaultStore::validate_desktop_upgrade(upgrade_macos::native_successor().ok()?).ok()?;
        }
    }
    let mut settings = SettingsRuntime::open_default().ok()?;
    let mut vault = VaultRuntime::open_default().ok()?;
    if crate::upgrade_pending() {
        settings.adopt_history_selections(vault.snapshot()).ok()?;
        #[cfg(target_os = "macos")]
        if !vault.shares_desktop() {
            if !crate::upgrade_macos::native_successor().ok()? { return None; }
            vault.cloud_payload().ok()?;
        }
    }
    if !FileVaultStore::desktop_import_incomplete(vault.root_dir()) {
        let _ = vault.ensure_app_version_backup(env!("CARGO_PKG_VERSION"));
    }
    Some(Route::Ready(Prepared(Some((vault, settings)))))
}

pub(super) fn start(boot: impl FnOnce(Option<crate::MainWindow>, Option<Zeroizing<String>>, &mut App) + 'static, cx: &mut App) {
    set_profile_detached(true);
    retry(Box::new(boot), None, None, None, cx);
}

pub(super) fn retry(boot: Boot, pass: Option<Zeroizing<String>>, previous: Option<AnyWindowHandle>, mut fallback: Option<crate::MainWindow>, cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut lock = previous;
        loop {
            let task = cx.background_executor().spawn(async { probe_profile(check) });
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
            if let Some(route) = result {
                cx.update(move |cx| {
                    match route {
                        Route::Ready(prepared) => {
                            set_profile_detached(false);
                            cx.set_global(prepared);
                            boot(fallback, pass, cx);
                        }
                        #[cfg(any(windows, target_os = "linux"))]
                        Route::Locked => crate::locked_import::show(boot, fallback, cx),
                        #[cfg(target_os = "macos")]
                        Route::Untrusted(reason) => crate::launch_failed(reason),
                    }
                    if let Some(main) = lock {
                        let _ = main.update(cx, |_, window, _| window.remove_window());
                    }
                });
                break;
            }
            if fallback.is_none() { fallback = cx.update(|cx| replace_lock(lock.take(), cx)); }
            cx.background_executor().timer(Duration::from_secs(5)).await;
        }
    }).detach();
}

fn replace_lock(lock: Option<AnyWindowHandle>, cx: &mut App) -> Option<crate::MainWindow> {
    let (main, shell) = crate::open_main_window(crate::init_appearance(cx), false, cx).ok()?;
    // There is no tray owner yet. Closing this window must stop the retry too.
    let _ = main.update(cx, |_, window, cx| {
        window.on_window_should_close(cx, |_, cx| { cx.quit(); true });
    });
    if let Some(lock) = lock {
        let _ = lock.update(cx, |_, window, _| window.remove_window());
    }
    Some((main, shell))
}
