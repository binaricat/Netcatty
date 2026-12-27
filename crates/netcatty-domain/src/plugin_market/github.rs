//! GitHub repository normalization, release asset planning, package download
//! validation (32 MiB cap, ZIP magic, SHA-256, redirect allowlist), and review
//! preview types for two-step GitHub plugin installation.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::permissions::ManifestInspection;

/// Maximum `.ncpkg` plugin archive download size (32 MiB, matching Electron `catalogService.cjs`).
pub const NCPKG_LIMIT_BYTES: u64 = 32 * 1024 * 1024;

/// Normalize a GitHub plugin repository to `https://github.com/owner/repo`.
pub fn parse_plugin_github_repository(input: &str) -> Result<String, &'static str> {
    let trimmed = input.trim().trim_end_matches('/');
    if trimmed.is_empty() || trimmed.contains(['?', '#', ' ', '\t']) {
        return Err("Enter a GitHub repository as owner/repo or https://github.com/owner/repo.");
    }
    if trimmed.contains('@') || trimmed.contains("--") {
        return Err("That repository address is not a public GitHub repo.");
    }
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let (host, rest) = if let Some(rest) = without_scheme.strip_prefix("github.com/") {
        ("github.com", rest)
    } else if !without_scheme.contains('/') {
        return Err("Enter a GitHub repository as owner/repo or https://github.com/owner/repo.");
    } else if without_scheme.starts_with("www.github.com/") {
        ("github.com", &without_scheme["www.github.com/".len()..])
    } else if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return Err("Plugin packages can only be reviewed from github.com.");
    } else {
        ("", without_scheme)
    };
    if host == "github.com" && rest.split('/').count() != 2 {
        return Err("Use the repository itself, not a file, branch, or extra path.");
    }
    let mut parts = rest.split('/');
    let owner = parts.next().unwrap_or("");
    let mut repo = parts
        .next()
        .unwrap_or("")
        .trim_end_matches(".git")
        .to_owned();
    if parts.next().is_some() || !valid_github_segment(owner) || !valid_github_segment(&repo) {
        return Err("That repository address is not a public GitHub repo.");
    }
    repo = repo.to_lowercase();
    let owner = owner.to_lowercase();
    Ok(format!("https://github.com/{owner}/{repo}"))
}

fn valid_github_segment(value: &str) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphanumeric() => {}
        _ => return false,
    }
    value.len() <= 100
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.')
        && !value.ends_with('.')
        && !value.contains("--")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitHubReleaseAsset {
    pub repository: String,
    pub tag: String,
    pub name: String,
    pub id: u64,
    pub size: u64,
    pub download_url: String,
    pub digest: Option<String>,
}

/// Inspected GitHub release package held between Step 1 (Download & Inspect) and
/// Step 2 (User Review & Confirm Install).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHubInstallPreview {
    #[serde(default)]
    pub official_catalog: bool,
    pub token: String,
    pub repository: String,
    pub origin: String,
    pub tag: String,
    pub commit: Option<String>,
    pub asset_name: String,
    pub size: u64,
    pub archive_sha256: String,
    pub staged_path: String,
    pub manifest: ManifestInspection,
    pub readme: Option<String>,
}

