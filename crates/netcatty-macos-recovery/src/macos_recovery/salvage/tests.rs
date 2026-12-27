use super::*;
use std::os::unix::process::ExitStatusExt;

mod permissions;

#[test]
fn recover_pair_without_overwriting() {
    const CHILD: &str = "NC_SALVAGE_TEST";
    if let Ok(id) = std::env::var(CHILD) {
        if let Ok(mode) = std::env::var("NC_EXPORT_STEP") {
            let base = std::env::current_dir().unwrap();
            let args = vec![id.into(), "2.0.1".into()];
            match mode.as_str() {
                "publish" => {
                    FAIL_SPACE.set(Some("published"));
                    let error = run(&base, false, args).unwrap_err();
                    assert_eq!(error.kind(), io::ErrorKind::StorageFull);
                    eprintln!("{error}");
                }
                "list" => run(&base, true, vec![]).unwrap(),
                "retry" => {
                    let error = run(&base, false, args).unwrap_err();
                    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
                    eprintln!("{error}");
                }
                "recover" => run(&base, false, args).unwrap(),
                _ => unreachable!(),
            }
            return;
        }
        run(
            &std::env::current_dir().unwrap(),
            false,
            vec![id.into(), "2.0.1".into()],
        )
        .unwrap();
        panic!("expected interruption");
    }
    for archived in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let state = base.join(".netcatty-upgrade");
        let prepared = state.join("prepared");
        for name in NAMES {
            fs::create_dir_all(prepared.join(name)).unwrap();
            fs::write(prepared.join(name).join("data"), name).unwrap();
            fs::create_dir(base.join(name)).unwrap();
            fs::write(base.join(name).join("data"), "old").unwrap();
        }
        record(&prepared, "2.0.1").unwrap();
        upgrade_macos::exercise_candidate(base, false);
        for name in NAMES {
            fs::write(base.join(name).join("data"), name).unwrap();
        }
        upgrade_macos::after_exit(base, || Ok(())).unwrap();
        let state = if archived {
            let history = base.join(".netcatty-history-test");
            fs::create_dir(&history).unwrap();
            fs::rename(state, history.join("transaction")).unwrap();
            history.join("transaction")
        } else {
            state
        };
        let failed = state.join("failed");
        let (id, version) = inspect(&failed).unwrap();
        run(base, true, vec![]).unwrap();
        let recover = || run(base, false, vec![id.clone().into(), version.clone().into()]);
        let dest = base.join(format!("Netcatty Recovered {version} {id}"));
        fs::create_dir(state.join("healthy")).unwrap();
        assert!(recover().is_err());
        fs::remove_dir(state.join("healthy")).unwrap();
        assert!(run(base, false, vec![id.clone().into(), "2.0.0".into()]).is_err());
        let native = failed.join("netcatty-gpui.rejected");
        let hold = base.join("hold");
        fs::rename(&native, &hold).unwrap();
        assert!(recover().is_err());
        fs::create_dir(&native).unwrap();
        assert!(recover().is_err());
        fs::remove_dir(&native).unwrap();
        std::os::unix::fs::symlink(&hold, &native).unwrap();
        assert!(recover().is_err());
        fs::remove_file(&native).unwrap();
        fs::rename(&hold, &native).unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .arg("recover_pair_without_overwriting")
            .current_dir(base)
            .env(CHILD, &id)
            .env("NC_TEST_INTERRUPT", "during-export")
            .status()
            .unwrap();
        assert_eq!(status.signal(), Some(libc::SIGKILL));
        assert!(!dest.exists());
        fs::create_dir(&dest).unwrap();
        assert_eq!(recover().unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        fs::remove_dir(&dest).unwrap();
        let step = |mode: &str| {
            let output = Command::new(std::env::current_exe().unwrap())
                .args(["recover_pair_without_overwriting", "--nocapture"])
                .current_dir(base)
                .env(CHILD, &id)
                .env("NC_EXPORT_STEP", mode)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            eprintln!("{mode}: {text}");
            assert_eq!(text.contains("Recovered offline copy:"), mode == "recover");
            assert!(text.contains(dest.to_str().unwrap()));
            text
        };
        assert!(step("publish").contains("directory sync failed"));
        let saved = base.join("saved export");
        for name in NAMES {
            let data = dest.join(name).join("data");
            assert_eq!(fs::read_to_string(&data).unwrap(), name);
            fs::write(data, "saved edit").unwrap();
        }
        for _ in 0..2 {
            assert!(step("list").contains(&format!("--export-rejected {id} {version}")));
            step("retry");
        }
        fs::rename(&dest, &saved).unwrap();
        step("recover");
        for name in NAMES {
            assert_eq!(
                fs::read_to_string(saved.join(name).join("data")).unwrap(),
                "saved edit"
            );
            let data = dest.join(name).join("data");
            assert_eq!(fs::read_to_string(&data).unwrap(), name);
            fs::write(data, "later").unwrap();
        }
        assert!(recover().is_err());
        for name in NAMES {
            assert_eq!(
                fs::read_to_string(base.join(name).join("data")).unwrap(),
                "old"
            );
            assert_eq!(
                fs::read_to_string(dest.join(name).join("data")).unwrap(),
                "later"
            );
            assert_eq!(
                fs::read_to_string(failed.join(format!("{name}.rejected/data"))).unwrap(),
                name
            );
        }
    }
}
