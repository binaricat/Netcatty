//! Platform install-form proof and manually handed-off native v2 packages.
//! The platform detector must independently prove the currently running
//! installation, not guess from an extension, path, environment or OS alone.
use netcatty_domain::release_check::{self, InstallForm, ReleaseInfo, UpdateAsset};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod windows;

pub(crate) fn detected_install_form() -> Option<InstallForm> {
    #[cfg(target_os = "windows")]
    let detected = windows::detect();
    #[cfg(target_os = "linux")]
    let detected = linux::detect();
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    let detected = None;
    supported_form(std::env::consts::OS, std::env::consts::ARCH, detected)
}

fn supported_form(os: &str, arch: &str, detected: Option<InstallForm>) -> Option<InstallForm> {
    use InstallForm::*;
    match (os, arch, detected?) {
        ("windows", "x86_64", form @ (WindowsNsisLegacy | WindowsPortable)) => Some(form),
        (
            "linux",
            "x86_64" | "aarch64",
            form @ (LinuxAppImage | LinuxDeb | LinuxRpm | LinuxPacman),
        ) => Some(form),
        _ => None,
    }
}

/// Has no public constructor: only a matching authenticated v2 asset can
/// produce this token. It is an offer, not authorization to run a package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ManualInstallCandidate {
    asset: UpdateAsset,
    form: InstallForm,
}

impl ManualInstallCandidate {
    pub(crate) fn asset(&self) -> &UpdateAsset {
        &self.asset
    }

    fn matches_proof(&self, asset: &UpdateAsset, detected: Option<InstallForm>) -> bool {
        self.asset == *asset && detected == Some(self.form)
    }
}

fn select_manual_install_for(
    release: &ReleaseInfo,
    os: &str,
    arch: &str,
    detected: Option<InstallForm>,
) -> Option<ManualInstallCandidate> {
    let form = supported_form(os, arch, detected)?;
    let asset = release_check::select_update_asset_for_install(release, os, arch, form)?;
    Some(ManualInstallCandidate { asset, form })
}

pub(crate) fn select_manual_install(release: &ReleaseInfo) -> Option<ManualInstallCandidate> {
    select_manual_install_for(
        release,
        std::env::consts::OS,
        std::env::consts::ARCH,
        detected_install_form(),
    )
}

/// Existing v1 Mac and private synthetic GUI tests use the old flow.
/// The production Windows/Linux path requires a verified v2 candidate and
/// fresh matching proof at every download/reveal boundary.
pub(crate) fn selection_current(
    asset: &UpdateAsset,
    manual: Option<&ManualInstallCandidate>,
) -> bool {
    selection_current_with(
        asset,
        manual,
        detected_install_form(),
        cfg!(target_os = "macos") || cfg!(test),
    )
}

