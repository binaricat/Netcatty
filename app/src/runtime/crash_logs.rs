//! Crash log panic hook, JSONL writer, 30-day retention pruning, 16 MiB daily cap,
//! and path-traversal validation (`SET-04`, mirroring `electron/bridges/crashLogBridge.cjs`).

use std::backtrace::Backtrace;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::{Duration, NaiveDate, Utc};

pub const MAX_DAILY_LOG_BYTES: u64 = 16 * 1024 * 1024;
pub const DEFAULT_RETENTION_DAYS: i64 = 30;

/// Validate that `name` is a single safe crash-log filename with no path traversal.
pub fn validate_crash_log_filename(name: &str) -> bool {
    if name.is_empty()
        || name.contains("..")
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
    {
        return false;
    }
    let Some(stem) = name
        .strip_suffix(".jsonl")
        .or_else(|| name.strip_suffix(".log"))
    else {
        return false;
    };
    let Some(rest) = stem.strip_prefix("crash-") else {
        return false;
    };
    !rest.is_empty()
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Append a JSONL crash log entry into `<dir>/crash-YYYY-MM-DD.log`, enforcing the
/// 16 MiB daily cap. Returns `Ok(true)` if written or `Ok(false)` if capped.
pub fn append_crash_entry(
    dir: &Path,
    source: &str,
    message: &str,
    stack: Option<&str>,
) -> std::io::Result<bool> {
    append_crash_entry_for_date(dir, Utc::now().date_naive(), source, message, stack, MAX_DAILY_LOG_BYTES)
}

fn append_crash_entry_for_date(
    dir: &Path,
    date: NaiveDate,
    source: &str,
    message: &str,
    stack: Option<&str>,
    max_bytes: u64,
) -> std::io::Result<bool> {
    fs::create_dir_all(dir)?;
    let filename = format!("crash-{}.log", date.format("%Y-%m-%d"));
    let path = dir.join(&filename);
    let current_size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let entry = serde_json::json!({
        "timestamp": Utc::now().to_rfc3339(),
        "source": source,
        "version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "message": message,
        "stack": stack,
    });
    let mut line = serde_json::to_string(&entry)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    line.push('\n');
    if current_size.saturating_add(line.len() as u64) > max_bytes {
        return Ok(false);
    }
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let mut file = options.open(&path)?;
    file.write_all(line.as_bytes())?;
    file.flush()?;
    Ok(true)
}

/// Delete validated `crash-YYYY-MM-DD.{log,jsonl}` files strictly older than `retention_days`.
pub fn prune_old_crash_logs(dir: &Path, today: NaiveDate, retention_days: i64) -> usize {
    let cutoff = today - Duration::days(retention_days.max(0));
    let mut removed = 0usize;
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !validate_crash_log_filename(name) {
            continue;
        }
        let date_part = name
            .trim_start_matches("crash-")
            .trim_end_matches(".jsonl")
            .trim_end_matches(".log");
        if let Ok(file_date) = NaiveDate::parse_from_str(date_part, "%Y-%m-%d") {
            if file_date < cutoff && fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

/// Safely clear all validated crash log files inside `dir`.
pub fn clear_crash_logs_in_dir(dir: &Path) -> usize {
    let mut removed = 0usize;
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if validate_crash_log_filename(name) && fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// Resolve the default crash logs directory under the user's Netcatty data dir.
pub fn default_crash_logs_dir() -> PathBuf {
    // Match SettingsRuntime, including packaged Windows portable storage.
    #[cfg(feature = "ui-tests")]
    if let Some(root) = std::env::var_os("NETCATTY_UI_TEST_PROFILE") {
        return PathBuf::from(root).join("crash-logs");
    }
    netcatty_domain::profile_directory::profile_directory()
        .unwrap_or_else(|| std::env::temp_dir().join("netcatty-gpui"))
        .join("crash-logs")
}

/// Install a process-wide panic hook chaining the existing hook and recording
/// panic payload, source location, and captured backtrace into `dir`.
pub fn install_panic_hook(dir: PathBuf) {
    let _ = prune_old_crash_logs(&dir, Utc::now().date_naive(), DEFAULT_RETENTION_DAYS);
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "panic".to_string()
        };
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown".into());
        let message = format!("{payload} at {location}");
        let bt = Backtrace::force_capture().to_string();
        if let Err(error) = append_crash_entry(&dir, "panic", &message, Some(&bt)) {
            let _ = writeln!(std::io::stderr(), "Could not save Netcatty crash log: {error}");
        }
        prev(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "ui-tests")]
    #[test]
    fn crash_survives_failed_process_in_the_selected_profile() {
        const CHILD: &str = "NETCATTY_CRASH_TEST_CHILD";
        if std::env::var_os(CHILD).is_some() {
            install_panic_hook(default_crash_logs_dir());
            panic!("isolated crash probe");
        }
        let root = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "runtime::crash_logs::tests::crash_survives_failed_process_in_the_selected_profile"])
            .env(CHILD, "1")
            .env("NETCATTY_UI_TEST_PROFILE", root.path())
            .output().unwrap();
        assert!(!output.status.success());
        let settings = crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(root.path().into()).unwrap();
        let logs = settings.root_dir().join("crash-logs");
        let path = fs::read_dir(logs).unwrap().next().unwrap().unwrap().path();
        let contents = fs::read_to_string(path).unwrap();
        let entry: serde_json::Value = serde_json::from_str(&contents).unwrap();
        assert_eq!(entry["source"], "panic");
        assert_eq!(entry["version"], env!("CARGO_PKG_VERSION"));
        assert!(entry["message"].as_str().unwrap().contains("isolated crash probe"));
        assert!(!entry["stack"].as_str().unwrap().is_empty());
    }

    #[test]
    fn set04_filename_validation_rejects_traversal_and_unrelated_files() {
        assert!(validate_crash_log_filename("crash-2026-12-16.log"));
        assert!(validate_crash_log_filename("crash-2026-12-16.jsonl"));
        assert!(!validate_crash_log_filename("../secret.json"));
        assert!(!validate_crash_log_filename("sub/crash-2026-12-16.log"));
        assert!(!validate_crash_log_filename("sub\\crash-2026-12-16.log"));
        assert!(!validate_crash_log_filename("settings.json"));
        assert!(!validate_crash_log_filename("crash-.log"));
        assert!(!validate_crash_log_filename("crash-2026-12-16.txt"));
    }

    #[test]
    fn set04_append_cap_prune_and_clear() {
        let dir = tempfile::tempdir().unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();

        // Append JSONL entry
        assert!(append_crash_entry_for_date(
            dir.path(),
            today,
            "panic",
            "boom",
            Some("frame0"),
            MAX_DAILY_LOG_BYTES
        )
        .unwrap());
        let log_path = dir.path().join("crash-2026-12-16.log");
        let content = fs::read_to_string(&log_path).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(content.trim()).unwrap();
        assert_eq!(parsed["source"], "panic");
        assert_eq!(parsed["message"], "boom");
        assert_eq!(parsed["stack"], "frame0");

        // Enforce daily cap
        assert!(!append_crash_entry_for_date(
            dir.path(),
            today,
            "panic",
            "too-large",
            None,
            10 // tiny cap
        )
        .unwrap());

        // 30-day retention pruning
        let old_log = dir.path().join("crash-2026-10-01.log");
        let recent_log = dir.path().join("crash-2026-12-10.log");
        let unrelated = dir.path().join("keep-me.json");
        fs::write(&old_log, "{}\n").unwrap();
        fs::write(&recent_log, "{}\n").unwrap();
        fs::write(&unrelated, "{}").unwrap();

        let pruned = prune_old_crash_logs(dir.path(), today, 30);
        assert_eq!(pruned, 1);
        assert!(!old_log.exists());
        assert!(recent_log.exists());
        assert!(unrelated.exists());

        // Clear removes only validated crash logs, preserving unrelated files
        let cleared = clear_crash_logs_in_dir(dir.path());
        assert_eq!(cleared, 2);
        assert!(!log_path.exists());
        assert!(!recent_log.exists());
        assert!(unrelated.exists());
    }
}
