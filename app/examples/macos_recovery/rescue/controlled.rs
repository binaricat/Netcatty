//! Independent upgrade while the original bundle is still installed.
use super::*;

pub(in crate::macos_recovery) fn source_id(app: &Path) -> io::Result<String> {
    let meta = app.symlink_metadata()?;
    if !meta.is_dir() {
        return Err(Error::other("Expected installed application"));
    }
    Ok(format!("{}:{}", meta.dev(), meta.ino()))
}

fn check_pair(base: &Path, app: &Path, next: &Path) -> io::Result<()> {
    let rescue = app.parent().unwrap().join(".netcatty-rescue");
    let (old, new) = receipt(base, &rescue)?;
    let saved = rescue.join("Netcatty.app");
    let source = rescue.join("source");
    if !source.symlink_metadata()?.is_file()
        || fs::read_to_string(source)? != source_id(app)?
        || fs::read_to_string(rescue.join("binding"))? != binding_for(base, app, &saved)?
        || fingerprint(app)? != old
        || fingerprint(&saved)? != old
        || fingerprint(next)? != new
        || install::version(&install::field(app, "CFBundleShortVersionString")?)?
            >= install::version(&install::field(next, "CFBundleShortVersionString")?)?
    {
        return Err(Error::other(
            "Installation changed since protection; no automatic replacement",
        ));
    }
    Ok(())
}

// Detect writers that do not participate in LevelDB locking, including files
// added or removed while the other profile was being copied. Never reopen LOCK.
pub(in crate::macos_recovery) fn generation(
    base: &Path,
) -> io::Result<Vec<(std::path::PathBuf, u64, u64, i64, i64)>> {
    let mut pending = Vec::new();
    for name in ["netcatty", "netcatty-gpui"] {
        let root = base.join(name);
        if upgrade_macos::directory(&root)? {
            pending.push(root);
        }
    }
    let mut entries = Vec::new();
    while let Some(path) = pending.pop() {
        let meta = path.symlink_metadata()?;
        if meta.is_dir() {
            for entry in fs::read_dir(&path)? {
                pending.push(entry?.path());
            }
        } else if !meta.is_file() {
            return Err(Error::other("Unexpected profile entry"));
        }
        entries.push((
            path,
            meta.ino(),
            meta.len(),
            meta.ctime(),
            meta.ctime_nsec(),
        ));
    }
    entries.sort_unstable();
    Ok(entries)
}

const NOTICE: &str = "Netcatty Recovery.txt";
const INSTRUCTIONS: &str = "If Netcatty did not reopen, quit both versions. Keep both profiles and all hidden folders.\nUse the trusted external macos_recovery tool you saved before installation, never a tool from the replacement.\nIn Terminal, run the tool with --check-protected followed by the absolute path to Netcatty.app (drag the app into Terminal).\nOnly if it reports recovery required, repeat with --resume-protected. Check again before opening Netcatty.\nIf verification fails, stop and retain all files. This note is not a failure report.\n";

fn leave_notice(parent: &Path) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let path = parent.join(NOTICE);
    match File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&path)
    {
        Ok(file) => {
            use std::io::Read;
            let mut bytes = Vec::new();
            if file.metadata()?.is_file() {
                file.take(INSTRUCTIONS.len() as u64 + 1)
                    .read_to_end(&mut bytes)?;
            }
            if bytes != INSTRUCTIONS.as_bytes() {
                return Err(Error::other(
                    "Conflicting recovery instructions; installation stopped",
                ));
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let mut draft = tempfile::NamedTempFile::new_in(parent)?;
            draft.write_all(INSTRUCTIONS.as_bytes())?;
            draft.as_file().sync_all()?;
            draft.persist_noclobber(path)?;
        }
        Err(e) => return Err(e),
    }
    File::open(parent)?.sync_all()
}

fn install_locked(
    base: &Path,
    app: &Path,
    next: &Path,
    candidate: &mut Command,
    stage: Option<tempfile::TempDir>,
) -> io::Result<()> {
    let old = File::open(app)?;
    old.try_lock()
        .map_err(|_| Error::other("Installed application busy"))?;
    let lock = File::open(next)?;
    lock.try_lock()
        .map_err(|_| Error::other("Candidate busy"))?;
    require_idle(base, app)?;
    check_pair(base, app, next)?;
    leave_notice(app.parent().unwrap())?;
    // Keep LevelDB locks on the actual originals through the decision. The
    // earlier rescue tree is evidence only, never the working copy.
    let original = generation(base)?;
    let _locks = prepare::snapshot(base, app, next, true, stage)?;
    check_pair(base, app, next)?;
    let state = base.join(".netcatty-upgrade");
    if upgrade_macos::handoff::pair(&state, app)? != (next.to_owned(), false)
        || old.metadata()?.ino() != app.metadata()?.ino()
        || lock.metadata()?.ino() != next.metadata()?.ino()
    {
        return Err(Error::other("Application changed during snapshot"));
    }
    require_stopped(app)?;
    if generation(base)? != original {
        return Err(Error::other("Profiles changed while preparing upgrade"));
    }
    exchange(app, next)?;
    require_stopped(next)?;
    require_stopped(app)?;
    if upgrade_macos::handoff::pair(&state, app)? != (next.to_owned(), true)
        || generation(base)? != original
    {
        return Err(Error::other(
            "Installation changed during exchange; resume protected recovery",
        ));
    }
    successor::watch(base, app, next, lock, old, candidate)
}

