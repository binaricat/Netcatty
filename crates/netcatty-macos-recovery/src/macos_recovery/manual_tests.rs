use super::*;
use upgrade_macos::handoff::manual::{check, record_build, retain};

#[test]
#[ignore = "requires signed old and new release copies"]
fn finder_replacement_preserves_profiles_and_allows_future_updates() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path();
    let app = base.join("Netcatty.app");
    let next = base.join("next/Netcatty.app");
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
    check(base, &app).unwrap();
    let profiles = ["netcatty", "netcatty-gpui"];
    for name in profiles {
        fs::create_dir(base.join(name)).unwrap();
        fs::write(base.join(name).join("original"), name).unwrap();
    }
    let intact = || {
        for name in profiles {
            assert_eq!(fs::read_dir(base.join(name)).unwrap().count(), 1);
            assert_eq!(
                fs::read_to_string(base.join(name).join("original")).unwrap(),
                name
            );
        }
    };
    check(base, &app).unwrap();
    exchange(&app, &next).unwrap();
    for _ in 0..2 {
        check(base, &app).unwrap();
        intact();
    }
    fs::remove_file(base.join(".netcatty-signed-build")).unwrap();
    fs::rename(&next, base.join("offline")).unwrap();
    check(base, &app).unwrap();
    assert!(base.join(".netcatty-signed-build").exists());
    intact();
    let state = base.join(".netcatty-upgrade");
    fs::create_dir_all(state.join("prepared")).unwrap();
    record_build(&state, &app).unwrap();
    use std::os::fd::AsRawFd;
    let lock = File::open(&app).unwrap();
    lock.try_lock().unwrap();
    let launch =
        || upgrade_macos::handoff::manual::check_launch(base, &app, Some(lock.as_raw_fd()));
    let old = base.join("offline");
    let meta = old.metadata().unwrap();
    fs::write(
        state.join("rollback-inode"),
        format!("{}:{}", meta.dev(), meta.ino()),
    )
    .unwrap();
    assert!(launch().is_err());
    intact();
    let rollback = base.join(".netcatty-rescue/Netcatty.app");
    fs::create_dir(rollback.parent().unwrap()).unwrap();
    fs::rename(&old, &rollback).unwrap();
    launch().unwrap();
    fs::rename(&rollback, &old).unwrap();
    drop(lock);
    for phase in ["pending", "failed", "healthy"] {
        assert!(check(base, &app).is_err());
        intact();
        let from = match phase {
            "pending" => "prepared",
            "failed" => "pending",
            _ => "failed",
        };
        fs::rename(state.join(from), state.join(phase)).unwrap();
    }
    for _ in 0..2 {
        check(base, &app).unwrap();
    }
    retain(base, &app).unwrap();
    fs::rename(base.join("offline"), &next).unwrap();
    // A completed update might belong to a different signed build.
    fs::write(state.join(".netcatty-signed-build"), "previous").unwrap();
    check(base, &app).unwrap();
    assert!(state.join("healthy").exists());
    retain(base, &app).unwrap();
    fs::rename(&state, base.join("history")).unwrap();
    check(base, &app).unwrap();
    fs::write(app.join("Contents/Resources/app-update.yml"), b"invalid").unwrap();
    assert!(check(base, &app).is_err());
    intact();
}
