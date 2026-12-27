use super::*;
use std::ptr;

#[test]
fn archive_barrier_worker() {
    let Some(root) = std::env::var_os("NC_SWAP_FIXTURE") else {
        return;
    };
    let root = Path::new(&root);
    assert_eq!(
        dirs::data_dir().unwrap(),
        root.join("Library/Application Support")
    );
    let point = std::env::var("NC_TEST_ARCHIVE_SYNC").unwrap();
    let action = std::env::var("NC_TEST_ARCHIVE_ACTION").unwrap();
    let error = run(
        action.as_ref(),
        vec![root.join("Netcatty.app").into_os_string()],
    )
    .unwrap_err();
    assert_eq!(error.to_string(), format!("injected {point} sync failure"));
    eprintln!("{action} refused success: {error}");
}

#[test]
#[ignore = "run through scripts/test-lab/macos-external-rescue.sh"]
fn external_rescue() {
    use std::os::unix::process::ExitStatusExt;
    if let Some(root) = std::env::var_os("NC_SWAP_FIXTURE") {
        let root = Path::new(&root);
        let base = root.join("Library/Application Support");
        assert_eq!(dirs::data_dir().unwrap(), base);
        let mut sentinel = if std::env::var("NC_TEST_INTERRUPT").as_deref() == Ok("before-rollback")
        {
            let mut child = Command::new(std::env::current_exe().unwrap());
            child.args([
                "--exact",
                "macos_recovery::rescue::controlled::tests::pending_writer",
            ]);
            child
        } else {
            let mut child = Command::new("/usr/bin/touch");
            child.arg(root.join("started"));
            child
        };
        install_locked(
            &base,
            &root.join("Netcatty.app"),
            &root.join(".tmpNext/Netcatty.app"),
            &mut sentinel,
            None,
        )
        .unwrap();
        panic!("monitor unexpectedly returned");
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let base = root.join("Library/Application Support");
    let app = root.join("Netcatty.app");
    let next = root.join(".tmpNext/Netcatty.app");
    for (key, dest) in [
        ("NETCATTY_OLD_FIXTURE", &app),
        ("NETCATTY_SIGNED_FIXTURE", &next),
    ] {
        assert!(
            Command::new("/usr/bin/ditto")
                .arg(std::env::var_os(key).unwrap())
                .arg(dest)
                .status()
                .unwrap()
                .success()
        );
    }
    let original = source_id(&app).unwrap();
    let replacement = source_id(&next).unwrap();
    let names = ["netcatty", "netcatty-gpui"];
    for name in names {
        fs::create_dir_all(base.join(name)).unwrap();
        fs::write(base.join(name).join("data"), b"early").unwrap();
    }
    let cli = |action: &str, ok: bool| {
        let mut cmd = Command::new(std::env::var_os("NC_EXTERNAL_HELPER").unwrap());
        cmd.env("HOME", &root).arg(action).arg(&app);
        if matches!(action, "--protect-before-install" | "--install-protected") {
            cmd.arg(&next);
        }
        let out = cmd.output().unwrap();
        let msg = String::from_utf8(out.stdout).unwrap();
        eprintln!(
            "{action}: {} {msg}{}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.status.success(), ok);
        msg
    };
    cli("--install-protected", false);
    cli("--resume-protected", false);
    assert_eq!(source_id(&app).unwrap(), original);
    cli("--protect-before-install", true);
    for name in names {
        fs::write(base.join(name).join("data"), name).unwrap();
    }
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "macos_recovery::rescue::controlled::tests::external_rescue",
        ])
        .env("HOME", &root)
        .env("NC_SWAP_FIXTURE", &root)
        .env("NC_TEST_INTERRUPT", "before-monitor")
        .status()
        .unwrap();
    assert_eq!(status.signal(), Some(libc::SIGKILL));
    assert!(!root.join("started").exists());
    assert_eq!(source_id(&app).unwrap(), replacement);
    let note = fs::read_to_string(root.join(NOTICE)).unwrap();
    assert!(note.contains("--check-protected") && note.contains("--resume-protected"));
    let rescue = root.join(".netcatty-rescue");
    let missing = root.join("missing");
    fs::rename(&rescue, &missing).unwrap();
    cli("--resume-protected", false);
    fs::rename(&missing, &rescue).unwrap();
    assert!(cli("--check-protected", true).contains("recovery required"));
    assert_eq!(source_id(&app).unwrap(), replacement);
    for action in [
        "--resume-protected",
        "--resume-protected",
        "--check-protected",
    ] {
        assert!(cli(action, true).contains("Original application verified"));
        assert_eq!(source_id(&app).unwrap(), original);
        for name in names {
            assert_eq!(
                fs::read_to_string(base.join(name).join("data")).unwrap(),
                name
            );
        }
    }
}

