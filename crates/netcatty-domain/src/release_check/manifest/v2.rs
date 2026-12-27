//! Native install-form release authority. A verified manifest identifies the
//! offered package, not the local installation. A platform adapter must supply
//! independently validated install provenance before entering the selector.
use super::*;

const MANIFEST_V2: &str = "netcatty-gpui-update-v2.json";

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum InstallForm {
    WindowsNsisLegacy,
    WindowsNsisPreview,
    WindowsPortable,
    #[serde(rename = "linux-appimage")]
    LinuxAppImage,
    LinuxDeb,
    LinuxRpm,
    LinuxPacman,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::release_check) struct VerifiedInstallAsset {
    os: String,
    arch: String,
    form: InstallForm,
    asset: UpdateAsset,
}

/// No production download occurs while the independent release key is absent.
pub fn manifest_v2_url(release: &ReleaseInfo, current: &str) -> Option<String> {
    RELEASE_KEY?;
    eligible(release, current)
        .then(|| format!("{RELEASE_ROOT}/download/{}/{MANIFEST_V2}", release.tag_name))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestV2 {
    schema: u8,
    product: String,
    channel: String,
    version: String,
    tag: String,
    assets: Vec<InstallAsset>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InstallAsset {
    os: String,
    arch: String,
    form: InstallForm,
    name: String,
    url: String,
    size: u64,
    sha256: String,
}

// Actual package names from windows-upgrade/build.ps1, windows.ps1, linux.sh
// and linux-electron-feed.py. The private preview and official legacy NSIS
// artifacts currently have the SAME basename; never authorize the preview
// under that ambiguous public name. No MSI, Windows ARM64 or guessed aliases.
fn official_name(version: &str, os: &str, arch: &str, form: InstallForm) -> Option<String> {
    let suffix = match (os, arch, form) {
        ("windows", "x86_64", InstallForm::WindowsNsisLegacy) => "win-x64.exe",
        ("windows", "x86_64", InstallForm::WindowsPortable) => "win-x64.zip",
        ("linux", "x86_64", InstallForm::LinuxAppImage) => "linux-x86_64.AppImage",
        ("linux", "aarch64", InstallForm::LinuxAppImage) => "linux-aarch64.AppImage",
        ("linux", "x86_64", InstallForm::LinuxDeb) => "linux-amd64.deb",
        ("linux", "aarch64", InstallForm::LinuxDeb) => "linux-arm64.deb",
        ("linux", "x86_64", InstallForm::LinuxRpm) => "linux-x86_64.rpm",
        ("linux", "aarch64", InstallForm::LinuxRpm) => "linux-aarch64.rpm",
        ("linux", "x86_64", InstallForm::LinuxPacman) => "linux-x64.pacman",
        ("linux", "aarch64", InstallForm::LinuxPacman) => "linux-aarch64.pacman",
        _ => return None,
    };
    Some(format!("Netcatty-{version}-{suffix}"))
}

/// Verify v2 authority separately from v1. Existing macOS authentication and
/// installer selection continue using the v1 feed unchanged.
pub fn verify_manifest_v2(
    release: &ReleaseInfo,
    current: &str,
    bytes: &[u8],
    sig: &[u8],
) -> Option<ReleaseInfo> {
    verify_v2(release, current, bytes, sig, RELEASE_KEY?)
}

pub(super) fn verify_v2(
    release: &ReleaseInfo,
    current: &str,
    bytes: &[u8],
    sig: &[u8],
    key: &[u8],
) -> Option<ReleaseInfo> {
    if !eligible(release, current) || bytes.len() > 65536 || sig.len() != 64 {
        return None;
    }
    UnparsedPublicKey::new(&ED25519, key)
        .verify(bytes, sig)
        .ok()?;
    let m: ManifestV2 = serde_json::from_slice(bytes).ok()?;
    if m.schema != 2
        || m.product != "com.netcatty.app"
        || m.channel != "stable"
        || m.version != release.version
        || m.tag != release.tag_name
        || m.assets.is_empty()
    {
        return None;
    }
    let mut tuples = std::collections::HashSet::new();
    let mut names = std::collections::HashSet::new();
    let mut result = release.clone();
    result.gpui_assets.clear();
    result.install_assets.clear();
    for a in m.assets {
        if a.name != official_name(&m.version, &a.os, &a.arch, a.form)?
            || a.url != format!("{RELEASE_ROOT}/download/{}/{}", m.tag, a.name)
            || !(1..=512 * 1024 * 1024).contains(&a.size)
            || a.sha256.len() != 64
            || !a.sha256.bytes().all(|c| c.is_ascii_hexdigit())
            || !tuples.insert((a.os.clone(), a.arch.clone(), a.form))
            || !names.insert(a.name.clone())
        {
            return None;
        }
        result.install_assets.push(VerifiedInstallAsset {
            os: a.os,
            arch: a.arch,
            form: a.form,
            asset: UpdateAsset {
                name: a.name,
                url: a.url,
                size: a.size,
                sha256: a.sha256,
            },
        });
    }
    Some(result)
}

/// Select exclusively from authenticated v2 assets of the supplied form.
/// The caller must independently prove the running installation's form;
/// this API never infers it from a path, OS, extension or available package.
/// With no local proof, do not call this selector. No adapter uses it yet.
pub fn select_update_asset_for_install(
    release: &ReleaseInfo,
    os: &str,
    arch: &str,
    form: InstallForm,
) -> Option<UpdateAsset> {
    let name = official_name(&release.version, os, arch, form)?;
    if release.tag_name != format!("v{}", release.version) {
        return None;
    }
    release
        .install_assets
        .iter()
        .find(|item| {
            item.os == os
                && item.arch == arch
                && item.form == form
                && item.asset.name == name
                && item.asset.url == format!("{RELEASE_ROOT}/download/{}/{name}", release.tag_name)
        })
        .map(|item| item.asset.clone())
}

#[cfg(test)]
mod tests;
