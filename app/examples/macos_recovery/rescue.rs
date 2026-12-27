//! Explicit offline rescue for the gap before the replacement ShipIt can run.
//! This executable must already be outside both bundles. Never restore data
//! here: only the profile transaction knows which generation is authoritative.
use super::*;
use std::ffi::OsString;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;

use upgrade_macos::handoff::fingerprint;
pub(super) mod controlled;

pub(super) fn require_idle(base: &Path, app: &Path) -> io::Result<()> {
    match fs::symlink_metadata(base.join(".netcatty-upgrade")) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        _ => return Err(Error::other("Profile transaction exists; do not downgrade")),
    }
    require_stopped(app)
}

pub(super) fn require_stopped(app: &Path) -> io::Result<()> {
    require_stopped_except(app, None)
}

// An in-bundle recovery helper itself is a ShipIt process. Exclude only the
// caller's exact PID when explicitly requested by the protected legacy path.
fn blocking_process(line: &[u8], app: &Path, except: Option<u32>) -> bool {
    let line = line.trim_ascii_start();
    if line.is_empty() {
        return false;
    }
    let Some(split) = line.iter().position(u8::is_ascii_whitespace) else {
        return true;
    };
    let Some(pid) = std::str::from_utf8(&line[..split])
        .ok()
        .and_then(|value| value.parse::<u32>().ok())
    else {
        return true;
    };
    if except == Some(pid) {
        return false;
    }
    let path = Path::new(std::ffi::OsStr::from_bytes(
        line[split..].trim_ascii_start(),
    ));
    path.starts_with(app)
        || (path.ends_with("ShipIt")
            && path.components().any(|part| {
                part.as_os_str() == "Netcatty.app" || part.as_os_str() == "com.netcatty.app.ShipIt"
            }))
}

pub(super) fn require_stopped_except(app: &Path, except: Option<u32>) -> io::Result<()> {
    let output = Command::new("/bin/ps")
        .args(["-axww", "-o", "pid=,comm="])
        .output()?;
    if !output.status.success()
        || output.stdout.is_empty()
        || output
            .stdout
            .split(|c| *c == b'\n')
            .any(|line| blocking_process(line, app, except))
    {
        return Err(Error::other(
            "Quit Netcatty and wait for the installer to exit",
        ));
    }
    Ok(())
}

#[test]
fn process_guard_excludes_only_exact_recovery_pid() {
    let app = Path::new("/QA/Netcatty.app");
    let own =
        b" 123 /QA/Netcatty.app/Contents/Frameworks/Squirrel.framework/Versions/A/Resources/ShipIt";
    let other =
        b" 124 /QA/Netcatty.app/Contents/Frameworks/Squirrel.framework/Versions/A/Resources/ShipIt";
    let old = b" 125 /Other/Netcatty.app/Contents/Frameworks/Squirrel.framework/Versions/A/Resources/ShipIt";
    assert!(blocking_process(own, app, None));
    assert!(!blocking_process(own, app, Some(123)));
    assert!(blocking_process(other, app, Some(123)));
    assert!(blocking_process(old, app, Some(123)));
    assert!(blocking_process(
        b" 126 /QA/Netcatty.app/Contents/MacOS/netcatty-gpui",
        app,
        Some(123)
    ));
}

// Run the real process-table guard from an in-bundle test executable with the
// exact ShipIt path. No application code, profile, or signed bundle is changed.
#[test]
fn in_bundle_process_guard_worker() {
    let Some(app) = std::env::var_os("NC_TEST_PROCESS_GUARD_APP") else {
        return;
    };
    let app = Path::new(&app);
    assert!(require_stopped(app).is_err());
    require_stopped_except(app, Some(std::process::id())).unwrap();
}

#[test]
fn in_bundle_process_guard_excludes_own_pid() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().canonicalize().unwrap().join("Netcatty.app");
    let helper = app.join(HELPER);
    fs::create_dir_all(helper.parent().unwrap()).unwrap();
    fs::copy(std::env::current_exe().unwrap(), &helper).unwrap();
    assert!(
        Command::new(&helper)
            .args([
                "--exact",
                "macos_recovery::rescue::in_bundle_process_guard_worker"
            ])
            .env("NC_TEST_PROCESS_GUARD_APP", &app)
            .status()
            .unwrap()
            .success()
    );
}

