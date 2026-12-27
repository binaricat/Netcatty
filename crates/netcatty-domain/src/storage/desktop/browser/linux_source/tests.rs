use super::*;
use std::os::unix::fs::symlink;

const OFF: &str = r#"{"enabled":false}"#;

fn fixture(test: impl FnOnce(&Path, &Path, &Source)) {
    let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let root = base.join("netcatty");
    let local = base.join("netcatty-gpui");
    fs::create_dir(&base).unwrap();
    fs::create_dir(&root).unwrap();
    fs::create_dir(&local).unwrap();
    fs::write(root.join(BOOKMARKS), b"[]").unwrap();
    fs::write(root.join("app-lock-settings.json"), OFF).unwrap();
    assert!(Source::paired(&root, local.clone(), root.clone()).is_err());
    let source = Source::paired(&local, local.clone(), root.clone()).unwrap();
    assert_eq!(source.read(&local).unwrap(), b"[]");
    test(&root, &local, &source);
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn late_recovery_requires_explicit_disabled_lock_on_every_read() {
    fixture(|root, local, source| {
        let lock = root.join("app-lock-settings.json");
        fs::remove_file(&lock).unwrap();
        assert!(source.read(local).is_err());
        assert!(!lock.exists());
        for raw in [
            "{",
            "{}",
            r#"{"enabled":true}"#,
            r#"{"enabled":"false"}"#,
            r#"{"enabled":true,"enabled":false}"#,
            r#"{"enabled":false,"future":true}"#,
            r#"{"enabled":false,"passwordVerifier":{}}"#,
            r#"{"enabled":false,"systemUnlockEnabled":true}"#,
        ] {
            fs::write(&lock, raw).unwrap();
            assert!(source.read(local).is_err());
            assert_eq!(fs::read_to_string(&lock).unwrap(), raw);
        }
        fs::write(&lock, r#"{"enabled":false,"timeoutMinutes":5,"systemUnlockEnabled":false,"systemUnlockAutoPromptEnabled":false,"passwordVerifier":null}"#).unwrap();
        assert_eq!(source.read(local).unwrap(), b"[]");
        assert_eq!(fs::read(root.join(BOOKMARKS)).unwrap(), b"[]");
        assert_eq!(fs::read_dir(local).unwrap().count(), 0);
    });
}

#[test]
fn late_recovery_never_resumes_first_run_or_follows_links() {
    fixture(|root, local, source| {
        let receipt = local.join(".electron-first-window");
        fs::write(&receipt, b"profile").unwrap();
        assert!(source.read(local).is_err());
        assert_eq!(fs::read(&receipt).unwrap(), b"profile");
        fs::remove_file(&receipt).unwrap();
        symlink("absent", &receipt).unwrap();
        assert!(source.read(local).is_err());
        fs::remove_file(receipt).unwrap();
        for name in [BOOKMARKS, "app-lock-settings.json"] {
            let path = root.join(name);
            let saved = path.with_extension("saved");
            fs::rename(&path, &saved).unwrap();
            symlink(&saved, &path).unwrap();
            assert!(source.read(local).is_err());
            fs::rename(saved, path).unwrap();
        }
    });
}

#[test]
fn confirmation_rejects_same_bytes_in_replaced_directories() {
    fixture(|root, local, source| {
        assert!(source.read(root).is_err());
        for path in [root, local] {
            let moved = path.with_extension("old");
            fs::rename(path, &moved).unwrap();
            fs::create_dir(path).unwrap();
            if path == root {
                fs::write(root.join(BOOKMARKS), b"[]").unwrap();
                fs::write(root.join("app-lock-settings.json"), OFF).unwrap();
            }
            assert!(source.read(local).is_err());
            fs::remove_dir_all(path).unwrap();
            fs::rename(moved, path).unwrap();
        }
    });
}
