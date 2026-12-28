//! Netcatty native desktop application.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_icon;
mod assets;
mod chrome;
mod external_editor;
#[cfg(any(windows, test))]
mod explorer;
#[cfg(target_os = "linux")]
mod linux_prompt;
#[cfg(all(target_os = "linux", not(feature = "ui-tests")))]
mod locked_import;
#[cfg(target_os = "linux")]
mod linux_ssh;
#[cfg(target_os = "macos")]
mod mac_fonts;
#[cfg(all(target_os = "macos", any(test, not(feature = "ui-tests"))))]
mod mac_vault_choice;
mod main_window;
mod model;
mod runtime;
mod shell;
mod theme;
mod tokio_bridge;
mod ui_bridge;
#[cfg(windows)]
mod windows_cli_console;
#[cfg(all(target_os = "macos", not(all(test, feature = "ui-tests"))))]
mod upgrade_macos;
mod upgrade_startup;

fn upgrade_pending() -> bool {
    upgrade_startup::pending()
}

#[cfg(all(windows, not(feature = "ui-tests")))]
fn upgrade_failed() -> ! {
    rfd::MessageDialog::new().set_title("Netcatty")
        .set_description("Close both apps and retry. If import still fails, keep the entire netcatty-gpui folder including hidden files. Do not delete the receipt. Open the previous version with the original profile. If you added data in this version, recover it separately before retrying in a fresh folder.\n请关闭两个版本后重试。若仍失败，请完整保留 netcatty-gpui 目录（含隐藏文件），不要删除恢复标记。可用原版本打开原资料；如当前版本有新增数据，请先单独恢复，再用空目录重试。")
        .set_level(rfd::MessageLevel::Error).show();
    std::process::exit(1)
}

#[cfg(all(target_os = "linux", not(feature = "ui-tests")))]
fn upgrade_failed() -> ! {
    eprintln!("{}", linux_prompt::UPGRADE_FAILED_MESSAGE);
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe)
            .arg("--linux-upgrade-failed")
            .status();
    }
    std::process::exit(1)
}

#[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
fn upgrade_failed() -> ! { std::process::exit(1) }

#[cfg(all(target_os = "macos", not(feature = "ui-tests")))]
fn launch_failed(reason: upgrade_macos::LaunchFailure) -> ! {
    use upgrade_macos::LaunchFailure;
    let message = match reason {
        LaunchFailure::Startup =>
            "Netcatty could not check the app or its local files. Check that you can access the app and save files in Application Support, then try again.\n\nNetcatty 无法检查应用或本地文件。请确认你能访问应用并在「应用程序支持」文件夹中保存文件，然后重试。",
        LaunchFailure::UnverifiedBuild =>
            "Netcatty could not verify this copy as an official release. Please use an official download. For local testing, use the development launcher.\n\n无法确认这份 Netcatty 来自官方。请使用官方下载的版本。本地测试请通过开发启动器运行。",
        LaunchFailure::ExistingProfiles =>
            "Netcatty found existing data and stopped before opening it. Open the version you used previously. To upgrade, use Check for Updates in that version.\n\n检测到已有的 Netcatty 资料，本次启动已停止，未打开这些资料。请打开之前使用的版本。如需升级，请在原版本中选择「检查更新」。",
        LaunchFailure::BuildMismatch =>
            "Netcatty could not match this copy to the one previously verified on this Mac. Keep your data folders and open the original copy.\n\n无法确认这份 Netcatty 与本机之前验证过的版本一致。请保留资料文件夹，并打开原来的应用。",
        LaunchFailure::Update => upgrade_failed(),
    };
    show_startup_error(message)
}

#[cfg(all(target_os = "macos", not(feature = "ui-tests")))]
fn show_startup_error(message: &str) -> ! {
    rfd::MessageDialog::new().set_title("Netcatty")
        .set_description(message)
        .set_level(rfd::MessageLevel::Error).show();
    std::process::exit(1)
}

