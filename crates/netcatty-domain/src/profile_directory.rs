//! Resolve the installed application's profile once, before any store opens.
use std::path::Path;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

static DETACHED: AtomicBool = AtomicBool::new(false);
thread_local! { static PROBING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

pub fn set_profile_detached(value: bool) {
    DETACHED.store(value, Ordering::Release);
}

pub fn profile_detached() -> bool {
    DETACHED.load(Ordering::Acquire) && !PROBING.get()
}

/// Only the synchronous import worker may resolve the real profile until
/// its lock and publication journal have been checked. Never span an await.
pub fn probe_profile<T>(check: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) { PROBING.set(self.0); }
    }
    let _restore = Restore(PROBING.replace(true));
    check()
}

// A lock file or an empty directory from a cancelled launch is not a profile.
// Keep an established 2.x device in place: its credentials and recovery
// journals must travel with the vault, including a deliberately empty vault.
fn native_directory(root: &Path, previous: PathBuf) -> Option<PathBuf> {
    let current = root.join("native-v2");
    for dir in [&current, &previous] {
        match dir.symlink_metadata() {
            Ok(meta) if meta.is_dir() && !meta.is_symlink() => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            _ => return None,
        }
        for name in ["vault.json", "settings.json", "desktop-state.json", "desktop-state.pending",
            "desktop-selected", "desktop-overrides.json", "storage-key-id", "credentials",
            ".electron-first-window", ".electron-partial", ".history-pending"] {
            if dir.join(name).try_exists().ok()? { return Some(dir.clone()); }
        }
    }
    Some(current)
}

#[cfg(not(windows))]
pub fn profile_directory() -> Option<PathBuf> {
    if profile_detached() { return None; }
    static PROFILE: OnceLock<Option<PathBuf>> = OnceLock::new();
    PROFILE
        .get_or_init(|| native_directory(&dirs::config_dir()?.join("netcatty"), dirs::data_dir()?.join("netcatty-gpui")))
        .clone()
}

// A portable data root remains self-contained even if it is empty. Sharing
// the root itself would let the native backup rotation erase Electron chats.
#[cfg(any(windows, test))]
pub(crate) fn windows_directories(
    portable: Option<PathBuf>,
    roaming: Option<PathBuf>,
) -> Option<(PathBuf, PathBuf)> {
    if let Some(data) = portable {
        return Some((native_directory(&data, data.join("netcatty-gpui"))?, data));
    }
    let base = roaming?;
    let root = base.join("netcatty");
    Some((native_directory(&root, base.join("netcatty-gpui"))?, root))
}

#[cfg(windows)]
fn windows_profile() -> Option<&'static (PathBuf, PathBuf)> {
    static PROFILE: OnceLock<Option<(PathBuf, PathBuf)>> = OnceLock::new();
    PROFILE
        .get_or_init(|| {
            let executable = std::env::current_exe().ok()?;
            let launcher = std::env::var_os("PORTABLE_EXECUTABLE_DIR");
            let launcher = launcher.as_ref().map(|s| s.to_str()).unwrap_or(Some(""))?;
            windows_directories(
                portable_directory(&executable, Some(launcher)),
                dirs::config_dir(),
            )
        })
        .as_ref()
}

#[cfg(windows)]
pub fn profile_directory() -> Option<PathBuf> {
    if profile_detached() { return None; }
    Some(windows_profile()?.0.clone())
}

#[cfg(windows)]
pub(crate) fn electron_directory() -> Option<PathBuf> {
    Some(windows_profile()?.1.clone())
}

#[cfg(any(windows, test))]
fn portable_directory(executable: &Path, launcher: Option<&str>) -> Option<PathBuf> {
    let base = executable.parent()?;
    // Installed alongside the executable by stage-native-app. A development
    // binary run from Cargo must ignore a neighboring data folder.
    if !base.join("resources/netcatty-package").is_file() {
        return None;
    }
    let directory = launcher
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(Path::new)
        .unwrap_or(base)
        .join("data");
    directory.is_dir().then_some(directory)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_history_and_backup_writers_are_separate_from_the_source() {
        let data = PathBuf::from("USB 空间/data");
        let base = PathBuf::from("AppData/Roaming");
        for roaming in [None, Some(base.clone())] {
            let (native, source) = windows_directories(Some(data.clone()), roaming).unwrap();
            assert_eq!(source, data);
            assert_eq!(native, data.join("native-v2"));
            assert_ne!(
                source.join("ai-sessions-backup"),
                native.join("ai-sessions-backup")
            );
        }
        assert_eq!(
            windows_directories(None, Some(base.clone())),
            Some((base.join("netcatty/native-v2"), base.join("netcatty")))
        );
        assert_eq!(windows_directories(None, None), None);
    }

    #[test]
    fn an_empty_directory_does_not_override_an_explicit_clear() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let old = root.join("netcatty-gpui");
        let new = root.join("native-v2");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir(&new).unwrap();
        assert_eq!(native_directory(&root, old.clone()).unwrap(), new);
        std::fs::write(old.join("vault.json"), r#"{"payload":{"hosts":[]}}"#).unwrap();
        assert_eq!(native_directory(&root, old.clone()).unwrap(), old);
        std::fs::write(new.join("desktop-selected"), "electron\n").unwrap();
        assert_eq!(native_directory(&root, old).unwrap(), new);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_packaged_windows_layouts_with_an_existing_directory_are_portable() {
        let tree = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let base = tree.join("runtime");
        let launcher = tree.join("usb drive");
        let executable = base.join("Netcatty.exe");
        let data = base.join("data");
        std::fs::create_dir_all(&data).unwrap();
        assert_eq!(portable_directory(&executable, None), None);
        std::fs::create_dir_all(base.join("resources")).unwrap();
        std::fs::write(base.join("resources/netcatty-package"), b"").unwrap();
        assert_eq!(
            portable_directory(&executable, Some("  ")),
            Some(data.clone())
        );
        let selected = format!("  {}  ", launcher.display());
        assert_eq!(portable_directory(&executable, Some(&selected)), None);
        std::fs::create_dir_all(&launcher).unwrap();
        std::fs::write(launcher.join("data"), b"ordinary file").unwrap();
        assert_eq!(portable_directory(&executable, Some(&selected)), None);
        std::fs::remove_file(launcher.join("data")).unwrap();
        std::fs::create_dir(launcher.join("data")).unwrap();
        assert_eq!(
            portable_directory(&executable, Some(&selected)),
            Some(launcher.join("data"))
        );
        std::fs::remove_dir_all(tree).unwrap();
    }
}
