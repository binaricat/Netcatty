use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(not(test))]
#[cfg(all(target_os = "macos", feature = "ui-tests"))]
pub(crate) mod probe;

static PENDING: AtomicBool = AtomicBool::new(false);

pub(crate) fn pending() -> bool {
    PENDING.load(Ordering::Acquire)
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn begin() {
    PENDING.store(true, Ordering::Release);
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
        begin();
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

    #[test]
    fn failed_application_confirmation_keeps_gate_closed() {
        isolated_health_case(|| {
            assert!(pending());
            let failed = std::panic::catch_unwind(|| {
                commit_or_exit(|| Err("synthetic".into()), || panic!("exit"));
            });
            assert!(failed.is_err() && pending());
            commit_or_exit(|| Ok(()), || panic!("unexpected failure"));
        });
    }
}