pub fn plan_github_release(
    repository_url: &str,
    release_json: &str,
) -> Result<GitHubReleaseAsset, String> {
    let origin = parse_plugin_github_repository(repository_url).map_err(|err| err.to_owned())?;
    let repository = origin
        .trim_start_matches("https://github.com/")
        .to_owned();
    let release: serde_json::Value = serde_json::from_str(release_json).map_err(|_| {
        "GitHub returned invalid release metadata (expected JSON object)".to_owned()
    })?;
    let release = release.as_object().ok_or_else(|| {
        "GitHub returned invalid release metadata (expected JSON object)".to_owned()
    })?;
    if release.get("draft").and_then(|v| v.as_bool()) == Some(true)
        || release.get("prerelease").and_then(|v| v.as_bool()) == Some(true)
    {
        return Err("Publish a stable GitHub release with a tag and a .ncpkg asset first".into());
    }
    let tag = release
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if tag.is_empty() || tag.len() > 256 || tag.chars().any(|ch| ch.is_control()) {
        return Err("Publish a stable GitHub release with a tag and a .ncpkg asset first".into());
    }
    let assets = release
        .get("assets")
        .and_then(|v| v.as_array())
        .map(|rows| {
            rows.iter()
                .filter(|asset| {
                    asset
                        .get("name")
                        .and_then(|v| v.as_str())
                        .is_some_and(|name| name.to_ascii_lowercase().ends_with(".ncpkg"))
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if assets.len() != 1 {
        return Err(if assets.is_empty() {
            "Release has no .ncpkg asset. Ask the author to build and attach one; source repositories cannot be built by Netcatty".into()
        } else {
            "Release contains multiple .ncpkg assets. Import the intended package locally".into()
        });
    }
    let asset = assets[0];
    let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let id = asset.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
    let state = asset.get("state").and_then(|v| v.as_str()).unwrap_or("");
    if !ncpkg_name_ok(name) || name.len() > 200 || id == 0 || state != "uploaded" {
        return Err("Invalid GitHub plugin artifact name or identity".into());
    }
    let download = asset
        .get("browser_download_url")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !github_asset_belongs(&repository, tag, name, download) {
        return Err("GitHub asset does not belong to the selected repository and release".into());
    }
    let size = asset.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
    if size == 0 || size > NCPKG_LIMIT_BYTES {
        return Err("GitHub package size is invalid or exceeds size limit".into());
    }
    let digest = asset
        .get("digest")
        .and_then(|v| v.as_str())
        .map(str::to_owned);
    Ok(GitHubReleaseAsset {
        repository,
        tag: tag.to_owned(),
        name: name.to_owned(),
        id,
        size,
        download_url: download.to_owned(),
        digest,
    })
}

fn ncpkg_name_ok(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let mut chars = lower.chars();
    matches!(chars.next(), Some(ch) if ch.is_ascii_alphanumeric())
        && lower.ends_with(".ncpkg")
        && lower
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
}

fn github_asset_belongs(repository: &str, tag: &str, name: &str, download: &str) -> bool {
    let Ok((host, path)) = download_https_path(download) else {
        return false;
    };
    if !host.eq_ignore_ascii_case("github.com") {
        return false;
    }
    let expected = format!(
        "{repository}/releases/download/{}/{name}",
        encode_path_segment(tag)
    );
    path.eq_ignore_ascii_case(&expected)
}

pub(super) fn download_https_path(value: &str) -> Result<(&str, &str), ()> {
    if value.chars().any(|ch| ch.is_control() || ch == '\\')
        || value.contains('@')
        || value.contains('#')
    {
        return Err(());
    }
    let rest = value.strip_prefix("https://").ok_or(())?;
    let (host, path) = rest.split_once('/').ok_or(())?;
    if host.contains(':') || path.contains('?') {
        return Err(());
    }
    Ok((host, path))
}

pub fn encode_path_segment(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ByteProgress {
    pub transferred: u64,
    pub total: u64,
    pub percent: u8,
}

pub fn byte_progress(transferred: u64, total: u64) -> ByteProgress {
    let percent = if total == 0 {
        0
    } else {
        ((transferred.min(total) as u128 * 100) / total as u128) as u8
    };
    ByteProgress {
        transferred: transferred.min(total.max(transferred)),
        total,
        percent,
    }
}

pub fn accept_ncpkg_bytes(
    bytes: &[u8],
    expected_size: u64,
    digest: Option<&str>,
) -> Result<String, String> {
    if bytes.len() as u64 > NCPKG_LIMIT_BYTES {
        return Err("Package exceeds 32 MiB size limit".into());
    }
    if expected_size > 0 && bytes.len() as u64 != expected_size {
        return Err("GitHub package size mismatch".into());
    }
    if bytes.len() < 4 || bytes[..4] != [0x50, 0x4b, 0x03, 0x04] {
        return Err(
            "Expected a .ncpkg ZIP package; GitHub returned another file (possibly HTML/XML)"
                .into(),
        );
    }
    let sha = hex_encode(&Sha256::digest(bytes));
    if let Some(digest) = digest {
        let normalized = digest.strip_prefix("sha256:").unwrap_or(digest);
        if !normalized.eq_ignore_ascii_case(&sha) {
            return Err("GitHub package SHA-256 mismatch".into());
        }
    }
    Ok(sha)
}

pub fn package_sha256(bytes: &[u8]) -> Result<String, String> {
    if bytes.len() as u64 > NCPKG_LIMIT_BYTES {
        return Err("Package exceeds 32 MiB size limit".into());
    }
    if bytes.len() < 4 || bytes[..4] != [0x50, 0x4b, 0x03, 0x04] {
        return Err(
            "Expected a .ncpkg ZIP package; GitHub returned another file (possibly HTML/XML)"
                .into(),
        );
    }
    Ok(hex_encode(&Sha256::digest(bytes)))
}

pub fn next_github_download_url(
    current: &str,
    location: Option<&str>,
    redirects: u32,
    api: bool,
) -> Result<String, String> {
    if api {
        return Err("GitHub repository moved. Enter its current repository URL".into());
    }
    if redirects >= 3 {
        return Err("Too many GitHub download redirects".into());
    }
    let location =
        location.ok_or_else(|| "GitHub download redirect has no destination".to_owned())?;
    let next = resolve_url(current, location)?;
    approved_github_url(&next)?;
    Ok(next)
}

pub fn approved_github_url(value: &str) -> Result<(), String> {
    if value.chars().any(|ch| ch.is_control() || ch == '\\')
        || value.contains('@')
        || value.contains('#')
    {
        return Err("GitHub download redirected outside approved HTTPS hosts".into());
    }
    let rest = value
        .strip_prefix("https://")
        .ok_or_else(|| "GitHub download redirected outside approved HTTPS hosts".to_owned())?;
    let host = rest.split(['/', '?']).next().unwrap_or("");
    if host.is_empty()
        || host.contains(':')
        || !matches!(
            host,
            "github.com"
                | "release-assets.githubusercontent.com"
                | "objects.githubusercontent.com"
                | "api.github.com"
                | "raw.githubusercontent.com"
        )
    {
        return Err("GitHub download redirected outside approved HTTPS hosts".into());
    }
    Ok(())
}

fn resolve_url(current: &str, location: &str) -> Result<String, String> {
    if location.starts_with("https://") {
        return Ok(location.to_owned());
    }
    let (host, path) = download_https_path(current)
        .map_err(|_| "GitHub download redirected outside approved HTTPS hosts".to_owned())?;
    if let Some(absolute) = location.strip_prefix('/') {
        return Ok(format!("https://{host}/{absolute}"));
    }
    let dir = path.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("");
    Ok(format!("https://{host}/{dir}/{location}"))
}

pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0xf) as usize] as char);
    }
    out
}
