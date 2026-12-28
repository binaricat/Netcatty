use super::*;
use std::io::Write;
use std::os::unix::fs::MetadataExt;

pub(crate) const FD: &str = "NETCATTY_UPGRADE_LOCK_FD";

fn id(path: &Path) -> io::Result<String> {
    let m = path.symlink_metadata()?;
    if !m.is_dir() {
        return Err(Error::other("Invalid bundle directory"));
    }
    Ok(format!("{}:{}", m.dev(), m.ino()))
}

pub(crate) fn record(draft: &Path, app: &Path, next: &Path) -> io::Result<()> {
    record_pair(draft, app, next, false)
}

// Legacy ShipIt has already replaced the installed bundle. The staged sibling
// is a verified compatible rescue baseline, not evidence of the overwritten app.
pub(crate) fn record_after_replacement(draft: &Path, app: &Path, baseline: &Path) -> io::Result<()> {
    record_pair(draft, app, baseline, true)
}

fn record_pair(draft: &Path, app: &Path, next: &Path, swapped: bool) -> io::Result<()> {
    let stage = next.parent().unwrap();
    let name = stage
        .file_name()
        .and_then(|v| v.to_str())
        .ok_or_else(|| Error::other("Invalid stage"))?;
    if stage.parent() != app.parent()
        || !name.starts_with(".tmp")
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.')
    {
        return Err(Error::other("Invalid staging sibling"));
    }
    let mut out = File::create_new(draft.join("handoff"))?;
    let (old, new) = if swapped { (next, app) } else { (app, next) };
    writeln!(out, "{name}\n{}\n{}", id(old)?, id(new)?)?;
    out.sync_all()?;
    flush(stage)?;
    flush(app.parent().unwrap())
}

pub(crate) fn pair(state: &Path, app: &Path) -> io::Result<(PathBuf, bool)> {
    let receipt = fs::read_to_string(state.join("handoff"))?;
    let mut lines = receipt.lines();
    let (Some(name), Some(old), Some(new), None) =
        (lines.next(), lines.next(), lines.next(), lines.next())
    else {
        return Err(Error::other("Invalid handoff receipt"));
    };
    if !name.starts_with(".tmp")
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.')
        || old == new
    {
        return Err(Error::other("Invalid staging identity"));
    }
    let stage = app.parent().unwrap().join(name);
    if !directory(&stage)? {
        return Err(Error::other("Missing retained application"));
    }
    let other = stage.join("Netcatty.app");
    let live = id(app)?;
    let saved = id(&other)?;
    if live == old && saved == new {
        Ok((other, false))
    } else if live == new && saved == old {
        Ok((other, true))
    } else {
        Err(Error::other("Unrelated application generation"))
    }
}

pub(crate) fn needs_recovery(state: &Path, app: &Path, fd: Option<i32>) -> io::Result<bool> {
    if directory(&state.join("healthy"))? || directory(&state.join("committing"))? {
        return Ok(false);
    }
    let (_, swapped) = pair(state, app)?;
    if !swapped || !directory(&state.join("prepared"))? {
        return Ok(true);
    }
    missing_launcher(app, fd)
}

fn missing_launcher(app: &Path, fd: Option<i32>) -> io::Result<bool> {
    if let Some(fd) = fd.filter(|n| *n >= 3) {
        // SAFETY: fstat only inspects the descriptor. Never take ownership of an environment-provided fd.
        let mut stat = std::mem::MaybeUninit::uninit();
        if unsafe { libc::fstat(fd, stat.as_mut_ptr()) } == 0 {
            // SAFETY: fstat initialized the result on success.
            let stat = unsafe { stat.assume_init() };
            let meta = app.metadata()?;
            if stat.st_dev as u64 == meta.dev() && stat.st_ino == meta.ino() {
                // SAFETY: restore close-on-exec so terminals cannot retain the upgrade lock.
                if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
                    return Err(Error::last_os_error());
                }
                return Ok(false);
            }
        }
    }
    Ok(true)
}

#[path = "manual.rs"]
pub(crate) mod manual;
pub(crate) use manual::{fingerprint, record_build};

