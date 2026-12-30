use super::*;

fn scope(root: &Path, user: &str, port: u16) -> DriveProfile {
    DriveProfile::for_host(
        root,
        "host-1",
        "server.invalid",
        &RdpConfig {
            hostname: "localhost".into(),
            port,
            username: user.into(),
            ..Default::default()
        },
    )
    .unwrap()
}

#[test]
fn explicit_choice_is_bound_to_host_login_and_tls_peer() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let target = dir.join("shared");
    fs::create_dir(&target).unwrap();
    let profile = scope(&dir, "admin", 3389);
    let mut first = Session::default();
    assert!(first.restore_folders(profile.clone(), [1; 32]).is_empty());
    let id = first.grant(&target, Access::ReadOnly).unwrap();
    assert_eq!(first.folders()[0].remembered, Some(false));
    assert!(!profile.has_saved());
    first.remember_folder(id, true).unwrap();
    assert!(profile.has_saved());
    assert!(!scope(&dir, "other", 3389).has_saved());
    assert!(!scope(&dir, "admin", 3390).has_saved());
    let changed_host = DriveProfile::for_host(
        &dir,
        "host-1",
        "other.invalid",
        &RdpConfig {
            hostname: "localhost".into(),
            port: 3389,
            username: "admin".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!changed_host.has_saved());
    assert!(Session::default()
        .restore_folders(profile.clone(), [9; 32])
        .is_empty());
    let mut second = Session::default();
    let rows = second.restore_folders(profile.clone(), [1; 32]);
    assert_eq!(rows.len(), 1);
    assert_ne!(rows[0].0, id);
    assert_eq!(second.folders()[0].remembered, Some(true));
    assert!(second.folders()[0].read_only);
    second.remember_folder(rows[0].0, false).unwrap();
    assert!(!profile.has_saved());
    assert_eq!(second.folder_count(), 1);
    first.change_access(id, Access::ReadWrite).unwrap();
    assert!(!profile.has_saved(), "a stale window cannot reauthorize");
}

#[test]
fn saved_permissions_use_the_pinned_directory_and_omit_replacements() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let a = root.join("A");
    let b = root.join("B");
    fs::create_dir(&a).unwrap();
    fs::create_dir(&b).unwrap();
    let profile = scope(&root, "user", 3389);
    let mut first = Session::default();
    first.restore_folders(profile.clone(), [3; 32]);
    for path in [&a, &b] {
        let id = first.grant(path, Access::ReadOnly).unwrap();
        first.remember_folder(id, true).unwrap();
        if path == &b {
            first.change_access(id, Access::ReadWrite).unwrap();
        }
    }
    drop(first);
    fs::rename(&a, root.join("original")).unwrap();
    fs::create_dir(&a).unwrap();
    let mut second = Session::default();
    let mounted = second.restore_folders(profile.clone(), [3; 32]);
    assert_eq!(mounted.len(), 1);
    assert_eq!(second.folders()[0].path, b);
    assert!(!second.folders()[0].read_only);
    second
        .change_access(mounted[0].0, Access::ReadOnly)
        .unwrap();
    let mut third = Session::default();
    third.restore_folders(profile, [3; 32]);
    assert!(third.folders()[0].read_only);
}

#[test]
fn credentials_or_untrusted_connections_never_select_a_profile_from_json() {
    let root = tempfile::tempdir().unwrap();
    let cfg = RdpConfig {
        username: "admin".into(),
        password: Some("fixture-secret".into()),
        accept_invalid_certs: true,
        ..Default::default()
    };
    assert!(DriveProfile::for_host(root.path(), "id", "host", &cfg).is_none());
    let mut cfg = RdpConfig {
        accept_invalid_certs: false,
        ..cfg
    };
    cfg.drive_profile = DriveProfile::for_host(root.path(), "id", "host", &cfg);
    assert!(cfg.drive_profile.is_some());
    let mut raw = serde_json::to_value(&cfg).unwrap();
    assert!(raw.get("driveProfile").is_none());
    raw["driveProfile"] = serde_json::json!("/ignored");
    let imported: RdpConfig = serde_json::from_value(raw).unwrap();
    assert!(imported.drive_profile.is_none());
}

#[test]
fn copied_corrupt_and_redirected_manifests_do_not_restore_grants() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let target = root.join("folder");
    fs::create_dir(&target).unwrap();
    let profile = scope(&root, "first", 3389);
    let mut session = Session::default();
    session.restore_folders(profile.clone(), [1; 32]);
    let id = session.grant(&target, Access::ReadOnly).unwrap();
    session.remember_folder(id, true).unwrap();
    let other = scope(&root, "second", 3389);
    fs::copy(&profile.0, &other.0).unwrap();
    assert!(Session::default()
        .restore_folders(other, [1; 32])
        .is_empty());
    #[cfg(unix)]
    {
        let dir = profile.0.parent().unwrap();
        let old = root.join("moved");
        fs::rename(dir, &old).unwrap();
        std::os::unix::fs::symlink(&old, dir).unwrap();
        assert!(Session::default()
            .restore_folders(profile.clone(), [1; 32])
            .is_empty());
        fs::remove_file(dir).unwrap();
        fs::rename(old, dir).unwrap();
    }
    fs::write(&profile.0, b"{").unwrap();
    assert!(Session::default()
        .restore_folders(profile, [1; 32])
        .is_empty());
}
