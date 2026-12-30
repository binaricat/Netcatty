//! GitHub release comparison used by Settings (`application/state/useUpdateCheck.ts`).

use serde::Deserialize;

mod manifest;
pub use manifest::{manifest_url, verify_manifest};
pub use manifest::v2::{
    InstallForm, manifest_v2_url, select_update_asset_for_install, verify_manifest_v2,
};
#[cfg(all(target_os = "macos", feature = "desktop-fixtures"))]
pub use manifest::fixture;

/// The official repository currently publishes Electron. These releases can
/// supply announcements, but have no authority to distribute native updates.
pub const ELECTRON_RELEASE_API: &str =
    "https://api.github.com/repos/binaricat/Netcatty/releases/latest";
const RELEASE_ROOT: &str = "https://github.com/binaricat/Netcatty/releases";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    pub tag_name: String,
    pub name: String,
    pub body: String,
    pub html_url: String,
    pub published_at: String,
    // Only a trusted GPUI distribution channel may populate this list.
    // In particular, never deserialize GitHub's unverified assets into it.
    gpui_assets: Vec<UpdateAsset>,
    // Separate authority: a v1 asset has no trusted install-form identity.
    install_assets: Vec<manifest::v2::VerifiedInstallAsset>,
}

impl ReleaseInfo {
    /// A cheap authority check for callers that would otherwise have to query
    /// platform installation provenance. Raw/cached announcements and v1
    /// manifests never populate the private verified v2 asset list.
    pub fn has_verified_install_assets(&self) -> bool {
        !self.install_assets.is_empty()
    }
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    published_at: String,
}

pub fn compare_versions(left: &str, right: &str) -> i8 {
    let (left, left_rank) = version_parts(left);
    let (right, right_rank) = version_parts(right);
    let len = left.len().max(right.len());
    for index in 0..len {
        let a = left.get(index).copied().unwrap_or(0);
        let b = right.get(index).copied().unwrap_or(0);
        if a > b {
            return 1;
        }
        if a < b {
            return -1;
        }
    }
    left_rank.cmp(&right_rank) as i8
}

fn version_parts(version: &str) -> (Vec<u64>, u32) {
    // Rank the installed RC below the final only after comparing the numeric
    // core. GitHub announcements still have to pass numeric_version.
    let version = version.trim();
    let (core, rank) = version
        .split_once("-rc.")
        .and_then(|(core, n)| Some((core, n.parse::<u8>().ok()? as u32)))
        .unwrap_or((version, u32::MAX));
    let parts = core
        .trim_start_matches(['v', 'V'])
        .split('.')
        .map(|part| {
            part.chars()
                .take_while(|ch| ch.is_ascii_digit())
                .collect::<String>()
                .parse()
                .unwrap_or(0)
        })
        .collect();
    (parts, rank)
}

pub(crate) fn numeric_version(tag: &str) -> Option<&str> {
    let version = tag.strip_prefix(['v', 'V']).unwrap_or(tag);
    (version.len() <= 64
        && version.split('.').all(|part| {
            !part.is_empty()
                && part.bytes().all(|b| b.is_ascii_digit())
                && part.parse::<u64>().is_ok()
        }))
    .then_some(version)
}

pub fn parse_github_release(body: &str) -> Result<ReleaseInfo, String> {
    let release: GitHubRelease =
        serde_json::from_str(body).map_err(|_| "GitHub did not return a release.".to_owned())?;
    if release.draft || release.prerelease {
        return Err("GitHub did not return a release.".into());
    }
    let version = numeric_version(&release.tag_name)
        .ok_or_else(|| "Invalid release version.".to_owned())?
        .to_owned();
    // Do not route an OS URL opener to an arbitrary html_url from a response.
    let html_url = format!("{RELEASE_ROOT}/tag/{}", release.tag_name);
    Ok(ReleaseInfo {
        version,
        name: if release.name.trim().is_empty() {
            release.tag_name.clone()
        } else {
            release.name
        },
        tag_name: release.tag_name,
        body: release.body,
        html_url,
        gpui_assets: Vec::new(),
        install_assets: Vec::new(),
        published_at: release.published_at,
    })
}

