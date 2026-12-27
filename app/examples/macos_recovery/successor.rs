use super::*;
use std::os::unix::fs::PermissionsExt;

fn sync_archive(dir: &Path, point: &str) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(dir)?;
    #[cfg(test)]
    if std::env::var("NC_TEST_ARCHIVE_SYNC").as_deref() == Ok(point)
        && (point != "history" || dir.join("transaction/failed/netcatty.rejected").is_dir())
    {
        return Err(Error::other(format!("injected {point} sync failure")));
    }
    file.sync_all().map_err(|error| {
        Error::new(
            error.kind(),
            format!("Cannot confirm {point} sync: {error}. Keep the recovery files and retry."),
        )
    })
}

// A visible retirement can outlive the process that was flushing either parent.
// No active transaction remains to identify which history was just published.
pub(super) fn confirm_retirement(base: &Path) -> io::Result<()> {
    for entry in fs::read_dir(base)? {
        let entry = entry?;
        if entry
            .file_name()
            .as_bytes()
            .starts_with(b".netcatty-history-")
            && entry.file_type()?.is_dir()
        {
            sync_archive(&entry.path(), "history")?;
        }
    }
    sync_archive(base, "profile parent")
}

fn retire(base: &Path, phase: &str) -> io::Result<()> {
    let state = base.join(".netcatty-upgrade");
    if !upgrade_macos::directory(&state)? {
        return Ok(());
    }
    let _lock = upgrade_macos::StateLock::acquire(&state)?;
    for name in ["prepared", "pending", "committing", "healthy", "failed"] {
        if upgrade_macos::directory(&state.join(name))? != (name == phase) {
            return Err(Error::other("Unresolved transaction"));
        }
    }
    let history = tempfile::Builder::new()
        .prefix(".netcatty-history-")
        .tempdir_in(base)?
        .keep();
    fs::set_permissions(&history, fs::Permissions::from_mode(0o700))?;
    fs::rename(state, history.join("transaction"))?;
    sync_archive(&history, "history")?;
    sync_archive(base, "profile parent")
}

pub(super) fn run(args: Vec<std::ffi::OsString>) -> io::Result<()> {
    let [app, stage, version, parent] = args.as_slice() else {
        return Err(Error::other("Missing handoff"));
    };
    let app = Path::new(app);
    let stage = Path::new(stage);
    let pid: i32 = parent.to_string_lossy().parse().map_err(Error::other)?;
    if pid <= 1
        || !app.ends_with("Netcatty.app")
        || app.parent() != stage.parent()
        || stage.canonicalize()? != stage
        || stage.metadata()?.permissions().mode() & 0o077 != 0
        || std::env::current_exe()?.canonicalize()? != app.join(HELPER)
    {
        return Err(Error::other("Invalid handoff"));
    }
    let next = stage.join("Netcatty.app");
    let base = dirs::data_dir().ok_or_else(|| Error::other("No Application Support"))?;
    let lock = File::open(&next)?;
    lock.try_lock()
        .map_err(|_| Error::other("Candidate busy"))?;
    wait_for_exit(pid)?;
    install_ready(app, &next, &base, lock, &version.to_string_lossy())
}

