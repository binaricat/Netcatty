//! Finder never invokes ShipIt. A packaged launch may open existing profiles
//! only for the recorded signed build, or via the supervised transaction.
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

pub(crate) fn record_build(dir: &Path, app: &Path) -> io::Result<()> {
    write_receipt(dir, &identity(app)?)
}

fn write_receipt(dir: &Path, value: &str) -> io::Result<()> {
    let mut receipt = tempfile::NamedTempFile::new_in(dir)?;
    receipt.write_all(value.as_bytes())?;
    receipt.as_file().sync_all()?;
    receipt
        .persist_noclobber(dir.join(BUILD))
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
    if !directory(&state)? {
        if base.join(BUILD).try_exists()? {
            return require_build(base, app).map_err(|_| LaunchFailure::BuildMismatch);
        }
        for name in PROFILES {
            if directory(&base.join(name))? {
                return Err(LaunchFailure::ExistingProfiles);
            }
        }
        let value = identity(app).map_err(|_| LaunchFailure::UnverifiedBuild)?;
        return write_receipt(base, &value).map_err(LaunchFailure::from);
    }
    // A completed update leaves its receipt in the healthy generation.
    require_build(&state, app).map_err(|_| {
        if matches!(directory(&state.join("healthy")), Ok(true)) {
            LaunchFailure::BuildMismatch
        } else {
            LaunchFailure::Update
        }
    })?;
    check_update(&state, app, fd).map_err(|_| LaunchFailure::Update)
}

fn check_update(state: &Path, app: &Path, fd: Option<i32>) -> io::Result<()> {
    if directory(&state.join("healthy"))? || directory(&state.join("committing"))? {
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
        if install::version(&install::field(&old, "CFBundleShortVersionString")?)?
            >= install::version(&install::field(app, "CFBundleShortVersionString")?)?
        {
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
    fn unverified_first_launch_never_adopts_profiles_or_records_a_build() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        let app = base.join("Netcatty.app");
        fs::create_dir(&app).unwrap();
        assert_eq!(check_launch(base, &app, None), Err(LaunchFailure::UnverifiedBuild));
        for name in PROFILES {
            let profile = base.join(name);
            fs::create_dir(&profile).unwrap();
            fs::write(profile.join("data"), b"original").unwrap();
            assert_eq!(check_launch(base, &app, None), Err(LaunchFailure::ExistingProfiles));
            assert_eq!(fs::read(profile.join("data")).unwrap(), b"original");
            fs::remove_dir_all(profile).unwrap();
        }
        assert!(!base.join(BUILD).exists());
        assert!(!base.join(".netcatty-upgrade").exists());
    }

    #[test]
    fn completed_update_and_interrupted_update_have_different_guidance() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        let app = base.join("Netcatty.app");
        fs::write(base.join(BUILD), b"previous").unwrap();
        assert_eq!(check_launch(base, &app, None), Err(LaunchFailure::BuildMismatch));
        let state = base.join(".netcatty-upgrade");
        fs::create_dir(&state).unwrap();
        fs::write(state.join(BUILD), b"previous").unwrap();
        for phase in ["prepared", "pending", "committing", "failed", "healthy"] {
            fs::create_dir(state.join(phase)).unwrap();
            let expected = if phase == "healthy" {
                LaunchFailure::BuildMismatch
            } else {
                LaunchFailure::Update
            };
            assert_eq!(check_launch(base, &app, None), Err(expected), "{phase}");
            fs::remove_dir(state.join(phase)).unwrap();
        }
        assert_eq!(fs::read(state.join(BUILD)).unwrap(), b"previous");
        assert_eq!(fs::read(base.join(BUILD)).unwrap(), b"previous");
    }

    #[test]
    fn invalid_profile_path_is_a_startup_error() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        fs::write(base.join(PROFILES[0]), b"original").unwrap();
        assert_eq!(check_launch(base, &base.join("Netcatty.app"), None), Err(LaunchFailure::Startup));
        assert_eq!(fs::read(base.join(PROFILES[0])).unwrap(), b"original");
    }
}
