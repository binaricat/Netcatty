use super::*;

#[test]
#[ignore = "requires dbus-run-session"]
fn inactive_kwallet_package_without_wallet_data_is_not_a_failed_lookup() {
    const CHILD: &str = "NETCATTY_TEST_INACTIVE_KWALLET";
    if std::env::var_os(CHILD).is_some() {
        let root = std::env::current_dir().unwrap();
        assert_eq!(dirs::data_dir().as_ref(), Some(&root));
        assert!(kwallet_passwords().is_ok_and(|passwords| passwords.is_empty()));
        let wallets = root.join("kwalletd");
        fs::create_dir(&wallets).unwrap();
        assert!(kwallet_passwords().is_ok_and(|passwords| passwords.is_empty()));
        fs::write(wallets.join("kdewallet.kwl"), b"fixture").unwrap();
        assert!(kwallet_passwords().is_err());
        fs::rename(&wallets, root.join("saved")).unwrap();
        std::os::unix::fs::symlink(root.join("missing"), &wallets).unwrap();
        assert!(kwallet_passwords().is_err());
        fs::create_dir(root.join("missing")).unwrap();
        assert!(kwallet_passwords().is_err());
        return;
    }
    let root = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(Uuid::new_v4().to_string());
    let services = root.join("dbus-1/services");
    fs::create_dir_all(&services).unwrap();
    fs::write(
        services.join("org.kde.kwalletd5.service"),
        "[D-BUS Service]\nName=org.kde.kwalletd5\nExec=/bin/false\n",
    )
    .unwrap();
    let status = std::process::Command::new("dbus-run-session")
        .arg("--")
        .arg(std::env::current_exe().unwrap())
        .args(["inactive_kwallet_package", "--ignored"])
        .current_dir(&root)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &root)
        .env("XDG_DATA_HOME", &root)
        .env("XDG_DATA_DIRS", &root)
        .env(CHILD, "1")
        .status()
        .unwrap();
    fs::remove_dir_all(root).unwrap();
    assert!(status.success());
}
