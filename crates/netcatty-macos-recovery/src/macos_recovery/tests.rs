use super::*;

#[test]
#[ignore = "requires signed old and new release copies"]
fn signed_fallback_after_reaping_candidate() {
    let fixture = std::env::var_os("NETCATTY_SIGNED_FIXTURE").unwrap();
    for mode in [
        "spawn-error",
        "killed",
        "interrupted",
        "healthy",
        "untrusted",
    ] {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let app = base.join("Netcatty.app");
        let previous = base.join(".netcatty-rescue/Netcatty.app");
        let staged = base.join("stage/Netcatty.app");
        let state = base.join(".netcatty-upgrade");
        assert!(
            Command::new("/usr/bin/ditto")
                .arg(std::env::var_os("NETCATTY_OLD_FIXTURE").unwrap())
                .arg(&app)
                .status()
                .unwrap()
                .success()
        );
        fs::create_dir_all(base.join("netcatty/Local Storage/leveldb")).unwrap();
        fs::write(base.join("netcatty/Local Storage/leveldb/LOCK"), b"").unwrap();
        fs::write(base.join("netcatty/opaque"), b"unknown").unwrap();
        assert!(
            Command::new("/usr/bin/ditto")
                .arg(&fixture)
                .arg(&staged)
                .status()
                .unwrap()
                .success()
        );
        rescue::protect(base, &app, &staged, previous.parent().unwrap()).unwrap();
        exchange(&app, &staged).unwrap();
        let candidate = app.metadata().unwrap().ino();
        let old = previous.metadata().unwrap().ino();
        let mut child = Command::new("/bin/sh");
        child.current_dir(base).arg("-c").arg(match mode {
            "healthy" => "mv .netcatty-upgrade/prepared .netcatty-upgrade/healthy; echo new > data; kill -9 $$",
            "killed" => "mv .netcatty-upgrade/prepared .netcatty-upgrade/pending; echo done > exited; kill -9 $$",
            _ => "exit 1",
        });
        if mode == "spawn-error" {
            child = Command::new(base.join("missing"));
        }
        if mode == "interrupted" {
            fs::create_dir_all(state.join("prepared")).unwrap();
            fs::rename(state.join("prepared"), state.join("pending")).unwrap();
            fs::create_dir(state.join("pending/netcatty.original")).unwrap();
            fs::write(state.join("pending/netcatty.original/data"), b"before").unwrap();
            fs::rename(
                base.join("netcatty"),
                state.join("pending/netcatty.rejected"),
            )
            .unwrap();
        }
        if mode == "untrusted" {
            fs::write(
                previous.join("Contents/Resources/app-update.yml"),
                b"altered",
            )
            .unwrap();
            assert!(supervise(base, &app, &previous, &mut child).is_err());
            assert_eq!(app.metadata().unwrap().ino(), candidate);
            continue;
        }
        for _ in 0..2 {
            supervise(base, &app, &previous, &mut child).unwrap();
            if mode == "healthy" {
                assert_eq!(app.metadata().unwrap().ino(), candidate);
                assert_eq!(fs::read(base.join("data")).unwrap(), b"new\n");
            } else {
                assert_eq!(app.metadata().unwrap().ino(), old);
                assert_eq!(previous.metadata().unwrap().ino(), candidate);
                assert!(state.join("failed").is_dir());
            }
        }
        if mode == "interrupted" {
            assert_eq!(fs::read(base.join("netcatty/data")).unwrap(), b"before");
        }
        if mode == "killed" {
            assert!(base.join("exited").exists());
        }
    }
}
