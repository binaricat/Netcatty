use super::*;

#[test]
#[ignore = "requires downloaded NETCATTY_OLD_FIXTURE and NETCATTY_SIGNED_FIXTURE"]
fn explicit_rescue_without_running_either_entry() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let live = base.join("Netcatty.app");
    let staged = base.join("stage/Netcatty.app");
    let rescue = base.join(".netcatty-rescue");
    for (var, dest) in [
        ("NETCATTY_OLD_FIXTURE", &live),
        ("NETCATTY_SIGNED_FIXTURE", &staged),
    ] {
        assert!(
            Command::new("/usr/bin/ditto")
                .arg(std::env::var_os(var).unwrap())
                .arg(dest)
                .status()
                .unwrap()
                .success()
        );
    }
    let old = fingerprint(&live).unwrap();
    let new = fingerprint(&staged).unwrap();
    fs::create_dir(base.join("netcatty")).unwrap();
    let data = base.join("netcatty/opaque");
    fs::write(&data, b"original").unwrap();
    fs::set_permissions(&data, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(
        Command::new("/usr/bin/xattr")
            .args(["-w", "org.netcatty.test", "opaque"])
            .arg(&data)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("/bin/chmod")
            .args(["+a", "everyone deny writeextattr"])
            .arg(&data)
            .status()
            .unwrap()
            .success()
    );
    let check = |path: &Path| {
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        let attrs = Command::new("/usr/bin/xattr")
            .args(["-p", "org.netcatty.test"])
            .arg(path)
            .output()
            .unwrap();
        assert_eq!(attrs.stdout, b"opaque\n");
        let acl = Command::new("/bin/ls")
            .arg("-led")
            .arg(path)
            .output()
            .unwrap();
        assert!(
            String::from_utf8(acl.stdout)
                .unwrap()
                .contains("everyone deny writeextattr")
        );
    };
    check(&data);
    assert!(protect(&base, &staged, &live, &rescue).is_err());
    assert!(!rescue.exists());
    protect(&base, &live, &staged, &rescue).unwrap();
    check(&rescue.join("netcatty/opaque"));
    assert!(protect(&base, &live, &staged, &rescue).is_err());
    assert_eq!(
        fs::read(rescue.join("netcatty/opaque")).unwrap(),
        b"original"
    );
    exchange(&live, &staged).unwrap();
    authorize_launch(&base, &live, &rescue).unwrap();
    let other = base.join("other-profile");
    fs::create_dir(&other).unwrap();
    assert!(authorize_launch(&other, &live, &rescue).is_err());
    let saved = rescue.join("Netcatty.app");
    exchange(&saved, &staged).unwrap();
    assert_eq!(fingerprint(&saved).unwrap(), old);
    assert!(authorize_launch(&base, &live, &rescue).is_err());
    exchange(&saved, &staged).unwrap();
    fs::rename(rescue.join("binding"), rescue.join("missing")).unwrap();
    assert!(authorize_launch(&base, &live, &rescue).is_err());
    fs::rename(rescue.join("missing"), rescue.join("binding")).unwrap();
    fs::write(&data, b"later").unwrap();
    let healthy = base.join(".netcatty-upgrade/healthy");
    fs::create_dir_all(&healthy).unwrap();
    assert!(restore(&base, &live, &rescue).is_err());
    assert_eq!(fingerprint(&live).unwrap(), new);
    fs::remove_dir(healthy).unwrap();
    fs::remove_dir(base.join(".netcatty-upgrade")).unwrap();
    for _ in 0..2 {
        restore(&base, &live, &rescue).unwrap();
        assert_eq!(fingerprint(&live).unwrap(), old);
        assert_eq!(fingerprint(&rescue.join("Netcatty.app")).unwrap(), new);
        assert_eq!(fs::read(&data).unwrap(), b"later");
        check(&data);
        check(&rescue.join("netcatty/opaque"));
    }
}
