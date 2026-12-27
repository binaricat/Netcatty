use super::*;
use std::env;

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
    assert_eq!(field(&app, "CFBundleExecutable").unwrap(), "netcatty-gpui");
    assert_eq!(field(&app, "CFBundleShortVersionString").unwrap(), "2.0.0");
    assert_eq!(validate_bundle(&app).unwrap_err().to_string(), refusal);
    drop(stage);
    assert_eq!(fs::read_dir(parent.path()).unwrap().count(), 0);
    println!(
        "unpackaged caller rejected; dev ZIP unpacked, candidate signature rejected, residue=0"
    );
}