#[cfg(all(target_os = "macos", not(feature = "ui-tests")))]
fn upgrade_failed() -> ! {
    show_startup_error("Netcatty could not complete the update. Quit Netcatty and use the saved recovery launcher before retrying. If the updater was interrupted before a recovery launcher was created, or the app was manually replaced, keep both profile folders and all hidden recovery files. Obtain the exact previous signed version from an official source (Electron 1.2.4 if that was your previous version). Do not downgrade a healthy GPUI installation or delete the transaction directory.\n更新未完成，请退出 Netcatty 并使用已保存的恢复启动器后再重试。若更新在创建恢复启动器前中断，或手动覆盖了程序，请保留两个资料目录及所有隐藏恢复文件，从官方渠道获取原签名版本（若此前为 Electron 1.2.4，请获取 1.2.4）。勿降级已健康安装的 GPUI，也勿删除更新事务目录。")
}

use gpui_kit::*;
#[allow(unused_imports)]
use {netcatty_domain as _, netcatty_terminal as _, netcatty_transport as _, netcatty_ui as _};

use crate::assets::{AppAssets, register_startup_fonts};
use crate::shell::{NetcattyShell, bind_global_keybindings};
use crate::theme::init_appearance;
use crate::tokio_bridge::TokioRuntime;
use crate::ui_bridge::{ResizeLayoutGlobal, UiInputRegistry};

const WINDOW_TITLE: &str = "Netcatty";

/// Return freed heap pages from glibc `ptmalloc2` arenas back to the OS on Linux.
pub(crate) fn trim_allocator_heap() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        extern "C" {
            fn malloc_trim(pad: usize) -> std::ffi::c_int;
        }
        let _ = malloc_trim(0);
    }
}

/// Return unused pages once GPUI has dropped closed views and windows.
pub(crate) fn schedule_allocator_trim(cx: &App) {
    trim_allocator_heap();
    #[cfg(target_os = "macos")]
    {
        // Coalesce simultaneous pane closes, and never scan malloc zones on
        // the event loop. A null zone and zero goal request best-effort relief.
        use std::sync::atomic::{AtomicBool, Ordering};
        static SCHEDULED: AtomicBool = AtomicBool::new(false);
        if !SCHEDULED.swap(true, Ordering::Relaxed) {
            let timer = cx.background_executor().timer(std::time::Duration::from_millis(750));
            cx.background_executor().spawn(async move {
                timer.await;
                SCHEDULED.store(false, Ordering::Relaxed);
                unsafe extern "C" {
                    fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
                }
                // SAFETY: macOS explicitly supports NULL to examine all zones.
                unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0); }
            }).detach();
        }
    }
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        let timer = cx.background_executor().timer(std::time::Duration::from_millis(150));
        cx.background_executor()
            .spawn(async move {
                timer.await;
                trim_allocator_heap();
            })
            .detach();
    }
}

/// Tune Linux glibc `ptmalloc2` before worker threads spawn:
/// - cap arenas to 2 (prevents 8*N_CPU per-thread dirty arena bloat)
/// - fix M_MMAP_THRESHOLD to 128 KiB so large transient buffers (`scrollback`,
///   renderbuffers, settings windows) are `munmap`ped back to the OS immediately
/// - fix M_TRIM_THRESHOLD to 128 KiB so the main arena trims promptly
pub(crate) fn configure_linux_allocator() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        extern "C" {
            fn mallopt(param: std::ffi::c_int, value: std::ffi::c_int) -> std::ffi::c_int;
        }
        const M_TRIM_THRESHOLD: std::ffi::c_int = -1;
        const M_MMAP_THRESHOLD: std::ffi::c_int = -3;
        const M_ARENA_MAX: std::ffi::c_int = -8;
        let _ = mallopt(M_ARENA_MAX, 2);
        let _ = mallopt(M_TRIM_THRESHOLD, 128 * 1024);
        let _ = mallopt(M_MMAP_THRESHOLD, 128 * 1024);
    }
}

