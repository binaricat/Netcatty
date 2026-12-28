//! The installer publishes a private `prepared` directory with verified working
//! copies. Only this process moves originals, before any storage handle opens.
use std::fs::{self, File};
use std::io::{self, Error};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[cfg(target_os = "macos")]
#[path = "upgrade_macos/handoff.rs"]
pub(crate) mod handoff;
#[cfg(target_os = "macos")]
#[path = "upgrade_macos/install.rs"]
pub(crate) mod install;

const PROFILES: [&str; 2] = ["netcatty", "netcatty-gpui"];
static ACTIVE: Mutex<Option<Transaction>> = Mutex::new(None);

struct Transaction {
    base: PathBuf,
    state: PathBuf,
    _lock: StateLock,
}

pub(crate) struct StateLock(File);

impl Drop for StateLock {
    fn drop(&mut self) {
        // A concurrent fork retains the open file description until exec, even
        // with CLOEXEC. Release the transaction explicitly before closing it.
        let _ = self.0.unlock();
    }
}

#[derive(Debug, PartialEq, Eq)]
enum RecoveryStop {
    Restored,
    AwaitingRollback,
}

impl std::fmt::Display for RecoveryStop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Restored => "Original profiles restored",
            Self::AwaitingRollback => "Application rollback pending",
        })
    }
}

impl std::error::Error for RecoveryStop {}