fn reopened(app: &Path, attempt: impl FnOnce() -> io::Result<()>) {
    // Electron and the native successor use different executable names.
    // Resolve the actual signed bundle entry, so both live-process guards run.
    verify(app).unwrap();
    let name = install::field(app, "CFBundleExecutable").unwrap();
    let executable = app.join("Contents/MacOS").join(name);
    let exe = CString::new(executable.as_os_str().as_bytes()).unwrap();
    let mut pid = 0;
    // SAFETY: spawn only the isolated copy, suspended before any Electron code
    // can run. Both argument lists are terminated; reap only our own child.
    unsafe {
        let mut attr = ptr::null_mut();
        assert_eq!(libc::posix_spawnattr_init(&mut attr), 0);
        assert_eq!(
            libc::posix_spawnattr_setflags(&mut attr, libc::POSIX_SPAWN_START_SUSPENDED as _),
            0
        );
        let rc = libc::posix_spawn(
            &mut pid,
            exe.as_ptr(),
            ptr::null(),
            &attr,
            [exe.as_ptr().cast_mut(), ptr::null_mut()].as_ptr(),
            [ptr::null_mut()].as_ptr(),
        );
        libc::posix_spawnattr_destroy(&mut attr);
        assert_eq!(rc, 0);
        assert!(pid > 1);
    }
    let result = attempt();
    // SAFETY: this child has never resumed and cannot have been reaped yet.
    unsafe {
        assert_eq!(libc::kill(pid, libc::SIGKILL), 0);
        assert_eq!(libc::waitpid(pid, ptr::null_mut(), 0), pid);
    }
    assert!(result.unwrap_err().to_string().contains("Quit Netcatty"));
}

#[test]
fn pending_writer() {
    use std::io::Read;
    use std::os::unix::net::UnixStream;
    let Some(root) = std::env::var_os("NC_SWAP_FIXTURE") else {
        return;
    };
    let root = Path::new(&root);
    let base = root.join("Library/Application Support");
    assert_eq!(dirs::data_dir().unwrap(), base);
    upgrade_macos::handoff::manual::check(&base, &root.join("Netcatty.app")).unwrap();
    upgrade_macos::exercise_candidate(&base, false);
    for name in ["netcatty", "netcatty-gpui"] {
        let dir = base.join(name);
        fs::write(dir.join("data"), format!("edited-{name}")).unwrap();
        fs::write(dir.join("added"), format!("added-{name}")).unwrap();
        fs::remove_file(dir.join("removed")).unwrap();
    }
    let mut control = UnixStream::connect(root.join("control")).unwrap();
    let mut byte = [0];
    control.read_exact(&mut byte).unwrap();
    assert_eq!(byte, *b"x");
    std::process::exit(42);
}

#[test]
fn interrupted_candidate() {
    let Some(root) = std::env::var_os("NC_CONTROLLED_ROOT") else {
        return;
    };
    let base = Path::new(&root);
    let app = base.join("Netcatty.app");
    upgrade_macos::handoff::manual::check(base, &app).unwrap();
    for name in ["netcatty", "netcatty-gpui"] {
        let prepared = base.join(".netcatty-upgrade/prepared").join(name);
        assert_eq!(
            fs::read_to_string(prepared.join("data")).unwrap(),
            format!("latest-{name}")
        );
        assert_eq!(fs::read(prepared.join("added")).unwrap(), b"later");
        assert!(!prepared.join("removed").exists());
    }
    upgrade_macos::exercise_candidate(base, false);
    fs::write(base.join("candidate-wrote"), b"yes").unwrap();
    std::process::exit(42);
}

