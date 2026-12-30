use super::*;
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};

#[test]
fn windows_signed_v1_has_no_installed_portable_or_zip_identity() {
    let pair = Ed25519KeyPair::generate().unwrap();
    let release = parse_github_release(r#"{"tag_name":"v2.0.0"}"#).unwrap();
    let signed = |arch: &str, suffix: &str| {
        let name = format!("Netcatty-GPUI-2.0.0-windows-{suffix}");
        let bytes = serde_json::to_vec(&serde_json::json!({
            "schema":1,"product":"com.netcatty.app","channel":"stable",
            "version":"2.0.0","tag":"v2.0.0","assets":[{
                "name":name,"os":"windows","arch":arch,"size":42,"sha256":"ab".repeat(32),
                "url":format!("{RELEASE_ROOT}/download/v2.0.0/{name}")
            }]
        }))
        .unwrap();
        verify(
            &release,
            "1.0.0",
            &bytes,
            pair.sign(&bytes).as_ref(),
            pair.public_key().as_ref(),
        )
    };
    for (arch, cpu, other) in [("x86_64", "x64", "arm64"), ("aarch64", "arm64", "x64")] {
        for ext in ["exe", "msi"] {
            let verified = signed(arch, &format!("{cpu}.{ext}")).unwrap();
            assert_eq!(verified.gpui_assets.len(), 1);
            for target in ["x86_64", "aarch64", "x86", ""] {
                assert!(select_update_asset(&verified, "windows", target).is_none());
            }
            assert!(signed(arch, &format!("{other}.{ext}")).is_none());
        }
        for suffix in ["portable-x64.exe", "x64-arm64.exe", "x64.zip", "setup.exe"] {
            assert!(signed(arch, suffix).is_none());
        }
    }
}

#[test]
fn linux_signed_v1_has_no_install_form_identity_and_accepts_pacman() {
    let pair = Ed25519KeyPair::generate().unwrap();
    let release = parse_github_release(r#"{"tag_name":"v2.0.0"}"#).unwrap();
    let signed = |arch: &str, suffix: &str| {
        let name = format!("Netcatty-GPUI-2.0.0-linux-{suffix}");
        let bytes = serde_json::to_vec(&serde_json::json!({
            "schema":1,"product":"com.netcatty.app","channel":"stable",
            "version":"2.0.0","tag":"v2.0.0","assets":[{
                "name":name,"os":"linux","arch":arch,"size":42,"sha256":"cd".repeat(32),
                "url":format!("{RELEASE_ROOT}/download/v2.0.0/{name}")
            }]
        }))
        .unwrap();
        verify(
            &release,
            "1.0.0",
            &bytes,
            pair.sign(&bytes).as_ref(),
            pair.public_key().as_ref(),
        )
    };
    for (arch, cpu, other) in [("x86_64", "x64", "arm64"), ("aarch64", "arm64", "x64")] {
        for ext in ["AppImage", "deb", "rpm", "pacman"] {
            let verified = signed(arch, &format!("{cpu}.{ext}")).unwrap();
            assert_eq!(verified.gpui_assets.len(), 1);
            for target in ["x86_64", "aarch64", "arm64", "amd64", ""] {
                assert!(select_update_asset(&verified, "linux", target).is_none());
            }
            assert!(signed(arch, &format!("{other}.{ext}")).is_none());
        }
        for suffix in ["x64.tar.gz", "x64.zip", "amd64.deb", "x86_64.AppImage"] {
            assert!(signed(arch, suffix).is_none());
        }
    }
}

#[test]
fn mac_release_shared_public_name_requires_independent_native_manifest() {
    let pair = Ed25519KeyPair::generate().unwrap();
    let mut listed = vec![
        "Netcatty-2.0.0-mac-arm64.zip",
        "Netcatty-2.0.0-mac-x64.zip",
        "Netcatty-GPUI-2.0.0-macos-arm64.zip",
        "Netcatty-GPUI-2.0.0-macos-x64.zip",
        "latest-mac.yml",
        MANIFEST,
        "netcatty-gpui-update-v1.json.sig",
    ];
    let asset = |name: &str, arch: &str| {
        serde_json::json!({
            "name":name, "arch":arch, "os":"macos", "size":12, "sha256":"ac".repeat(32),
            "url":format!("{RELEASE_ROOT}/download/v2.0.0/{name}")
        })
    };
    let arm = asset(listed[0], "aarch64");
    let intel = asset(listed[1], "x86_64");
    let wrong_family = asset(listed[2], "aarch64");
    let mislabeled = asset(listed[0], "x86_64");
    for _ in 0..2 {
        listed.reverse();
        let assets: Vec<_> = listed
            .iter()
            .map(|name| serde_json::json!({"name":name}))
            .collect();
        let release = parse_github_release(
            &serde_json::json!({"tag_name":"v2.0.0", "assets":assets}).to_string(),
        )
        .unwrap();
        let signed = |rows: &[&serde_json::Value]| {
            let body = serde_json::to_vec(&serde_json::json!({
                "schema":1,"product":"com.netcatty.app","channel":"stable",
                "version":"2.0.0","tag":"v2.0.0","assets":rows
            }))
            .unwrap();
            verify(
                &release,
                "1.0.0",
                &body,
                pair.sign(&body).as_ref(),
                pair.public_key().as_ref(),
            )
        };
        for (arch, expected, other) in [("aarch64", &arm, &intel), ("x86_64", &intel, &arm)] {
            assert!(select_update_asset(&release, "macos", arch).is_none());
            assert!(select_update_asset(&signed(&[other]).unwrap(), "macos", arch).is_none());
            for rows in [[expected, other], [other, expected]] {
                let selected = select_update_asset(&signed(&rows).unwrap(), "macos", arch).unwrap();
                assert_eq!(selected.name, expected["name"].as_str().unwrap());
                assert_eq!(selected.url, expected["url"].as_str().unwrap());
            }
        }
        for bad in [&wrong_family, &mislabeled, &arm] {
            assert!(signed(&[&arm, bad]).is_none());
        }
        // No legacy alias fallback, even when an obsolete name is explicitly signed.
        assert!(signed(&[&wrong_family]).is_none());
        for (arch, cpu) in [("aarch64", "arm64"), ("x86_64", "x64")] {
            let dmg = asset(&format!("Netcatty-2.0.0-mac-{cpu}.dmg"), arch);
            let zip = asset(&format!("Netcatty-2.0.0-mac-{cpu}.zip"), arch);
            let verified = signed(&[&dmg, &zip]).unwrap();
            assert_eq!(
                select_update_asset(&verified, "macos", arch).unwrap().name,
                zip["name"].as_str().unwrap()
            );
            assert!(signed(&[&asset(&format!("Netcatty-2.0.0-macos-{cpu}.zip"), arch)]).is_none());
            assert!(signed(&[&asset(&format!("Netcatty-2.0.0-mac-{cpu}.exe"), arch)]).is_none());
        }
    }
}

#[test]
fn signed_release_is_bound_to_channel_target_and_exact_bytes() {
    let key = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
    let public = key.public_key().as_ref();
    let release = parse_github_release(r#"{"tag_name":"v2.0.0"}"#).unwrap();
    let name = "Netcatty-2.0.0-mac-arm64.zip";
    let json = serde_json::json!({"schema":1,"product":"com.netcatty.app","channel":"stable",
        "version":"2.0.0","tag":"v2.0.0","assets":[{"name":name,"os":"macos","arch":"aarch64",
        "url":format!("https://github.com/binaricat/Netcatty/releases/download/v2.0.0/{name}"),
        "size":7,"sha256":"ab".repeat(32)}]});
    let raw = json.to_string();
    let bytes = raw.as_bytes();
    let signature = key.sign(bytes);
    let sig = signature.as_ref();
    assert!(verify(&release, "1.0", bytes, &sig[..63], public).is_none());
    assert!(verify(&release, "1.0", bytes, &[sig, &[0]].concat(), public).is_none());
    let verified = verify(&release, "1.0", bytes, sig, public).unwrap();
    assert_eq!(
        select_update_asset(&verified, "macos", "aarch64")
            .unwrap()
            .name,
        name
    );
    assert!(select_update_asset(&verified, "macos", "x86_64").is_none());
    assert!(
        select_update_asset(
            &cached_announcement(&announcement_record(&verified)).unwrap(),
            "macos",
            "aarch64"
        )
        .is_none()
    );
    assert!(verify(&release, "1.0", bytes, sig, &[8; 32]).is_none());
    assert!(verify(&release, "1.0", format!("{raw} ").as_bytes(), sig, public).is_none());
    assert!(verify(&release, "2.0.1", bytes, sig, public).is_none());
    let next = parse_github_release(r#"{"tag_name":"v2.0.1"}"#).unwrap();
    assert!(verify(&next, "1.0", bytes, sig, public).is_none());
    for (field, value) in [
        ("/version", "2.0.1"),
        ("/tag", "v2.0.1"),
        ("/product", "another"),
        ("/channel", "beta"),
        ("/assets/0/url", "https://example.org/a"),
        ("/assets/0/arch", "x86_64"),
        ("/assets/0/os", "linux"),
        ("/assets/0/name", "other.zip"),
        ("/assets/0/sha256", "ab"),
    ] {
        let mut bad = json.clone();
        *bad.pointer_mut(field).unwrap() = value.into();
        let raw = bad.to_string();
        assert!(
            verify(
                &release,
                "1.0",
                raw.as_bytes(),
                key.sign(raw.as_bytes()).as_ref(),
                public
            )
            .is_none(),
            "{field}"
        );
    }
}
