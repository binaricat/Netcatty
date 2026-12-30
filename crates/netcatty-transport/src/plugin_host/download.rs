//! Pure-Rust HTTPS downloader & catalog/GitHub review engine using workspace
//! `reqwest` (`rustls` + `aws-lc-rs`, zero `ring`, zero external `curl`).
//!
//! Enforces:
//! - 32 MiB hard cap on `.ncpkg` downloads (Content-Length + streaming counter)
//! - SHA-256 verification and ZIP magic bytes (`PK\x03\x04`)
//! - Strict HTTPS origin whitelist & manual redirect inspection
//! - SSRF DNS public-IP verification for third-party catalog origins
//! - Safe `.ncpkg` staging inspection for two-step GitHub install review

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use netcatty_domain::plugin_market::{
    CatalogEntry, DISTRIBUTION_ORIGIN, GitHubInstallPreview, MAX_CATALOG_BYTES, MAX_README_BYTES,
    ManifestInspection, NCPKG_LIMIT_BYTES, OFFICIAL_RAW_CATALOG_URL, OFFICIAL_REGISTRY_URL,
    SnapshotResourceRef, assert_download_url, approved_github_url, byte_progress,
    canonical_third_party_origin, encode_path_segment, hex_encode, inspect_manifest_value,
    is_public_ip, next_github_download_url, official_catalog, bind_catalog_assets,
    parse_plugin_github_repository, plan_github_release, validate_catalog,
    validate_snapshot_pointer,
};
use reqwest::Client;
use sha2::{Digest, Sha256};

use super::package;

const APP_UPDATE_LIMIT_BYTES: u64 = 512 * 1024 * 1024;
const USER_AGENT: &str = "Netcatty-Plugin-Installer";

fn ensure_crypto_provider() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

fn build_no_redirect_client(timeout_secs: u64, use_proxy: bool) -> Result<Client, String> {
    ensure_crypto_provider();
    let builder = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent(USER_AGENT);
    let builder = if use_proxy {
        crate::http_proxy::apply_http_network_proxy(builder).map_err(|e| e.to_string())?
    } else {
        builder.no_proxy()
    };
    builder.build().map_err(|e| e.to_string())
}

/// Resolve `origin` DNS and verify every IP address is public routable, returning
/// pinned `SocketAddr`s for `reqwest::ClientBuilder::resolve_to_addrs` (eliminates
/// DNS rebinding SSRF for third-party plugin sources).
async fn resolve_public_origin_addrs(origin: &str) -> Result<(String, Vec<std::net::SocketAddr>), String> {
    let parsed = reqwest::Url::parse(origin).map_err(|_| "Invalid source origin".to_owned())?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "Source origin has no hostname".to_owned())?
        .to_owned();
    let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host.as_str(), 443))
        .await
        .map_err(|e| format!("Could not resolve source host: {e}"))?
        .collect();
    if addrs.is_empty() {
        return Err("Source DNS returned no addresses".into());
    }
    for addr in &addrs {
        if !is_public_ip(addr.ip()) {
            return Err("Source DNS resolves to a non-public address".into());
        }
    }
    Ok((host, addrs))
}

fn build_pinned_third_party_client(
    timeout_secs: u64,
    host: &str,
    addrs: &[std::net::SocketAddr],
) -> Result<Client, String> {
    ensure_crypto_provider();
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent(USER_AGENT)
        .no_proxy()
        .resolve_to_addrs(host, addrs)
        .build()
        .map_err(|e| e.to_string())
}

fn is_github_release_download_url(url: &str) -> bool {
    approved_github_url(url).is_ok()
        && url.starts_with("https://github.com/")
        && url.contains("/releases/download/")
}

fn is_html_or_xml(content_type: Option<&str>) -> bool {
    let Some(ct) = content_type else {
        return false;
    };
    let lower = ct.to_ascii_lowercase();
    lower.contains("text/html")
        || lower.contains("application/xml")
        || lower.contains("text/xml")
        || lower.contains("+xml")
}