fn selection_current_with(
    asset: &UpdateAsset,
    manual: Option<&ManualInstallCandidate>,
    proof: Option<InstallForm>,
    allow_legacy: bool,
) -> bool {
    match manual {
        Some(manual) => manual.matches_proof(asset, proof),
        None => allow_legacy,
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use netcatty_domain::release_check::fixture;
    use serde_json::json;
    use sha2::{Digest, Sha256};

    fn signed_offer() -> ReleaseInfo {
        let release = release_check::parse_github_release(r#"{"tag_name":"v2.0.1"}"#).unwrap();
        let sha = format!("{:x}", Sha256::digest(b"fixture"));
        let body = serde_json::to_vec(&json!({
            "schema":2,"product":"com.netcatty.app","channel":"stable",
            "version":"2.0.1","tag":"v2.0.1","assets":[
                {"os":"windows","arch":"x86_64","form":"windows-nsis-legacy",
                 "name":"Netcatty-2.0.1-win-x64.exe",
                 "url":"https://github.com/binaricat/Netcatty/releases/download/v2.0.1/Netcatty-2.0.1-win-x64.exe",
                 "size":7,"sha256":sha},
                {"os":"windows","arch":"x86_64","form":"windows-portable",
                 "name":"Netcatty-2.0.1-win-x64.zip",
                 "url":"https://github.com/binaricat/Netcatty/releases/download/v2.0.1/Netcatty-2.0.1-win-x64.zip",
                 "size":7,"sha256":sha},
                {"os":"linux","arch":"x86_64","form":"linux-deb",
                 "name":"Netcatty-2.0.1-linux-amd64.deb",
                 "url":"https://github.com/binaricat/Netcatty/releases/download/v2.0.1/Netcatty-2.0.1-linux-amd64.deb",
                 "size":7,"sha256":sha}
            ]
        })).unwrap();
        let (key, sig) = fixture::ephemeral_fixture_signature(&body);
        assert!(release_check::verify_manifest_v2(&release, "2.0.0", &body, &sig).is_none());
        fixture::verify_v2_with_fixture_key(&release, "2.0.0", &body, &sig, &key).unwrap()
    }

    #[test]
    fn manual_install_requires_verified_offer_and_explicit_current_form() {
        use InstallForm::*;
        let verified = signed_offer();
        let raw = release_check::parse_github_release(r#"{"tag_name":"v2.0.1"}"#).unwrap();
        let cached =
            release_check::cached_announcement(&release_check::announcement_record(&verified))
                .unwrap();
        for announcement in [&raw, &cached] {
            assert!(select_manual_install_for(
                announcement,
                "windows",
                "x86_64",
                Some(WindowsNsisLegacy)
            )
            .is_none());
        }
        assert!(select_manual_install_for(&verified, "windows", "x86_64", None).is_none());
        assert!(select_manual_install_for(
            &verified,
            "windows",
            "x86_64",
            Some(WindowsNsisPreview)
        )
        .is_none());
        assert!(select_manual_install_for(
            &verified,
            "windows",
            "aarch64",
            Some(WindowsNsisLegacy)
        )
        .is_none());
        assert!(select_manual_install_for(&verified, "linux", "x86_64", Some(LinuxRpm)).is_none());
        assert!(
            select_manual_install_for(&verified, "linux", "x86_64", Some(WindowsNsisLegacy))
                .is_none()
        );
        let candidate =
            select_manual_install_for(&verified, "windows", "x86_64", Some(WindowsNsisLegacy))
                .unwrap();
        assert_eq!(candidate.asset().name, "Netcatty-2.0.1-win-x64.exe");
        assert!(candidate.matches_proof(candidate.asset(), Some(WindowsNsisLegacy)));
        assert!(!candidate.matches_proof(candidate.asset(), Some(WindowsPortable)));
        assert!(!candidate.matches_proof(candidate.asset(), None));
        let mut tampered = candidate.asset().clone();
        tampered.sha256 = "ab".repeat(32);
        assert!(!candidate.matches_proof(&tampered, Some(WindowsNsisLegacy)));
        // On the Mac test host there is no proven Windows/Linux install.
        assert!(detected_install_form().is_none());
        assert!(!selection_current(candidate.asset(), Some(&candidate)));
        // Exercise the non-Mac production branch without the old synthetic
        // GUI fixture exception: an asset alone is never a valid token.
        assert!(!selection_current_with(
            candidate.asset(),
            None,
            Some(WindowsNsisLegacy),
            false
        ));
        assert!(selection_current_with(
            candidate.asset(),
            Some(&candidate),
            Some(WindowsNsisLegacy),
            false
        ));
        assert!(!selection_current_with(
            candidate.asset(),
            Some(&candidate),
            Some(WindowsPortable),
            false
        ));
        assert!(!selection_current_with(
            candidate.asset(),
            Some(&candidate),
            None,
            false
        ));
    }

    #[test]
    fn manual_v2_zip_never_uses_installer_and_digest_must_match_before_reveal() {
        use InstallForm::*;
        let verified = signed_offer();
        let candidate =
            select_manual_install_for(&verified, "windows", "x86_64", Some(WindowsPortable))
                .unwrap();
        assert_eq!(candidate.asset().name, "Netcatty-2.0.1-win-x64.zip");
        assert!(super::super::installer_for(candidate.asset(), Some(&candidate)).is_none());
        let temp = tempfile::tempdir().unwrap();
        let package = temp.path().join(&candidate.asset().name);
        std::fs::write(&package, b"fixture").unwrap();
        assert!(super::super::verify_package(&package, candidate.asset()));
        std::fs::write(&package, b"badbyte").unwrap();
        assert!(!super::super::verify_package(&package, candidate.asset()));
        // Different form cannot reuse a verified package, even on same OS/arch.
        assert!(!candidate.matches_proof(candidate.asset(), Some(WindowsNsisLegacy)));
    }
}