pub(in crate::macos_recovery) fn run(
    action: &std::ffi::OsStr,
    args: Vec<OsString>,
) -> io::Result<()> {
    let installing = action == "--install-protected";
    if args.len() != if installing { 2 } else { 1 } {
        return Err(Error::other(
            "Expected installed application and, for installation, candidate",
        ));
    }
    let app = Path::new(&args[0]);
    let exe = std::env::current_exe()?.canonicalize()?;
    if !app.is_absolute()
        || !app.ends_with("Netcatty.app")
        || app.canonicalize()? != app
        || exe.starts_with(app)
    {
        return Err(Error::other(
            "Use an independent helper and canonical installed path",
        ));
    }
    let base = dirs::data_dir().ok_or_else(|| Error::other("No Application Support"))?;
    require_stopped(app)?;
    let rescue = app.parent().unwrap().join(".netcatty-rescue");
    if !upgrade_macos::directory(&rescue)? {
        return Err(Error::other(
            "Missing pre-install protection. Stop and keep both profiles; do not replace or downgrade Netcatty.",
        ));
    }
    if !installing {
        let state = base.join(".netcatty-upgrade");
        let live = File::open(app)?;
        live.try_lock()
            .map_err(|_| Error::other("Installer still active; wait and check again"))?;
        let (prior, target) = receipt(&base, &rescue)?;
        let saved = rescue.join("Netcatty.app");
        if fs::read_to_string(rescue.join("binding"))? != binding_for(&base, app, &saved)? {
            return Err(Error::other("Unrelated protection; keep both profiles"));
        }
        if !upgrade_macos::directory(&state)? {
            if source_id(app)? != fs::read_to_string(rescue.join("source"))?
                || fingerprint(app)? != prior
            {
                return Err(Error::other(
                    "No controlled transaction for this installation; keep both profiles",
                ));
            }
            successor::confirm_retirement(&base)?;
            println!("Original application verified; no pending transaction.");
            return Ok(());
        }
        let (other, swapped) = upgrade_macos::handoff::pair(&state, app)?;
        let (old, new) = if swapped {
            (other.as_path(), app)
        } else {
            (app, other.as_path())
        };
        require_stopped(&other)?;
        if source_id(old)? != fs::read_to_string(rescue.join("source"))?
            || fingerprint(old)? != prior
            || fingerprint(new)? != target
        {
            return Err(Error::other("Unrelated recovery generation"));
        }
        if !upgrade_macos::handoff::needs_recovery(&state, app, None)? {
            println!("Commit started or completed; do not downgrade.");
            return Ok(());
        }
        if action == "--check-protected" {
            println!("Netcatty recovery required. Quit both versions and use --resume-protected.");
            return Ok(());
        }
        drop(live);
        successor::recover(&base, app)?;
        return run("--check-protected".as_ref(), args);
    }
    let input = Path::new(&args[1]);
    if input.canonicalize()? != input || exe.starts_with(input) || !input.ends_with("Netcatty.app")
    {
        return Err(Error::other("Invalid candidate path"));
    }
    require_idle(&base, app)?;
    check_pair(&base, app, input)?;
    if install::field(app, "CFBundleExecutable")? != "Netcatty"
        || install::field(app, "NetcattyNativeRuntime").is_ok()
        || !app
            .join("Contents/Resources/app.asar")
            .symlink_metadata()?
            .is_file()
        || !install::matching_executable(&app.join("Contents/MacOS/Netcatty"))?
    {
        return Err(Error::other(
            "Expected matching Electron source architecture",
        ));
    }
    let stage = tempfile::tempdir_in(app.parent().unwrap())?;
    prepare::security::private(stage.path())?;
    let next = stage.path().join("Netcatty.app");
    if !Command::new("/usr/bin/ditto")
        .arg(input)
        .arg(&next)
        .status()?
        .success()
    {
        return Err(Error::other("Cannot stage candidate"));
    }
    install::validate_candidate(
        app,
        &next,
        &install::field(input, "CFBundleShortVersionString")?,
    )?;
    install_locked(
        &base,
        app,
        &next,
        &mut Command::new(app.join(MAIN)),
        Some(stage),
    )
}

#[cfg(test)]
mod tests;
