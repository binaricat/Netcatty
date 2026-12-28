//! Only an update in progress needs the exact build staged by the installer.
//! Ordinary signed replacements take a backup before opening existing data.
use super::*;
use std::process::Command;

const BUILD: &str = ".netcatty-signed-build";

pub(crate) fn fingerprint(app: &Path) -> io::Result<String> {
    if !directory(app)?
        || !Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict", "--deep", install::REQUIREMENT])
            .arg(app)
            .stderr(std::process::Stdio::null())
            .status()?
            .success()
    {
        return Err(Error::other("Untrusted Netcatty application"));
    }
    let output = Command::new("/usr/bin/codesign")
        .args(["-d", "--verbose=4"])
        .arg(app)
        .output()?;
    let text = String::from_utf8_lossy(&output.stderr);
    let hash = text
        .lines()
        .find_map(|line| line.strip_prefix("CDHash="))
        .filter(|s| {
            output.status.success() && s.len() == 40 && s.bytes().all(|c| c.is_ascii_hexdigit())
        })
        .ok_or_else(|| Error::other("Cannot identify signed build"))?;
    Ok(hash.to_owned())
}

fn identity(app: &Path) -> io::Result<String> {
    let hash = fingerprint(app)?;
    let version = install::field(app, "CFBundleShortVersionString")?;
    install::version(&version)?;
    Ok(format!("{version} {hash}\n"))
}

#[cfg(any(test, netcatty_recovery))]
pub(crate) fn record_build(dir: &Path, app: &Path) -> io::Result<()> {
    write_receipt(dir, &identity(app)?)
}

fn write_receipt(dir: &Path, value: &str) -> io::Result<()> {
    let mut receipt = tempfile::NamedTempFile::new_in(dir)?;
    receipt.write_all(value.as_bytes())?;
    receipt.as_file().sync_all()?;
    receipt
        .persist(dir.join(BUILD))
        .map_err(|e| e.error)?;
    flush(dir)
}

pub(crate) fn require_build(dir: &Path, app: &Path) -> io::Result<()> {
    let path = dir.join(BUILD);
    if !path.symlink_metadata()?.is_file() || fs::read_to_string(path)? != identity(app)? {
        return Err(Error::other(
            "Different signed build: restore the previous app before upgrading",
        ));
    }
    Ok(())
}

// Keep the last successful generation recognizable after retiring its state,
// including if the following installation fails before publishing a snapshot.
#[cfg(netcatty_recovery)]
pub(crate) fn retain(base: &Path, app: &Path) -> io::Result<()> {
    let state = base.join(".netcatty-upgrade");
    if !directory(&state)? {
        return require_build(base, app);
    }
    if !directory(&state.join("healthy"))? {
        return Err(Error::other("Unresolved transaction"));
    }
    require_build(&state, app)?;
    let mut out = tempfile::NamedTempFile::new_in(base)?;
    out.write_all(&fs::read(state.join(BUILD))?)?;
    out.as_file().sync_all()?;
    out.persist(base.join(BUILD)).map_err(|e| e.error)?;
    flush(base)
}

pub(crate) fn check(base: &Path, app: &Path) -> Result<(), LaunchFailure> {
    check_launch(
        base,
        app,
        std::env::var(FD).ok().and_then(|v| v.parse().ok()),
    )
}

pub(crate) fn check_launch(base: &Path, app: &Path, fd: Option<i32>) -> Result<(), LaunchFailure> {
    let state = base.join(".netcatty-upgrade");
    let receipt_dir = if !directory(&state)? {
        base
    } else if directory(&state.join("healthy"))? {
        &state
    } else {
        require_build(&state, app).map_err(|_| LaunchFailure::Update)?;
        return check_update(&state, app, fd).map_err(|_| LaunchFailure::Update);
    };
    let current = identity(app).map_err(|_| LaunchFailure::UnverifiedBuild)?;
    accept_signed_build(base, receipt_dir, &current)
}

pub(super) fn check_development(state: &Path) -> Result<(), LaunchFailure> {
    if directory(state)? && !directory(&state.join("healthy"))? {
        return Err(LaunchFailure::Update);
    }
    Ok(())
}

fn accept_signed_build(base: &Path, receipt_dir: &Path, current: &str) -> Result<(), LaunchFailure> {
    if fs::read_to_string(receipt_dir.join(BUILD)).as_deref().ok() == Some(current) {
        return Ok(());
    }
    // The manual copy is supplemental. Its failure must not lock the user
    // out of a readable vault or erase the previous backup.
    if let Err(error) = backup_profiles(base) {
        eprintln!("Netcatty could not create a manual upgrade backup: {error}");
    }
    write_receipt(receipt_dir, current)?;
    Ok(())
}

