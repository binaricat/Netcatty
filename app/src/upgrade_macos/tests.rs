use super::*;

#[cfg(not(netcatty_recovery_minimal))]
#[path = "roundtrip.rs"]
mod roundtrip;

fn stop(error: &io::Error) -> Option<&RecoveryStop> {
    error.get_ref()?.downcast_ref()
}

fn check_restart(base: &Path) {
    let expected = if base.join(".netcatty-upgrade/failed").is_dir() {
        RecoveryStop::AwaitingRollback
    } else {
        RecoveryStop::Restored
    };
    let error = Transaction::begin(base.into()).err().unwrap();
    assert_eq!(stop(&error), Some(&expected), "{error:?}");
}

fn exercise(case: &str, run: impl FnOnce(&Path)) {
    let base = std::env::temp_dir().join(format!("nc-upgrade-{}-{case}", std::process::id()));
    fs::create_dir(&base).unwrap();
    for name in PROFILES {
        for prefix in ["", ".netcatty-upgrade/prepared"] {
            let dir = base.join(prefix).join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("data"), name).unwrap();
        }
    }
    run(&base);
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn every_interrupted_directory_barrier_preserves_originals() {
    for (phase, steps) in [("begin", 2..=10), ("restore", 1..=12)] {
        for step in steps {
            exercise(&format!("{phase}-{step}"), |base| {
                if phase == "restore" {
                    drop(Transaction::begin(base.into()).unwrap().unwrap());
                    for name in PROFILES {
                        fs::write(base.join(name).join("data"), "partial").unwrap();
                    }
                }
                FAIL_SYNC.with(|n| n.set(step));
                let error = Transaction::begin(base.into()).err().unwrap();
                assert_eq!(error.to_string(), "injected directory sync failure");
                for _ in 0..2 {
                    check_restart(base);
                    assert!(base.join(".netcatty-upgrade/failed").is_dir());
                    for name in PROFILES {
                        assert_eq!(
                            fs::read_to_string(base.join(name).join("data")).unwrap(),
                            name
                        );
                    }
                }
            });
        }
    }
}

