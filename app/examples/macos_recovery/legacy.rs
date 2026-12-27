//! Direct handoff from the already-installed legacy Electron/Squirrel updater.
//! Squirrel has deleted the original bundle before invoking this entry. Never
//! claim its exact version: the signed, digest-pinned Electron 1.2.4 bundle is
//! an explicitly compatible rescue baseline. No profile is opened by GPUI
//! until the ordinary supervised handoff has been published and synced.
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
const NOTICE: &str = "Netcatty Direct Upgrade Recovery.txt";
const INSTRUCTIONS: &str = "The legacy Electron updater has already replaced the old application. Its exact original version cannot be recovered; the rescue is the verified official Electron 1.2.4 compatibility baseline. Keep both profile folders and all hidden recovery folders. If GPUI cannot finish the update, quit Netcatty and reopen it to try recovery. If that fails, use the saved independent macos_recovery helper in the hidden .tmp folder with --recover-legacy followed by the absolute path to Netcatty.app. Do not delete the transaction or downgrade a healthy installation. If verification fails, keep the data and obtain the official signed Electron 1.2.4 package.\n旧 Electron 更新器已替换原程序，无法确认原安装的确切版本；救援基线为已验签的官方 Electron 1.2.4。请保留两个资料目录及所有隐藏恢复目录。如更新无法完成，先退出再重新打开尝试恢复。若仍失败，可用隐藏 .tmp 目录中独立 macos_recovery 工具执行 --recover-legacy 加 Netcatty.app 的绝对路径。请勿删除事务或降级已健康提交的版本。验签失败时请保留资料并从官方渠道取得原签名 Electron 1.2.4。\n";

// A privileged ShipIt job must never open root's profile or infer another
// user's home from inherited HOME. Only the ordinary user's canonical macOS
// profile store is eligible for this direct adoption path.
fn installed_user_base() -> io::Result<PathBuf> {
    use std::ffi::{CStr, OsStr};
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: uid reads are pure; passwd data is copied immediately before
    // another call can invalidate libc's process-local result.
    let uid = unsafe { libc::getuid() };
    if uid == 0 || unsafe { libc::geteuid() } != uid {
        return Err(Error::other(
            "Privileged ShipIt cannot access the installed user's profile; keep both profiles",
        ));
    }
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
    let expected = home.join("Library/Application Support").canonicalize()?;
    let base = dirs::data_dir()
        .ok_or_else(|| Error::other("No Application Support"))?
        .canonicalize()?;
    let meta = base.symlink_metadata()?;
    if base != expected || !meta.is_dir() || meta.uid() != uid {
        return Err(Error::other(
            "Profile directory is not the installed user's canonical Application Support",
        ));
    }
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
        || !install::matching_executable(&app.join("Contents/MacOS/Netcatty"))?
    {
        return Err(Error::other("Wrong signed Electron compatibility baseline"));
    }
    require_gatekeeper(app)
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
    File::open(stage)?.sync_all()?;
    Ok(baseline)
}

fn note(parent: &Path) -> io::Result<()> {
    let file = parent.join(NOTICE);
    match File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&file)
    {
        Ok(mut input) => {
            if !input.metadata()?.is_file() {
                return Err(Error::other("Unsafe recovery notice"));
            }
            let mut bytes = Vec::new();
            Read::by_ref(&mut input)
                .take(INSTRUCTIONS.len() as u64 + 1)
                .read_to_end(&mut bytes)?;
            if bytes != INSTRUCTIONS.as_bytes() {
                return Err(Error::other("Conflicting recovery notice; keep all files"));
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
            tmp.write_all(INSTRUCTIONS.as_bytes())?;
            tmp.as_file().sync_all()?;
            tmp.persist_noclobber(&file).map_err(|e| e.error)?;
        }
        Err(e) => return Err(e),
    }
    File::open(parent)?.sync_all()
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
        return Err(Error::other(
            "No signed compatibility rescue ZIP; keep both profiles",
        ));
    }
    let base = installed_user_base()?;
    if base.join(".netcatty-upgrade").try_exists()?
        || base.join(".netcatty-signed-build").try_exists()?
    {
        return Err(Error::other(
            "Existing GPUI transaction or build; refuse legacy adoption",
        ));
    }
    note(app.parent().unwrap())?;
    let draft = tempfile::tempdir_in(app.parent().unwrap())?;
    prepare::security::private(draft.path())?;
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

