use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(not(test))]
#[cfg(all(target_os = "macos", feature = "ui-tests"))]
pub(crate) mod probe;

static PENDING: AtomicBool = AtomicBool::new(false);

pub(crate) fn pending() -> bool {
    PENDING.load(Ordering::Acquire)
}

#[cfg(any(test, all(target_os = "macos", feature = "ui-tests")))]
pub(crate) fn begin_or_exit(
    recover: fn() -> Result<(), String>,
    is_pending: fn() -> Result<bool, String>,
    failed: fn() -> !,
) {
    begin(recover, is_pending).unwrap_or_else(|_| failed());
}

// Failed checks leave the prior health gate intact for a later retry.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn begin(
    recover: impl FnOnce() -> Result<(), String>,
    is_pending: impl FnOnce() -> Result<bool, String>,
) -> Result<(), String> {
    let upgrading = recover().and_then(|()| is_pending())?;
    PENDING.store(upgrading, Ordering::Release);
    Ok(())
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn commit(write: fn() -> Result<(), String>) -> Result<(), String> {
    if !pending() { return Err("No pending upgrade".into()); }
    write()?;
    PENDING.store(false, Ordering::Release);
    Ok(())
}

#[cfg(any(test, all(target_os = "macos", feature = "ui-tests")))]
pub(crate) fn commit_or_exit(write: fn() -> Result<(), String>, failed: fn() -> !) {
    commit(write).unwrap_or_else(|_| failed());
}

// The health gate and MCP privacy state are process-wide. Never flip them in the suite.
#[cfg(test)]
pub(crate) fn isolated_health_case(run: impl FnOnce()) {
    const CHILD: &str = "NETCATTY_TEST_HEALTH_CASE";
    let thread = std::thread::current();
    let name = thread.name().unwrap();
    if std::env::var(CHILD).as_deref() == Ok(name) {
        begin_or_exit(|| Ok(()), || Ok(true), || panic!("fixture recovery"));
        run();
        assert!(!pending());
        return;
    }
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--format", "pretty"])
        .env(CHILD, name)
        .output().unwrap();
    assert!(result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"), "{result:?}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs, process};

    #[test]
    fn external_restore_failed_commit_keeps_gate_closed() {
        isolated_health_case(|| {
            assert!(pending());
            let failed = std::panic::catch_unwind(|| {
                commit_or_exit(|| Err("synthetic".into()), || panic!("exit"));
            });
            assert!(failed.is_err() && pending());
            commit_or_exit(|| Ok(()), || panic!("unexpected failure"));
        });
    }

    #[test]
    fn retryable_preflight_does_not_clear_pending_receipt() {
        isolated_health_case(|| {
            assert!(pending());
            assert_eq!(
                begin(|| Ok(()), || Err("unreadable receipt".into())),
                Err("unreadable receipt".into()),
            );
            assert!(pending());
            begin(|| Ok(()), || Ok(true)).unwrap();
            assert!(pending());
            commit_or_exit(|| Ok(()), || panic!("unexpected failure"));
        });
    }

    #[test]
    fn startup_exit_contract() {
        if let Ok(case) = env::var("NETCATTY_HANDOFF_CHILD_CASE") {
            let fail = || process::exit(1);
            begin_or_exit(
                || match env::var("NETCATTY_HANDOFF_CHILD_CASE").unwrap().as_str() {
                    "recover" => Err("private failure".into()),
                    _ => Ok(()),
                },
                || Ok(std::path::Path::new("pending").try_exists().unwrap()),
                fail,
            );
            assert_eq!(pending(), case != "ordinary");
            if pending() {
                if case == "interrupt" {
                    process::exit(2);
                }
                commit_or_exit(
                    || {
                        assert!(pending());
                        if env::var("NETCATTY_HANDOFF_CHILD_CASE").unwrap() == "commit" {
                            return Err("private failure".into());
                        }
                        fs::rename("pending", "healthy").unwrap();
                        Ok(())
                    },
                    fail,
                );
            }
            assert!(!pending());
            use std::io::Write;
            fs::OpenOptions::new().create(true).append(true).open("services").unwrap()
                .write_all(b"S").unwrap();
            return;
        }
        for case in ["recover", "commit", "ordinary", "upgrade", "interrupt"] {
            let dir = env::temp_dir().join(format!("nc-gate-{}-{case}", process::id()));
            fs::create_dir(&dir).unwrap();
            if case != "ordinary" {
                fs::write(dir.join("pending"), "original").unwrap();
            }
            let run = |scenario: &str| process::Command::new(env::current_exe().unwrap())
                .arg("startup_exit_contract")
                .current_dir(&dir)
                .env("NETCATTY_HANDOFF_CHILD_CASE", scenario)
                .output()
                .unwrap();
            if case == "interrupt" {
                assert_eq!(run(case).status.code(), Some(2));
                assert!(!dir.join("services").exists());
                assert_eq!(run("upgrade").status.code(), Some(0));
                assert_eq!(fs::read(dir.join("services")).unwrap(), b"S");
                assert_eq!(run("ordinary").status.code(), Some(0));
                assert_eq!(fs::read(dir.join("services")).unwrap(), b"SS");
                fs::remove_dir_all(dir).unwrap();
                continue;
            }
            let output = run(case);
            let failed = matches!(case, "recover" | "commit");
            assert_eq!(output.status.code(), Some(i32::from(failed)), "{output:?}");
            assert_eq!(dir.join("services").exists(), !failed);
            assert_eq!(dir.join("healthy").exists(), case == "upgrade");
            if failed {
                assert_eq!(fs::read_to_string(dir.join("pending")).unwrap(), "original");
                assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
            }
            fs::remove_dir_all(dir).unwrap();
        }
    }
}
