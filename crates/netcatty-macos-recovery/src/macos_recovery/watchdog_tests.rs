use super::*;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};

fn worker(base: &Path, role: &str) -> Command {
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.current_dir(base)
        .args(["--exact", "macos_recovery::watchdog_tests::process"])
        .env("NC_WATCH_ROLE", role);
    cmd
}

#[test]
fn process() {
    let Ok(role) = std::env::var("NC_WATCH_ROLE") else {
        return;
    };
    let base = std::env::current_dir().unwrap();
    if role == "window" {
        let home = base.parent().unwrap().parent().unwrap();
        fs::create_dir(home.join("tmp")).unwrap();
        let mut child = Command::new("/bin/sh");
        child
            .env_clear()
            .current_dir(home)
            .env("HOME", home)
            .env("TMPDIR", home.join("tmp"))
            .env("NETCATTY_UI_TEST_PROFILE", base.join("netcatty-gpui"))
            .args([
                "-c",
                "echo $$ > candidate.pid; exec \"$1\" --upgrade-window-probe timeout",
                "probe",
            ])
            .arg(std::env::var_os("NETCATTY_WINDOW_PROBE").unwrap());
        supervise(
            &base,
            &base.join("Netcatty.app"),
            &base.join(".netcatty-rescue/Netcatty.app"),
            &mut child,
        )
        .unwrap();
        return;
    }
    if role == "monitor" {
        supervise(
            &base,
            &base.join("Netcatty.app"),
            &base.join(".netcatty-rescue/Netcatty.app"),
            &mut worker(&base, "candidate"),
        )
        .unwrap();
        return;
    }
    let mut socket = UnixStream::connect("control").unwrap();
    let healthy = base.join("commit").exists();
    upgrade_macos::handoff::manual::check(&base, &base.join("Netcatty.app")).unwrap();
    if healthy {
        // Simulate a delayed authorization reply without opening any Keychain.
        let mut reply = [0];
        socket.read_exact(&mut reply).unwrap();
        assert_eq!(reply, *b"y");
    }
    upgrade_macos::exercise_candidate(&base, healthy);
    socket.write_all(b"ready").unwrap();
    let mut action = [0];
    if socket.read_exact(&mut action).is_ok() && action == *b"x" {
        std::process::exit(42);
    }
}

