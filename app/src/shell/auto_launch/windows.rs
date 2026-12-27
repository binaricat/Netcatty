//! Only manage this product's exact per-user command. Startup Apps policy is
//! read-only; a user disabling an item there must never be overridden here.
use super::{UNSUPPORTED, windows_command, windows_state};
use windows_registry::{CURRENT_USER, Type};
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const NAME: &str = "Netcatty";
const ELECTRON_NAME: &str = "electron.app.Netcatty";
// Electron 45.5's default Run name is its AUMID, electron.app.Netcatty.
// Earlier native previews used the second alias. Do not enumerate other names.
const NAMES: [&str; 3] = [NAME, ELECTRON_NAME, "Netcatty GPUI"];

fn optional<T>(result: windows_registry::Result<T>) -> Result<Option<T>, String> {
    match result {
        Ok(value) => Ok(Some(value)),
        // HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND / ERROR_PATH_NOT_FOUND).
        Err(error) if matches!(error.code().0 as u32, 0x80070002 | 0x80070003) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn command() -> Result<Option<String>, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or_else(|| UNSUPPORTED.to_owned())?;
    if !dir
        .join("resources/netcatty-package")
        .try_exists()
        .map_err(|e| e.to_string())?
    {
        return Ok(None);
    }
    windows_command(exe.to_str().ok_or("Unsupported Windows executable path")?).map(Some)
}

fn entries(run: &str) -> Result<Vec<(&'static str, String)>, String> {
    let Some(key) = optional(CURRENT_USER.open(run))? else {
        return Ok(Vec::new());
    };
    let mut entries = Vec::new();
    for name in NAMES {
        if let Some(value) = optional(key.get_string(name))? {
            entries.push((name, value));
        }
    }
    Ok(entries)
}

fn approval(approved: &str, name: &str) -> Result<Option<u32>, String> {
    let Some(key) = optional(CURRENT_USER.open(approved))? else {
        return Ok(None);
    };
    let Some(data) = optional(key.get_value(name))? else {
        return Ok(None);
    };
    if data.ty() != Type::Bytes || data.len() < 4 {
        return Err("Invalid Startup Apps state".into());
    }
    Ok(Some(u32::from_le_bytes(data[..4].try_into().unwrap())))
}

// The old Electron writer and our preview writer both quote the executable and
// append exactly --hidden. Compare only the path case-insensitively (Windows
// paths); neither extra switches nor commands for a different installation are
// accepted. Deliberately do not resolve symlinks, shell syntax or env variables.
fn owned(expected: &str, actual: &str) -> bool {
    fn path(value: &str) -> Option<&str> {
        value.strip_prefix('"')?.strip_suffix("\" --hidden")
    }
    match (path(expected), path(actual)) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        _ => false,
    }
}

fn owned_enabled(expected: &str, approved: &str, name: &str) -> Result<bool, String> {
    let policy = approval(approved, name)?;
    // Electron 45.5 accepted both zero and two for an enabled Run item.
    // Preserve that interpretation only for our exact old Electron alias.
    let policy = if name == ELECTRON_NAME && policy == Some(0) {
        Some(2)
    } else {
        policy
    };
    windows_state(expected, Some(expected), policy)
}

fn read_at(run: &str, approved: &str, expected: &str) -> Result<bool, String> {
    let mut enabled = false;
    for (name, value) in entries(run)? {
        if owned(expected, &value) {
            enabled |= owned_enabled(expected, approved, name)?;
        }
    }
    Ok(enabled)
}

pub(super) fn read() -> Result<Option<bool>, String> {
    let Some(expected) = command()? else {
        return Ok(None);
    };
    read_at(RUN, APPROVED, &expected).map(Some)
}

fn write_at(run: &str, approved: &str, expected: &str, enabled: bool) -> Result<(), String> {
    let existing = entries(run)?;
    if enabled {
        // Keep a working legacy entry instead of registering a second command.
        // Never migrate a disabled alias to a fresh name: that would bypass
        // the user's Windows Startup Apps policy. A later explicit off/on
        // registers the canonical Netcatty name.
        let mut has_owned = false;
        let mut has_enabled = false;
        for (name, value) in &existing {
            if owned(expected, value) {
                has_owned = true;
                has_enabled |= owned_enabled(expected, approved, name)?;
            }
        }
        if has_enabled {
            return Ok(());
        }
        if has_owned || !windows_state(expected, Some(expected), approval(approved, NAME)?)? {
            return Err("Enable Netcatty in Windows Startup Apps first".into());
        }
        if !existing.is_empty() {
            return Err("A different Netcatty login command already exists".into());
        }
        let key = CURRENT_USER.create(run).map_err(|e| e.to_string())?;
        // Recheck all recognised values on the writable handle before writing.
        // Never overwrite a command which was present or appeared meanwhile.
        for name in NAMES {
            if optional(key.get_string(name))?.is_some() {
                return Err("A Netcatty login command changed; retry".into());
            }
        }
        key.set_string(NAME, expected).map_err(|e| e.to_string())
    } else {
        if !existing.iter().any(|(_, value)| owned(expected, value)) {
            return Ok(());
        }
        let Some(key) = optional(CURRENT_USER.options().read().write().open(run))? else {
            return Ok(());
        };
        for (name, value) in existing {
            if owned(expected, &value)
                && optional(key.get_string(name))?.is_some_and(|current| owned(expected, &current))
            {
                let _ = optional(key.remove_value(name))?;
            }
        }
        Ok(())
    }
}