// Copy before opening either store. macOS cp uses copy-on-write clones where
// available and copies symlinks as links, including Electron's singleton links.
fn backup_profiles(base: &Path) -> io::Result<()> {
    let mut sources = Vec::new();
    for name in PROFILES {
        let source = base.join(name);
        if directory(&source)? {
            sources.push(source);
        }
    }
    if sources.is_empty() {
        return Ok(());
    }
    use std::os::unix::fs::PermissionsExt;
    let backup = tempfile::Builder::new()
        .prefix("Netcatty Backup ")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(base)?;
    if !Command::new("/bin/cp")
        .arg("-cRP")
        .args(sources)
        .arg(backup.path())
        .status()?
        .success()
    {
        return Err(Error::other("Could not copy Netcatty profiles"));
    }
    let _ = backup.keep();
    Ok(())
}

fn check_update(state: &Path, app: &Path, fd: Option<i32>) -> io::Result<()> {
    if directory(&state.join("committing"))? {
        return Ok(());
    }
    if directory(&state.join("prepared"))? && !missing_launcher(app, fd)? {
        let old = if state.join("handoff").try_exists()? {
            let (path, swapped) = pair(state, app)?;
            if !swapped {
                return Err(Error::other("Incomplete application exchange"));
            }
            path
        } else {
            app.parent()
                .unwrap()
                .join(".netcatty-rescue/Netcatty.app")
        };
        if id(&old)? != fs::read_to_string(state.join("rollback-inode"))? {
            return Err(Error::other("Retained application changed"));
        }
        fingerprint(&old)?;
        if !install::newer(app, &old)? {
            return Err(Error::other("Expected a newer signed application"));
        }
        return Ok(());
    }
    Err(Error::other(
        "Unfinished upgrade: use the recovery launcher",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_replacements_back_up_once_per_change_and_preserve_live_data() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        let backups = || fs::read_dir(base).unwrap().flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("Netcatty Backup "))
            .map(|e| e.path()).collect::<Vec<_>>();
        for name in PROFILES {
            fs::create_dir(base.join(name)).unwrap();
            fs::write(base.join(name).join("data"), "old").unwrap();
        }
        for (index, build) in ["2.0.0 stable", "2.0.1 rc1", "2.0.1 rc2", "2.0.1 final"].iter().enumerate() {
            accept_signed_build(base, base, build).unwrap();
            accept_signed_build(base, base, build).unwrap();
            assert_eq!(backups().len(), index + 1);
            for name in PROFILES {
                assert_eq!(fs::read_to_string(base.join(name).join("data")).unwrap(), "old");
            }
        }
        for name in PROFILES {
            fs::write(base.join(name).join("data"), "edited").unwrap();
            for backup in backups() {
                assert_eq!(fs::read_to_string(backup.join(name).join("data")).unwrap(), "old");
            }
        }
    }

    #[test]
    fn development_can_open_a_completed_upgrade_without_replacing_its_receipt() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join(".netcatty-upgrade");
        check_development(&state).unwrap();
        fs::create_dir_all(state.join("healthy")).unwrap();
        fs::write(state.join("handoff"), "old").unwrap();
        fs::write(state.join(BUILD), "previous").unwrap();
        check_development(&state).unwrap();
        assert_eq!(fs::read_to_string(state.join(BUILD)).unwrap(), "previous");
    }

    #[test]
    fn unsigned_app_cannot_adopt_an_existing_profile_or_completed_upgrade() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        let app = base.join("Netcatty.app");
        fs::create_dir(&app).unwrap();
        fs::create_dir(base.join(PROFILES[0])).unwrap();
        assert_eq!(check_launch(base, &app, None), Err(LaunchFailure::UnverifiedBuild));
        assert!(!base.join(BUILD).exists());
        let state = base.join(".netcatty-upgrade");
        fs::create_dir_all(state.join("healthy")).unwrap();
        fs::write(state.join(BUILD), "previous").unwrap();
        assert_eq!(check_launch(base, &app, None), Err(LaunchFailure::UnverifiedBuild));
        assert_eq!(fs::read_to_string(state.join(BUILD)).unwrap(), "previous");
    }

    #[test]
    fn unfinished_upgrade_still_requires_the_installer() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        let state = base.join(".netcatty-upgrade");
        fs::create_dir(&state).unwrap();
        for phase in ["prepared", "pending", "committing", "failed"] {
            fs::create_dir(state.join(phase)).unwrap();
            assert_eq!(check_development(&state), Err(LaunchFailure::Update));
            assert_eq!(check_launch(base, &base.join("Netcatty.app"), None), Err(LaunchFailure::Update));
            fs::remove_dir(state.join(phase)).unwrap();
        }
    }

    #[test]
    fn backup_failure_does_not_block_a_signed_replacement_or_overwrite_data() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        fs::write(base.join(BUILD), "previous").unwrap();
        fs::write(base.join(PROFILES[0]), "original").unwrap();
        accept_signed_build(base, base, "next").unwrap();
        assert_eq!(fs::read_to_string(base.join(BUILD)).unwrap(), "next");
        assert_eq!(fs::read_to_string(base.join(PROFILES[0])).unwrap(), "original");
    }
}