/// Download a URL to `dest` via workspace `reqwest` (zero external `curl`).
///
/// When `require_ncpkg` is `true`, enforces 32 MiB limit, ZIP magic, optional
/// SHA-256 verification, and strict HTTPS origin/GitHub redirect allowlist.
pub async fn download_package_file(
    url: String,
    dest: PathBuf,
    expected_size: u64,
    expected_sha256: Option<String>,
    require_ncpkg: bool,
    allowed_origin: Option<String>,
    progress: Arc<AtomicU8>,
) -> Result<String, String> {
    let limit = if require_ncpkg {
        NCPKG_LIMIT_BYTES
    } else {
        APP_UPDATE_LIMIT_BYTES
    };
    if expected_size > limit {
        return Err(format!(
            "Package size ({expected_size} B) exceeds {} MiB limit",
            limit / (1024 * 1024)
        ));
    }

    let is_github = is_github_release_download_url(&url);
    let is_third_party_origin = allowed_origin
        .as_deref()
        .is_some_and(|o| o != DISTRIBUTION_ORIGIN && !is_github);

    let client = if require_ncpkg {
        if let Some(origin) = allowed_origin.as_deref() {
            if assert_download_url(&url, origin).is_err() && !is_github {
                return Err(
                    "Catalog download URL is not an approved HTTPS static distribution source"
                        .into(),
                );
            }
        } else if !is_github {
            assert_download_url(&url, DISTRIBUTION_ORIGIN)?;
        }
        if is_third_party_origin {
            let origin = allowed_origin.as_deref().unwrap_or_default();
            let (host, addrs) = resolve_public_origin_addrs(origin).await?;
            build_pinned_third_party_client(180, &host, &addrs)?
        } else {
            build_no_redirect_client(180, true)?
        }
    } else {
        approved_github_url(&url)?;
        build_no_redirect_client(180, true)?
    };
    let mut current_url = url;
    let mut redirects: u32 = 0;

    let mut response = loop {
        let resp = client
            .get(&current_url)
            .header("Accept", "application/octet-stream")
            .send()
            .await
            .map_err(|e| format!("Download request failed: {e}"))?;

        let status = resp.status();
        if matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308) {
            if !is_github {
                return Err("Catalog redirects are not allowed".into());
            }
            let location = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok());
            current_url = next_github_download_url(&current_url, location, redirects, false)?;
            redirects += 1;
            continue;
        }
        if !status.is_success() {
            return Err(format!("Download failed (HTTP {})", status.as_u16()));
        }
        break resp;
    };

    if require_ncpkg
        && is_html_or_xml(
            response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
        )
    {
        return Err("Expected a .ncpkg ZIP package; server returned HTML/XML".into());
    }

    let content_length = response.content_length().unwrap_or(0);
    if content_length > limit {
        return Err(format!(
            "Download exceeds {} MiB size limit",
            limit / (1024 * 1024)
        ));
    }
    let total_for_progress = if expected_size > 0 {
        expected_size
    } else {
        content_length
    };

    let parent = dest
        .parent()
        .ok_or_else(|| "Invalid download destination path".to_owned())?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;

    let mut hasher = Sha256::new();
    let mut total: u64 = 0;
    let mut first_four = Vec::with_capacity(4);

    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("Download interrupted: {e}"))?
    {
        total = total.saturating_add(chunk.len() as u64);
        if total > limit {
            return Err(format!(
                "Download exceeds {} MiB size limit",
                limit / (1024 * 1024)
            ));
        }
        if first_four.len() < 4 {
            let need = 4 - first_four.len();
            first_four.extend_from_slice(&chunk[..chunk.len().min(need)]);
        }
        hasher.update(&chunk);
        temp.write_all(&chunk).map_err(|e| e.to_string())?;
        if total_for_progress > 0 {
            let pct = byte_progress(total, total_for_progress).percent;
            progress.store(pct, Ordering::Relaxed);
        }
    }

    if expected_size > 0 && total != expected_size {
        return Err(format!(
            "Downloaded package size mismatch (expected {expected_size} B, got {total} B)"
        ));
    }
    if require_ncpkg && (first_four.len() < 4 || first_four.as_slice() != [0x50, 0x4b, 0x03, 0x04]) {
        return Err("Expected a .ncpkg ZIP package; server returned another file".into());
    }

    let got_sha = hex_encode(&hasher.finalize());
    if let Some(expected) = expected_sha256.as_deref() {
        let norm = expected.strip_prefix("sha256:").unwrap_or(expected);
        if !norm.eq_ignore_ascii_case(&got_sha) {
            return Err("Package SHA-256 verification failed".into());
        }
    }

    temp.as_file().sync_all().map_err(|e| e.to_string())?;
    temp.persist(&dest).map_err(|e| e.error.to_string())?;
    progress.store(100, Ordering::Relaxed);
    Ok(got_sha)
}