fn stalled_window(base: &Path, app: &Path, previous: &Path) {
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    let saved = previous.metadata().unwrap().ino();
    let installed = app.metadata().unwrap().ino();
    let log = base.join("diagnostic");
    let mut helper = worker(base, "window")
        .process_group(0)
        .stderr(File::create_new(&log).unwrap())
        .spawn()
        .unwrap();
    let start = std::time::Instant::now();
    let pause = || {
        assert!(
            start.elapsed().as_secs() < 60,
            "{:?}",
            fs::read_to_string(&log)
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    while !base.join("stalled").exists() || !fs::read_to_string(&log).unwrap().contains("Ctrl-C") {
        assert!(
            helper.try_wait().unwrap().is_none(),
            "{:?}",
            fs::read_to_string(&log)
        );
        pause();
    }
    let pid: i32 = fs::read_to_string(base.ancestors().nth(2).unwrap().join("candidate.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(pid > 1);
    // SAFETY: the helper leads a private process group, as does its test candidate.
    unsafe {
        assert_eq!(libc::getpgid(pid), pid);
        assert_eq!(libc::kill(-(helper.id() as i32), libc::SIGINT), 0);
    }
    assert_eq!(helper.wait().unwrap().signal(), Some(libc::SIGINT));
    let resume = || resume_upgrade(base, app, previous);
    let blocked = resume().is_err();
    let unchanged = app.metadata().unwrap().ino() == installed;
    // Simulate the operator quitting only this disposable, deliberately stalled probe.
    // SAFETY: check the private group again after interrupting the helper.
    unsafe {
        assert_eq!(libc::getpgid(pid), pid);
        assert_eq!(libc::kill(pid, libc::SIGTERM), 0);
        while libc::kill(pid, 0) == 0 {
            pause();
        }
    }
    assert!(blocked && unchanged);
    assert_eq!(
        fs::read_to_string(base.join("events")).unwrap(),
        "restore false true\nopened false true\nusable false true\n"
    );
    for _ in 0..2 {
        resume().unwrap();
        assert_eq!(app.metadata().unwrap().ino(), saved);
        for name in ["netcatty", "netcatty-gpui"] {
            assert_eq!(
                fs::read_to_string(base.join(name).join("latest")).unwrap(),
                format!("before-swap:{name}")
            );
            assert_eq!(
                fs::read_to_string(base.join(format!(
                    ".netcatty-upgrade/failed/{name}.rejected/candidate-only"
                )))
                .unwrap(),
                format!("pending:{name}")
            );
        }
    }
    println!(
        "GPUI stalled: warning, helper SIGINT, live refusal, confirmed exit and two recoveries passed"
    );
}

#[test]
#[ignore = "requires two signed release copies"]
fn live_candidate_and_interrupted_monitor() {
    let mut modes = vec!["error", "interrupted", "healthy"];
    if std::env::var_os("NETCATTY_WINDOW_PROBE").is_some() {
        modes.push("window");
    }
    for mode in modes {
        let temp = tempfile::Builder::new()
            .prefix("nc-window-")
            .tempdir_in("/private/tmp")
            .unwrap();
        let root = temp.path().join("Library/Application Support");
        let base = if mode == "window" {
            fs::create_dir_all(&root).unwrap();
            root.as_path()
        } else {
            temp.path()
        };
        let app = base.join("Netcatty.app");
        let previous = base.join(".netcatty-rescue/Netcatty.app");
        let staged = base.join("stage/Netcatty.app");
        for (key, path) in [
            ("NETCATTY_OLD_FIXTURE", &app),
            ("NETCATTY_SIGNED_FIXTURE", &staged),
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
        let inode = || app.metadata().unwrap().ino();
        let profiles = ["netcatty", "netcatty-gpui"];
        for name in profiles {
            fs::create_dir(base.join(name)).unwrap();
            fs::write(base.join(name).join("data"), name).unwrap();
        }
        rescue::protect(base, &app, &staged, previous.parent().unwrap()).unwrap();
        if mode == "window" {
            for name in profiles {
                fs::write(
                    base.join(name).join("latest"),
                    format!("before-swap:{name}"),
                )
                .unwrap();
            }
        }
        exchange(&app, &staged).unwrap();
        let new = inode();
        let old = previous.metadata().unwrap().ino();
        let resume = || resume_upgrade(base, &app, &previous);
        assert!(resume().is_err());
        if mode == "window" {
            stalled_window(base, &app, &previous);
            continue;
        }
        if mode == "healthy" {
            fs::write(base.join("commit"), []).unwrap();
        }
        let listener = UnixListener::bind(base.join("control")).unwrap();
        listener.set_nonblocking(true).unwrap();
        let log = base.join("diagnostic");
        let gui = std::env::var_os("NETCATTY_TEST_PANEL").is_some();
        let mut command = worker(base, "monitor");
        if gui && mode == "interrupted" {
            command.env("NETCATTY_TEST_PANEL", base.join("missing-panel"));
        }
        let mut monitor = command
            .stderr(File::create_new(&log).unwrap())
            .spawn()
            .unwrap();
        let start = std::time::Instant::now();
        let pause = || {
            assert!(start.elapsed().as_secs() < 60, "test handshake stalled");
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        let mut socket = loop {
            match listener.accept() {
                Ok((s, _)) => break s,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
                Err(e) => panic!("{e}"),
            }
        };
        socket.set_nonblocking(false).unwrap();
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(15)))
            .unwrap();
        if mode == "healthy" || gui {
            while !fs::read_to_string(&log).unwrap().contains("Ctrl-C") {
                assert!(monitor.try_wait().unwrap().is_none());
                pause();
            }
            if gui {
                println!("panel case {mode} monitor {}", monitor.id());
                std::thread::sleep(std::time::Duration::from_secs(4));
                assert!(monitor.try_wait().unwrap().is_none());
                let diagnostic = fs::read_to_string(&log).unwrap();
                assert_eq!(
                    diagnostic.matches("panel spawned").count(),
                    usize::from(mode != "interrupted"),
                    "{diagnostic}"
                );
            }
            assert!(resume().is_err());
            assert_eq!(inode(), new);
        }
        if mode == "healthy" {
            socket.write_all(b"y").unwrap();
        }
        let mut ready = [0; 5];
        socket.read_exact(&mut ready).unwrap();
        assert_eq!(&ready, b"ready");
        if mode == "healthy" {
            while monitor.try_wait().unwrap().is_none() {
                pause();
            }
            assert!(monitor.wait().unwrap().success());
            assert_eq!(
                fs::read_to_string(&log)
                    .unwrap()
                    .matches("Netcatty is still starting")
                    .count(),
                1
            );
            File::open(&app).unwrap().try_lock().unwrap();
            for name in profiles {
                fs::write(base.join(name).join("data"), b"later").unwrap();
            }
            resume().unwrap();
        } else {
            assert!(monitor.try_wait().unwrap().is_none());
            assert!(resume().is_err());
            if mode == "interrupted" {
                monitor.kill().unwrap();
                assert!(!monitor.wait().unwrap().success());
                assert!(resume().is_err());
            }
            for name in profiles {
                assert_eq!(
                    fs::read(base.join(name).join("data")).unwrap(),
                    b"candidate"
                );
            }
        }
        assert_eq!(inode(), new);
        socket
            .write_all(if mode == "error" { b"x" } else { b"q" })
            .unwrap();
        assert_eq!(socket.read(&mut ready).unwrap(), 0);
        if mode == "error" {
            assert!(monitor.wait().unwrap().success());
        }
        while File::open(&app).unwrap().try_lock().is_err() {
            pause();
        }
        for _ in 0..2 {
            resume().unwrap();
            assert_eq!(inode(), if mode == "healthy" { new } else { old });
            for name in profiles {
                assert_eq!(
                    fs::read_to_string(base.join(name).join("data")).unwrap(),
                    if mode == "healthy" { "later" } else { name }
                );
            }
        }
    }
}
