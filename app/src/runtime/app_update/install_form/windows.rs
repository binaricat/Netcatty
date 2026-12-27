//! Recognize only the proven, default per-user legacy-compatible NSIS install.
//! Detection is read-only and is not authority to execute an installer.
use netcatty_domain::release_check::InstallForm;
use std::{fs, io::ErrorKind, os::windows::fs::MetadataExt, path::Path};
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE, Type};
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

const INSTALL_KEY: &str = r"Software\31df50fe-edbb-5d76-969b-4e1d47e4b7d7";
const UNINSTALL_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\31df50fe-edbb-5d76-969b-4e1d47e4b7d7";
const WOW64_32KEY: u32 = 0x0200;

#[derive(Debug)]
struct Registration {
    location: String,
    uninstall: String,
    quiet_uninstall: String,
    version: String,
    name: String,
    publisher: String,
}

fn read_string(key: &Key, name: &str) -> Option<String> {
    let value = key.get_value(name).ok()?;
    // The NSIS writer emits REG_SZ. Never expand environment variables or
    // coerce an unexpected value type into a local command.
    if value.ty() != Type::String {
        return None;
    }
    String::try_from(value).ok()
}

fn registration(install_key: &str, uninstall_key: &str) -> Option<Registration> {
    let install = CURRENT_USER.open(install_key).ok()?;
    let uninstall = CURRENT_USER.open(uninstall_key).ok()?;
    Some(Registration {
        location: read_string(&install, "InstallLocation")?,
        uninstall: read_string(&uninstall, "UninstallString")?,
        quiet_uninstall: read_string(&uninstall, "QuietUninstallString")?,
        version: read_string(&uninstall, "DisplayVersion")?,
        name: read_string(&uninstall, "DisplayName")?,
        publisher: read_string(&uninstall, "Publisher")?,
    })
}

fn machine_key_missing(result: windows_registry::Result<Key>) -> bool {
    matches!(result, Err(error) if matches!(error.code().0 as u32, 0x80070002 | 0x80070003))
}

fn machine_scope_absent() -> bool {
    // The published x64 installer uses the 64-bit view. Reject a machine-scope
    // installation in either view rather than confusing it with stale HKCU.
    [INSTALL_KEY, UNINSTALL_KEY].into_iter().all(|path| {
        machine_key_missing(LOCAL_MACHINE.open(path))
            && machine_key_missing(
                LOCAL_MACHINE
                    .options()
                    .read()
                    .access(WOW64_32KEY)
                    .open(path),
            )
    })
}

fn path_equal(a: &Path, b: &Path) -> bool {
    match (a.to_str(), b.to_str()) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        _ => false,
    }
}

fn command_matches(value: &str, path: &Path, suffix: &str) -> bool {
    value
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix(suffix))
        .is_some_and(|actual| path_equal(Path::new(actual), path))
}

fn ordinary(path: &Path, directory: bool) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| {
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
            && if directory {
                metadata.is_dir()
            } else {
                metadata.is_file()
            }
    })
}

fn absent(path: &Path) -> bool {
    matches!(fs::symlink_metadata(path), Err(error) if error.kind() == ErrorKind::NotFound)
}

fn verified_layout(
    local_app_data: &Path,
    current_exe: &Path,
    version: &str,
    registration: &Registration,
    no_machine_scope: bool,
    portable_launcher: bool,
) -> bool {
    if !no_machine_scope || portable_launcher || !local_app_data.is_absolute() {
        return false;
    }
    let programs = local_app_data.join("Programs");
    let install = programs.join("Netcatty");
    let exe = install.join("Netcatty.exe");
    let uninstaller = install.join("Uninstall Netcatty.exe");
    let resources = install.join("resources");
    if !path_equal(current_exe, &exe)
        || !path_equal(Path::new(&registration.location), &install)
        || registration.version != version
        || registration.name != format!("Netcatty {version}")
        || registration.publisher != "binaricat"
        || !command_matches(&registration.uninstall, &uninstaller, "\" /currentuser")
        || !command_matches(
            &registration.quiet_uninstall,
            &uninstaller,
            "\" /currentuser /S",
        )
    {
        return false;
    }
    if !ordinary(local_app_data, true) || !ordinary(&programs, true) || !ordinary(&install, true) || !ordinary(&resources, true)
        || !ordinary(&exe, false) || !ordinary(&uninstaller, false)
        || !ordinary(&resources.join("netcatty-package"), false)
        // Portable data or an Electron runtime means another form.
        || !absent(&install.join("data")) || !absent(&resources.join("app.asar"))
    {
        return false;
    }
    let Ok(canonical_actual) = fs::canonicalize(current_exe) else {
        return false;
    };
    let Ok(canonical_expected) = fs::canonicalize(&exe) else {
        return false;
    };
    path_equal(&canonical_actual, &canonical_expected)
}