pub(super) fn protect(base: &Path, app: &Path, candidate: &Path, rescue: &Path) -> io::Result<()> {
    if rescue.try_exists()? {
        return Err(Error::other("Retain the existing rescue generation"));
    }
    let source = controlled::source_id(app)?;
    let old = fingerprint(app)?;
    let new = fingerprint(candidate)?;
    if old == new
        || install::version(&install::field(candidate, "CFBundleShortVersionString")?)?
            <= install::version(&install::field(app, "CFBundleShortVersionString")?)?
    {
        return Err(Error::other("Expected a newer signed candidate"));
    }
    let parent = rescue.parent().unwrap();
    let draft = tempfile::tempdir_in(parent)?;
    prepare::security::private(draft.path())?;
    let copy = draft.path().join("Netcatty.app");
    if !Command::new("/usr/bin/ditto")
        .arg(app)
        .arg(&copy)
        .status()?
        .success()
        || fingerprint(&copy)? != old
    {
        return Err(Error::other("Old bundle copy failed validation"));
    }
    let mut locks = Vec::new();
    for name in ["netcatty", "netcatty-gpui"] {
        let source = base.join(name);
        match source.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
            Ok(_) => prepare::copy_tree(&source, &draft.path().join(name), &mut locks)?,
        }
    }
    let mut receipt = File::create_new(draft.path().join("builds"))?;
    writeln!(receipt, "{old}\n{new}")?;
    receipt.sync_all()?;
    let mut binding = File::create_new(draft.path().join("binding"))?;
    binding.write_all(binding_for(base, app, &copy)?.as_bytes())?;
    binding.sync_all()?;
    let mut original = File::create_new(draft.path().join("source"))?;
    original.write_all(source.as_bytes())?;
    original.sync_all()?;
    File::open(draft.path())?.sync_all()?;
    require_idle(base, app)?;
    if fingerprint(app)? != old || controlled::source_id(app)? != source {
        return Err(Error::other("Installed build changed during protection"));
    }
    fs::rename(draft.path(), rescue)?;
    File::open(parent)?.sync_all()
}

fn binding_for(base: &Path, app: &Path, copy: &Path) -> io::Result<String> {
    let mut value = String::new();
    for path in [base, app.parent().unwrap(), copy] {
        let meta = path.symlink_metadata()?;
        if !meta.is_dir() {
            return Err(Error::other("Invalid rescue location"));
        }
        value.push_str(&format!("{}:{}\n", meta.dev(), meta.ino()));
    }
    Ok(value)
}

fn receipt(base: &Path, rescue: &Path) -> io::Result<(String, String)> {
    let meta = rescue.symlink_metadata()?;
    if !meta.is_dir()
        || meta.permissions().mode() & 0o077 != 0
        || meta.uid() != base.metadata()?.uid()
    {
        return Err(Error::other("Expected a private rescue directory"));
    }
    for name in ["builds", "binding"] {
        if !rescue.join(name).symlink_metadata()?.is_file() {
            return Err(Error::other("Unsafe rescue receipt"));
        }
    }
    let builds = fs::read_to_string(rescue.join("builds"))?;
    let mut lines = builds.lines();
    let (Some(old), Some(new), None) = (lines.next(), lines.next(), lines.next()) else {
        return Err(Error::other("Invalid rescue receipt"));
    };
    Ok((old.to_owned(), new.to_owned()))
}

pub(super) fn authorize_launch(base: &Path, app: &Path, rescue: &Path) -> io::Result<()> {
    if upgrade_macos::directory(&base.join(".netcatty-upgrade"))? {
        return Err(Error::other(
            "Existing transaction: use the recovery launcher",
        ));
    }
    let (old, new) = receipt(base, rescue)?;
    let copy = rescue.join("Netcatty.app");
    if app.file_name() != Some("Netcatty.app".as_ref())
        || fs::read_to_string(rescue.join("binding"))? != binding_for(base, app, &copy)?
        || fingerprint(app)? != new
        || fingerprint(&copy)? != old
        || install::version(&install::field(app, "CFBundleShortVersionString")?)?
            <= install::version(&install::field(&copy, "CFBundleShortVersionString")?)?
    {
        return Err(Error::other(
            "No matching pre-install protection; keep both profiles",
        ));
    }
    Ok(())
}

fn restore(base: &Path, app: &Path, rescue: &Path) -> io::Result<()> {
    let (old, _) = receipt(base, rescue)?;
    let live = fingerprint(app)?;
    if live == old {
        File::open(rescue)?.sync_all()?;
        return File::open(app.parent().unwrap())?.sync_all();
    }
    let previous = rescue.join("Netcatty.app");
    authorize_launch(base, app, rescue)?;
    require_idle(base, app)?;
    exchange(app, &previous)
}

pub(super) fn run(before: bool, args: Vec<OsString>) -> io::Result<()> {
    if args.len() != if before { 2 } else { 1 } {
        return Err(Error::other(
            "Expected installed Netcatty.app and, for protection, signed candidate",
        ));
    }
    let app = Path::new(&args[0]);
    if app.file_name() != Some("Netcatty.app".as_ref())
        || app.canonicalize()? != app
        || std::env::current_exe()?.canonicalize()?.starts_with(app)
    {
        return Err(Error::other(
            "Use an external helper and the canonical installed path",
        ));
    }
    let base = dirs::data_dir().ok_or_else(|| Error::other("No Application Support"))?;
    let rescue = app.parent().unwrap().join(".netcatty-rescue");
    let lock = File::open(app)?;
    lock.try_lock().map_err(|_| Error::other("Launcher busy"))?;
    require_idle(&base, app)?;
    if before {
        protect(&base, app, Path::new(&args[1]), &rescue)
    } else {
        restore(&base, app, &rescue)
    }
}

#[cfg(test)]
mod tests;