pub(crate) fn directory(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => Ok(true),
        Ok(_) => Err(Error::other("Unexpected upgrade path")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
thread_local! { static FAIL_SYNC: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

fn flush(path: &Path) -> io::Result<()> {
    #[cfg(test)]
    if FAIL_SYNC.with(|n| n.replace(n.get().saturating_sub(1)) == 1) {
        return Err(Error::other("injected directory sync failure"));
    }
    File::open(path)?.sync_all()
}

fn move_dir(from: &Path, to: &Path) -> io::Result<()> {
    if !directory(from)? || directory(to)? {
        return Err(Error::other("Conflicting upgrade directories"));
    }
    fs::rename(from, to).map_err(|error| {
        if error.kind() == io::ErrorKind::StorageFull {
            Error::new(error.kind(), format!("Upgrade directory rename: {error}"))
        } else {
            error
        }
    })?;
    flush(to.parent().unwrap())?;
    if from.parent() != to.parent() {
        flush(from.parent().unwrap())?;
    }
    Ok(())
}

impl StateLock {
    pub(crate) fn acquire(state: &Path) -> io::Result<Self> {
        use std::os::unix::fs::OpenOptionsExt;
        let lock = File::options()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(state)?;
        lock.try_lock().map_err(|e| match e {
            std::fs::TryLockError::WouldBlock => {
                Error::new(io::ErrorKind::WouldBlock, "Upgrade in use")
            }
            std::fs::TryLockError::Error(e) => e,
        })?;
        Ok(Self(lock))
    }

    #[cfg(netcatty_recovery)]
    pub(crate) fn sync(&self) -> io::Result<()> {
        self.0.sync_all()
    }
}

impl Transaction {
    fn acquire(base: PathBuf, state: PathBuf) -> io::Result<Self> {
        let _lock = StateLock::acquire(&state)?;
        Ok(Self { base, state, _lock })
    }

    fn begin(base: PathBuf) -> io::Result<Option<Self>> {
        let state = base.join(".netcatty-upgrade");
        if !directory(&state)? {
            return Ok(None);
        }
        let tx = Self::acquire(base, state)?;
        let pending = tx.state.join("pending");
        let prepared = tx.state.join("prepared");
        let committing = tx.state.join("committing");
        let healthy = tx.state.join("healthy");
        let failed = tx.state.join("failed");
        let mut found = false;
        for path in [&prepared, &pending, &committing, &healthy, &failed] {
            if directory(path)? && std::mem::replace(&mut found, true) {
                return Err(Error::other("Conflicting upgrade generations"));
            }
        }
        // A visible rename may have been followed by a failed fsync. Reissue
        // the barrier before trusting any state, including a terminal one.
        flush(&tx.state)?;
        if directory(&committing)? {
            move_dir(&committing, &healthy)?;
            return Ok(None);
        }
        if directory(&healthy)? {
            return Ok(None);
        }
        if directory(&failed)? {
            return Err(Error::other(RecoveryStop::AwaitingRollback));
        }
        if directory(&pending)? {
            tx.restore()?;
            return Err(Error::other(RecoveryStop::Restored));
        }
        if !directory(&prepared)? {
            return Ok(None);
        }
        for name in PROFILES {
            let live = tx.base.join(name);
            if !directory(&prepared.join(name))?
                || directory(&prepared.join(format!("{name}.original")))?
            {
                return Err(Error::other("Invalid upgrade snapshot"));
            }
            if !directory(&live)? {
                fs::create_dir(live)?;
            }
        }
        move_dir(&prepared, &pending)?;
        for name in PROFILES {
            let live = tx.base.join(name);
            move_dir(&live, &pending.join(format!("{name}.original")))?;
            move_dir(&pending.join(name), &live)?;
        }
        Ok(Some(tx))
    }

    fn restore(&self) -> io::Result<()> {
        let pending = self.state.join("pending");
        for name in PROFILES {
            let original = pending.join(format!("{name}.original"));
            if directory(&original)? {
                let live = self.base.join(name);
                if directory(&live)? {
                    move_dir(&live, &pending.join(format!("{name}.rejected")))?;
                }
                move_dir(&original, &live)?;
                #[cfg(all(test, target_os = "macos"))]
                if std::env::var_os("NC_TEST_RECOVERY_ROOT").as_deref()
                    == Some(self.base.as_os_str())
                    && std::env::var("NC_TEST_INTERRUPT").as_deref() == Ok("mid-restore")
                {
                    // SAFETY: only the isolated fault-injection worker terminates itself.
                    unsafe {
                        libc::raise(libc::SIGKILL);
                    }
                }
            }
        }
        flush(&self.base)?;
        flush(&pending)?;
        move_dir(&pending, &self.state.join("failed"))
    }

    fn commit(&self) -> io::Result<()> {
        let committing = self.state.join("committing");
        move_dir(&self.state.join("pending"), &committing)?;
        move_dir(&committing, &self.state.join("healthy"))
    }
}

#[cfg(all(test, netcatty_recovery, target_os = "macos"))]
pub(crate) fn exercise_candidate(base: &Path, healthy: bool) {
    let tx = Transaction::begin(base.into()).unwrap().unwrap();
    for name in PROFILES {
        fs::write(base.join(name).join("data"), b"candidate").unwrap();
    }
    if healthy {
        tx.commit().unwrap();
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LaunchFailure {
    Startup,
    UnverifiedBuild,
    #[cfg(not(feature = "ui-tests"))]
    MissingProfile,
    #[cfg(not(feature = "ui-tests"))]
    InterruptedRestore,
    #[cfg(not(feature = "ui-tests"))]
    Storage,
    Update,
}

impl From<io::Error> for LaunchFailure {
    fn from(_: io::Error) -> Self {
        Self::Startup
    }
}

pub(crate) fn recover_before_open() -> Result<(), LaunchFailure> {
    let base = dirs::data_dir().ok_or(LaunchFailure::Startup)?;
    let mut active = ACTIVE.lock().map_err(|_| LaunchFailure::Startup)?;
    if active.is_none() {
        #[cfg(target_os = "macos")]
        handoff::before_open(&base)?;
        *active = Transaction::begin(base).map_err(|_| LaunchFailure::Update)?;
    }
    Ok(())
}

pub(crate) fn is_pending() -> Result<bool, String> {
    Ok(ACTIVE
        .lock()
        .map_err(|_| "Upgrade state unavailable")?
        .is_some())
}

#[cfg(all(target_os = "macos", not(feature = "ui-tests")))]
pub(crate) fn native_successor() -> Result<bool, String> {
    let active = ACTIVE.lock().map_err(|_| "Upgrade state unavailable")?;
    let Some(tx) = active.as_ref() else { return Ok(false) };
    let exe = std::env::current_exe().and_then(|path| path.canonicalize())
        .map_err(|error| error.to_string())?;
    let app = exe.ancestors().nth(3)
        .filter(|path| path.ends_with("Netcatty.app") && path.join(install::MAIN) == exe)
        .ok_or("Expected packaged successor application")?;
    handoff::is_native_successor(&tx.base, &tx.state, app).map_err(|error| error.to_string())
}

pub(crate) fn commit_healthy() -> Result<(), String> {
    let mut active = ACTIVE.lock().map_err(|_| "Upgrade state unavailable")?;
    if let Some(tx) = active.as_ref() {
        tx.commit().map_err(|e| e.to_string())?;
        *active = None;
    }
    Ok(())
}

#[cfg(any(test, netcatty_recovery))]
/// Only the independent launcher calls this, after reaping the candidate.
/// Hold the profile lock across application replacement as well.
pub(super) fn after_exit(base: &Path, replace: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
    let state = base.join(".netcatty-upgrade");
    if !directory(&state)? {
        return Err(Error::other("Missing upgrade state"));
    }
    let tx = Transaction::acquire(base.into(), state)?;
    flush(&tx.state)?;
    let mut phase = None;
    for name in ["prepared", "pending", "committing", "healthy", "failed"] {
        if directory(&tx.state.join(name))? && phase.replace(name).is_some() {
            return Err(Error::other("Conflicting upgrade generations"));
        }
    }
    match phase {
        Some("healthy" | "committing") => return Ok(()),
        Some("pending") => tx.restore()?,
        Some("prepared") => move_dir(&tx.state.join("prepared"), &tx.state.join("failed"))?,
        Some("failed") => (),
        _ => return Err(Error::other("Missing upgrade decision")),
    }
    replace()
}

#[cfg(test)]
#[path = "upgrade_macos/tests.rs"]
mod tests;

// Both the app tests and independent recovery tests use the exact same fixture.
#[cfg(all(test, not(netcatty_recovery_minimal)))]
pub(crate) fn write_roundtrip_script(path: &Path) -> io::Result<()> {
    fs::write(path, include_bytes!("upgrade_macos/roundtrip.cjs"))
}
