//! Direct handoff from the already-installed legacy Electron/Squirrel updater.
use super::*;
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Stdio;

const BASELINE: &str = "1.2.4";
const HELPER_NAME: &str = "macos_recovery";
const ARCHIVE: &str = "Contents/Resources/rollback.zip";

// A privileged ShipIt job must never open root's profile or infer another
// user's home from inherited HOME. Only the ordinary user's canonical macOS
// profile store is eligible for this direct adoption path.
fn validate_user(uid: u32, euid: u32) -> io::Result<()> {
    if uid == 0 || uid != euid {
        return Err(Error::other("ShipIt must run as the installed user"));
    }
    Ok(())
}

fn validate_base(base: &Path, expected: &Path, uid: u32) -> io::Result<()> {
    let meta = base.symlink_metadata()?;
    if base != expected || !meta.is_dir() || meta.uid() != uid {
        return Err(Error::other(
            "Profile directory is not the installed user's canonical Application Support",
        ));
    }
    Ok(())
}

fn validate_home(home: &Path, inherited: Option<&Path>) -> io::Result<()> {
    if let Some(inherited) = inherited {
        if !inherited.is_absolute() || inherited.canonicalize()? != home.canonicalize()? {
            return Err(Error::other("HOME does not match the installed user"));
        }
    }
    Ok(())
}

pub(super) fn installed_user_base() -> io::Result<PathBuf> {
    use std::ffi::{CStr, OsStr};
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: uid reads are pure; passwd data is copied immediately before
    // another call can invalidate libc's process-local result.
    let uid = unsafe { libc::getuid() };
    validate_user(uid, unsafe { libc::geteuid() })?;
    // SAFETY: getpwuid returns a libc-owned pointer, read-only here; copy the
    // home path immediately, and reject missing or nonabsolute paths.
    let passwd = unsafe { libc::getpwuid(uid) };
    if passwd.is_null() || unsafe { (*passwd).pw_dir }.is_null() {
        return Err(Error::other("Cannot identify installed user home"));
    }
    let bytes = unsafe { CStr::from_ptr((*passwd).pw_dir) }.to_bytes();
    let home = PathBuf::from(OsStr::from_bytes(bytes));
    if !home.is_absolute() {
        return Err(Error::other("Invalid installed user home"));
    }
    let inherited = std::env::var_os("HOME");
    validate_home(&home, inherited.as_deref().map(Path::new))?;
    let expected = home.join("Library/Application Support").canonicalize()?;
    let base = dirs::data_dir()
        .ok_or_else(|| Error::other("No Application Support"))?
        .canonicalize()?;
    validate_base(&base, &expected, uid)?;
    Ok(base)
}

fn baseline_digest() -> io::Result<&'static str> {
    match std::env::consts::ARCH {
        "aarch64" => Ok("930682774eb9fd86f3d38b8023ecb490fc33b4b9fbe382fe5b8e462e353fc9a7"),
        "x86_64" => Ok("5f1d96c1afd0e18e59db4166e1b49f92b141444d4225bd943d3ff2867b18c0de"),
        _ => Err(Error::other("Unsupported rescue architecture")),
    }
}

fn require_gatekeeper(app: &Path) -> io::Result<()> {
    if !Command::new("/usr/sbin/spctl")
        .args(["--assess", "--type", "execute"])
        .arg(app)
        .status()?
        .success()
    {
        return Err(Error::other("Gatekeeper refused the signed application"));
    }
    Ok(())
}

fn candidate(app: &Path) -> io::Result<()> {
    if !app.ends_with("Netcatty.app") || app.canonicalize()? != app {
        return Err(Error::other("Expected canonical installed Netcatty.app"));
    }
    install::validate_bundle(app)?;
    require_gatekeeper(app)?;
    if install::version(&install::field(app, "CFBundleShortVersionString")?)?
        <= install::version(BASELINE)?
    {
        return Err(Error::other("Expected a newer signed GPUI candidate"));
    }
    Ok(())
}

