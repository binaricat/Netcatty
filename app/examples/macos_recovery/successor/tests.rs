use super::*;
use std::os::unix::process::ExitStatusExt;
use upgrade_macos::handoff::needs_recovery;

#[test]
fn worker() {
    let Some(root) = std::env::var_os("NC_TEST_RECOVERY_ROOT") else {
        return;
    };
    let base = Path::new(&root);
    let app = base.join("Netcatty.app");
    let next = base.join(".tmpStage/Netcatty.app");
    let state = base.join(".netcatty-upgrade");
    match std::env::var("NC_TEST_ACTION").unwrap().as_str() {
        "install" => {
            let old = File::open(&app).unwrap();
            let new = File::open(&next).unwrap();
            old.try_lock().unwrap();
            new.try_lock().unwrap();
            replace_and_watch(base, &app, &next, new, old).unwrap();
        }
        "open" => {
            let mut dispatched = false;
            if state.exists()
                && upgrade_macos::handoff::gate(&state, &app, || {
                    dispatched = true;
                    Ok(())
                })
                .is_err()
            {
                assert!(dispatched);
                recover(base, &app).unwrap();
                return;
            }
            fs::write(base.join("service"), b"started").unwrap();
        }
        "dispatch" => {
            crate::upgrade_startup::begin_or_exit(
                || {
                    let base = std::path::PathBuf::from(
                        std::env::var_os("NC_TEST_RECOVERY_ROOT").unwrap(),
                    );
                    upgrade_macos::handoff::gate(
                        &base.join(".netcatty-upgrade"),
                        &base.join("Netcatty.app"),
                        || {
                            Command::new(std::env::current_exe()?)
                                .args(["--exact", "macos_recovery::successor::tests::worker"])
                                .env("NC_TEST_ACTION", "resume")
                                .env("NC_TEST_PID", std::process::id().to_string())
                                .spawn()?;
                            Ok(())
                        },
                    )
                    .map_err(|e| e.to_string())
                },
                upgrade_macos::is_pending,
                || std::process::exit(1),
            );
            fs::write(base.join("service"), b"premature").unwrap();
        }
        "candidate" => {
            upgrade_macos::handoff::gate(&state, &app, || panic!("supervised launch rejected"))
                .unwrap();
            upgrade_macos::exercise_candidate(base, true);
        }
        "resume" => {
            wait_for_exit(std::env::var("NC_TEST_PID").unwrap().parse().unwrap()).unwrap();
            recover(base, &app).unwrap();
            fs::write(base.join("resumed"), b"done").unwrap();
        }
        _ => panic!(),
    }
}

#[test]
#[ignore = "signed 1.2.3 and 1.2.4 copies required"]
fn kill_at_exchange_and_resume() {
    for point in [
        "before-swap",
        "after-swap",
        "before-monitor",
        "before-spawn",
        "healthy",
    ] {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let app = base.join("Netcatty.app");
        let next = base.join(".tmpStage/Netcatty.app");
        for (key, path) in [
            ("NETCATTY_OLD_FIXTURE", &app),
            ("NETCATTY_SIGNED_FIXTURE", &next),
        ] {
            assert!(
                Command::new("/usr/bin/ditto")
                    .arg(std::env::var_os(key).unwrap())
                    .arg(path)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let old = app.metadata().unwrap().ino();
        let new = next.metadata().unwrap().ino();
        let state = base.join(".netcatty-upgrade");
        let data = base.join("netcatty/data");
        fs::create_dir(base.join("netcatty")).unwrap();
        fs::write(&data, b"old").unwrap();
        fs::create_dir(base.join("netcatty-gpui")).unwrap();
        fs::write(base.join("netcatty-gpui/data"), b"native").unwrap();
        let run = |action: &str, stop: &str| {
            let status = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "macos_recovery::successor::tests::worker"])
                .env("NC_TEST_ACTION", action)
                .env("NC_TEST_INTERRUPT", stop)
                .env("NC_TEST_RECOVERY_ROOT", base)
                .status()
                .unwrap();
            if action == "dispatch" {
                assert_eq!(status.code(), Some(1));
            } else if stop.is_empty() {
                assert!(status.success());
            } else {
                assert_eq!(status.signal(), Some(libc::SIGKILL));
            }
            eprintln!("{point}: {action}/{stop} {status}");
        };
        run(
            "install",
            if point == "healthy" {
                "before-spawn"
            } else {
                point
            },
        );
        assert_eq!(
            app.metadata().unwrap().ino(),
            if point == "before-swap" { old } else { new }
        );
        assert!(needs_recovery(&state, &app, None).unwrap());
        if point == "healthy" {
            let lock = File::open(&app).unwrap();
            lock.try_lock().unwrap();
            let mut child = Command::new(std::env::current_exe().unwrap());
            child
                .args(["--exact", "macos_recovery::successor::tests::worker"])
                .env("NC_TEST_ACTION", "candidate")
                .env("NC_TEST_RECOVERY_ROOT", base);
            monitor(base, &app, &next, &mut child, lock, true).unwrap();
            assert!(state.join("healthy").is_dir());
            fs::write(&data, b"later").unwrap();
            for _ in 0..2 {
                recover(base, &app).unwrap();
                run("open", "");
            }
            assert_eq!(fs::read(&data).unwrap(), b"later");
            assert_eq!(app.metadata().unwrap().ino(), new);
            assert!(base.join("service").exists());
            continue;
        }
        if point == "before-spawn" {
            upgrade_macos::exercise_candidate(base, false);
            run("open", "mid-restore");
            assert_eq!(fs::read(&data).unwrap(), b"old");
            assert_eq!(
                fs::read(base.join("netcatty-gpui/data")).unwrap(),
                b"candidate"
            );
            run("open", "restored-data");
            assert_eq!(fs::read(&data).unwrap(), b"old");
            run("open", "after-swap");
            assert_eq!(app.metadata().unwrap().ino(), old);
        }
        if point == "before-monitor" {
            run("dispatch", "");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while !base.join("resumed").exists() {
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        } else {
            run("open", "");
        }
        assert!(!base.join("service").exists());
        assert!(!state.exists());
        run("open", "");
        assert!(base.join("service").exists());
        assert_eq!(app.metadata().unwrap().ino(), old);
        assert_eq!(next.metadata().unwrap().ino(), new);
        assert_eq!(
            fs::read(base.join("netcatty-gpui/data")).unwrap(),
            b"native"
        );
        assert_eq!(fs::read(&data).unwrap(), b"old");
    }
}
