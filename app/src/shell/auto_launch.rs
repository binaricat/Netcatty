//! OS auto-launch registration and `--hidden` cold-start helper (`SET-05`).

use std::ffi::OsStr;
#[cfg(any(test, target_os = "linux"))]
use std::path::{Path, PathBuf};

#[cfg(any(test, target_os = "linux"))]
const DESKTOP_FILENAME: &str = "netcatty.desktop";

/// Returns `true` when the process was launched with `--hidden` (e.g. from OS autostart).
pub fn started_hidden(args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> bool {
    args.into_iter().any(|a| a.as_ref() == "--hidden")
}

#[cfg(any(test, target_os = "linux"))]
/// Format an XDG `.desktop` autostart entry launching `<exe> --hidden`.
pub fn desktop_entry_content(exe: &Path) -> Result<String, String> {
    let path = exe
        .to_str()
        .ok_or_else(|| "Non-UTF-8 executable path".to_string())?;
    if !exe.is_absolute() || path.contains(['\n', '\r', '\0']) {
        return Err("Invalid executable path for auto-launch".into());
    }
    let mut quoted = String::with_capacity(path.len() + 8);
    for c in path.chars() {
        match c {
            '%' => quoted.push('%'),
            '\\' => quoted.push_str(r"\\\"),
            '"' | '`' | '$' => quoted.push_str(r"\\"),
            _ => (),
        }
        quoted.push(c);
    }
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName=Netcatty\nComment=SSH, SFTP, and Remote Desktop Client\nExec=\"{quoted}\" --hidden\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"
    ))
}

#[cfg(any(test, target_os = "linux"))]
/// Resolve the XDG autostart directory (`${XDG_CONFIG_HOME:-$HOME/.config}/autostart`).
pub fn autostart_dir_with_env(
    xdg_config_home: Option<&OsStr>,
    home: Option<&Path>,
) -> Option<PathBuf> {
    let base = xdg_config_home
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| home.map(|h| h.join(".config")))?;
    Some(base.join("autostart"))
}

#[cfg(any(test, target_os = "linux"))]
fn entry_enabled(dir: &Path, exe: &Path) -> Result<bool, String> {
    let path = dir.join(DESKTOP_FILENAME);
    let metadata = match std::fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.to_string()),
        Ok(m) => m,
    };
    if !metadata.is_file() {
        return Err("Unexpected autostart entry type".into());
    }
    let content = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    if content != desktop_entry_content(exe)? {
        return Err("A different netcatty.desktop login entry already exists".into());
    }
    Ok(true)
}

