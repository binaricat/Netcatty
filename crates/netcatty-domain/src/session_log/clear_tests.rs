use super::super::{tests::TestDirectory, FileTarget};
use super::*;
use std::path::PathBuf;

fn put(dir: &Path, name: &str) -> PathBuf {
    let file = dir.join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, name).unwrap();
    file
}

#[test]
fn artifact_names_cover_official_patterns_and_only_native_host_collisions() {
    let stamp = "2026-19-88T44-55-66";
    for name in [
        format!("{stamp}.LOG"),
        format!("机房_{stamp}.HtMl"),
        format!("{}.txt", stamp.to_ascii_lowercase()),
    ] {
        assert!(is_artifact(name.as_ref(), false));
    }
    for suffix in ["-1", "-0", "-02", "-18446744073709551616", ".000"] {
        assert!(!is_artifact(format!("{stamp}{suffix}.txt").as_ref(), true));
    }
    for name in [
        format!("_{stamp}.txt"),
        format!("host_{stamp}-2.log"),
        format!("{stamp}-2.LOG"),
        format!("{stamp}.ans"),
        "unrelated.txt".into(),
    ] {
        assert!(!is_artifact(name.as_ref(), true));
    }
    let numbered = format!("{stamp}-2.log");
    assert!(!is_artifact(numbered.as_ref(), false));
    assert!(is_artifact(numbered.as_ref(), true));
}

#[test]
fn clear_counts_pure_hosts_once_and_keeps_writers_and_other_files() {
    let tmp = TestDirectory::new();
    let root = tmp.0.as_path();
    let name = "2026-12-01T01-02-03.txt";
    let active_path = put(root, name);
    let writer = {
        let mut active = ACTIVE_FILES.lock().unwrap();
        FileTarget::acquire(&active_path, true, &mut active).unwrap()
    };
    let sibling = put(root, &format!("host/unused_{name}"));
    let alias = root.join(format!("host/current_{name}"));
    fs::hard_link(&active_path, &alias).unwrap();
    let inactive = put(root, &format!("past/{name}"));
    put(root, "past/2026-12-01T01-02-03-2.txt");
    let mixed = put(root, &format!("mixed/{name}"));
    let foreign = put(root, "mixed/readme.txt");
    let deep = put(root, &format!("another/nested/{name}"));
    fs::create_dir(root.join("empty")).unwrap();
    assert_eq!(
        clear_inactive_logs(root).unwrap(),
        ClearLogCounts {
            deleted: 3,
            failed: 0
        }
    );
    assert!(active_path.exists() && alias.exists() && foreign.exists() && deep.exists());
    assert!(!sibling.exists() && !mixed.exists() && !inactive.parent().unwrap().exists());
    assert!(root.join("empty").is_dir());
    drop(writer);
    assert_eq!(
        clear_inactive_logs(root).unwrap(),
        ClearLogCounts {
            deleted: 2,
            failed: 0
        }
    );
    assert_eq!(
        clear_inactive_logs(&root.join("absent")).unwrap(),
        ClearLogCounts::default()
    );
    assert!(clear_inactive_logs(Path::new("")).is_err());
}

#[cfg(unix)]
#[test]
fn protects_unmaterialized_target_parent_and_skips_symlink_entries() {
    let tmp = TestDirectory::new();
    let outer = TestDirectory::new();
    let root = tmp.0.as_path();
    let name = "2026-12-01T01-02-03.txt";
    let active_path = put(root, &format!("live/{name}"));
    let writer = {
        let mut active = ACTIVE_FILES.lock().unwrap();
        FileTarget::acquire(&active_path, true, &mut active).unwrap()
    };
    fs::remove_file(&active_path).unwrap();
    put(root, &format!("live/closed_{name}"));
    let external = put(&outer.0, name);
    std::os::unix::fs::symlink(&outer.0, root.join("linked-dir")).unwrap();
    std::os::unix::fs::symlink(&external, root.join(name)).unwrap();
    let sibling = put(root, &format!("mixed/closed_{name}"));
    std::os::unix::fs::symlink(&external, root.join("mixed").join(name)).unwrap();
    assert_eq!(
        clear_inactive_logs(root).unwrap(),
        ClearLogCounts {
            deleted: 2,
            failed: 0
        }
    );
    assert!(active_path.parent().unwrap().is_dir() && !sibling.exists());
    assert!(
        external.exists()
            && root.join(name).is_symlink()
            && root.join("mixed").join(name).is_symlink()
    );
    drop(writer);
}

#[cfg(unix)]
#[test]
fn concurrent_directory_changes_preserve_new_entries() {
    let tmp = TestDirectory::new();
    let root = platform::Directory::open(&tmp.0).unwrap();
    let name = OsStr::new("host");
    let path = tmp.0.join(name);
    fs::create_dir(&path).unwrap();
    let visited = root.child(name).unwrap();
    let foreign = put(&path, "another-file");
    let error = root.remove_empty_child(name, visited).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::DirectoryNotEmpty);
    assert!(foreign.exists());

    let visited = root.child(name).unwrap();
    fs::rename(&path, tmp.0.join("moved")).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(!root.remove_empty_child(name, visited).unwrap());
    assert!(path.is_dir());
}
