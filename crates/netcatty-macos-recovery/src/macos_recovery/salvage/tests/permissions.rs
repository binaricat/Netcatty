use super::*;

fn tool(cmd: &str, args: &[&str], path: &Path) -> Vec<u8> {
    let result = Command::new(cmd).args(args).arg(path).output().unwrap();
    assert!(result.status.success(), "{result:?}");
    result.stdout
}

fn verify(root: &Path, expected: &[u8]) {
    for (name, mode) in [("", 0o750), ("note", 0o640), ("LOCK", 0o600)] {
        let path = root.join(name);
        let stat = path.metadata().unwrap();
        assert_eq!(stat.permissions().mode() & 0o7777, mode);
        assert_eq!(stat.uid(), root.parent().unwrap().metadata().unwrap().uid());
        assert_eq!(stat.gid(), root.parent().unwrap().metadata().unwrap().gid());
        let acl = String::from_utf8(tool("/bin/ls", &["-led"], &path)).unwrap();
        assert!(acl.contains("group:everyone deny writeextattr"), "{acl}");
        let attr = tool("/usr/bin/xattr", &["-px", "org.netcatty.test"], &path);
        assert_eq!(
            String::from_utf8(attr)
                .unwrap()
                .split_whitespace()
                .collect::<String>(),
            "00FF38"
        );
    }
    assert_eq!(fs::read(root.join("note")).unwrap(), expected);
    assert!(fs::read(root.join("LOCK")).unwrap().is_empty());
}

#[test]
fn metadata_through_backup_rollback_and_export() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path();
    let prepared = base.join(".netcatty-upgrade/prepared");
    fs::create_dir_all(&prepared).unwrap();
    let mut locks = Vec::new();
    for name in NAMES {
        let root = base.join(name);
        fs::create_dir(&root).unwrap();
        fs::write(root.join("note"), b"old").unwrap();
        fs::write(root.join("LOCK"), []).unwrap();
        for (entry, mode) in [("", 0o750), ("note", 0o640), ("LOCK", 0o600)] {
            let path = root.join(entry);
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
            tool(
                "/usr/bin/xattr",
                &["-wx", "org.netcatty.test", "00ff38"],
                &path,
            );
            tool("/bin/chmod", &["+a", "everyone deny writeextattr"], &path);
        }
        verify(&root, b"old");
        prepare::copy_tree(&root, &prepared.join(name), &mut locks).unwrap();
        verify(&prepared.join(name), b"old");
        let probe = Command::new("/usr/bin/python3")
            .args([
                "-c",
                r#"
import fcntl, sys
with open('LOCK', 'r+') as f:
    try: fcntl.lockf(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError: sys.exit(0)
    sys.exit(1)
"#,
            ])
            .current_dir(&root)
            .status()
            .unwrap();
        assert!(probe.success(), "copy released the source database lock");
    }
    drop(locks);
    record(&prepared, "2.0.1").unwrap();
    upgrade_macos::exercise_candidate(base, false);
    for name in NAMES {
        fs::write(base.join(name).join("note"), b"new").unwrap();
    }
    upgrade_macos::after_exit(base, || Ok(())).unwrap();
    let failed = base.join(".netcatty-upgrade/failed");
    let (id, version) = inspect(&failed).unwrap();
    let saved = export(base, &failed, &id, &version).unwrap();
    for name in NAMES {
        verify(&saved.join(name), b"new");
    }
    let restored = base.join("isolated");
    fs::rename(&saved, &restored).unwrap();
    for name in NAMES {
        verify(&base.join(name), b"old");
        verify(&failed.join(format!("{name}.rejected")), b"new");
        verify(&restored.join(name), b"new");
    }
}

#[test]
fn quarantine_is_kept_exact_or_export_is_refused() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path();
    let prepared = base.join(".netcatty-upgrade/prepared");
    for name in NAMES {
        fs::create_dir_all(prepared.join(name)).unwrap();
        fs::create_dir(base.join(name)).unwrap();
    }
    record(&prepared, "2.0.1").unwrap();
    upgrade_macos::exercise_candidate(base, false);
    let note = base.join("netcatty/note");
    fs::write(&note, b"keep").unwrap();
    let key = "com.apple.quarantine";
    tool(
        "/usr/bin/xattr",
        &[
            "-w",
            key,
            "0081;6592a000;NetcattyTest;00000000-0000-0000-0000-000000000000",
        ],
        &note,
    );
    let original = tool("/usr/bin/xattr", &["-px", key], &note);
    upgrade_macos::after_exit(base, || Ok(())).unwrap();
    let failed = base.join(".netcatty-upgrade/failed");
    let (id, version) = inspect(&failed).unwrap();
    match export(base, &failed, &id, &version) {
        Ok(saved) => assert_eq!(
            tool(
                "/usr/bin/xattr",
                &["-px", key],
                &saved.join("netcatty/note")
            ),
            original
        ),
        Err(e) => {
            assert!(e.to_string().contains("attribute"), "{e}");
            assert!(
                !base
                    .join(format!("Netcatty Recovered {version} {id}"))
                    .exists()
            );
        }
    }
    let source = failed.join("netcatty.rejected/note");
    assert_eq!(tool("/usr/bin/xattr", &["-px", key], &source), original);
    assert_eq!(fs::read(source).unwrap(), b"keep");
}

#[test]
fn inherited_access_or_unsafe_mode_blocks_copy() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path();
    let source = parent.join("original");
    fs::create_dir(&source).unwrap();
    let file = source.join("data");
    fs::write(&file, b"unchanged").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o4600)).unwrap();
    assert!(prepare::copy_tree(&source, &parent.join("copy"), &mut vec![]).is_err());
    assert_eq!(fs::read(&file).unwrap(), b"unchanged");
    tool(
        "/bin/chmod",
        &["+a", "everyone allow read,file_inherit,directory_inherit"],
        parent,
    );
    let draft = tempfile::tempdir_in(parent).unwrap();
    assert!(prepare::security::private(draft.path()).is_err());
    assert_eq!(fs::read_dir(draft.path()).unwrap().count(), 0);
}