async fn fetch_bounded_bytes(
    client: &Client,
    url: &str,
    limit: usize,
    accept: &str,
) -> Result<(u16, Vec<u8>), String> {
    let mut resp = client
        .get(url)
        .header("Accept", accept)
        .send()
        .await
        .map_err(|e| format!("Network request failed: {e}"))?;
    let status = resp.status().as_u16();
    if matches!(status, 301 | 302 | 303 | 307 | 308) {
        return Err("Redirects are not allowed for this endpoint".into());
    }
    if !resp.status().is_success() {
        return Ok((status, Vec::new()));
    }
    if resp.content_length().is_some_and(|len| len as usize > limit) {
        return Err("Response exceeds maximum allowed size".into());
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        if buf.len() + chunk.len() > limit {
            return Err("Response exceeds maximum allowed size".into());
        }
        buf.extend_from_slice(&chunk);
    }
    Ok((status, buf))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteCatalogSource {
    Registry,
    OfflineFallback,
}

#[derive(Clone, Debug)]
pub struct RemoteCatalogResult {
    pub entries: Vec<CatalogEntry>,
    pub source: RemoteCatalogSource,
    pub error: Option<String>,
}

async fn try_fetch_snapshot_catalog(
    client: &Client,
    origin: &str,
    pointer_url: &str,
) -> Result<Vec<CatalogEntry>, String> {
    let (status, bytes) = fetch_bounded_bytes(client, pointer_url, 16 * 1024, "application/json")
        .await?;
    if status != 200 {
        return Err(format!("Catalog snapshot returned HTTP {status}"));
    }
    let pointer_body =
        String::from_utf8(bytes).map_err(|_| "Invalid UTF-8 snapshot pointer".to_owned())?;
    let pointer = validate_snapshot_pointer(&pointer_body)?;

    let catalog_url = format!("{origin}{}", pointer.catalog.path);
    let (cat_status, cat_bytes) =
        fetch_bounded_bytes(client, &catalog_url, MAX_CATALOG_BYTES, "application/json").await?;
    if cat_status != 200
        || cat_bytes.len() as u64 != pointer.catalog.size
        || hex_encode(&Sha256::digest(&cat_bytes)) != pointer.catalog.sha256
    {
        return Err("Snapshot catalog SHA-256 or size mismatch".into());
    }
    let cat_body =
        String::from_utf8(cat_bytes).map_err(|_| "Invalid UTF-8 catalog JSON".to_owned())?;
    let mut entries = validate_catalog(&cat_body, origin)?;

    let delivery_url = format!("{origin}{}", pointer.delivery.path);
    if let Ok((200, del_bytes)) =
        fetch_bounded_bytes(client, &delivery_url, MAX_CATALOG_BYTES, "application/json").await
    {
        if del_bytes.len() as u64 == pointer.delivery.size
            && hex_encode(&Sha256::digest(&del_bytes)) == pointer.delivery.sha256
        {
            if let Ok(del_body) = String::from_utf8(del_bytes) {
                bind_catalog_assets(&mut entries, &del_body, &pointer.catalog.sha256)?;
            }
        }
    }
    Ok(entries)
}

/// Fetch live remote catalog for official or third-party HTTPS marketplace source.
/// On network failure for the official marketplace, falls back to the bundled
/// catalog snapshot with `RemoteCatalogSource::OfflineFallback` + error message.
pub async fn fetch_remote_catalog(origin: &str, is_official: bool) -> RemoteCatalogResult {
    let normalized = if is_official {
        DISTRIBUTION_ORIGIN.to_owned()
    } else {
        match canonical_third_party_origin(origin) {
            Ok(url) => url,
            Err(err) => {
                return RemoteCatalogResult {
                    entries: Vec::new(),
                    source: RemoteCatalogSource::OfflineFallback,
                    error: Some(err),
                };
            }
        }
    };

    let client = if is_official {
        match build_no_redirect_client(25, true) {
            Ok(c) => c,
            Err(err) => return offline_catalog_result(true, err),
        }
    } else {
        let (host, addrs) = match resolve_public_origin_addrs(&normalized).await {
            Ok(res) => res,
            Err(err) => {
                return RemoteCatalogResult {
                    entries: Vec::new(),
                    source: RemoteCatalogSource::OfflineFallback,
                    error: Some(err),
                };
            }
        };
        match build_pinned_third_party_client(25, &host, &addrs) {
            Ok(c) => c,
            Err(err) => return offline_catalog_result(false, err),
        }
    };

    // Only the official marketplace splits the GPUI and Electron channels.
    let pointer = if is_official {
        OFFICIAL_REGISTRY_URL.to_owned()
    } else {
        format!("{normalized}/v1/snapshot.json")
    };
    if let Ok(entries) = try_fetch_snapshot_catalog(&client, &normalized, &pointer).await {
        return RemoteCatalogResult {
            entries,
            source: RemoteCatalogSource::Registry,
            error: None,
        };
    }

    let mut last_error = "Remote catalog unavailable".to_owned();
    if is_official {
        for url in ["https://plugins.netcatty.app/v2/catalog.json", OFFICIAL_RAW_CATALOG_URL] {
            match fetch_bounded_bytes(&client, url, MAX_CATALOG_BYTES, "application/json").await {
                Ok((200, bytes)) => {
                    if let Ok(body) = String::from_utf8(bytes) {
                        match validate_catalog(&body, DISTRIBUTION_ORIGIN) {
                            Ok(entries) => {
                                return RemoteCatalogResult {
                                    entries,
                                    source: RemoteCatalogSource::Registry,
                                    error: None,
                                };
                            }
                            Err(e) => last_error = e,
                        }
                    }
                }
                Ok((status, _)) => last_error = format!("Catalog endpoint returned HTTP {status}"),
                Err(e) => last_error = e,
            }
        }
    } else {
        let direct_url = format!("{normalized}/catalog.json");
        match fetch_bounded_bytes(&client, &direct_url, MAX_CATALOG_BYTES, "application/json").await
        {
            Ok((200, bytes)) => match String::from_utf8(bytes)
                .map_err(|_| "Invalid UTF-8 catalog JSON".to_owned())
                .and_then(|body| validate_catalog(&body, &normalized))
            {
                Ok(entries) => {
                    return RemoteCatalogResult {
                        entries,
                        source: RemoteCatalogSource::Registry,
                        error: None,
                    };
                }
                Err(e) => last_error = e,
            },
            Ok((status, _)) => last_error = format!("Catalog endpoint returned HTTP {status}"),
            Err(e) => last_error = e,
        }
    }

    offline_catalog_result(is_official, last_error)
}

fn offline_catalog_result(is_official: bool, error: String) -> RemoteCatalogResult {
    RemoteCatalogResult {
        entries: if is_official {
            official_catalog().unwrap_or_default()
        } else {
            Vec::new()
        },
        source: RemoteCatalogSource::OfflineFallback,
        error: Some(error),
    }
}

async fn fetch_catalog_asset(
    origin: &str,
    is_official: bool,
    r: &SnapshotResourceRef,
    limit: usize,
    accept: &str,
) -> Result<Vec<u8>, String> {
    let client = if is_official {
        if origin != DISTRIBUTION_ORIGIN {
            return Err("Invalid official source".into());
        }
        build_no_redirect_client(20, true)?
    } else {
        canonical_third_party_origin(origin)?;
        let (host, addrs) = resolve_public_origin_addrs(origin).await?;
        build_pinned_third_party_client(20, &host, &addrs)?
    };
    let url = format!("{origin}{}", r.path);
    assert_download_url(&url, origin)?;
    let (status, bytes) = fetch_bounded_bytes(&client, &url, limit, accept).await?;
    if status != 200
        || bytes.len() as u64 != r.size
        || hex_encode(&Sha256::digest(&bytes)) != r.sha256
    {
        return Err("Catalog asset SHA-256 or size mismatch".into());
    }
    Ok(bytes)
}

/// Only request verified, same-origin icons. Limit parallel downloads across
/// settings windows, including DNS and format validation.
pub async fn fetch_catalog_icon(
    origin: &str,
    is_official: bool,
    r: &SnapshotResourceRef,
) -> Option<image::RgbaImage> {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    if !r.is_icon() {
        return None;
    }
    let _slot = SLOTS.acquire().await.ok()?;
    let bytes = fetch_catalog_asset(
        origin,
        is_official,
        r,
        r.size as usize,
        "image/png, image/webp",
    )
    .await
    .ok()?;
    package::validate_icon_bytes(&r.path, &bytes).ok()?;
    super::thumbnails::thumbnail_pixels(&bytes)
}

/// Load only a digest-bound image from the same delivery snapshot as the README.
pub async fn fetch_readme_image(
    origin: &str,
    official: bool,
    asset: &SnapshotResourceRef,
) -> Option<image::RgbaImage> {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    if !asset.is_icon() {
        return None;
    }
    let slot = SLOTS.acquire().await.ok()?;
    let path = asset.path.clone();
    let bytes = fetch_catalog_asset(
        origin, official, asset, asset.size as usize, "image/png, image/webp",
    ).await.ok()?;
    tokio::task::spawn_blocking(move || {
        let _slot = slot;
        package::validate_static_raster(&path, &bytes, 4096).ok()?;
        let image = image::load_from_memory(&bytes).ok()?;
        Some(if image.width().max(image.height()) > 1024 {
            image.thumbnail(1024, 1024).into_rgba8()
        } else {
            image.into_rgba8()
        })
    }).await.ok()?
}

/// Fetch README markdown for a catalog entry (either SHA-verified snapshot asset
/// or pinned GitHub commit raw markdown).
pub async fn fetch_catalog_readme(
    entry: &CatalogEntry,
    origin: &str,
    is_official: bool,
) -> Result<String, String> {
    if let Some(r) = &entry.delivery_readme {
        let bytes =
            fetch_catalog_asset(origin, is_official, r, MAX_README_BYTES, "text/plain").await?;
        return String::from_utf8(bytes).map_err(|_| "README is not valid UTF-8".to_owned());
    }
    let client = build_no_redirect_client(20, true)?;
    let raw_url = entry.pinned_readme_raw_url();
    approved_github_url(&raw_url)?;
    let (status, bytes) =
        fetch_bounded_bytes(&client, &raw_url, MAX_README_BYTES, "text/plain").await?;
    if status != 200 {
        return Err(format!("README unavailable (HTTP {status})"));
    }
    String::from_utf8(bytes).map_err(|_| "README is not valid UTF-8".to_owned())
}

async fn fetch_github_api_json(client: &Client, url: &str) -> Result<serde_json::Value, String> {
    approved_github_url(url)?;
    let resp = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|_| {
            "Cannot reach GitHub. Check your network connection and try again".to_owned()
        })?;
    let status = resp.status().as_u16();
    if matches!(status, 301 | 302 | 303 | 307 | 308) {
        return Err("GitHub repository moved. Enter its current repository URL".into());
    }
    if status == 429
        || (status == 403
            && resp
                .headers()
                .get("x-ratelimit-remaining")
                .and_then(|v| v.to_str().ok())
                == Some("0"))
    {
        return Err("GitHub API rate limit reached. Try again later".into());
    }
    if status == 404 {
        return Err("GitHub repository or release not found. Only accessible public repositories with a stable release are supported.".into());
    }
    if status == 401 || status == 403 {
        return Err("GitHub access denied. Private repositories and login are not supported".into());
    }
    if !resp.status().is_success() {
        return Err(format!("GitHub API request failed (HTTP {status})"));
    }
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    if bytes.len() > MAX_CATALOG_BYTES {
        return Err("GitHub metadata response exceeds size limit".into());
    }
    serde_json::from_slice(&bytes)
        .map_err(|_| "GitHub returned invalid release metadata (expected JSON object)".to_owned())
}

