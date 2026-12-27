use super::*;
use std::process::Output;

fn success(output: Output) -> String {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn worker(dir: &Path, mode: &str) {
    let out = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "upgrade_macos::tests::roundtrip::mac_content_roundtrip",
            "--ignored",
            "--nocapture",
        ])
        .env("NC_MAC_ROUNDTRIP_WORKER", mode)
        .env("HOME", dir)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(success(out).contains("1 passed; 0 failed"));
}

#[test]
#[ignore = "build the recovery example first and set NETCATTY_TEST_ELECTRON"]
fn exported_profile_cold_read() {
    check_export("rollback");
}

#[test]
#[ignore = "requires Electron and the recovery CLI"]
fn reference_export_cold_read() {
    check_export("reference");
}

#[test]
#[ignore = "requires Electron and the recovery CLI"]
fn clone_export_cold_read() {
    check_export("clone");
}

fn check_export(scenario: &str) {
    let cli = std::env::var_os("NETCATTY_RECOVERY_CLI")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/debug/examples/macos_recovery")
        })
        .canonicalize()
        .unwrap();
    let home = tempfile::tempdir().unwrap();
    let library = home.path().join("Library");
    let base = library.join("Application Support");
    let root = base.join("netcatty");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("fixture-only"), "Netcatty").unwrap();
    let electron = |root: &Path, mode: &str| {
        success(
            Command::new(std::env::var_os("NETCATTY_TEST_ELECTRON").unwrap())
                .arg(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/src/upgrade_macos/roundtrip.cjs"
                ))
                .arg(root)
                .arg(mode)
                .env("HOME", home.path())
                .env("TMPDIR", root.parent().unwrap().parent().unwrap())
                .output()
                .unwrap(),
        );
    };
    electron(&root, scenario);
    fs::create_dir(base.join("netcatty-gpui")).unwrap();
    let state = base.join(".netcatty-upgrade");
    let prepared = state.join("prepared");
    fs::create_dir_all(&prepared).unwrap();
    for name in NAMES {
        prepare::copy_tree(&base.join(name), &prepared.join(name), &mut vec![]).unwrap();
    }
    record(&prepared, "2.0.1").unwrap();
    upgrade_macos::exercise_candidate(&base, false);
    worker(&base, "edit");
    let sidecar = base.join("netcatty-gpui/desktop-state.json");
    success(
        Command::new("/usr/bin/xattr")
            .args(["-w", "org.netcatty.test", "edited"])
            .arg(&sidecar)
            .output()
            .unwrap(),
    );
    success(
        Command::new("/bin/chmod")
            .args(["+a", "everyone deny writeextattr"])
            .arg(&sidecar)
            .output()
            .unwrap(),
    );
    let check_sidecar = |file: &Path| {
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        let acl = success(
            Command::new("/bin/ls")
                .arg("-led")
                .arg(file)
                .output()
                .unwrap(),
        );
        assert!(acl.contains("everyone deny writeextattr"));
        assert_eq!(
            success(
                Command::new("/usr/bin/xattr")
                    .args(["-p", "org.netcatty.test"])
                    .arg(file)
                    .output()
                    .unwrap()
            ),
            "edited\n"
        );
    };
    check_sidecar(&sidecar);
    upgrade_macos::after_exit(&base, || Ok(())).unwrap();
    let invoke = |args: &[&str]| {
        Command::new(&cli)
            .args(args)
            .env("HOME", home.path())
            .current_dir(home.path())
            .output()
            .unwrap()
    };
    let list = success(invoke(&["--list-rejected"]));
    let args: Vec<_> = list.split_whitespace().collect();
    assert_eq!(args.len(), 3);
    assert_eq!(args[0], "--export-rejected");
    assert_eq!(args[2], "2.0.1");
    let dest = base.join(format!("Netcatty Recovered 2.0.1 {}", args[1]));
    let stale = base.join(".netcatty-export-interrupted");
    fs::create_dir(&stale).unwrap();
    fs::write(stale.join("keep"), "partial").unwrap();
    let denied = state.join("failed/netcatty-gpui.rejected/desktop-state.json");
    check_sidecar(&denied);
    for (path, mode) in [(&denied, 0), (&base, 0o500)] {
        let permissions = path.metadata().unwrap().permissions();
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        let output = invoke(&args);
        fs::set_permissions(path, permissions).unwrap();
        assert!(
            !output.status.success()
                && String::from_utf8_lossy(&output.stderr).contains("PermissionDenied"),
            "{output:?}"
        );
        assert!(!dest.exists());
    }
    let failed = state.join("failed");
    FAIL_SPACE.set(Some("copy"));
    let error = export(&base, &failed, args[1], args[2]).unwrap_err();
    FAIL_SPACE.set(None);
    assert_eq!(error.raw_os_error(), Some(libc::ENOSPC));
    assert!(!dest.exists());
    assert_eq!(
        fs::read_dir(&base)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().as_bytes().starts_with(b".netcatty-export-"))
            .count(),
        1
    );
    let result = success(invoke(&args));
    assert!(result.contains(dest.to_str().unwrap()));
    check_sidecar(&dest.join("netcatty-gpui/desktop-state.json"));
    assert_eq!(dest.metadata().unwrap().permissions().mode() & 0o777, 0o700);
    assert!(!invoke(&args).status.success());
    assert_eq!(fs::read(stale.join("keep")).unwrap(), b"partial");
    // Remove all fallback paths from the worker's view before the first read.
    let isolated = tempfile::tempdir().unwrap();
    let copy = isolated.path().join("export");
    fs::rename(&dest, &copy).unwrap();
    worker(&copy, "restart");
    electron(&copy.join("netcatty"), "edited");
    worker(&copy, "restart");
    check_sidecar(&copy.join("netcatty-gpui/desktop-state.json"));
    check_sidecar(&denied);
    electron(&root, "original");
    worker(&base, "original");
    FAIL_SPACE.set(Some("published"));
    let error = export(&base, &failed, args[1], args[2]).unwrap_err();
    FAIL_SPACE.set(None);
    assert_eq!(error.kind(), io::ErrorKind::StorageFull);
    assert!(error.to_string().contains(dest.to_str().unwrap()));
    assert!(!invoke(&args).status.success());
    worker(&dest, "restart");
    assert_eq!(fs::read(stale.join("keep")).unwrap(), b"partial");
}
