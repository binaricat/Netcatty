//! Only manage this product's exact per-user command. Startup Apps policy is
//! read-only; a user disabling an item there must never be overridden here.
use super::{windows_command, windows_state, UNSUPPORTED};
use windows_registry::{Type, CURRENT_USER};
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const NAME: &str = "Netcatty GPUI";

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

fn read_entry() -> Result<Option<String>, String> {
    let Some(key) = optional(CURRENT_USER.open(RUN))? else {
        return Ok(None);
    };
    optional(key.get_string(NAME))
}

fn approval() -> Result<Option<u32>, String> {
    let Some(key) = optional(CURRENT_USER.open(APPROVED))? else {
        return Ok(None);
    };
    let Some(data) = optional(key.get_value(NAME))? else {
        return Ok(None);
    };
    if data.ty() != Type::Bytes || data.len() < 4 {
        return Err("Invalid Startup Apps state".into());
    }
    Ok(Some(u32::from_le_bytes(data[..4].try_into().unwrap())))
}

pub(super) fn read() -> Result<Option<bool>, String> {
    let Some(expected) = command()? else {
        return Ok(None);
    };
    let entry = read_entry()?;
    let policy = if entry.as_ref() == Some(&expected) {
        approval()?
    } else {
        None
    };
    windows_state(&expected, entry.as_deref(), policy).map(Some)
}

pub(super) fn write(enabled: bool) -> Result<(), String> {
    let expected = command()?.ok_or_else(|| UNSUPPORTED.to_owned())?;
    let entry = read_entry()?;
    if entry.as_ref().is_some_and(|s| s != &expected) {
        return Err("A different Netcatty login command already exists".into());
    }
    if enabled {
        if !windows_state(&expected, Some(&expected), approval()?)? {
            return Err("Enable Netcatty in Windows Startup Apps first".into());
        }
        CURRENT_USER
            .create(RUN)
            .and_then(|key| key.set_string(NAME, &expected))
            .map_err(|e| e.to_string())
    } else if entry.is_some() {
        CURRENT_USER
            .options()
            .write()
            .open(RUN)
            .and_then(|key| key.remove_value(NAME))
            .map_err(|e| e.to_string())
    } else {
        Ok(())
    }
}