/// Official macOS traffic-light origin matching `electron/bridges/windowManager/mainWindow.cjs:504`
/// (`trafficLightPosition: { x: 12, y: 12 }`). In GPUI's macOS backend, `y = 12` centers the
/// ~12pt traffic lights vertically inside the 36px (`h-9`) top tab bar (`12 + 12 + 12 = 36`).
pub fn macos_traffic_light_position() -> Option<Point<Pixels>> {
    cfg!(target_os = "macos").then(|| point(px(12.0), px(12.0)))
}

#[cfg(all(feature = "native-successor-lab", any(feature = "ui-tests", not(target_os = "macos"))))]
compile_error!("native-successor-lab requires macOS with the normal production startup gate");

fn main() {
    #[cfg(windows)]
    windows_cli_console::attach_for_cli();
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--native-successor-lab")) {
        #[cfg(all(target_os = "macos", feature = "native-successor-lab"))]
        {
            if let Err(error) = runtime::app_update::native_lab::initialize() {
                eprintln!("Private native successor lab refused: {error}");
                std::process::exit(2);
            }
        }
        #[cfg(not(all(target_os = "macos", feature = "native-successor-lab")))]
        {
            eprintln!("Private native successor lab is unavailable in this build");
            std::process::exit(2);
        }
    }

    #[cfg(all(target_os = "macos", feature = "native-successor-lab"))]
    if !runtime::app_update::native_lab::active()
        && std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new("--check-bundled-assets"))
    {
        eprintln!("Private lab build requires explicit --native-successor-lab");
        std::process::exit(2);
    }
    #[cfg(any(windows, target_os = "linux"))]
    if std::env::args_os().skip(1).any(|arg| arg == "--preview-electron") {
        if std::env::args_os().len() != 2 {
            eprintln!("Use --preview-electron alone. No profile was opened.");
            std::process::exit(2);
        }
        println!("Read only the current saved profile's Local Storage counts? [y/N]");
        let mut answer = String::new();
        if std::io::stdin().read_line(&mut answer).is_err() || !answer.trim().eq_ignore_ascii_case("y") {
            println!("Cancelled. No profile was opened.");
            return;
        }
        match netcatty_domain::FileVaultStore::preview_desktop_counts() {
            Ok(Some([hosts, notes, snippets])) => {
                println!("Local Storage: hosts: {hosts}, notes: {notes}, snippets: {snippets}. Counts do not guarantee recovery.");
                println!("Keep both profiles. For hosts, export CSV without credentials from the previous app, then choose Import > CSV in the native vault.");
                println!("For a listed backup, review Settings > Sync > Local Backup History. Restore can replace current data.");
            }
            Ok(None) => println!("No Local Storage database in the selected profile. Other profiles and backups were not scanned."),
            Err(_) => {
                eprintln!("Cannot safely preview. Close the previous app, check the profile lock and finish any pending restore before retrying. Keep both profiles.");
                std::process::exit(1);
            }
        }
        return;
    }
    #[cfg(target_os = "linux")]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--export-electron-vault")) {
        if std::env::args_os().len() == 2 {
            if let Ok(path) = runtime::vault_runtime::VaultRuntime::export_electron_vault() {
                println!("Vault only. Keep both original profiles. Open the previous version with --user-data-dir=\"{}\"", path.display());
                return;
            }
        }
        eprintln!("Vault export not confirmed. Keep both profiles. Close both apps, unlock Netcatty and the original keyring, and check for unsupported data or an existing ~/Netcatty-Electron-Export. Nothing will be overwritten.");
        std::process::exit(1);
    }
    #[cfg(all(target_os = "linux", not(feature = "ui-tests")))]
    if let Some(mode) = std::env::args_os().nth(1).and_then(|v| v.into_string().ok()) {
        if mode == "--linux-upgrade-failed" && std::env::args_os().len() == 2 {
            configure_linux_allocator();
            gpui_kit::application().with_assets(AppAssets).run(|cx| {
                gpui_kit::init(cx);
                linux_prompt::init(cx);
                linux_prompt::import_failed(linux_prompt::UPGRADE_FAILED_MESSAGE, cx);
            });
            std::process::exit(1);
        }
        if mode == "--linux-confirm-forwards" && std::env::args_os().len() == 3 {
            let count = std::env::args().nth(2).and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
            if count == 0 {
                std::process::exit(2);
            }
            configure_linux_allocator();
            gpui_kit::application().with_assets(AppAssets).run(move |cx| {
                gpui_kit::init(cx);
                linux_prompt::init(cx);
                linux_prompt::confirm_forwards(count, cx);
            });
            std::process::exit(2);
        }
    }
    #[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--upgrade-window-probe")) {
        return upgrade_startup::probe::run();
    }
    #[cfg(windows)]
    if let Some(code) = netcatty_transport::ssh::fido::run_fido_helper() {
        std::process::exit(code);
    }
    // libmalloc has already consumed the launch setting. Don't pass it to
    // local shells, terminal commands, or external editors.
    #[cfg(target_os = "macos")]
    if std::env::var_os("MallocLargeCache").as_deref() == Some(std::ffi::OsStr::new("0")) {
        // SAFETY: this is the first action in main, before starting any workers.
        unsafe { std::env::remove_var("MallocLargeCache") };
    }
    configure_linux_allocator();
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--check-bundled-assets")) {
        #[cfg(target_os = "macos")]
        if std::env::current_exe().ok().is_some_and(|path| {
            path.parent().is_some_and(|dir| dir.ends_with("Contents/MacOS"))
        }) && !netcatty_transport::remote_desktop::legacy_tls::is_available() {
            eprintln!("Netcatty missing packaged RDP TLS runtime");
            std::process::exit(1);
        }
        match assets::check_bundled_assets() {
            Ok(count) => println!("Verified {count} embedded interface assets"),
            Err(error) => {
                eprintln!("Netcatty resource check failed: {error}");
                std::process::exit(1);
            }
        }
        return;
    }
    #[cfg(windows)]
    if let Some(code)=netcatty_transport::run_et_helper(){std::process::exit(code); }
    if let Some(code) = netcatty_transport::ssh::try_run_ssh_bridge_proxy() {
        std::process::exit(code);
    }
    netcatty_transport::init_tls_crypto_provider();
    if let Some(mode) = std::env::args_os().nth(1).and_then(|v|v.into_string().ok())
        .filter(|v| matches!(v.as_str(), "--tool-cli" | "--mcp-stdio"))
    {
        let args = std::env::args().skip(2).collect::<Vec<_>>();
        if let Err(error) = netcatty_transport::external_mcp_loopback::cli::run(mode == "--mcp-stdio", &args) {
            eprintln!("{}",serde_json::json!({"ok":false,"error":error}));
            std::process::exit(1);
        }
        return;
    }
    #[cfg(windows)]
    let explorer = explorer::start();
    #[cfg(all(target_os = "macos", not(feature = "ui-tests")))]
    upgrade_startup::begin_or_exit(
        || {
            upgrade_macos::recover_before_open().unwrap_or_else(|reason| launch_failed(reason));
            Ok(())
        },
        upgrade_macos::is_pending,
        upgrade_failed,
    );
    #[cfg(all(target_os = "macos", not(feature = "ui-tests")))]
    runtime::app_update::register_installer(|path, version, sha256| {
        let prepared = upgrade_macos::install::prepare(path, version, sha256)?;
        Ok(Box::new(move || prepared.authorize()))
    });
    crate::runtime::crash_logs::install_panic_hook(
        crate::runtime::crash_logs::default_crash_logs_dir(),
    );
    #[cfg(windows)]
    std::thread::spawn(netcatty_transport::local_pty::discover_local_shells);
    #[cfg(target_os = "linux")]
    let inbox = match linux_ssh::start() {
        Ok(inbox) => inbox,
        Err(error) => {
            eprintln!("SSH link delivery unavailable: {error}");
            if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--open-ssh")) {
                std::process::exit(1);
            }
            None
        }
    };
    let application = gpui_kit::application().with_assets(AppAssets);
    // Subscribe before run so opening a URL while the app is starting is also delivered.
    #[cfg(target_os = "macos")]
    let native_links = {
        let (send, receive) = async_channel::unbounded();
        application.on_open_urls(move |urls| {
            for url in netcatty_domain::deep_link::collect_scheme_deep_links(urls) {
                let _ = send.try_send(url);
            }
        });
        Some(receive)
    };
    // On macOS the native delegate also handles Dock clicks with visible auxiliary windows.
    #[cfg(not(target_os = "macos"))]
    application.on_reopen(crate::shell::tray::show_main);
    application.run(move |cx| {
            // The login Apple Event is available during didFinishLaunching.
            let start_hidden = crate::shell::auto_launch::hidden_launch_requested();
            gpui_kit::init(cx);
            #[cfg(target_os = "linux")]
            linux_prompt::init(cx);
            #[cfg(any(windows, target_os = "linux"))]
            crate::app_icon::track_new_windows(cx);
            netcatty_ui::init_markdown_editor(cx);
            UiInputRegistry::init(cx);
            ResizeLayoutGlobal::init(cx);
            bind_global_keybindings(cx);
            crate::chrome::settings::bind_settings_keybindings(cx);
            TokioRuntime::init(cx);
            #[cfg(target_os = "macos")]
            cx.set_global(assets::MacFallbackFonts::default());
            register_startup_fonts(cx);

            #[cfg(all(target_os = "macos", not(feature = "ui-tests")))]
            if let Err(message) = open_desktop_profile() {
                rfd::MessageDialog::new().set_title("Netcatty")
                    .set_description(message)
                    .set_level(rfd::MessageLevel::Error).show();
                std::process::exit(1);
            }
            #[cfg(all(target_os = "linux", not(feature = "ui-tests")))]
            match netcatty_domain::FileVaultStore::default_isolated().and_then(|s| s.locked_import_required()) {
                Ok(true) => return locked_import::show(cx),
                Err(_) => return linux_prompt::import_failed("Cannot verify the original lock. System unlock and unknown lock formats are unsupported. Keep both profiles and reopen the previous version.", cx),
                Ok(false) => (),
            }
            #[cfg(all(any(target_os = "linux", windows), not(feature = "ui-tests")))]
            if let Err(error) = crate::runtime::vault_runtime::VaultRuntime::import_desktop_snapshot(confirm_forward_start) {
                let message = if matches!(error, netcatty_domain::DomainError::UnsupportedTotpPrompt) {
                    UNSUPPORTED_TOTP_MESSAGE
                } else if matches!(error, netcatty_domain::DomainError::InterruptedVaultApply) {
                    INTERRUPTED_RESTORE
                } else if cfg!(target_os = "linux") && matches!(error, netcatty_domain::DomainError::SecretStore(_)) {
                    "Netcatty could not safely access credentials. Your original profile is unchanged.\n\nShared Chromium entry in KWallet: unlocking cannot enable import. Keep the profile and wallet. Close this window and use the previous version under the same account.\n\nNetcatty-only Secret Service entry: quit the previous app, unlock the original keyring, allow access and saving, then restart Netcatty.\n\n无法安全访问凭据，原资料未修改。\n\n若使用 KWallet 共享 Chromium 条目，解锁也无法导入。请保留原资料和钱包，关闭此窗口，用原账户继续使用原版本。\n\n若使用 Netcatty 专属 Secret Service 条目，请退出原版本，解锁原密钥环并允许读写，再重启当前版本。"
                } else {
                    "Netcatty could not import the complete profile. It may be locked, in use or contain unsupported records. The original profile is unchanged. Close the other app and restart to retry.\n无法完整导入 Netcatty 资料。资料可能已锁定、正在使用或包含不支持的记录。原资料未修改。请关闭其他版本后重启重试。"
                };
                #[cfg(target_os = "linux")]
                return linux_prompt::import_failed(message, cx);
                #[cfg(windows)]
                {
                    rfd::MessageDialog::new().set_title("Netcatty")
                        .set_description(message)
                        .set_level(rfd::MessageLevel::Warning).show();
                    std::process::exit(1);
                }
            }
            #[cfg(all(any(windows, target_os = "linux"), not(feature = "ui-tests")))]
            upgrade_startup::begin_or_exit(
                || Ok(()),
                || netcatty_domain::FileVaultStore::default_isolated()
                    .and_then(|store| store.desktop_import_pending()).map_err(|e| e.to_string()),
                upgrade_failed,
            );
            #[cfg(windows)]
            if let Some(launch) = &explorer { launch.init(cx); }
            let appearance = init_appearance(cx);
            let (main, shell) = open_main_window(appearance, start_hidden, cx)
                .unwrap_or_else(|_| {
                    #[cfg(all(any(target_os = "macos", windows, target_os = "linux"), not(feature = "ui-tests")))]
                    if upgrade_pending() { upgrade_failed(); }
                    panic!("Failed to open Netcatty window")
                });
            #[cfg(all(any(target_os = "macos", windows, target_os = "linux"), not(feature = "ui-tests")))]
            if upgrade_pending() {
                main.update(cx, |_, window, cx| {
                    shell.update(cx, |shell, cx| shell.finish_upgrade(window, cx));
                }).unwrap_or_else(|_| upgrade_failed());
            }
            #[cfg(target_os = "linux")]
            let native_links = inbox.map(|inbox| inbox.receive());
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            let startup_request = native_links.as_ref().is_some_and(|queue| !queue.is_empty());
            #[cfg(windows)]
            let startup_request = explorer.as_ref().is_some_and(|launch| launch.has_startup_requests());
            #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
            let startup_request = false;
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            if let Some(links) = native_links {
                let owner = shell.downgrade();
                cx.spawn(async move |cx| {
                    while let Ok(url) = links.recv().await {
                        cx.update(crate::shell::tray::show_main);
                        if owner.update(cx, |shell, cx| shell.enqueue_ssh_link(url, cx)).is_err() {
                            break;
                        }
                    }
                }).detach();
            }
            #[cfg(windows)]
            if let Some(launch) = explorer { launch.listen(&shell, cx); }
            NetcattyShell::schedule_startup_landing(&shell, startup_request, cx);
            crate::shell::tray::install(main, shell, cx);
            if start_hidden {
                crate::shell::auto_launch::ensure_recoverable(cx);
            }
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            {
                let timer = cx.background_executor().timer(std::time::Duration::from_millis(350));
                cx.background_executor()
                    .spawn(async move {
                        timer.await;
                        trim_allocator_heap();
                    })
                    .detach();
            }
        });
}