/// Safely unpack a staged `.ncpkg` in a temporary directory and inspect its
/// `netcatty.plugin.json` manifest & permissions WITHOUT installing or running code.
pub fn inspect_ncpkg_archive(
    path: &Path,
) -> Result<(ManifestInspection, String, u64, Option<String>), String> {
    let data = package::read_bounded(path, NCPKG_LIMIT_BYTES).map_err(|e| e.to_string())?;
    let size = data.len() as u64;
    let sha = hex_encode(&Sha256::digest(&data));
    let stage = tempfile::Builder::new()
        .prefix(".review-")
        .tempdir()
        .map_err(|e| e.to_string())?;
    // Validate full archive structure, paths, icons, engines, and contract schema
    package::unpack(
        std::io::Cursor::new(&data),
        stage.path(),
        &sha,
        package::Purpose::Admission,
    )
    .map_err(|e| e.to_string())?;
    let manifest_path = stage.path().join("netcatty.plugin.json");
    let raw_manifest = package::read_bounded(&manifest_path, 1024 * 1024)
        .map_err(|_| "Package is missing netcatty.plugin.json".to_owned())?;
    let manifest_val: serde_json::Value =
        serde_json::from_slice(&raw_manifest).map_err(|e| e.to_string())?;
    let inspection = inspect_manifest_value(&manifest_val);
    let readme = ["README.md", "readme.md"]
        .into_iter()
        .find_map(|name| {
            let p = stage.path().join(name);
            p.is_file()
                .then(|| package::read_bounded(&p, MAX_README_BYTES as u64).ok())
                .flatten()
                .and_then(|bytes| String::from_utf8(bytes).ok())
        });
    Ok((inspection, sha, size, readme))
}