// Existing native source helpers already publish a swapped handoff and
// preserve their previously trusted signed-build receipt in the base. Unlike
// an Electron rescue, the retained bundle must be a signed GPUI runtime.
pub(super) fn is_native_successor(base: &Path, state: &Path, app: &Path) -> io::Result<bool> {
    if !directory(&state.join("pending"))? || !state.join("handoff").try_exists()? {
        return Ok(false);
    }
    match state.join("legacy-compatible-rescue").symlink_metadata() {
        Ok(_) => return Ok(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => (),
        Err(error) => return Err(error),
    }
    let (old, swapped) = pair(state, app)?;
    if !swapped || install::validate_bundle(&old).is_err() {
        return Ok(false);
    }
    // Signed old app alone proves neither this profile nor a completed
    // previous generation. The ordinary native handoff retained this receipt.
    manual::require_build(base, &old)?;
    Ok(true)
}

pub(super) fn before_open(base: &Path) -> Result<(), LaunchFailure> {
    let state = base.join(".netcatty-upgrade");
    let exe = std::env::current_exe()?.canonicalize()?;
    if !exe.ends_with(install::MAIN) && !state.join("handoff").try_exists()? {
        return Ok(());
    }
    let app = exe
        .ancestors()
        .nth(3)
        .filter(|p| p.ends_with("Netcatty.app") && p.join(install::MAIN) == exe)
        .ok_or_else(|| Error::other("Expected installed GPUI"))?;
    if !directory(&state)? || !state.join("handoff").try_exists()? {
        return manual::check(base, app);
    }
    gate(&state, app, || {
        // The helper waits for this PID to exit. A background profile retry
        // must not spawn another waiter for the same handoff.
        static DISPATCHED: std::sync::OnceLock<()> = std::sync::OnceLock::new();
        if DISPATCHED.get().is_some() { return Ok(()); }
        std::process::Command::new(app.join(install::HELPER))
            .arg("--recover-after-exit")
            .arg(app)
            .arg(std::process::id().to_string())
            .spawn()?;
        let _ = DISPATCHED.set(());
        Ok(())
    }).map_err(|_| LaunchFailure::Update)?;
    manual::check(base, app)
}

pub(crate) fn gate(
    state: &Path,
    app: &Path,
    dispatch: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    if needs_recovery(
        state,
        app,
        std::env::var(FD).ok().and_then(|v| v.parse().ok()),
    )? {
        let lock = File::open(app)?;
        lock.try_lock()
            .map_err(|_| Error::other("Installer still active"))?;
        dispatch()?;
        return Err(Error::other(
            "Interrupted update: quit for recovery, then reopen Netcatty",
        ));
    }
    Ok(())
}

#[test]
#[ignore = "requires signed native and legacy Electron fixture apps"]
fn native_successor_provenance_requires_retained_signed_native_receipt() {
    let native = PathBuf::from(std::env::var_os("NETCATTY_SIGNED_FIXTURE").unwrap()).canonicalize().unwrap();
    let legacy = PathBuf::from(std::env::var_os("NETCATTY_OLD_FIXTURE").unwrap()).canonicalize().unwrap();
    for (source, expected) in [(&native, true), (&legacy, false)] {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let app = base.join("Netcatty.app");
        let stage = base.join(".tmpStage");
        fs::create_dir(&stage).unwrap();
        let old = stage.join("Netcatty.app");
        for (from, to) in [(&native, &app), (source, &old)] {
            assert!(std::process::Command::new("/usr/bin/ditto").arg(from).arg(to).status().unwrap().success());
        }
        let state = base.join(".netcatty-upgrade");
        fs::create_dir(&state).unwrap();
        fs::create_dir(state.join("pending")).unwrap();
        // Fixture models the pair after atomic exchange. In production the old
        // source's ordinary native helper writes this same receipt pre-swap.
        record_after_replacement(&state, &app, &old).unwrap();
        manual::record_build(&base, &old).unwrap();
        assert_eq!(is_native_successor(&base, &state, &app).unwrap(), expected);
        if expected {
            // Even a trusted native app must belong to the saved generation.
            fs::remove_file(base.join(".netcatty-signed-build")).unwrap();
            assert!(is_native_successor(&base, &state, &app).is_err());
            manual::record_build(&base, &old).unwrap();
            fs::write(state.join("legacy-compatible-rescue"), b"legacy adoption").unwrap();
            assert!(!is_native_successor(&base, &state, &app).unwrap());
        }
    }
}
