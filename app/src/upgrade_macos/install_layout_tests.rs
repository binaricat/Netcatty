use super::*;
use std::env;

#[test]
fn protected_upgrade_orders_signed_bundle_versions() {
    let dir = tempfile::tempdir().unwrap();
    let bundle = |name: &str, full: Option<&str>| {
        let app = dir.path().join(name);
        fs::create_dir_all(app.join("Contents")).unwrap();
        let extra = full.map_or_else(String::new, |v| {
            format!("<key>NetcattyVersion</key><string>{v}</string>")
        });
        fs::write(
            app.join("Contents/Info.plist"),
            format!("<plist version=\"1.0\"><dict><key>CFBundleShortVersionString</key><string>2.0.1</string>{extra}</dict></plist>"),
        )
        .unwrap();
        app
    };
    let rc = bundle("early", Some("2.0.1-rc.2"));
    let later = bundle("later", Some("2.0.1-rc.10"));
    let stable = bundle("stable", Some("2.0.1"));
    let legacy = bundle("legacy", None);
    assert!(newer(&later, &rc).unwrap());
    assert!(newer(&stable, &later).unwrap());
    assert!(!newer(&rc, &stable).unwrap());
    assert!(!newer(&stable, &legacy).unwrap());
    assert!(newer(&bundle("wrong", Some("2.0.2-rc.1")), &rc).is_err());
    for bad in ["2.0.1-rc.0", "2.0.1-rc.01", "2.0.1-rc.256"] {
        assert!(release_order(bad).is_err());
    }
    assert!(version("2.0.1-rc.1").is_err());
}

#[test]
fn native_executable_requires_a_real_executable_at_the_expected_path() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().canonicalize().unwrap().join("helper");
    fs::copy("/usr/bin/true", &file).unwrap();
    assert!(matching_executable(&file).unwrap());
    let alias = file.with_extension("alias");
    std::os::unix::fs::symlink(&file, &alias).unwrap();
    assert!(!matching_executable(&alias).unwrap());
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(!matching_executable(&file).unwrap());
    fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
    File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_len(4096)
        .unwrap();
    assert!(!matching_executable(&file).unwrap());
    for bad in [
        b"#!/bin/sh".as_slice(),
        b"\xcf\xfa\xed\xfe",
        b"\xca\xfe\xba\xbe",
        b"",
    ] {
        fs::write(&file, bad).unwrap();
        assert!(!matching_executable(&file).unwrap());
    }
}

#[test]
fn shared_executable_name_does_not_identify_electron_as_native() {
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path().join("Netcatty.app");
    fs::create_dir_all(app.join("Contents/Resources")).unwrap();
    let plist = app.join("Contents/Info.plist");
    let identity = |marker: &str| {
        fs::write(&plist, format!(r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleExecutable</key><string>Netcatty</string><key>CFBundleName</key><string>Netcatty</string>{marker}</dict></plist>"#)).unwrap();
    };
    identity("");
    assert!(!native_identity(&app).unwrap_or(false));
    identity("<key>NetcattyNativeRuntime</key><string>gpui</string>");
    assert!(native_identity(&app).unwrap());
    let asar = app.join("Contents/Resources/app.asar");
    fs::write(&asar, b"electron").unwrap();
    assert!(!native_identity(&app).unwrap());
    fs::remove_file(&asar).unwrap();
    std::os::unix::fs::symlink("missing", &asar).unwrap();
    assert!(!native_identity(&app).unwrap());
    // Structural marker alone cannot make an unsigned app a trusted update.
    assert!(validate_bundle(&app).is_err());
}

fn digest(path: &Path) -> String {
    let mut hash = Sha256::new();
    io::copy(&mut File::open(path).unwrap(), &mut hash).unwrap();
    format!("{:x}", hash.finalize())
}

#[test]
#[ignore = "run scripts/test-lab/upgrade-layout-macos.py with local dev binaries"]
fn dev_archive() {
    let root = env::current_dir().unwrap();
    let zip = root.join("update.zip");
    let hash = env::var("NC_LAYOUT_SHA256").unwrap();
    let refusal = "Expected signed Netcatty GPUI bundle";
    if env::var_os("NC_LAYOUT_PACKAGED").is_some() {
        assert_eq!(
            prepare(&zip, "2.0.0", "bad").err().unwrap(),
            "ZIP digest mismatch"
        );
        assert_eq!(prepare(&zip, "2.0.0", &hash).err().unwrap(), refusal);
        println!(
            "packaged test caller: bad digest rejected, correct digest reached caller signature refusal"
        );
        return;
    }
    assert_eq!(
        prepare(&zip, "2.0.0", &hash).err().unwrap(),
        "Not a packaged installation"
    );
    let parent = tempfile::tempdir_in(&root).unwrap();
    for case in ["current", "resources", "both"] {
        let linked = root.join(format!("{case}.zip"));
        let error = unpack(&linked, &digest(&linked), parent.path()).unwrap_err();
        assert_eq!(error.to_string(), "Unsafe GPUI archive");
        println!("{case}: {error}");
    }
    let stage = unpack(&zip, &hash, parent.path()).unwrap();
    assert_eq!(
        stage.path().metadata().unwrap().permissions().mode() & 0o7777,
        0o700
    );
    let app = stage.path().join("Netcatty.app");
    for (name, mode) in [
        (MAIN, 0o755),
        (HELPER, 0o755),
        ("Contents/Info.plist", 0o644),
    ] {
        let file = app.join(name);
        assert_eq!(file.canonicalize().unwrap(), file);
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o7777, mode);
        let actual = digest(&file);
        assert_eq!(actual, digest(&root.join("Netcatty.app").join(name)));
        println!("{name} {mode:o} {actual}");
        if mode == 0o755 {
            // The dev ZIP has no bundle signature. Its rejection is checked below.
            assert!(has_native_slice(&file));
        }
    }
    assert_eq!(field(&app, "CFBundleExecutable").unwrap(), "Netcatty");
    assert_eq!(field(&app, "NetcattyNativeRuntime").unwrap(), "gpui");
    assert_eq!(field(&app, "CFBundleShortVersionString").unwrap(), "2.0.0");
    assert_eq!(validate_bundle(&app).unwrap_err().to_string(), refusal);
    drop(stage);
    assert_eq!(fs::read_dir(parent.path()).unwrap().count(), 0);
    println!(
        "unpackaged caller rejected; dev ZIP unpacked, candidate signature rejected, residue=0"
    );
}