mod repository;
pub(super) use repository::recheck_catalog_review;

/// Resolve the repository against the GPUI channel before trying GitHub latest.
/// Inspect the archive and permissions without installing or executing it.
pub async fn prepare_github_install_review(
    repository_input: &str,
    staging_dir: PathBuf,
    progress: Arc<AtomicU8>,
) -> Result<GitHubInstallPreview, String> {
    let origin = parse_plugin_github_repository(repository_input).map_err(str::to_owned)?;
    let repository = origin.trim_start_matches("https://github.com/").to_owned();
    let catalog = repository::resolve(&repository).await?;
    let (url, size, expected_sha, tag, commit, asset_name) = if let Some(entry) = &catalog {
        let artifact = entry.artifact.as_ref().ok_or("Missing marketplace package")?;
        (
            artifact.url.clone(),
            0,
            Some(artifact.sha256.clone()),
            format!("v{}", entry.version),
            Some(entry.commit.clone()),
            artifact.url.rsplit('/').next().unwrap_or_default().to_owned(),
        )
    } else {
        let (asset, commit) = repository::github_release(&origin, &repository).await?;
        let digest = asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).map(str::to_owned);
        (asset.download_url, asset.size, digest, asset.tag, commit, asset.name)
    };

    // Download staged archive via reqwest (32 MiB + ZIP + SHA-256)
    std::fs::create_dir_all(&staging_dir).map_err(|e| e.to_string())?;
    let token = uuid::Uuid::new_v4().to_string();
    let staged_path = staging_dir.join(format!("github-review-{token}.ncpkg"));
    let sha = download_package_file(
        url,
        staged_path.clone(),
        size,
        expected_sha,
        true,
        catalog.as_ref().map(|_| DISTRIBUTION_ORIGIN.to_owned()),
        progress,
    )
    .await?;

    // Inspect archive manifest & permissions on blocking pool (no execution)
    let inspect_path = staged_path.clone();
    let inspected = tokio::task::spawn_blocking(move || inspect_ncpkg_archive(&inspect_path))
        .await
        .map_err(|e| e.to_string())?;
    let (manifest, inspected_sha, inspected_size, readme) = match inspected {
        Ok(res) => res,
        Err(err) => {
            let _ = std::fs::remove_file(&staged_path);
            return Err(err);
        }
    };
    if inspected_sha != sha {
        let _ = std::fs::remove_file(&staged_path);
        return Err("Staged package digest mismatch during inspection".into());
    }

    if catalog.as_ref().is_some_and(|e| e.id != manifest.id || e.version != manifest.version) {
        let _ = std::fs::remove_file(&staged_path);
        return Err("Downloaded plugin does not match the marketplace listing".into());
    }
    Ok(GitHubInstallPreview {
        official_catalog: catalog.is_some(),
        token,
        repository,
        origin,
        tag,
        commit,
        asset_name,
        size: inspected_size,
        archive_sha256: sha,
        staged_path: staged_path.to_string_lossy().into_owned(),
        manifest,
        readme,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn catalog_icons_reject_foreign_paths_and_invalid_bytes() {
        let sha = "a".repeat(64);
        let mut r = SnapshotResourceRef {
            path: "https://example.com/i.png".into(),
            sha256: sha.clone(),
            size: 200,
        };
        assert!(fetch_catalog_icon(DISTRIBUTION_ORIGIN, true, &r)
            .await
            .is_none());
        r.path = format!("/assets/{sha}.png");
        assert!(fetch_catalog_icon("https://example.org", true, &r)
            .await
            .is_none());
        assert!(fetch_catalog_icon("http://localhost", false, &r)
            .await
            .is_none());
        for side in [128, 513] {
            let mut png = std::io::Cursor::new(Vec::new());
            image::RgbaImage::new(side, side)
                .write_to(&mut png, image::ImageFormat::Png)
                .unwrap();
            let bytes = png.into_inner();
            assert_eq!(
                package::validate_icon_bytes(&r.path, &bytes).is_ok(),
                side == 128
            );
            if side == 128 {
                assert_eq!(
                    super::super::thumbnails::thumbnail_pixels(&bytes)
                        .unwrap()
                        .dimensions(),
                    (72, 72)
                );
            }
            assert!(package::validate_icon_bytes("i.webp", &bytes).is_err());
        }
    }

    #[test]
    fn inspect_ncpkg_archive_extracts_theme_pack_manifest_without_installing() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/forest-theme-pack.ncpkg");
        let (inspection, sha, size, _readme) =
            inspect_ncpkg_archive(&fixture).expect("inspect forest theme pack");
        assert_eq!(inspection.id, "com.netcatty.forest-themes");
        assert_eq!(inspection.runtime, "theme");
        assert_eq!(sha.len(), 64);
        assert!(size > 0 && size <= NCPKG_LIMIT_BYTES);
    }

    #[tokio::test]
    async fn download_rejects_unapproved_origin_before_network() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("bad.ncpkg");
        let progress = Arc::new(AtomicU8::new(0));
        let err = download_package_file(
            "https://evil.example.com/pkg.ncpkg".into(),
            dest,
            1024,
            None,
            true,
            Some(DISTRIBUTION_ORIGIN.into()),
            progress,
        )
        .await
        .unwrap_err();
        assert!(err.contains("approved HTTPS"));
    }

    #[tokio::test]
    async fn download_rejects_oversized_32mib_package_before_network() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("huge.ncpkg");
        let progress = Arc::new(AtomicU8::new(0));
        let err = download_package_file(
            "https://plugins.netcatty.app/assets/huge.ncpkg".into(),
            dest,
            NCPKG_LIMIT_BYTES + 1,
            None,
            true,
            Some(DISTRIBUTION_ORIGIN.into()),
            progress,
        )
        .await
        .unwrap_err();
        assert!(err.contains("32 MiB"));
    }
}
