use super::*;
use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};

pub(super) mod v2;

const MANIFEST: &str = "netcatty-gpui-update-v1.json";
// Provision only after the independent release key has been approved.
const RELEASE_KEY: Option<&[u8; 32]> = None;

pub fn manifest_url(release: &ReleaseInfo, current: &str) -> Option<String> {
    RELEASE_KEY?;
    eligible(release, current)
        .then(|| format!("{RELEASE_ROOT}/download/{}/{MANIFEST}", release.tag_name))
}

fn eligible(release: &ReleaseInfo, current: &str) -> bool {
    release.tag_name == format!("v{}", release.version)
        && release.version.split('.').count() == 3
        && release
            .version
            .split('.')
            .all(|part| part.parse::<u32>().is_ok_and(|n| n.to_string() == part))
        && numeric_version(current).is_some()
        && compare_versions(current, "0") > 0
        && has_newer_release(current, release)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema: u8,
    product: String,
    channel: String,
    version: String,
    tag: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asset {
    os: String,
    arch: String,
    name: String,
    url: String,
    size: u64,
    sha256: String,
}

pub fn verify_manifest(
    release: &ReleaseInfo,
    current: &str,
    bytes: &[u8],
    sig: &[u8],
) -> Option<ReleaseInfo> {
    verify(release, current, bytes, sig, RELEASE_KEY?)
}

fn verify(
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
    let m: Manifest = serde_json::from_slice(bytes).ok()?;
    if m.schema != 1
        || m.product != "com.netcatty.app"
        || m.channel != "stable"
        || m.version != release.version
        || m.tag != release.tag_name
        || m.assets.is_empty()
    {
        return None;
    }
    let mut result = release.clone();
    result.gpui_assets.clear();
    result.install_assets.clear();
    for a in m.assets {
        let ext = a.name.rsplit_once('.')?.1;
        let arch = match a.arch.as_str() {
            "aarch64" => "arm64",
            "x86_64" => "x64",
            _ => return None,
        };
        // Both legacy Electron metadata and the independently signed native
        // manifest reference the same public macOS distribution filename.
        // Only manifest signature establishes native authority, not the name.
        let expected_name = if a.os == "macos" {
            format!("Netcatty-{}-mac-{arch}.{ext}", m.version)
        } else {
            format!("Netcatty-GPUI-{}-{}-{arch}.{ext}", m.version, a.os)
        };
        if !matches!(
            (a.os.as_str(), ext),
            ("macos", "zip" | "dmg")
                | ("windows", "exe" | "msi")
                | ("linux", "AppImage" | "deb" | "rpm" | "pacman")
        ) || a.name != expected_name
            || a.url != format!("{RELEASE_ROOT}/download/{}/{}", m.tag, a.name)
            || !(1..=512 * 1024 * 1024).contains(&a.size)
            || a.sha256.len() != 64
            || !a.sha256.bytes().all(|c| c.is_ascii_hexdigit())
            || result.gpui_assets.iter().any(|old| old.name == a.name)
        {
            return None;
        }
        result.gpui_assets.push(UpdateAsset {
            name: a.name,
            url: a.url,
            size: a.size,
            sha256: a.sha256,
        });
    }
    result
        .gpui_assets
        .sort_by_key(|a| !a.name.ends_with(".zip"));
    Some(result)
}

#[cfg(test)]
mod tests;

#[cfg(all(target_os = "macos", feature = "desktop-fixtures"))]
pub mod fixture {
    use super::*;
    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};

    /// Private fixture caller supplies the explicitly approved ephemeral key.
    /// Normal native verification still has no release key or key override.
    pub fn verify_with_fixture_key(
        release: &ReleaseInfo,
        current: &str,
        bytes: &[u8],
        sig: &[u8],
        public: &[u8; 32],
    ) -> Option<ReleaseInfo> {
        verify(release, current, bytes, sig, public)
    }

    /// App unit tests exercise the v2 offer with an ephemeral fixture key.
    /// The ordinary native verifier still has no key override.
    pub fn verify_v2_with_fixture_key(
        release: &ReleaseInfo,
        current: &str,
        bytes: &[u8],
        sig: &[u8],
        public: &[u8; 32],
    ) -> Option<ReleaseInfo> {
        v2::verify_v2(release, current, bytes, sig, public)
    }

    /// A fresh in-memory fixture key; the private half is never returned.
    pub fn ephemeral_fixture_signature(bytes: &[u8]) -> ([u8; 32], Vec<u8>) {
        let pair = Ed25519KeyPair::generate().unwrap();
        (
            pair.public_key().as_ref().try_into().unwrap(),
            pair.sign(bytes).as_ref().to_vec(),
        )
    }

    pub fn signed_manifest(
        bytes: &[u8],
    ) -> (
        Vec<u8>,
        impl Fn(&ReleaseInfo, &[u8], &[u8]) -> Option<ReleaseInfo>,
    ) {
        let pair = Ed25519KeyPair::generate().unwrap();
        let signature = pair.sign(bytes).as_ref().to_vec();
        let public = pair.public_key().as_ref().to_vec();
        (signature, move |release, body, sig| {
            verify(release, "1.0.0", body, sig, &public)
        })
    }
}