// Reopen uses the same window, storage, session restore and startup lock as a cold
// start. Process-wide services (tray, hotkeys, runtime) are installed only once.
fn open_main_window(
    appearance: Entity<theme::AppearanceStore>,
    start_hidden: bool,
    cx: &mut App,
) -> anyhow::Result<(AnyWindowHandle, Entity<NetcattyShell>)> {
    let window_background = appearance.read(cx).window_background_appearance();

    let (mut options, startup) = main_window::options(window_background, cx);
    if start_hidden {
        options.show = false;
        options.focus = false;
    }
    gpui_kit::open_window(options, cx, |window, cx| {
        #[cfg(windows)]
        {
            main_window::fit_outer_frame(window, startup.get_bounds());
            if matches!(startup, WindowBounds::Maximized(_)) {
                window.zoom_window();
            }
            // The synchronous WM_SIZE arrives before GPUI registers this window.
            window.bounds_changed(cx);
        }
        cx.new(|cx| {
            main_window::track(startup, window, cx);
            NetcattyShell::new(appearance, window, cx)
        })
    })
}

fn shell_window_options(title: &str, bounds: WindowBounds, minimum: Size<Pixels>, window_background: WindowBackgroundAppearance) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(bounds),
        titlebar: Some(TitlebarOptions {
            title: Some(title.to_owned().into()),
            appears_transparent: true,
            traffic_light_position: macos_traffic_light_position(),
        }),
        window_background,
        window_decorations: Some(WindowDecorations::Client),
        app_owns_titlebar_drag: true,
        window_min_size: Some(minimum),
        ..WindowOptions::default()
    }
}