fn wait_for_exit(pid: i32) -> io::Result<()> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    loop {
        // SAFETY: signal zero only checks process existence.
        if unsafe { libc::kill(pid, 0) } != 0 {
            let e = Error::last_os_error();
            if e.raw_os_error() == Some(libc::ESRCH) {
                break;
            }
            return Err(e);
        }
        if std::time::Instant::now() >= deadline {
            return Err(Error::other("Previous app still running"));
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    Ok(())
}

pub(super) fn resume(args: Vec<std::ffi::OsString>) -> io::Result<()> {
    let [app, parent] = args.as_slice() else {
        return Err(Error::other("Missing recovery request"));
    };
    let app = Path::new(app);
    let pid: i32 = parent.to_string_lossy().parse().map_err(Error::other)?;
    if pid <= 1
        || !app.ends_with("Netcatty.app")
        || std::env::current_exe()?.canonicalize()? != app.join(HELPER)
    {
        return Err(Error::other("Invalid recovery request"));
    }
    wait_for_exit(pid)?;
    let base = dirs::data_dir().ok_or_else(|| Error::other("No Application Support"))?;
    recover(&base, app)
}

pub(super) fn recover(base: &Path, app: &Path) -> io::Result<()> {
    let live = File::open(app)?;
    live.try_lock()
        .map_err(|_| Error::other("Application busy"))?;
    let state = base.join(".netcatty-upgrade");
    if !upgrade_macos::directory(&state)?
        || !upgrade_macos::handoff::needs_recovery(&state, app, None)?
    {
        return Ok(());
    }
    let (other, swapped) = upgrade_macos::handoff::pair(&state, app)?;
    let saved = File::open(&other)?;
    saved
        .try_lock()
        .map_err(|_| Error::other("Retained app busy"))?;
    verify(if swapped { &other } else { app })?;
    legacy::verify_transaction_rescue(
        &state,
        other.parent().unwrap(),
        if swapped { &other } else { app },
        if swapped { app } else { &other },
    )?;
    upgrade_macos::after_exit(base, || {
        #[cfg(test)]
        interrupt("restored-data");
        legacy::recheck_transaction_rescue(
            &state,
            other.parent().unwrap(),
            if swapped { &other } else { app },
            if swapped { app } else { &other },
        )?;
        if swapped {
            exchange(app, &other)?;
        }
        File::open(app.parent().unwrap())?.sync_all()?;
        File::open(other.parent().unwrap())?.sync_all()
    })?;
    if !upgrade_macos::handoff::pair(&state, app)?.1 {
        retire(base, "failed")?;
    }
    Ok(())
}

fn install_ready(
    app: &Path,
    next: &Path,
    base: &Path,
    lock: File,
    version: &str,
) -> io::Result<()> {
    let old = File::open(app)?;
    old.try_lock()
        .map_err(|_| Error::other("Previous app busy"))?;
    install::validate(app, next, version)?;
    let processes = Command::new("/bin/ps")
        .args(["-axww", "-o", "comm="])
        .output()?;
    if !processes.status.success()
        || processes.stdout.is_empty()
        || processes
            .stdout
            .split(|b| *b == b'\n')
            .any(|line| Path::new(std::ffi::OsStr::from_bytes(line)).ends_with(MAIN))
    {
        return Err(Error::other("Another GPUI instance is running"));
    }
    upgrade_macos::handoff::manual::retain(base, app)?;
    retire(base, "healthy")?;
    replace_and_watch(base, app, next, lock, old)
}

fn replace_and_watch(
    base: &Path,
    app: &Path,
    next: &Path,
    lock: File,
    old: File,
) -> io::Result<()> {
    let _locks = prepare::snapshot(base, app, next, true, None)?;
    #[cfg(test)]
    interrupt("before-swap");
    exchange(app, next)?;
    watch(
        base,
        app,
        next,
        lock,
        old,
        &mut Command::new(app.join(MAIN)),
    )
}

pub(super) fn watch(
    base: &Path,
    app: &Path,
    next: &Path,
    lock: File,
    old: File,
    candidate: &mut Command,
) -> io::Result<()> {
    #[cfg(test)]
    interrupt("before-monitor");
    monitor(base, app, next, candidate, lock, true)?;
    if app.metadata()?.ino() == old.metadata()?.ino() {
        retire(base, "failed")?;
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn interrupt(point: &str) {
    if std::env::var("NC_TEST_INTERRUPT").as_deref() == Ok(point) {
        // SAFETY: fault injection targets only this test subprocess.
        unsafe {
            libc::raise(libc::SIGKILL);
        }
    }
}

#[cfg(test)]
mod tests;

#[test]
fn retain_only_unambiguous_terminal_generation() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path();
    let state = base.join(".netcatty-upgrade");
    fs::create_dir_all(state.join("healthy")).unwrap();
    fs::create_dir(state.join("pending")).unwrap();
    assert_eq!(
        retire(base, "healthy").unwrap_err().to_string(),
        "Unresolved transaction"
    );
    fs::remove_dir(state.join("pending")).unwrap();
    fs::write(state.join("healthy/data"), b"retain").unwrap();
    retire(base, "healthy").unwrap();
    assert!(!state.exists());
    let saved = fs::read_dir(base).unwrap().next().unwrap().unwrap().path();
    assert_eq!(
        fs::read(saved.join("transaction/healthy/data")).unwrap(),
        b"retain"
    );
}