#[test]
fn inherited_descriptor_does_not_extend_transaction() {
    use std::io::{Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixStream;
    use std::os::unix::process::CommandExt;
    exercise("inherited", |base| {
        let tx = Transaction::begin(base.into()).unwrap().unwrap();
        let fd = tx._lock.0.as_raw_fd();
        let (mut parent, child) = UnixStream::pair().unwrap();
        child
            .set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .unwrap();
        parent
            .set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .unwrap();
        let socket = child.as_raw_fd();
        let worker = std::thread::spawn(move || {
            let mut cmd = std::process::Command::new("/usr/bin/true");
            // SAFETY: between fork and exec only use async-signal-safe syscalls.
            unsafe {
                cmd.pre_exec(move || {
                    let mut byte = libc::fcntl(fd, libc::F_GETFD) as u8;
                    if libc::write(socket, (&byte as *const u8).cast(), 1) != 1
                        || libc::read(socket, (&mut byte as *mut u8).cast(), 1) != 1
                    {
                        libc::_exit(2);
                    }
                    Ok(())
                });
            }
            let status = cmd.status().unwrap();
            drop(child);
            assert!(status.success());
        });
        let mut flags = [0];
        parent.read_exact(&mut flags).unwrap();
        let busy = Transaction::begin(base.into()).err();
        tx.commit().unwrap();
        drop(tx);
        let reopened = Transaction::begin(base.into());
        parent.write_all(&[1]).unwrap();
        worker.join().unwrap();
        assert_eq!(flags[0], libc::FD_CLOEXEC as u8);
        assert_eq!(busy.unwrap().kind(), io::ErrorKind::WouldBlock);
        assert!(reopened.unwrap().is_none());
    });
}

#[test]
fn interrupted_restore_is_repeatable() {
    exercise("rollback", |base| {
        let tx = Transaction::begin(base.into()).unwrap().unwrap();
        assert_eq!(
            Transaction::begin(base.into()).err().unwrap().kind(),
            io::ErrorKind::WouldBlock
        );
        for name in PROFILES {
            fs::write(base.join(name).join("data"), "partial").unwrap();
        }
        fs::rename(
            base.join("netcatty"),
            tx.state.join("pending/netcatty.rejected"),
        )
        .unwrap();
        drop(tx);
        for _ in 0..2 {
            check_restart(base);
            for name in PROFILES {
                assert_eq!(
                    fs::read_to_string(base.join(name).join("data")).unwrap(),
                    name
                );
            }
        }
    });
}

#[test]
fn visible_commit_requires_a_successful_barrier_even_on_restart() {
    for step in [1, 2] {
        exercise(&format!("sync-{step}"), |base| {
            let tx = Transaction::begin(base.into()).unwrap().unwrap();
            let live = base.join("netcatty/data");
            fs::write(&live, "new").unwrap();
            FAIL_SYNC.with(|n| n.set(step));
            assert_eq!(
                tx.commit().unwrap_err().to_string(),
                "injected directory sync failure"
            );
            drop(tx);
            for _ in 0..2 {
                FAIL_SYNC.with(|n| n.set(1));
                assert_eq!(
                    Transaction::begin(base.into()).err().unwrap().to_string(),
                    "injected directory sync failure"
                );
                assert_eq!(fs::read_to_string(&live).unwrap(), "new");
            }
            assert!(Transaction::begin(base.into()).unwrap().is_none());
            assert_eq!(fs::read_to_string(&live).unwrap(), "new");
            assert_eq!(
                fs::read_to_string(base.join(".netcatty-upgrade/healthy/netcatty.original/data"))
                    .unwrap(),
                "netcatty"
            );
        });
    }
}

#[test]
fn competing_recovery_processes() {
    use std::process::{Command, Stdio, exit};
    const CASE: &str = "NETCATTY_RECOVERY_RACER";
    if std::env::var_os(CASE).is_some() {
        crate::upgrade_startup::begin_or_exit(
            || {
                let error = Transaction::begin(std::env::current_dir().unwrap())
                    .err()
                    .unwrap();
                let outcome = match stop(&error) {
                    Some(RecoveryStop::Restored) => "restored",
                    Some(RecoveryStop::AwaitingRollback) => "waiting",
                    None if error.kind() == io::ErrorKind::WouldBlock => "busy",
                    None => panic!("{error:?}"),
                };
                fs::write(std::process::id().to_string(), outcome).unwrap();
                Err(error.to_string())
            },
            is_pending,
            || exit(1),
        );
        File::create_new("services-started").unwrap();
        return;
    }
    exercise("racers", |base| {
        let spawn = || {
            Command::new(std::env::current_exe().unwrap())
                .arg("competing_recovery_processes")
                .env(CASE, "1")
                .current_dir(base)
                .stdout(Stdio::null())
                .spawn()
                .unwrap()
        };
        let outcome = |mut child: std::process::Child| {
            assert_eq!(child.wait().unwrap().code(), Some(1));
            fs::read_to_string(base.join(child.id().to_string())).unwrap()
        };
        let tx = Transaction::begin(base.into()).unwrap().unwrap();
        for name in PROFILES {
            fs::write(base.join(name).join("data"), "partial").unwrap();
        }
        assert_eq!(outcome(spawn()), "busy");
        exercise("independent", |other| {
            Transaction::begin(other.into())
                .unwrap()
                .unwrap()
                .commit()
                .unwrap()
        });
        drop(tx);
        let racers: Vec<_> = (0..6).map(|_| spawn()).collect();
        assert_eq!(
            racers
                .into_iter()
                .map(outcome)
                .filter(|s| s == "restored")
                .count(),
            1
        );
        assert_eq!(outcome(spawn()), "waiting");
        assert!(!base.join("services-started").exists());
        for name in PROFILES {
            assert_eq!(
                fs::read_to_string(base.join(name).join("data")).unwrap(),
                name
            );
            assert_eq!(
                fs::read_to_string(
                    base.join(format!(".netcatty-upgrade/failed/{name}.rejected/data"))
                )
                .unwrap(),
                "partial"
            );
        }
    });
}

#[test]
fn committing_restart_gates_services() {
    use std::process::{Command, exit};
    const CASE: &str = "NETCATTY_COMMITTING_RESTART_TEST";
    if let Ok(mode) = std::env::var(CASE) {
        if mode == "fail" {
            FAIL_SYNC.with(|n| n.set(1));
        }
        crate::upgrade_startup::begin_or_exit(
            || {
                let tx = Transaction::begin(std::env::current_dir().unwrap())
                    .map_err(|e| e.to_string())?;
                *ACTIVE.lock().unwrap() = tx;
                Ok(())
            },
            is_pending,
            || exit(1),
        );
        assert!(!crate::upgrade_startup::pending());
        File::create_new("services-started").unwrap();
        return;
    }
    exercise("restart-gate", |base| {
        let tx = Transaction::begin(base.into()).unwrap().unwrap();
        FAIL_SYNC.with(|n| n.set(1));
        assert!(tx.commit().is_err());
        drop(tx);
        for mode in ["fail", "fail", "success"] {
            let output = Command::new(std::env::current_exe().unwrap())
                .arg("committing_restart_gates_services")
                .env(CASE, mode)
                .current_dir(base)
                .output()
                .unwrap();
            let failed = mode == "fail";
            assert_eq!(output.status.code(), Some(i32::from(failed)), "{output:?}");
            assert_eq!(base.join("services-started").exists(), !failed);
            assert_eq!(base.join(".netcatty-upgrade/committing").exists(), failed);
            assert_eq!(base.join(".netcatty-upgrade/healthy").exists(), !failed);
        }
    });
}

#[test]
fn healthy_never_restores_stale_files() {
    exercise("healthy", |base| {
        Transaction::begin(base.into())
            .unwrap()
            .unwrap()
            .commit()
            .unwrap();
        let path = base.join("netcatty/data");
        fs::write(&path, "new").unwrap();
        assert!(Transaction::begin(base.into()).unwrap().is_none());
        assert_eq!(fs::read_to_string(path).unwrap(), "new");
    });
}

#[test]
fn refuses_symlink_before_moving_originals() {
    exercise("link", |base| {
        let staged = base.join(".netcatty-upgrade/prepared/netcatty-gpui");
        fs::remove_dir_all(&staged).unwrap();
        std::os::unix::fs::symlink(base, staged).unwrap();
        assert!(Transaction::begin(base.into()).is_err());
        assert!(!base.join(".netcatty-upgrade/pending").exists());
    });
}
