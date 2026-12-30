use super::*;

const OLD: &[u8] = b"---\nmetadata:\n  managed-by: netcatty\n---\nold\n";

#[test]
fn bundled_skill_installs_privately_and_reinstall_is_a_noop() {
    let home = tempfile::tempdir().unwrap();
    for (client, name) in [
        (Client::Codex, ".agents"),
        (Client::Claude, ".claude"),
        (Client::Grok, ".grok"),
    ] {
        let root = home.path().join(name);
        let path = root.join(SKILL_PATH);
        assert!(matches!(check(client, home.path()), Status::Ready));
        assert!(!root.exists());
        assert!(matches!(install(client, home.path()), Status::Configured));
        assert_eq!(fs::read(&path).unwrap(), CONTENT.as_bytes());
        let first = fs::metadata(&path).unwrap();
        assert!(matches!(check(client, home.path()), Status::Configured));
        assert!(matches!(install(client, home.path()), Status::Configured));
        let after = fs::metadata(&path).unwrap();
        assert_eq!(first.modified().unwrap(), after.modified().unwrap());
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_eq!(first.ino(), after.ino());
            assert_eq!(after.mode() & 0o777, 0o600);
            for folder in path.ancestors().skip(1).take(3) {
                assert_eq!(fs::metadata(folder).unwrap().mode() & 0o777, 0o700);
            }
        }
    }
}

#[test]
fn custom_paths_and_isolation() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    for value in [
        "custom claude",
        "~/custom claude",
        home.join("custom claude").to_str().unwrap(),
    ] {
        assert_eq!(
            location(home, ".claude", Some(value)).unwrap(),
            home.join("custom claude").join(SKILL_PATH)
        );
    }
    assert_eq!(
        location(home, ".grok", Some(" ~ ")).unwrap(),
        home.join(SKILL_PATH)
    );
    assert_eq!(
        location(home, ".grok", Some("  ")).unwrap(),
        home.join(".grok").join(SKILL_PATH)
    );
    let outside = tempfile::tempdir().unwrap();
    assert!(matches!(
        location(home, ".grok", outside.path().to_str()),
        Err(Status::Conflict)
    ));
    assert!(matches!(
        location(home, ".grok", Some("../other")),
        Err(Status::Conflict)
    ));
    assert!(matches!(
        check(Client::Codex, &std::env::temp_dir()),
        Status::Conflict
    ));
    for c in [Client::Other, Client::Cursor] {
        assert!(matches!(install(c, home), Status::Missing));
    }
    assert_eq!(fs::read_dir(home).unwrap().count(), 0);
}

#[test]
fn updates_managed_skill_but_preserves_unmanaged_bytes() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join(".agents").join(SKILL_PATH);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, OLD).unwrap();
    assert!(matches!(check(Client::Codex, home.path()), Status::Ready));
    assert!(matches!(
        install(Client::Codex, home.path()),
        Status::Configured
    ));
    for contents in [
        &b"---\nname: netcatty-mcp\n---\ncustom\n"[..],
        b"---\nname: custom\n---\nmanaged-by: netcatty",
        b"---\nmetadata:\n  managed-by: netcatty-other\n---\n",
        b"---\nmetadata:\n  description: |\n    managed-by: netcatty\n---\n",
        b"\xff\xfe",
        b"",
    ] {
        fs::write(&path, contents).unwrap();
        assert!(matches!(
            check(Client::Codex, home.path()),
            Status::Conflict
        ));
        assert!(matches!(
            install(Client::Codex, home.path()),
            Status::Conflict
        ));
        assert_eq!(fs::read(&path).unwrap(), contents);
    }
}

#[test]
fn refuses_replacement_if_text_changed_during_install() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join(".grok").join(SKILL_PATH);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, OLD).unwrap();
    let previous = inspect(&path).unwrap();
    fs::write(&path, b"user content").unwrap();
    assert!(matches!(publish(&path, previous), Err(Status::Conflict)));
    assert!(matches!(publish(&path, None), Err(Status::Conflict)));
    assert_eq!(fs::read(&path).unwrap(), b"user content");
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn refuses_wrong_file_types() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join(".claude");
    fs::write(&root, b"file").unwrap();
    assert!(matches!(
        install(Client::Claude, home.path()),
        Status::Conflict
    ));
    fs::remove_file(&root).unwrap();
    fs::create_dir_all(root.join(SKILL_PATH)).unwrap();
    assert!(matches!(
        install(Client::Claude, home.path()),
        Status::Conflict
    ));
}

#[cfg(unix)]
#[test]
fn refuses_redirected_skill_paths_including_broken_links() {
    use std::os::unix::fs::symlink;
    for component in [
        ".grok",
        ".grok/skills",
        ".grok/skills/netcatty-mcp",
        ".grok/skills/netcatty-mcp/SKILL.md",
    ] {
        let home = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let path = home.path().join(component);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let target = other.path().join("dest");
        symlink(&target, &path).unwrap();
        assert!(matches!(
            install(Client::Grok, home.path()),
            Status::Conflict
        ));
        assert!(!target.exists());
        if component.ends_with("SKILL.md") {
            fs::write(&target, OLD).unwrap()
        } else {
            fs::create_dir(&target).unwrap()
        }
        assert!(matches!(
            install(Client::Grok, home.path()),
            Status::Conflict
        ));
        if target.is_dir() {
            assert_eq!(fs::read_dir(&target).unwrap().count(), 0)
        } else {
            assert_eq!(fs::read(&target).unwrap(), OLD)
        }
    }
}
