use super::*;
use std::os::unix::fs::PermissionsExt;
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
    legacy::installed_user_base()?;
    let lock = File::open(&next)?;
    lock.try_lock()
        .map_err(|_| Error::other("Candidate busy"))?;
    wait_for_exit(pid)?;
    install_ready(app, &next, lock, &version.to_string_lossy())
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

fn install_ready(app: &Path, next: &Path, lock: File, version: &str) -> io::Result<()> {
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
    rescue::require_stopped_except(app, Some(std::process::id()))?;
    exchange(app, next)?;
    monitor(app, next, lock, old)
}
