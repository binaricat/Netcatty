use super::*;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};

pub(super) mod security;

#[cfg(test)]
thread_local! {
    pub(super) static FULL_AT: std::cell::RefCell<Option<std::path::PathBuf>> = const { std::cell::RefCell::new(None) };
}

pub(super) fn copy_tree(source: &Path, target: &Path, locks: &mut Vec<File>) -> io::Result<()> {
    if !source.symlink_metadata()?.is_dir() {
        return Err(Error::other("Unsafe profile directory"));
    }
    fs::DirBuilder::new().mode(0o700).create(target)?;
    let lock = source.join("LOCK");
    let lock_index = locks.len();
    if lock.try_exists()? {
        let file = File::options()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(lock)?;
        let mut request = libc::flock {
            l_start: 0,
            l_len: 0,
            l_pid: 0,
            l_type: libc::F_WRLCK,
            l_whence: libc::SEEK_SET as _,
        };
        // SAFETY: the descriptor and flock live across this nonblocking call.
        if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETLK, &mut request) } < 0 {
            return Err(Error::last_os_error());
        }
        locks.push(file);
    }
    for item in fs::read_dir(source)? {
        let item = item?;
        let to = target.join(item.file_name());
        let kind = item.file_type()?;
        if kind.is_dir() {
            copy_tree(&item.path(), &to, locks)?;
        } else if !kind.is_file() || item.metadata()?.nlink() != 1 {
            return Err(Error::other("Linked or special profile entry"));
        } else if item.file_name() == "LOCK" {
            // Closing another descriptor for this inode releases POSIX locks.
            if item.metadata()?.len() != 0 {
                return Err(Error::other("Unexpected database lock contents"));
            }
            let input = locks
                .get(lock_index)
                .ok_or_else(|| Error::other("Database lock appeared during copy"))?;
            if input.metadata()?.ino() != item.metadata()?.ino() {
                return Err(Error::other("Database lock changed during copy"));
            }
            security::preserve(input, &File::create_new(to)?)?;
        } else {
            let mut input = File::options()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(item.path())?;
            let mut output = File::create_new(&to)?;
            #[cfg(test)]
            if FULL_AT.with_borrow_mut(|fault| fault.take_if(|path| *path == item.path()).is_some())
            {
                return Err(Error::from_raw_os_error(libc::ENOSPC));
            }
            io::copy(&mut input, &mut output)?;
            security::preserve(&input, &output)?;
            let mut saved = File::open(to)?;
            io::Seek::rewind(&mut input)?;
            let mut buf = [0; 32768];
            let mut copy = [0; 32768];
            loop {
                let count = input.read(&mut buf)?;
                saved.read_exact(&mut copy[..count])?;
                if buf[..count] != copy[..count] || (count == 0 && saved.read(&mut copy)? != 0) {
                    return Err(Error::other("Profile changed during backup"));
                }
                if count == 0 {
                    break;
                }
            }
        }
    }
    security::preserve(&File::open(source)?, &File::open(target)?)
}

#[cfg(test)]
#[test]
fn snapshot_refuses_busy_inaccessible_and_linked_files() {
    use std::io::{BufRead, BufReader};
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::process::Stdio;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let source = root.join("source");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("LOCK"), []).unwrap();
    let mut holder = Command::new("/usr/bin/python3")
        .args(["-c", "import fcntl,sys; f=open('LOCK','r+'); fcntl.lockf(f,fcntl.LOCK_EX); print('locked',flush=True); sys.stdin.read()"])
        .current_dir(&source).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut line = String::new();
    BufReader::new(holder.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert_eq!(line, "locked\n");
    let busy = copy_tree(&source, &root.join("busy"), &mut vec![]);
    drop(holder.stdin.take());
    assert!(holder.wait().unwrap().success());
    assert!(busy.is_err());
    let item = source.join("data");
    fs::write(&item, b"preserve").unwrap();
    fs::set_permissions(&item, fs::Permissions::from_mode(0)).unwrap();
    assert!(copy_tree(&source, &root.join("denied"), &mut vec![]).is_err());
    fs::set_permissions(&item, fs::Permissions::from_mode(0o600)).unwrap();
    symlink(&item, source.join("link")).unwrap();
    assert!(copy_tree(&source, &root.join("linked"), &mut vec![]).is_err());
    assert_eq!(fs::read(item).unwrap(), b"preserve");
}

#[cfg(test)]
pub(super) fn stage(base: &Path, app: &Path, previous: &Path) -> io::Result<Vec<File>> {
    snapshot(base, app, previous, false, None)
}

pub(super) fn snapshot(
    base: &Path,
    app: &Path,
    previous: &Path,
    successor: bool,
    stage: Option<tempfile::TempDir>,
) -> io::Result<Vec<File>> {
    snapshot_mode(base, app, previous, successor, false, stage)
}

pub(super) fn post_replacement_snapshot(
    base: &Path,
    app: &Path,
    baseline: &Path,
) -> io::Result<Vec<File>> {
    snapshot_mode(base, app, baseline, true, true, None)
}

fn snapshot_mode(
    base: &Path,
    app: &Path,
    previous: &Path,
    successor: bool,
    post_replacement: bool,
    stage: Option<tempfile::TempDir>,
) -> io::Result<Vec<File>> {
    let rollback = previous.parent().unwrap();
    if rollback.try_exists()? && !rollback.symlink_metadata()?.is_dir() {
        return Err(Error::other("Unsafe rollback directory"));
    }
    let state = base.join(".netcatty-upgrade");
    if state.try_exists()? {
        if successor {
            return Err(Error::other("Existing transaction"));
        }
        if !state.symlink_metadata()?.is_dir() {
            return Err(Error::other("Unsafe upgrade state"));
        }
        return Ok(Vec::new());
    }
    verify(previous)?;
    let draft = tempfile::tempdir_in(base)?;
    security::private(draft.path())?;
    if post_replacement {
        upgrade_macos::handoff::record_after_replacement(draft.path(), app, previous)?;
        use std::io::Write;
        let mut note = File::create_new(draft.path().join("legacy-compatible-rescue"))?;
        note.write_all(b"Original bundle was overwritten by legacy ShipIt; compatible rescue baseline: official signed Electron 1.2.4. Exact original version unknown.\n")?;
        note.sync_all()?;
    } else if successor {
        upgrade_macos::handoff::record(draft.path(), app, previous)?;
    }
    let prepared = draft.path().join("prepared");
    fs::create_dir(&prepared)?;
    let mut locks = Vec::new();
    for name in ["netcatty", "netcatty-gpui"] {
        let source = base.join(name);
        if source.try_exists()? {
            copy_tree(&source, &prepared.join(name), &mut locks)?;
        } else {
            fs::DirBuilder::new()
                .mode(0o700)
                .create(prepared.join(name))?;
        }
    }
    let candidate = if successor && !post_replacement { previous } else { app };
    upgrade_macos::handoff::record_build(draft.path(), candidate)?;
    salvage::record(
        &prepared,
        &install::field(candidate, "CFBundleShortVersionString")?,
    )?;
    File::open(&prepared)?.sync_all()?;
    File::open(draft.path())?.sync_all()?;
    fs::rename(draft.path(), state)?;
    // Recovery owns the sibling from publication, even if the parent sync fails.
    if let Some(stage) = stage {
        let _ = stage.keep();
    }
    File::open(base)?.sync_all()?;
    Ok(locks)
}