fn digest(file: &Path) -> io::Result<String> {
    let mut file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(file)?;
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

fn verify_baseline(app: &Path) -> io::Result<()> {
    verify(app)?;
    if install::field(app, "CFBundleShortVersionString")? != BASELINE
        || install::field(app, "CFBundleExecutable")? != "Netcatty"
        || install::field(app, "CFBundleName")? != "Netcatty"
        || install::field(app, "NetcattyNativeRuntime").is_ok()
        || !app
            .join("Contents/Resources/app.asar")
            .symlink_metadata()?
            .is_file()
        || !install::matching_executable(&app.join("Contents/MacOS/Netcatty"))?
    {
        return Err(Error::other("Wrong signed Electron compatibility baseline"));
    }
    require_gatekeeper(app)
}

// Synchronize only regular files and actual directories after the pinned ZIP
// is extracted and its signature verified. Framework symlinks are legitimate;
// sync their parent directory, never follow them or sync outside this bundle.
fn sync_bundle(path: &Path) -> io::Result<()> {
    let meta = path.symlink_metadata()?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    if meta.is_dir() {
        for entry in fs::read_dir(path)? {
            sync_bundle(&entry?.path())?;
        }
    } else if !meta.is_file() {
        return Err(Error::other("Unexpected special entry in signed rescue"));
    }
    let mut options = File::options();
    options
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    if meta.is_dir() {
        options.custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW);
    }
    let file = options.open(path)?;
    let actual = file.metadata()?;
    if actual.dev() != meta.dev() || actual.ino() != meta.ino() {
        return Err(Error::other("Signed rescue changed during sync"));
    }
    file.sync_all()
}

// The exact official ZIP is pinned before extraction. Unlike GPUI's own ZIP,
// the historical Electron framework legitimately contains bundle symlinks;
// extract using ditto only after the immutable copied ZIP matches the pin.
fn extract_baseline(archive: &Path, stage: &Path) -> io::Result<PathBuf> {
    if archive.canonicalize()? != archive || !archive.symlink_metadata()?.is_file() {
        return Err(Error::other("Missing or unsafe signed rescue ZIP"));
    }
    let mut src = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(archive)?;
    let copy = stage.join("baseline.zip");
    let mut out = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&copy)?;
    let mut hash = Sha256::new();
    let mut block = [0u8; 65536];
    let mut total = 0u64;
    loop {
        let n = src.read(&mut block)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > 256 << 20 {
            return Err(Error::other("Unexpected rescue ZIP size"));
        }
        hash.update(&block[..n]);
        out.write_all(&block[..n])?;
    }
    out.sync_all()?;
    if format!("{:x}", hash.finalize()) != baseline_digest()? {
        return Err(Error::other("Official Electron rescue ZIP digest mismatch"));
    }
    drop(out);
    if !Command::new("/usr/bin/ditto")
        .arg("-xk")
        .arg(&copy)
        .arg(stage)
        .status()?
        .success()
    {
        return Err(Error::other("Cannot extract official Electron rescue ZIP"));
    }
    let baseline = stage.join("Netcatty.app");
    verify_baseline(&baseline)?;
    sync_bundle(&baseline)?;
    File::open(stage)?.sync_all()?;
    Ok(baseline)
}

fn external_identity(app: &Path, stage: &Path) -> io::Result<()> {
    let exe = std::env::current_exe()?.canonicalize()?;
    let metadata = stage.symlink_metadata()?;
    if stage.parent() != app.parent()
        || stage.canonicalize()? != stage
        || !metadata.is_dir()
        || metadata.permissions().mode() & 0o077 != 0
        || metadata.uid() != unsafe { libc::geteuid() }
        || !stage.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
            n.starts_with(".tmp") && n.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'.')
        })
        || exe != stage.join(HELPER_NAME)
        || !install::matching_executable(&exe)?
        || !Command::new("/usr/bin/codesign")
            .args([
                "--verify",
                "--strict",
                "-R=anchor apple generic and certificate leaf[subject.OU] = \"H7WS5L2ML4\"",
            ])
            .arg(&exe)
            .status()?
            .success()
    {
        return Err(Error::other(
            "Expected independent signed recovery helper in private staging sibling",
        ));
    }
    Ok(())
}

fn same_user_app_process(line: &str, uid: u32) -> bool {
    let line = line.trim_start();
    let Some(split) = line.find(char::is_whitespace) else {
        return false;
    };
    if line[..split].parse::<u32>().ok() != Some(uid) {
        return false;
    }
    let command = line[split..].trim_start();
    command.ends_with("/Contents/MacOS/Netcatty")
        || command.ends_with("/Contents/MacOS/netcatty-gpui")
        || command.contains("/Contents/Frameworks/Netcatty Helper")
}