fn wait_until_stopped(app: &Path) -> io::Result<()> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    loop {
        if rescue::require_stopped(app).is_ok() {
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            return Err(Error::other(
                "Legacy ShipIt or Netcatty is still running; keep both profiles",
            ));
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
    wait_until_stopped(app)?;
    candidate(app)?;
    if digest(&std::env::current_exe()?.canonicalize()?)? != digest(&app.join(HELPER))? {
        return Err(Error::other(
            "Recovery helper differs from the signed installed candidate",
        ));
    }
    let base = installed_user_base()?;
    let previous = extract_baseline(&app.join(ARCHIVE), stage)?;
    let mut command = Command::new(app.join(MAIN));
    let result = adopt_pair(&base, app, &previous, &mut command);
    if result.is_err() {
        // A complete handoff already owns rollback. Before publication, there
        // have been no GPUI writes, so a verified baseline can be restored
        // explicitly or immediately if all safe-recovery guards still hold.
        let recovery = recover(vec![app.as_os_str().to_owned()]);
        if let Err(e) = recovery {
            eprintln!("Direct-upgrade recovery deferred: {e}");
        }
    }
    if result.is_ok()
        && matches!(
            install::field(app, "CFBundleShortVersionString").as_deref(),
            Ok(BASELINE)
        )
    {
        eprintln!(
            "GPUI did not commit; restored the official compatible Electron 1.2.4 baseline, not an assertion of the overwritten version."
        );
    }
    result
}

// The signed candidate is already the installed inode. The signed baseline is
// already a retained staging sibling. The shared handoff is therefore published
// as swapped, not by fabricating an old installed inode or source receipt.
fn adopt_pair(base: &Path, app: &Path, baseline: &Path, launch: &mut Command) -> io::Result<()> {
    candidate(app)?;
    verify_baseline(baseline)?;
    let lock = File::open(app)?;
    lock.try_lock()
        .map_err(|_| Error::other("Installed candidate busy"))?;
    let old = File::open(baseline)?;
    old.try_lock()
        .map_err(|_| Error::other("Compatible rescue busy"))?;
    rescue::require_idle(base, app)?;
    if base.join(".netcatty-signed-build").try_exists()? {
        return Err(Error::other("Existing GPUI build; refuse legacy adoption"));
    }
    let current = controlled_id(app)?;
    let retained = controlled_id(baseline)?;
    let generation = rescue::controlled::generation(base)?;
    // Snapshot publishes the legacy-compatible-rescue note and swapped handoff
    // together, so main's existing startup gate recovers even if this supervisor
    // is interrupted before spawning any GPUI process.
    let _locks = prepare::post_replacement_snapshot(base, app, baseline)?;
    rescue::require_stopped(app)?;
    if controlled_id(app)? != current
        || controlled_id(baseline)? != retained
        || upgrade_macos::handoff::pair(&base.join(".netcatty-upgrade"), app)?
            != (baseline.to_owned(), true)
        || rescue::controlled::generation(base)? != generation
    {
        return Err(Error::other(
            "Application or profile changed during legacy protection; recover before launch",
        ));
    }
    verify_baseline(baseline)?;
    successor::watch(base, app, baseline, lock, old, launch)
}

fn controlled_id(app: &Path) -> io::Result<String> {
    rescue::controlled::source_id(app)
}

fn verify_retained_baseline(stage: &Path, baseline: &Path) -> io::Result<()> {
    // A later recovery must not trust just a mutable staged app. Re-extract the
    // pinned official ZIP into another private directory, then compare its
    // verified signed build fingerprint to the actual rollback bundle.
    let check = tempfile::tempdir_in(stage)?;
    prepare::security::private(check.path())?;
    let expected = extract_baseline(&stage.join("baseline.zip"), check.path())?;
    verify_baseline(baseline)?;
    if upgrade_macos::handoff::fingerprint(&expected)?
        != upgrade_macos::handoff::fingerprint(baseline)?
    {
        return Err(Error::other(
            "Retained compatibility rescue differs from pinned package",
        ));
    }
    Ok(())
}

pub(super) fn recover(args: Vec<OsString>) -> io::Result<()> {
    let [app] = args.as_slice() else {
        return Err(Error::other("Expected installed Netcatty.app"));
    };
    let app = Path::new(app);
    if app.canonicalize()? != app || !app.ends_with("Netcatty.app") {
        return Err(Error::other("Expected canonical installed application"));
    }
    let exe = std::env::current_exe()?.canonicalize()?;
    let stage = exe
        .parent()
        .ok_or_else(|| Error::other("Missing recovery stage"))?;
    external_identity(app, stage)?;
    let base = installed_user_base()?;
    rescue::require_stopped(app)?;
    let state = base.join(".netcatty-upgrade");
    if upgrade_macos::directory(&state)? {
        if upgrade_macos::directory(&state.join("healthy"))?
            || upgrade_macos::directory(&state.join("committing"))?
        {
            return Err(Error::other("Committed installation; do not downgrade"));
        }
        let (other, swapped) = upgrade_macos::handoff::pair(&state, app)?;
        if !state
            .join("legacy-compatible-rescue")
            .symlink_metadata()?
            .is_file()
            || other != stage.join("Netcatty.app")
        {
            return Err(Error::other("Unrelated transaction; retain all data"));
        }
        verify_retained_baseline(stage, if swapped { &other } else { app })?;
        return successor::recover(&base, app);
    }
    // If snapshot publication never occurred, GPUI could not have opened any
    // profile. Restore only the fixed, signature-checked compatibility baseline
    // via atomic exchange; no original profile files are rewritten.
    rescue::require_idle(&base, app)?;
    if base.join(".netcatty-signed-build").try_exists()? {
        return Err(Error::other("Existing GPUI build; refuse downgrade"));
    }
    let lock = File::open(app)?;
    lock.try_lock()
        .map_err(|_| Error::other("Installed application busy"))?;
    candidate(app)?;
    if digest(&exe)? != digest(&app.join(HELPER))? {
        return Err(Error::other("Unrelated recovery helper"));
    }
    let baseline = stage.join("Netcatty.app");
    verify_retained_baseline(stage, &baseline)?;
    exchange(app, &baseline)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker() {
        let Some(root) = std::env::var_os("NC_LEGACY_TEST_ROOT") else {
            return;
        };
        let root = Path::new(&root);
        let app = root.join("Netcatty.app");
        upgrade_macos::handoff::manual::check(root, &app).unwrap();
        let state = root.join(".netcatty-upgrade");
        assert!(state.join("legacy-compatible-rescue").is_file());
        assert!(upgrade_macos::handoff::pair(&state, &app).unwrap().1);
        let healthy = std::env::var_os("NC_LEGACY_TEST_HEALTHY").is_some();
        upgrade_macos::exercise_candidate(root, healthy);
        if !healthy {
            std::process::exit(42);
        }
    }

    fn child(root: &Path, healthy: bool) -> Command {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args(["--exact", "macos_recovery::legacy::tests::worker"])
            .env("NC_LEGACY_TEST_ROOT", root);
        if healthy {
            cmd.env("NC_LEGACY_TEST_HEALTHY", "1");
        }
        cmd
    }

    fn profiles(root: &Path, expected: &[u8]) {
        for name in ["netcatty", "netcatty-gpui"] {
            assert_eq!(fs::read(root.join(name).join("data")).unwrap(), expected);
        }
    }

    #[test]
    #[ignore = "requires official Electron ZIP and signed GPUI bundle"]
    fn legacy_post_replacement_health_and_failure() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let app = root.join("Netcatty.app");
        let signed = std::env::var_os("NETCATTY_SIGNED_FIXTURE").unwrap();
        assert!(
            Command::new("/usr/bin/ditto")
                .arg(&signed)
                .arg(&app)
                .status()
                .unwrap()
                .success()
        );
        let stage = tempfile::tempdir_in(&root).unwrap();
        prepare::security::private(stage.path()).unwrap();
        let archive = PathBuf::from(std::env::var_os("NETCATTY_LEGACY_ROLLBACK_ZIP").unwrap())
            .canonicalize()
            .unwrap();
        let baseline = extract_baseline(&archive, stage.path()).unwrap();
        let old = upgrade_macos::handoff::fingerprint(&baseline).unwrap();
        let new = upgrade_macos::handoff::fingerprint(&app).unwrap();
        assert_ne!(old, new);
        for name in ["netcatty", "netcatty-gpui"] {
            let dir = root.join(name);
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("data"), b"original").unwrap();
        }
        let state = root.join(".netcatty-upgrade");
        // A native build receipt is not evidence of an Electron update.
        fs::write(root.join(".netcatty-signed-build"), b"native-existing").unwrap();
        assert!(adopt_pair(&root, &app, &baseline, &mut child(&root, true)).is_err());
        fs::remove_file(root.join(".netcatty-signed-build")).unwrap();
        assert!(!state.exists());
        profiles(&root, b"original");
        // A live exact target process must stop adoption before snapshot.
        let path = std::ffi::CString::new(app.join(MAIN).as_os_str().as_bytes()).unwrap();
        let mut pid = 0;
        // SAFETY: launch only our isolated signed fixture suspended before its
        // executable runs; reap only that exact child after the guard check.
        unsafe {
            let mut attr = std::ptr::null_mut();
            assert_eq!(libc::posix_spawnattr_init(&mut attr), 0);
            assert_eq!(
                libc::posix_spawnattr_setflags(&mut attr, libc::POSIX_SPAWN_START_SUSPENDED as _),
                0
            );
            let argv = [path.as_ptr().cast_mut(), std::ptr::null_mut()];
            let env = [std::ptr::null_mut()];
            let rc = libc::posix_spawn(
                &mut pid,
                path.as_ptr(),
                std::ptr::null(),
                &attr,
                argv.as_ptr(),
                env.as_ptr(),
            );
            libc::posix_spawnattr_destroy(&mut attr);
            assert_eq!(rc, 0);
        }
        let blocked = adopt_pair(&root, &app, &baseline, &mut child(&root, true));
        // SAFETY: this test child has never executed any application code.
        unsafe {
            assert_eq!(libc::kill(pid, libc::SIGKILL), 0);
            assert_eq!(libc::waitpid(pid, std::ptr::null_mut(), 0), pid);
        }
        assert!(blocked.unwrap_err().to_string().contains("Quit Netcatty"));
        assert!(!state.exists());
        profiles(&root, b"original");
        // A snapshot denied by the filesystem or simulated exhaustion cannot
        // cause the GPUI process to start and cannot rewrite the source data.
        let item = root.join("netcatty-gpui/data");
        fs::set_permissions(&item, fs::Permissions::from_mode(0)).unwrap();
        assert!(adopt_pair(&root, &app, &baseline, &mut child(&root, true)).is_err());
        fs::set_permissions(&item, fs::Permissions::from_mode(0o600)).unwrap();
        prepare::FULL_AT.replace(Some(item));
        assert!(adopt_pair(&root, &app, &baseline, &mut child(&root, true)).is_err());
        assert!(!state.exists());
        profiles(&root, b"original");
        // The real post-replacement handoff must be independently recoverable
        // even if the supervisor dies immediately after snapshot publication
        // and never writes a monitor receipt or starts the candidate.
        let locks = prepare::post_replacement_snapshot(&root, &app, &baseline).unwrap();
        drop(locks);
        assert!(upgrade_macos::handoff::pair(&state, &app).unwrap().1);
        assert!(!state.join("rollback-inode").exists());
        successor::recover(&root, &app).unwrap();
        assert_eq!(upgrade_macos::handoff::fingerprint(&app).unwrap(), old);
        assert!(!state.exists());
        profiles(&root, b"original");
        exchange(&app, &baseline).unwrap();
        // A child opens the protected generation, writes candidate data, then
        // fails. Real signed baseline must be restored, profiles must be original.
        adopt_pair(&root, &app, &baseline, &mut child(&root, false)).unwrap();
        assert_eq!(upgrade_macos::handoff::fingerprint(&app).unwrap(), old);
        assert_eq!(upgrade_macos::handoff::fingerprint(&baseline).unwrap(), new);
        assert!(!state.exists());
        profiles(&root, b"original");
        assert!(fs::read_dir(&root).unwrap().any(|v| {
            v.unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".netcatty-history-")
        }));
        // Model a subsequent legacy installer replacing the restored baseline
        // again; the prior failed transaction was retired, and retry is safe.
        exchange(&app, &baseline).unwrap();
        adopt_pair(&root, &app, &baseline, &mut child(&root, true)).unwrap();
        assert_eq!(upgrade_macos::handoff::fingerprint(&app).unwrap(), new);
        assert!(state.join("healthy").is_dir());
        assert!(state.join("legacy-compatible-rescue").is_file());
        profiles(&root, b"candidate");
        // Committed generation refuses another legacy adoption.
        assert!(adopt_pair(&root, &app, &baseline, &mut child(&root, false)).is_err());
        profiles(&root, b"candidate");
    }

    #[test]
    fn damaged_rescue_archive_fails_before_extraction() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let archive = root.join("bad.zip");
        fs::write(&archive, b"not the signed rescue").unwrap();
        let stage = tempfile::tempdir_in(&root).unwrap();
        assert!(
            extract_baseline(&archive, stage.path())
                .unwrap_err()
                .to_string()
                .contains("digest mismatch")
        );
        assert!(!stage.path().join("Netcatty.app").exists());
    }
}