#[cfg(not(feature = "ui-tests"))]
const INTERRUPTED_RESTORE: &str = "The last restore was interrupted. Open the previous version, go to Settings → Sync & Cloud → Restore and apply a protective backup. Quit the previous version before retrying.\n上次恢复中断，资料可能不完整。请在原版本的设置 → 同步与云 → 恢复中应用保护备份，退出原版本后重试。";

#[cfg(all(any(target_os = "linux", windows), not(feature = "ui-tests")))]
const UNSUPPORTED_TOTP_MESSAGE: &str = "This version does not support the TOTP prompt rule. Edit it in the previous version and retry. Your original profile is unchanged.\n此版本不支持该 TOTP 提示规则，请在原版本中修改后重试。原资料未更改。";

#[cfg(all(target_os = "macos", not(feature = "ui-tests")))]
fn open_desktop_profile() -> Result<(), &'static str> {
    use netcatty_domain::{DomainError, FileVaultStore};
    FileVaultStore::connect_installed_desktop(mac_vault_choice::choose_shared).map_err(|error| match error {
        DomainError::MissingDesktopProfile => mac_vault_choice::MISSING,
        DomainError::InterruptedVaultApply => INTERRUPTED_RESTORE,
        DomainError::SecretStore(_) =>
            "Could not open saved credentials. Check Netcatty’s Keychain access.\n无法读取已保存的凭据，请检查 Netcatty 的钥匙串授权。",
        _ =>
            "Could not read the Netcatty profile. If another copy is running, quit it and try again.\n无法读取 Netcatty 本地数据。如果另一个版本正在运行，请先退出再重试。",
    })?;
    if upgrade_pending() {
        let native_successor = upgrade_macos::native_successor()
            .unwrap_or_else(|_| upgrade_failed());
        if FileVaultStore::validate_desktop_upgrade(native_successor).is_err() {
            eprintln!("Upgrade profile validation failed; preserve the protected generation.");
            upgrade_failed();
        }
    }
    crate::runtime::settings_runtime::SettingsRuntime::open_default()
        .map(|_| ())
        .map_err(|_| "Could not read Netcatty settings or app lock.\n无法读取 Netcatty 设置或应用锁配置。")
}

#[cfg(all(target_os = "linux", not(feature = "ui-tests")))]
fn confirm_forward_start(count: usize) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    std::process::Command::new(exe)
        .args(["--linux-confirm-forwards", &count.to_string()])
        .status()
        .is_ok_and(|status| status.code() == Some(0))
}

#[cfg(all(windows, not(feature = "ui-tests")))]
fn confirm_forward_start(count: usize) -> bool {
    let message = format!(
        "Start {count} imported port forwarding rules now and on future launches? They can open SSH connections and listen on network interfaces. Choose No to save the rules with auto-start off.\n是否立即启动并在以后启动时自动运行导入的 {count} 条端口转发规则？这些规则可能连接 SSH 服务器并监听网络端口。选择“否”会保留规则并关闭自动启动。"
    );
    rfd::MessageDialog::new()
        .set_title("Netcatty")
        .set_description(message)
        .set_buttons(rfd::MessageButtons::YesNo)
        .set_level(rfd::MessageLevel::Warning)
        .show() == rfd::MessageDialogResult::Yes
}