pub(super) fn detect() -> Option<InstallForm> {
    // No verified native updater artifact currently exists for other Windows arches.
    if !cfg!(target_arch = "x86_64") {
        return None;
    }
    let current_exe = std::env::current_exe().ok()?;
    let local_app_data = dirs::data_local_dir()?;
    let portable_launcher =
        std::env::var_os("PORTABLE_EXECUTABLE_DIR").is_some_and(|value| !value.is_empty());
    let registration = registration(INSTALL_KEY, UNINSTALL_KEY)?;
    verified_layout(
        &local_app_data,
        &current_exe,
        env!("CARGO_PKG_VERSION"),
        &registration,
        machine_scope_absent(),
        portable_launcher,
    )
    .then_some(InstallForm::WindowsNsisLegacy)
}

#[cfg(test)]
mod tests {
    use super::*;
    struct RegistryCleanup(String);
    impl Drop for RegistryCleanup {
        fn drop(&mut self) {
            let _ = CURRENT_USER.remove_tree(&self.0);
        }
    }

    #[test]
    fn trusted_default_current_user_install_requires_exact_registry_and_layout() {
        let temp = tempfile::tempdir().unwrap();
        let local = temp.path().join("LocalAppData");
        let install = local.join("Programs").join("Netcatty");
        let exe = install.join("Netcatty.exe");
        let uninstaller = install.join("Uninstall Netcatty.exe");
        let resources = install.join("resources");
        fs::create_dir_all(&resources).unwrap();
        // Synthetic plain files: no execution, network or real profile is involved.
        fs::write(&exe, b"synthetic exe").unwrap();
        fs::write(&uninstaller, b"synthetic uninstaller").unwrap();
        fs::write(resources.join("netcatty-package"), b"").unwrap();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = format!(
            r"Software\NetcattyInstallFormQa-{}-{stamp}",
            std::process::id()
        );
        let _cleanup = RegistryCleanup(root.clone());
        let install_key = format!(r"{root}\Install");
        let uninstall_key = format!(r"{root}\Uninstall");
        let ik = CURRENT_USER.create(&install_key).unwrap();
        let uk = CURRENT_USER.create(&uninstall_key).unwrap();
        let version = "2.0.0";
        let cmd = format!("\"{}\" /currentuser", uninstaller.display());
        ik.set_string("InstallLocation", install.to_str().unwrap())
            .unwrap();
        uk.set_string("UninstallString", &cmd).unwrap();
        uk.set_string("QuietUninstallString", format!("{cmd} /S"))
            .unwrap();
        uk.set_string("DisplayVersion", version).unwrap();
        uk.set_string("DisplayName", format!("Netcatty {version}"))
            .unwrap();
        uk.set_string("Publisher", "binaricat").unwrap();
        let check = |machine_absent, portable| {
            registration(&install_key, &uninstall_key).is_some_and(|r| {
                verified_layout(&local, &exe, version, &r, machine_absent, portable)
            })
        };
        assert!(check(true, false));
        assert!(!check(false, false)); // per-machine / ambiguous scope
        assert!(!check(true, true)); // portable environment
        let r = registration(&install_key, &uninstall_key).unwrap();
        assert!(!verified_layout(
            &local,
            &local.join("Other/Netcatty.exe"),
            version,
            &r,
            true,
            false
        ));
        assert!(!verified_layout(&local, &exe, "2.0.1", &r, true, false));
        uk.set_string(
            "UninstallString",
            format!("\"{}\" /allusers", uninstaller.display()),
        )
        .unwrap();
        assert!(!check(true, false));
        uk.set_string("UninstallString", &cmd).unwrap();
        ik.set_string("InstallLocation", local.join("Other").to_str().unwrap())
            .unwrap();
        assert!(!check(true, false));
        ik.set_string("InstallLocation", install.to_str().unwrap())
            .unwrap();
        uk.set_string("DisplayVersion", "2.0.1").unwrap();
        assert!(!check(true, false));
        uk.set_string("DisplayVersion", version).unwrap();
        uk.set_string("DisplayName", "Netcatty GPUI Preview")
            .unwrap();
        assert!(!check(true, false));
        uk.set_string("DisplayName", format!("Netcatty {version}"))
            .unwrap();
        fs::create_dir(install.join("data")).unwrap();
        assert!(!check(true, false));
        fs::remove_dir(install.join("data")).unwrap();
        fs::write(resources.join("app.asar"), b"electron").unwrap();
        assert!(!check(true, false));
        fs::remove_file(resources.join("app.asar")).unwrap();
        fs::remove_file(resources.join("netcatty-package")).unwrap();
        assert!(!check(true, false));
        fs::write(resources.join("netcatty-package"), b"").unwrap();
        assert!(check(true, false));
        drop(ik);
        drop(uk);
        CURRENT_USER.remove_tree(&root).unwrap();
        assert!(machine_key_missing(CURRENT_USER.open(&root)));
    }
}