fn require_profile_stopped(base: &Path, app: &Path) -> io::Result<()> {
    rescue::require_stopped_except(app, Some(std::process::id()))?;
    // Only test binaries may operate on an explicitly disposable system temp
    // subtree. Production must prove the canonical ordinary-user base; an
    // identity error must never disable the shared-profile process check.
    #[cfg(test)]
    if let Ok(temp) = std::env::temp_dir().canonicalize() {
        if base != temp && base.starts_with(&temp) && base.canonicalize()? == base {
            return Ok(());
        }
    }
    let canonical = installed_user_base()?;
    if canonical != base {
        return Err(Error::other(
            "Legacy recovery profile base does not match installed user",
        ));
    }
    {
        let output = Command::new("/bin/ps")
            .args(["-axww", "-o", "uid=,comm="])
            .output()?;
        if !output.status.success()
            || output.stdout.is_empty()
            || String::from_utf8_lossy(&output.stdout)
                .lines()
                .any(|line| same_user_app_process(line, unsafe { libc::geteuid() }))
        {
            return Err(Error::other(
                "Quit every Netcatty instance sharing this user's profile",
            ));
        }
    }
    Ok(())
}

// Legacy ShipIt waits for its new helper process to exit. Spawn an independent
// supervisor (outside the installed bundle) and return before it checks that
// both ShipIt processes have exited; otherwise a shutdown wait deadlocks.
pub(super) fn launch(args: Vec<OsString>) -> io::Result<()> {
    let [app] = args.as_slice() else {
        return Err(Error::other("Missing legacy launch bundle"));
    };
    let app = Path::new(app).canonicalize()?;
    if std::env::current_exe()?.canonicalize()? != app.join(HELPER) {
        return Err(Error::other("Refusing unrelated legacy launch bundle"));
    }
    candidate(&app)?;
    let archive = app.join(ARCHIVE);
    if archive.canonicalize()? != archive || !archive.symlink_metadata()?.is_file() {
        return Err(Error::other("Missing signed application rollback ZIP"));
    }
    installed_user_base()?;
    let draft = tempfile::tempdir_in(app.parent().unwrap())?;
    fs::set_permissions(draft.path(), fs::Permissions::from_mode(0o700))?;
    let helper = draft.path().join(HELPER_NAME);
    if !Command::new("/usr/bin/ditto")
        .arg(app.join(HELPER))
        .arg(&helper)
        .status()?
        .success()
        || !install::matching_executable(&helper)?
        || digest(&helper)? != digest(&app.join(HELPER))?
    {
        return Err(Error::other(
            "Cannot retain independent signed recovery helper",
        ));
    }
    File::open(&helper)?.sync_all()?;
    File::open(draft.path())?.sync_all()?;
    File::open(app.parent().unwrap())?.sync_all()?;
    let stage = draft.keep();
    let log = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(stage.join("recovery.log"))?;
    Command::new(&helper)
        .arg("--adopt-legacy")
        .arg(&app)
        .arg(&stage)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log.try_clone()?))
        .stderr(Stdio::from(log))
        .process_group(0)
        .spawn()?;
    Ok(())
}

fn wait_until_stopped(base: &Path, app: &Path) -> io::Result<()> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    loop {
        if require_profile_stopped(base, app).is_ok() {
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            return Err(Error::other("ShipIt or Netcatty is still running"));
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

pub(super) fn adopt(args: Vec<OsString>) -> io::Result<()> {
    let [app, stage] = args.as_slice() else {
        return Err(Error::other("Missing legacy adoption request"));
    };
    let app = Path::new(app);
    let stage = Path::new(stage);
    external_identity(app, stage)?;
    let stage_lock = File::open(stage)?;
    stage_lock
        .try_lock()
        .map_err(|_| Error::other("Recovery stage busy"))?;
    let base = installed_user_base()?;
    wait_until_stopped(&base, app)?;
    candidate(app)?;
    if digest(&std::env::current_exe()?.canonicalize()?)? != digest(&app.join(HELPER))? {
        return Err(Error::other(
            "Recovery helper differs from the signed installed candidate",
        ));
    }
    let lock = File::open(app)?;
    lock.try_lock()
        .map_err(|_| Error::other("Installed candidate busy"))?;
    // Squirrel has already replaced the application. Extract only its signed
    // rollback bundle into a new private directory, never into user data.
    let backup = tempfile::tempdir_in(stage)?;
    let previous = extract_baseline(&app.join(ARCHIVE), backup.path())?;
    let old = File::open(&previous)?;
    old.try_lock()
        .map_err(|_| Error::other("Rollback bundle busy"))?;
    require_profile_stopped(&base, app)?;
    monitor(app, &previous, lock, old)
}