/// Both Chromium localStorage and the native cache hold the same announcement.
/// Decode only informational fields. Reconstruct the link from a validated tag
/// and never promote a cached download into a native installation candidate.
pub fn cached_announcement(row: &serde_json::Value) -> Option<ReleaseInfo> {
    let tag = row["tagName"].as_str()?;
    let release = parse_github_release(
        &serde_json::json!({
            "tag_name": tag,
            "name": row["name"].as_str().unwrap_or(tag),
            "body": row["body"].as_str().unwrap_or_default(),
            "published_at": row["publishedAt"].as_str().unwrap_or_default(),
        }).to_string(),
    ).ok()?;
    (row["version"].as_str()? == release.version).then_some(release)
}

pub fn announcement_record(release: &ReleaseInfo) -> serde_json::Value {
    serde_json::json!({
        "version": release.version,
        "tagName": release.tag_name,
        "name": release.name,
        "htmlUrl": release.html_url,
        "body": release.body,
        "publishedAt": release.published_at,
        "assets": [],
    })
}

pub fn has_newer_release(current: &str, latest: &ReleaseInfo) -> bool {
    compare_versions(&latest.version, current) > 0
}

pub fn release_url(version: Option<&str>) -> String {
    match version.and_then(numeric_version) {
        Some(version) => format!("{RELEASE_ROOT}/tag/v{version}"),
        None => RELEASE_ROOT.to_owned(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdatePhase {
    Idle,
    Checking,
    Available,
    Downloading,
    Ready,
    Error,
}

/// electron-updater status (`electron/bridges/autoUpdateBridge.cjs`).
///
/// A check-phase failure does not become a download error. Auto-download off
/// stays at available with percent 0 instead of a stuck downloading state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateDownload {
    pub phase: UpdatePhase,
    pub percent: u8,
    pub bytes_per_second: u64,
    pub transferred: u64,
    pub total: u64,
    pub version: Option<String>,
    pub error: Option<String>,
    pub auto_download: bool,
    pub installing: bool,
}

impl Default for UpdateDownload {
    fn default() -> Self {
        Self {
            phase: UpdatePhase::Idle,
            percent: 0,
            bytes_per_second: 0,
            transferred: 0,
            total: 0,
            version: None,
            error: None,
            auto_download: true,
            installing: false,
        }
    }
}

impl UpdateDownload {
    pub fn update_available(&mut self, version: impl Into<String>) {
        self.version = Some(version.into());
        self.error = None;
        self.percent = 0;
        self.transferred = 0;
        self.phase = if self.auto_download {
            UpdatePhase::Downloading
        } else {
            UpdatePhase::Available
        };
    }

    pub fn progress(&mut self, percent: f64, bytes_per_second: u64, transferred: u64, total: u64) {
        if self.phase != UpdatePhase::Downloading {
            return;
        }
        self.percent = percent.round().clamp(0.0, 100.0) as u8;
        self.bytes_per_second = bytes_per_second;
        self.transferred = transferred;
        self.total = total;
    }

    pub fn downloaded(&mut self) {
        self.phase = UpdatePhase::Ready;
        self.percent = 100;
        self.error = None;
    }

    /// Check failures stay on the check phase. Download and install failures surface.
    pub fn fail(&mut self, message: impl Into<String>) -> bool {
        // An installer can both report an error and return the same failure.
        // Preserve the first report and notify listeners only once.
        if self.phase == UpdatePhase::Error {
            return false;
        }
        if self.phase != UpdatePhase::Downloading && !self.installing {
            self.phase = UpdatePhase::Idle;
            return false;
        }
        self.phase = UpdatePhase::Error;
        self.installing = false;
        self.error = Some(message.into());
        true
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateAsset {
    pub name: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

/// OS and architecture are compatibility filters, never proof of product
/// identity. Only select from already authenticated native assets.
pub fn select_update_asset(release: &ReleaseInfo, os: &str, arch: &str) -> Option<UpdateAsset> {
    let suffix: &[&str] = match os {
        // Windows staging marks installed, portable and unpacked builds alike.
        // Neither that marker nor a signed v1 EXE identifies a matching pair.
        "windows" => return None,
        // Linux packages span AppImage, DEB, RPM and Pacman with no trusted
        // local install-form receipt yet. Keep Linux announcement-only too.
        "linux" => return None,
        "macos" | "darwin" => &[".dmg", ".zip"],
        _ => return None,
    };
    release
        .gpui_assets
        .iter()
        .find(|asset| {
            let lower = asset.name.to_ascii_lowercase();
            suffix.iter().any(|ext| lower.ends_with(ext))
                && arch_matches(&lower, arch)
                && (1..=512 * 1024 * 1024).contains(&asset.size)
                && asset.sha256.len() == 64
                && asset.sha256.bytes().all(|b| b.is_ascii_hexdigit())
                && asset.url.starts_with("https://github.com/")
        })
        .cloned()
}

fn arch_matches(name: &str, arch: &str) -> bool {
    let arm = name.contains("arm64") || name.contains("aarch64");
    let x64 = name.contains("x86_64")
        || name.contains("amd64")
        || name.contains("-x64")
        || name.contains("_x64")
        || name.ends_with("x64.appimage")
        || name.ends_with("x64.deb")
        || name.ends_with("x64.rpm")
        || name.ends_with("x64.pacman")
        || name.ends_with("x64.exe")
        || name.ends_with("x64.msi")
        || name.ends_with("x64.dmg")
        || name.ends_with("x64.zip");
    match arch {
        "x86_64" | "amd64" => x64 && !arm,
        "aarch64" | "arm64" => arm && !x64,
        other => !other.is_empty() && name.contains(&other.to_ascii_lowercase()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_url_uses_the_release_index_or_a_single_version_prefix() {
        let base = "https://github.com/binaricat/Netcatty/releases";
        assert_eq!(release_url(None), base);
        assert_eq!(release_url(Some("")), base);
        for version in ["V1.2", "v1.2", "1.2"] {
            assert_eq!(release_url(Some(version)), format!("{base}/tag/v1.2"));
        }
    }

    #[test]
    fn versions_compare_numeric_segments_and_release_json_strips_the_v_prefix() {
        assert_eq!(compare_versions("1.2.3", "1.2.3"), 0);
        assert_eq!(compare_versions("v1.10.0", "1.9.9"), 1);
        assert_eq!(compare_versions("1.2", "1.2.1"), -1);
        let release = parse_github_release(
            r#"{"tag_name":"v2.4.0","name":"2.4.0","body":"notes","html_url":"https://github.com/binaricat/Netcatty/releases/tag/v2.4.0","published_at":"2026-12-01T00:00:00Z"}"#,
        )
        .unwrap();
        assert_eq!(release.version, "2.4.0");
        assert!(has_newer_release("2.3.1", &release));
        assert!(has_newer_release("2.4.0-rc.1", &release));
        assert!(!has_newer_release("2.4.1-rc.1", &release));
        assert_eq!(compare_versions("2.4.0-rc.2", "2.4.0-rc.10"), -1);
        assert!(parse_github_release(r#"{"tag_name":"v2.4.1-rc.1"}"#).is_err());
        assert!(parse_github_release(r#"{"tag_name":"v2.4.1","prerelease":true}"#).is_err());
        assert!(!has_newer_release("2.4.0", &release));
        assert!(parse_github_release("{").is_err());
    }

    #[test]
    fn updater_progress_stays_available_when_auto_download_is_off_and_ignores_check_errors() {
        let mut download = UpdateDownload::default();
        download.auto_download = false;
        download.update_available("2.4.0");
        assert_eq!(download.phase, UpdatePhase::Available);
        assert_eq!(download.percent, 0);
        download.auto_download = true;
        download.update_available("2.4.0");
        assert_eq!(download.phase, UpdatePhase::Downloading);
        download.progress(33.6, 1200, 336, 1000);
        assert_eq!(download.percent, 34);
        download.phase = UpdatePhase::Checking;
        assert!(!download.fail("check failed"));
        assert!(download.error.is_none());
        download.auto_download = true;
        download.update_available("2.4.0");
        assert!(download.fail("disk full"));
        assert_eq!(download.phase, UpdatePhase::Error);
        download.phase = UpdatePhase::Downloading;
        download.downloaded();
        assert_eq!(download.phase, UpdatePhase::Ready);
        assert_eq!(download.percent, 100);
    }

    #[test]
    fn synchronous_install_failure_is_reported_once_and_allows_retry() {
        let mut update = UpdateDownload::default();
        update.update_available("2.4.0");
        update.downloaded();
        update.installing = true;
        assert!(update.fail("boom"));
        assert!(!update.installing);
        assert!(!update.fail("duplicate"));
        assert_eq!(update.phase, UpdatePhase::Error);
        assert_eq!(update.error.as_deref(), Some("boom"));
        update.update_available("2.4.0");
        assert!(update.error.is_none());
        assert_eq!(update.phase, UpdatePhase::Downloading);
    }

    #[test]
    fn electron_feed_cannot_supply_gpui_packages_or_external_links() {
        let raw = serde_json::json!({
            "tag_name":"v2.0.0",
            "html_url":"file:///untrusted",
            "assets": (["Netcatty-2.0.0-win-x64.exe","Netcatty-2.0.0-mac-arm64.dmg","Netcatty-GPUI-linux-x64.AppImage"].map(|name|serde_json::json!({
                "name":name, "size":100, "browser_download_url":format!("{RELEASE_ROOT}/download/v2.0.0/{name}"), "digest":format!("sha256:{}", "a".repeat(64))
            }))),
            "gpui_assets":[{"name":"Netcatty-GPUI-win-x64.exe"}]
        });
        let release = parse_github_release(&raw.to_string()).unwrap();
        assert_eq!(release.html_url, release_url(Some("2.0.0")));
        for (os, arch) in [
            ("windows", "x86_64"),
            ("macos", "aarch64"),
            ("linux", "x86_64"),
        ] {
            assert!(select_update_asset(&release, os, arch).is_none());
        }
        for tag in ["v", "v1/../foo", "v1.0?next=a", "v1.0#other", "1..2"] {
            assert!(
                parse_github_release(&serde_json::json!({"tag_name":tag}).to_string()).is_err()
            );
            assert_eq!(release_url(Some(tag)), RELEASE_ROOT);
        }
        assert!(parse_github_release(r#"{"tag_name":"v1.2","draft":true}"#).is_err());
        assert!(parse_github_release(r#"{"tag_name":"v1.2","prerelease":true}"#).is_err());
    }

    #[test]
    fn native_asset_matching_still_requires_platform_size_and_checksum() {
        let mut release = parse_github_release(r#"{"tag_name":"v2.0.0"}"#).unwrap();
        for name in [
            "native-macos-arm64.zip",
            "native-macos-x64.dmg",
            "native-linux-x86_64.AppImage",
            "native-win-x64.exe",
        ] {
            release.gpui_assets.push(UpdateAsset {
                name: name.into(),
                size: 10,
                sha256: "0".repeat(64),
                url: format!("{RELEASE_ROOT}/download/v2.0.0/{name}"),
            });
        }
        assert_eq!(
            select_update_asset(&release, "macos", "aarch64")
                .unwrap()
                .name,
            "native-macos-arm64.zip"
        );
        assert_eq!(
            select_update_asset(&release, "macos", "x86_64")
                .unwrap()
                .name,
            "native-macos-x64.dmg"
        );
        assert!(select_update_asset(&release, "windows", "x86_64").is_none());
        assert!(select_update_asset(&release, "linux", "x86_64").is_none());
        assert!(select_update_asset(&release, "linux", "aarch64").is_none());
        release.gpui_assets[0].sha256.clear();
        release.gpui_assets[1].size = 0;
        assert!(select_update_asset(&release, "macos", "aarch64").is_none());
        assert!(select_update_asset(&release, "macos", "x86_64").is_none());
    }
}