#[cfg(any(test, target_os = "linux"))]
/// Idempotently write or remove `netcatty.desktop` inside `autostart_dir`.
pub fn set_auto_launch_in_dir(
    autostart_dir: &Path,
    exe: &Path,
    enabled: bool,
) -> Result<(), String> {
    let entry_path = autostart_dir.join(DESKTOP_FILENAME);
    if entry_enabled(autostart_dir, exe)? == enabled {
        return Ok(());
    }
    if enabled {
        let content = desktop_entry_content(exe)?;
        std::fs::create_dir_all(autostart_dir).map_err(|e| e.to_string())?;
        use std::io::Write;
        let mut file = std::fs::File::create_new(&entry_path).map_err(|e| e.to_string())?;
        if let Err(e) = file.write_all(content.as_bytes()) {
            let _ = std::fs::remove_file(&entry_path);
            return Err(e.to_string());
        }
    } else {
        std::fs::remove_file(&entry_path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

const UNSUPPORTED: &str = "Login startup is unavailable for this installation";

#[cfg(target_os = "linux")]
mod linux;
#[cfg(all(target_os = "macos", not(test)))]
mod macos;
#[cfg(windows)]
mod windows;
#[cfg(all(target_os = "linux", not(test)))]
use linux as platform;
#[cfg(all(target_os = "macos", not(test)))]
use macos as platform;
#[cfg(all(windows, not(test)))]
use windows as platform;
#[cfg(any(test, not(any(windows, target_os = "linux", target_os = "macos"))))]
mod platform {
    pub(super) fn read() -> Result<Option<bool>, String> {
        Ok(None)
    }
    pub(super) fn write(_: bool) -> Result<(), String> {
        Err(super::UNSUPPORTED.into())
    }
}

#[cfg(any(test, target_os = "macos"))]
fn login_event(id: u32, marker: Option<u32>) -> bool {
    id == u32::from_be_bytes(*b"oapp") && marker == Some(u32::from_be_bytes(*b"lgit"))
}

#[cfg(any(test, target_os = "macos"))]
fn login_status(status: isize) -> Result<bool, String> {
    match status {
        0 => Ok(false),
        // SMAppServiceStatusRequiresApproval is registered, awaiting user consent.
        1 | 2 => Ok(true),
        _ => Err(format!(
            "Unknown or unavailable SMAppService status ({status})"
        )),
    }
}

#[cfg(any(test, windows))]
fn windows_command(exe: &str) -> Result<String, String> {
    if exe.is_empty() || exe.contains(['"', '\r', '\n', '\0']) {
        return Err("Invalid executable path for login startup".into());
    }
    let command = format!("\"{exe}\" --hidden");
    if command.encode_utf16().count() > 260 {
        return Err("Windows login command exceeds 260 characters".into());
    }
    Ok(command)
}

#[cfg(any(test, windows))]
fn windows_state(
    expected: &str,
    actual: Option<&str>,
    approved: Option<u32>,
) -> Result<bool, String> {
    if actual != Some(expected) {
        return Ok(false);
    }
    match approved {
        None | Some(2 | 6) => Ok(true),
        Some(3 | 7) => Ok(false),
        Some(other) => Err(format!("Unknown Windows Startup Apps status ({other})")),
    }
}

pub fn hidden_launch_requested() -> bool {
    // The existing Linux restore path can map X11 windows only.
    #[cfg(target_os = "linux")]
    if std::env::var_os("DISPLAY").is_none() || std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return false;
    }
    if started_hidden(std::env::args_os().skip(1)) {
        return true;
    }
    #[cfg(all(target_os = "macos", not(test)))]
    {
        return macos::opened_at_login();
    }
    #[cfg(any(not(target_os = "macos"), test))]
    false
}

pub fn ensure_recoverable(cx: &mut gpui_kit::App) {
    use super::tray;
    if tray::can_restore_hidden(cx) {
        return;
    }
    #[cfg(target_os = "linux")]
    {
        // Give the asynchronous StatusNotifierWatcher handshake a short grace period.
        let timer = cx
            .background_executor()
            .timer(std::time::Duration::from_millis(800));
        cx.spawn(async move |cx| {
            timer.await;
            cx.update(|cx| {
                if !tray::can_restore_hidden(cx) {
                    tray::show_main(cx);
                }
            });
        })
        .detach();
    }
    #[cfg(not(target_os = "linux"))]
    tray::show_main(cx);
}

/// None means this installation has no supported native login integration.
pub fn os_auto_launch_enabled() -> Result<Option<bool>, String> {
    platform::read()
}

/// Only called on an explicit user toggle. Failed reads must never trigger writes.
pub fn sync_os_auto_launch(enabled: bool) -> Result<(), String> {
    synchronize(enabled, platform::read, platform::write)
}

fn synchronize(
    enabled: bool,
    read: impl Fn() -> Result<Option<bool>, String>,
    write: impl FnOnce(bool) -> Result<(), String>,
) -> Result<(), String> {
    let current = read()?.ok_or_else(|| UNSUPPORTED.to_owned())?;
    if current == enabled {
        return Ok(());
    }
    write(enabled)?;
    if read()? != Some(enabled) {
        return Err("The operating system did not apply the login startup change".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set05_xdg_autostart_write_escaping_idempotence_and_removal() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = autostart_dir_with_env(Some(tmp.path().as_os_str()), None).unwrap();
        assert_eq!(dir, tmp.path().join("autostart"));

        let exe = Path::new("/opt/My Netcatty %u/netcatty-gpui");
        set_auto_launch_in_dir(&dir, exe, true).unwrap();
        let entry = dir.join(DESKTOP_FILENAME);
        assert!(entry.is_file());
        let first = std::fs::read_to_string(&entry).unwrap();
        assert!(first.contains("Exec=\"/opt/My Netcatty %%u/netcatty-gpui\" --hidden\n"));
        assert!(first.contains("X-GNOME-Autostart-enabled=true\n"));

        // Idempotent second enable
        set_auto_launch_in_dir(&dir, exe, true).unwrap();
        assert_eq!(std::fs::read_to_string(&entry).unwrap(), first);

        // Clean disable removal
        set_auto_launch_in_dir(&dir, exe, false).unwrap();
        assert!(!entry.exists());

        // Second disable is a no-op
        set_auto_launch_in_dir(&dir, exe, false).unwrap();

        std::fs::write(&entry, "foreign desktop launcher").unwrap();
        assert!(set_auto_launch_in_dir(&dir, exe, true).is_err());
        assert!(set_auto_launch_in_dir(&dir, exe, false).is_err());
        assert_eq!(
            std::fs::read_to_string(entry).unwrap(),
            "foreign desktop launcher"
        );

        // --hidden flag parsing
        assert!(started_hidden(["netcatty", "--hidden"]));
        assert!(!started_hidden(["netcatty", "--open-ssh", "ssh://host"]));
    }
    #[test]
    fn native_login_effective_state_and_cold_start_flags() {
        assert_eq!(os_auto_launch_enabled(), Ok(None));
        assert!(sync_os_auto_launch(true).is_err());
        assert!(sync_os_auto_launch(false).is_err());
        assert_eq!(login_status(0), Ok(false));
        assert_eq!(login_status(1), Ok(true));
        assert_eq!(login_status(2), Ok(true));
        assert!(login_status(3).is_err());
        let id = u32::from_be_bytes(*b"oapp");
        let marker = Some(u32::from_be_bytes(*b"lgit"));
        assert!(login_event(id, marker));
        assert!(!login_event(id, None));
        assert!(!login_event(id, Some(u32::from_be_bytes(*b"svit"))));
        assert!(!login_event(u32::from_be_bytes(*b"rapp"), marker));
        assert!(!started_hidden(["--hidden=false", " --hidden"]));
    }

    #[test]
    fn windows_startup_is_scoped_to_exact_command_and_respects_policy() {
        let exe = r"C:\Apps\Netcatty GPUI\netcatty-gpui.exe";
        let command = windows_command(exe).unwrap();
        assert_eq!(command, format!(r#""{exe}" --hidden"#));
        assert_eq!(windows_state(&command, None, None), Ok(false));
        assert_eq!(windows_state(&command, Some(exe), Some(2)), Ok(false));
        for policy in [None, Some(2), Some(6)] {
            assert_eq!(windows_state(&command, Some(&command), policy), Ok(true));
        }
        for policy in [3, 7] {
            assert_eq!(
                windows_state(&command, Some(&command), Some(policy)),
                Ok(false)
            );
        }
        assert!(windows_state(&command, Some(&command), Some(88)).is_err());
        assert!(windows_command(r#"bad" --flag"#).is_err());
        assert!(windows_command(&"a".repeat(260)).is_err());
    }

    #[test]
    fn explicit_toggle_requires_successful_readback_and_propagates_failures() {
        let state = std::cell::Cell::new(false);
        let read = || Ok(Some(state.get()));
        synchronize(true, read, |value| {
            state.set(value);
            Ok(())
        })
        .unwrap();
        synchronize(true, read, |_| panic!("already enabled")).unwrap();
        assert!(synchronize(false, read, |_| Ok(())).is_err());
        assert_eq!(
            synchronize(false, read, |_| Err("denied".into())),
            Err("denied".into())
        );
        assert_eq!(
            synchronize(false, || Err("unknown".into()), |_| panic!()),
            Err("unknown".into())
        );
        synchronize(false, read, |value| {
            state.set(value);
            Ok(())
        })
        .unwrap();
        assert!(!state.get());
    }

    #[cfg(feature = "ui-tests")]
    #[::core::prelude::v1::test]
    fn no_tray_cannot_offer_hidden_window_recovery() {
        gpui_kit::TestAppContext::single()
            .update(|cx| assert!(!super::super::tray::can_restore_hidden(cx)));
    }
}