pub(super) fn write(enabled: bool) -> Result<(), String> {
    let expected = command()?.ok_or_else(|| UNSUPPORTED.to_owned())?;
    write_at(RUN, APPROVED, &expected, enabled)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_registry::Value;

    struct Cleanup(String);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = CURRENT_USER.remove_tree(&self.0);
        }
    }

    #[test]
    fn compatible_login_names_do_not_override_policy_or_foreign_commands() {
        // Use a dedicated, unique HKCU test subtree, never the real Run keys.
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = format!(r"Software\NetcattyStartupQa-{}-{stamp}", std::process::id());
        let _cleanup = Cleanup(root.clone());
        let run = format!(r"{root}\Run");
        let approved = format!(r"{root}\StartupApproved\Run");
        let key = CURRENT_USER.create(&run).unwrap();
        let policy = CURRENT_USER.create(&approved).unwrap();
        let expected = windows_command(r"C:\QA User\Programs\Netcatty\Netcatty.exe").unwrap();
        let legacy = ELECTRON_NAME;
        let preview = "Netcatty GPUI";
        let foreign = windows_command(r"C:\Other App\Netcatty.exe").unwrap();
        let disabled = Value::from(&[3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0][..]);
        let enabled = Value::from(&[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0][..]);
        let electron_enabled_zero = Value::from(&[0u8; 12][..]);

        assert_eq!(read_at(&run, &approved, &expected), Ok(false));
        key.set_string(legacy, &expected).unwrap();
        policy.set_value(legacy, &enabled).unwrap();
        assert_eq!(read_at(&run, &approved, &expected), Ok(true));
        policy.set_value(legacy, &electron_enabled_zero).unwrap();
        assert_eq!(read_at(&run, &approved, &expected), Ok(true));
        write_at(&run, &approved, &expected, true).unwrap();
        assert_eq!(entries(&run).unwrap().len(), 1);
        assert!(optional(key.get_string(NAME)).unwrap().is_none());
        assert_eq!(key.get_string(legacy).unwrap(), expected);
        assert_eq!(approval(&approved, legacy), Ok(Some(0)));

        // Disabling our legacy item must leave an unrelated preview command
        // and all StartupApproved values untouched.
        key.set_string(preview, &foreign).unwrap();
        write_at(&run, &approved, &expected, false).unwrap();
        assert!(optional(key.get_string(legacy)).unwrap().is_none());
        assert_eq!(key.get_string(preview).unwrap(), foreign);
        assert_eq!(approval(&approved, legacy), Ok(Some(0)));
        assert!(write_at(&run, &approved, &expected, true).is_err());
        key.remove_value(preview).unwrap();

        // A disabled old preview cannot be bypassed by a new canonical name.
        key.set_string(preview, &expected).unwrap();
        policy.set_value(preview, &disabled).unwrap();
        assert_eq!(read_at(&run, &approved, &expected), Ok(false));
        assert!(write_at(&run, &approved, &expected, true).is_err());
        assert!(optional(key.get_string(NAME)).unwrap().is_none());
        assert_eq!(approval(&approved, preview), Ok(Some(3)));
        write_at(&run, &approved, &expected, false).unwrap();
        assert!(optional(key.get_string(preview)).unwrap().is_none());
        assert_eq!(approval(&approved, preview), Ok(Some(3)));

        // Fresh registration uses only the formal name. Unknown Run values
        // and disabled policy for that name remain untouched.
        policy.set_value(NAME, &disabled).unwrap();
        assert!(write_at(&run, &approved, &expected, true).is_err());
        policy.remove_value(NAME).unwrap();
        key.set_string("Other product", &foreign).unwrap();
        write_at(&run, &approved, &expected, true).unwrap();
        assert_eq!(key.get_string(NAME).unwrap(), expected);
        assert_eq!(read_at(&run, &approved, &expected), Ok(true));
        assert_eq!(key.get_string("Other product").unwrap(), foreign);
        write_at(&run, &approved, &expected, false).unwrap();
        assert!(optional(key.get_string(NAME)).unwrap().is_none());
        key.set_string(NAME, &foreign).unwrap();
        assert!(write_at(&run, &approved, &expected, true).is_err());
        write_at(&run, &approved, &expected, false).unwrap();
        assert_eq!(key.get_string(NAME).unwrap(), foreign);
        drop(key);
        drop(policy);
        CURRENT_USER.remove_tree(&root).unwrap();
        assert!(optional(CURRENT_USER.open(&root)).unwrap().is_none());
    }

    #[test]
    fn exact_owned_windows_path_and_argument() {
        let expected = windows_command(r"C:\QA User\Netcatty.exe").unwrap();
        assert!(owned(&expected, &expected));
        assert!(owned(&expected, r#""c:\qa user\NETCATTY.EXE" --hidden"#));
        assert!(!owned(
            &expected,
            r#""C:\QA User\Netcatty.exe" --hidden --other"#
        ));
        assert!(!owned(&expected, r#""C:\QA User\Netcatty.exe" --HIDDEN"#));
        assert!(!owned(&expected, r#""C:\Other\Netcatty.exe" --hidden"#));
    }
}