#[test]
#[ignore = "requires both signed release copies"]
fn recheck_live_source_and_recover_latest_pair() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let app = base.join("Netcatty.app");
    let retry = tempfile::tempdir_in(&base).unwrap();
    let next = retry.path().join("Netcatty.app");
    let same = base.join("same/Netcatty.app");
    let rescue = base.join(".netcatty-rescue");
    for (key, dest) in [
        ("NETCATTY_OLD_FIXTURE", &app),
        ("NETCATTY_OLD_FIXTURE", &same),
        ("NETCATTY_SIGNED_FIXTURE", &next),
    ] {
        assert!(
            Command::new("/usr/bin/ditto")
                .arg(std::env::var_os(key).unwrap())
                .arg(dest)
                .status()
                .unwrap()
                .success()
        );
    }
    let original = source_id(&app).unwrap();
    let names = ["netcatty", "netcatty-gpui"];
    for name in names {
        let dir = base.join(name);
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("data"), b"stale").unwrap();
        fs::write(dir.join("removed"), b"gone").unwrap();
        fs::write(dir.join("LOCK"), []).unwrap();
    }
    let second = base.join("netcatty-gpui/data");
    let old = fingerprint(&app).unwrap();
    let count = fs::read_dir(&base).unwrap().count();
    for errno in [libc::EACCES, libc::ENOSPC] {
        if errno == libc::EACCES {
            fs::set_permissions(&second, fs::Permissions::from_mode(0)).unwrap();
        } else {
            prepare::FULL_AT.replace(Some(second.clone()));
        }
        let error = protect(&base, &app, &next, &rescue).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(errno));
        fs::set_permissions(&second, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(fs::read_dir(&base).unwrap().count(), count);
        assert!(!rescue.exists());
        assert_eq!(source_id(&app).unwrap(), original);
        assert_eq!(fingerprint(&app).unwrap(), old);
        for name in names {
            assert_eq!(fs::read(base.join(name).join("data")).unwrap(), b"stale");
        }
    }
    protect(&base, &app, &next, &rescue).unwrap();
    for name in names {
        let dir = base.join(name);
        fs::write(dir.join("data"), format!("latest-{name}")).unwrap();
        fs::write(dir.join("added"), b"later").unwrap();
        fs::remove_file(dir.join("removed")).unwrap();
    }
    let mut candidate = Command::new(std::env::current_exe().unwrap());
    candidate
        .args([
            "--exact",
            "macos_recovery::rescue::controlled::tests::interrupted_candidate",
        ])
        .env("NC_CONTROLLED_ROOT", &base);
    for replacement in [&next, &same] {
        exchange(&app, replacement).unwrap();
        assert!(install_locked(&base, &app, &next, &mut candidate, None).is_err());
        assert!(!base.join(".netcatty-upgrade").exists());
        exchange(&app, replacement).unwrap();
    }
    let stage = tempfile::tempdir_in(&base).unwrap();
    let copy = stage.path().join("Netcatty.app");
    assert!(
        Command::new("/usr/bin/ditto")
            .arg(&next)
            .arg(&copy)
            .status()
            .unwrap()
            .success()
    );
    prepare::FULL_AT.replace(Some(second));
    let error = install_locked(&base, &app, &copy, &mut candidate, Some(stage)).unwrap_err();
    assert_eq!(error.raw_os_error(), Some(libc::ENOSPC));
    assert!(!copy.parent().unwrap().exists());
    assert_eq!(fs::read_dir(&base).unwrap().count(), count + 2);
    assert_eq!(fs::read_to_string(base.join(NOTICE)).unwrap(), INSTRUCTIONS);
    assert_eq!(source_id(&app).unwrap(), original);
    assert_eq!(fingerprint(&app).unwrap(), old);
    assert!(!base.join("candidate-wrote").exists());
    for name in names {
        assert_eq!(
            fs::read_to_string(base.join(name).join("data")).unwrap(),
            format!("latest-{name}")
        );
    }
    reopened(&app, || {
        install_locked(&base, &app, &next, &mut candidate, None)
    });
    reopened(&next, || require_stopped(&next));
    assert!(!base.join(".netcatty-upgrade").exists());
    let root = base.clone();
    let writer = std::thread::spawn(move || {
        let start = std::time::Instant::now();
        while !root.join(".netcatty-upgrade/prepared").is_dir() {
            assert!(start.elapsed().as_secs() < 30);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        fs::write(root.join("netcatty/added"), b"raced").unwrap();
    });
    let error = install_locked(&base, &app, &next, &mut candidate, Some(retry)).unwrap_err();
    writer.join().unwrap();
    assert!(next.is_dir());
    assert!(error.to_string().contains("Profiles changed"), "{error}");
    assert_eq!(source_id(&app).unwrap(), original);
    assert!(!base.join("candidate-wrote").exists());
    successor::recover(&base, &app).unwrap();
    assert_eq!(fs::read(base.join("netcatty/added")).unwrap(), b"raced");
    fs::write(base.join("netcatty/added"), b"later").unwrap();
    install_locked(&base, &app, &next, &mut candidate, None).unwrap();
    assert!(base.join("candidate-wrote").exists());
    for _ in 0..2 {
        successor::recover(&base, &app).unwrap();
        assert_eq!(source_id(&app).unwrap(), original);
        for name in names {
            let dir = base.join(name);
            assert_eq!(
                fs::read_to_string(dir.join("data")).unwrap(),
                format!("latest-{name}")
            );
            assert_eq!(fs::read(dir.join("added")).unwrap(), b"later");
            assert!(!dir.join("removed").exists());
            assert_eq!(fs::read(rescue.join(name).join("data")).unwrap(), b"stale");
        }
    }
}
