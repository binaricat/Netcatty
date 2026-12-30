//! Marketplace catalog validation, remote snapshot models, third-party origin
//! safety, search filtering, cross-source conflict detection, and update checking.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::permissions::{ManifestInspection, inspect_manifest_value};

pub const DISTRIBUTION_ORIGIN: &str = "https://plugins.netcatty.app";
pub const OFFICIAL_REGISTRY_URL: &str = "https://plugins.netcatty.app/v2/snapshot.json";
pub const OFFICIAL_RAW_CATALOG_URL: &str =
    "https://raw.githubusercontent.com/binaricat/netcatty-plugins/main/v2/catalog.json";
pub const OFFICIAL_SOURCE_ID: &str = "official";
pub const LOCAL_SOURCE_ID: &str = "local";
pub const GITHUB_SOURCE_ID: &str = "github";
pub const MAX_CATALOG_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_README_BYTES: usize = 256 * 1024;
pub const OFFICIAL_CATALOG_JSON: &str = include_str!("../../assets/plugin-catalog.json");

const CATALOG_FIELDS: &[&str] = &[
    "id",
    "version",
    "name",
    "description",
    "author",
    "repository",
    "commit",
    "license",
    "readme",
    "manifest",
    "artifact",
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSource {
    pub name: String,
    #[serde(default)]
    pub origin: String,
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
}

fn enabled_by_default() -> bool {
    true
}

impl PluginSource {
    pub fn from_url(url: &str) -> Self {
        let origin = url.trim().trim_end_matches('/').to_owned();
        Self {
            name: host_label(&origin).unwrap_or_else(|| origin.clone()),
            origin,
            enabled: true,
        }
    }

    pub fn source_id(&self) -> String {
        let norm = canonical_third_party_origin(&self.origin)
            .unwrap_or_else(|_| self.origin.trim().trim_end_matches('/').to_ascii_lowercase());
        format!("third-party:{norm}")
    }

    /// `{name} — {hostname}` as shown in the third-party source selector.
    pub fn selector_label(&self) -> String {
        match host_label(&self.origin) {
            Some(host) => format!("{} — {host}", self.name),
            None => self.name.clone(),
        }
    }
}

pub fn host_label(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let host = rest.split(['/', '?', '#']).next()?.trim();
    let host = host.split('@').next_back()?.trim();
    (!host.is_empty()).then(|| host.trim_end_matches('.').to_owned())
}

/// Strictly validate a third-party marketplace HTTPS origin (no credentials,
/// no custom port, no query/fragment/path, no localhost or private IP literal).
pub fn canonical_third_party_origin(input: &str) -> Result<String, String> {
    let trimmed = input.trim().trim_end_matches('/');
    if trimmed.is_empty()
        || trimmed
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace() || matches!(ch, '\\' | '%' | '?' | '#'))
    {
        return Err("Enter a valid public HTTPS origin (e.g. https://plugins.example.com).".into());
    }
    let parsed = url::Url::parse(trimmed)
        .map_err(|_| "Enter a valid public HTTPS origin (e.g. https://plugins.example.com).".to_owned())?;
    if parsed.scheme() != "https" {
        return Err("Third-party plugin sources must use HTTPS.".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() || parsed.port().is_some() {
        return Err("Third-party source origins cannot contain credentials or custom ports.".into());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("Third-party source origins cannot contain query strings or fragments.".into());
    }
    if parsed.path() != "/" && !parsed.path().is_empty() {
        return Err("Use the source origin only (https://host), without a sub-path.".into());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "Third-party source must have a valid hostname.".to_owned())?;
    let host_lower = host.trim_end_matches('.').to_ascii_lowercase();
    if host_lower.is_empty()
        || host_lower == "localhost"
        || host_lower.ends_with(".localhost")
        || host_lower.ends_with(".local")
        || host_lower.ends_with(".internal")
    {
        return Err("Third-party source hostname must be a public domain.".into());
    }
    if let Ok(ip) = host_lower.trim_matches(|c| c == '[' || c == ']').parse::<IpAddr>() {
        if !is_public_ip(ip) {
            return Err("Third-party source cannot target a private or loopback IP address.".into());
        }
    }
    if host_lower == "plugins.netcatty.app" {
        return Err("The official Netcatty marketplace is already built in.".into());
    }
    Ok(format!("https://{host_lower}"))
}

/// Public IPv4 check matching Electron `electron/plugins/sourceFetch.cjs` SSRF blocklist.
pub fn is_public_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    let blocked = o[0] == 0 // 0.0.0.0/8
        || o[0] == 10 // 10.0.0.0/8
        || (o[0] == 100 && (o[1] & 0b1100_0000) == 64) // 100.64.0.0/10
        || o[0] == 127 // 127.0.0.0/8
        || (o[0] == 169 && o[1] == 254) // 169.254.0.0/16
        || (o[0] == 172 && (16..=31).contains(&o[1])) // 172.16.0.0/12
        || (o[0] == 192 && o[1] == 0 && (o[2] == 0 || o[2] == 2)) // 192.0.0.0/24, 192.0.2.0/24
        || (o[0] == 192 && o[1] == 168) // 192.168.0.0/16
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19)) // 198.18.0.0/15
        || (o[0] == 198 && o[1] == 51 && o[2] == 100) // 198.51.100.0/24
        || (o[0] == 203 && o[1] == 0 && o[2] == 113) // 203.0.113.0/24
        || o[0] >= 224; // 224.0.0.0/4 & 240.0.0.0/4
    !blocked
}

pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_ipv4(v4),
        IpAddr::V6(v6) => is_public_ipv6(v6),
    }
}

fn is_public_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_ipv4(v4);
    }
    let seg = ip.segments();
    !ip.is_loopback()
        && !ip.is_unspecified()
        && !ip.is_multicast()
        && (seg[0] & 0xfe00) != 0xfc00 // fc00::/7 ULA
        && (seg[0] & 0xffc0) != 0xfe80 // fe80::/10 link-local
        && !(seg[0] == 0x2001 && seg[1] == 0x0db8) // 2001:db8::/32 docs
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogArtifact {
    pub url: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogEntry {
    pub id: String,
    pub version: String,
    pub name: String,
    pub description: String,
    pub author: String,
    pub repository: String,
    pub commit: String,
    pub license: String,
    pub readme: String,
    pub artifact: Option<CatalogArtifact>,
    pub manifest: Value,
    manifest_digest: String,
    pub delivery_readme: Option<SnapshotResourceRef>,
    pub readme_images: Vec<SnapshotResourceRef>,
    pub delivery_icons: [Option<SnapshotResourceRef>; 2],
}

/// Compare the parsed package manifest with its catalog metadata, ignoring
/// whitespace and the order of object keys. Retain only a digest in the UI.
pub fn manifest_digest(manifest: &Value) -> String {
    let mut canonical = manifest.clone();
    canonical.sort_all_objects();
    format!("{:x}", Sha256::digest(canonical.to_string()))
}

impl CatalogEntry {
    /// Same maintenance authority as Electron sourceIdentity.cjs. Publication
    /// in the official market alone does not identify a first-party author.
    pub fn officially_maintained(&self, source_id: &str, origin: &str) -> bool {
        source_id == OFFICIAL_SOURCE_ID
            && origin == DISTRIBUTION_ORIGIN
            && repository_ok(&self.repository)
            && self
                .repository
                .split_once('/')
                .is_some_and(|(owner, _)| owner.eq_ignore_ascii_case("binaricat"))
            && (self.id.starts_with("com.binaricat.") || self.id.starts_with("com.netcatty."))
            && self.manifest["publisher"].as_str().is_some_and(|name| {
                name.eq_ignore_ascii_case("netcatty") || name.eq_ignore_ascii_case("binaricat")
            })
    }

    pub fn matches_package(&self, id: &str, version: &str, archive: &str, manifest: &str) -> bool {
        self.id == id
            && self.version == version
            && self.manifest_digest == manifest
            && self.artifact.as_ref().is_some_and(|a| a.sha256 == archive)
    }

    pub fn source_example(&self) -> bool {
        self.artifact.is_none()
    }

    pub fn tree_url(&self) -> String {
        format!(
            "https://github.com/{}/tree/{}",
            self.repository,
            &self.commit[..self.commit.len().min(12)]
        )
    }

    pub fn pinned_readme_raw_url(&self) -> String {
        format!(
            "https://raw.githubusercontent.com/{}/{}/{}",
            self.repository, self.commit, self.readme
        )
    }

    pub fn inspect_manifest(&self) -> ManifestInspection {
        inspect_manifest_value(&self.manifest)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotResourceRef {
    pub path: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotPointer {
    pub schema_version: u64,
    pub registry_commit: String,
    pub snapshot_id: String,
    pub catalog: SnapshotResourceRef,
    pub index: SnapshotResourceRef,
    pub delivery: SnapshotResourceRef,
}

pub fn validate_snapshot_pointer(body: &str) -> Result<SnapshotPointer, String> {
    if body.len() > 16 * 1024 {
        return Err("Invalid static snapshot pointer".into());
    }
    let pointer: SnapshotPointer =
        serde_json::from_str(body).map_err(|_| "Invalid static snapshot pointer".to_owned())?;
    if pointer.schema_version != 1
        || !is_hex_len(&pointer.registry_commit, 40)
        || !is_hex_len(&pointer.snapshot_id, 64)
        || pointer.snapshot_id != pointer.delivery.sha256
    {
        return Err("Invalid static snapshot pointer".into());
    }
    for (name, r) in [
        ("catalog", &pointer.catalog),
        ("index", &pointer.index),
        ("delivery", &pointer.delivery),
    ] {
        let expected = format!("/snapshots/{}/{name}.json", pointer.snapshot_id);
        if r.path != expected
            || !is_hex_len(&r.sha256, 64)
            || r.size as usize > MAX_CATALOG_BYTES
        {
            return Err("Invalid static snapshot resource reference".into());
        }
    }
    Ok(pointer)
}

impl SnapshotResourceRef {
    pub fn is_icon(&self) -> bool {
        (1..=256 * 1024).contains(&self.size)
            && is_hex_len(&self.sha256, 64)
            && ["png", "webp"]
                .iter()
                .any(|ext| self.path == format!("/assets/{}.{ext}", self.sha256))
    }
}

/// Delivery metadata must describe this exact catalog and release. Unverified
/// assets are not displayed, even if a different release reused the plugin ID.
pub fn bind_catalog_assets(
    entries: &mut [CatalogEntry],
    body: &str,
    catalog_hash: &str,
) -> Result<(), String> {
    let invalid = || "Invalid static delivery".to_owned();
    if body.len() > MAX_CATALOG_BYTES {
        return Err(invalid());
    }
    let delivery: Value = serde_json::from_str(body).map_err(|_| invalid())?;
    if delivery["catalogSha256"] != catalog_hash {
        return Err(invalid());
    }
    let mut resources = BTreeMap::new();
    for item in delivery["plugins"].as_array().ok_or_else(invalid)? {
        let id = item["id"].as_str().ok_or_else(invalid)?;
        if resources.insert(id, item).is_some() {
            return Err(invalid());
        }
    }
    if entries.len() != resources.len()
        || !entries.iter().all(|entry| {
            resources.get(entry.id.as_str()).is_some_and(|item| {
                item["version"] == entry.version
                    && item["commit"] == entry.commit
                    && item["repository"] == entry.repository
            })
        })
    {
        return Err(invalid());
    }
    for entry in entries {
        let item = resources[entry.id.as_str()];
        let resource =
            |key: &str| serde_json::from_value::<SnapshotResourceRef>(item[key].clone()).ok();
        entry.delivery_readme = resource("readme").filter(|r| {
            r.path == format!("/assets/{}.md", r.sha256)
                && is_hex_len(&r.sha256, 64)
                && r.size <= MAX_README_BYTES as u64
        });
        // A raw repository README must never inherit an unrelated image list.
        entry.readme_images = item["readmeImages"]
            .as_array()
            .filter(|images| entry.delivery_readme.is_some() && images.len() <= 8)
            .and_then(|images| {
                let mut paths = BTreeSet::new();
                images.iter().map(|asset| {
                    let r = serde_json::from_value::<SnapshotResourceRef>(asset.clone()).ok()?;
                    (r.is_icon() && paths.insert(r.path.clone())).then_some(r)
                }).collect::<Option<Vec<_>>>()
            })
            .unwrap_or_default();
        entry.delivery_icons =
            ["iconLight", "iconDark"].map(|key| resource(key).filter(SnapshotResourceRef::is_icon));
    }
    Ok(())
}

pub fn validate_catalog(body: &str, origin: &str) -> Result<Vec<CatalogEntry>, String> {
    if body.len() > MAX_CATALOG_BYTES {
        return Err("Invalid plugin catalog".into());
    }
    let value: Value =
        serde_json::from_str(body).map_err(|_| "Invalid plugin catalog".to_owned())?;
    let entries = value
        .as_array()
        .ok_or_else(|| "Invalid plugin catalog".to_owned())?;
    if entries.len() > 1000 {
        return Err("Invalid plugin catalog".into());
    }
    let mut ids = BTreeSet::new();
    let mut out = Vec::new();
    for entry in entries {
        let object = entry
            .as_object()
            .ok_or_else(|| "Invalid or unpinned plugin catalog entry".to_owned())?;
        if object
            .keys()
            .any(|key| !CATALOG_FIELDS.contains(&key.as_str()))
        {
            return Err("Invalid or unpinned plugin catalog entry".into());
        }
        let text = |key: &str| -> Result<String, String> {
            let value = object
                .get(key)
                .and_then(|value| value.as_str())
                .ok_or_else(|| "Invalid or unpinned plugin catalog entry".to_owned())?;
            if value.is_empty() || value.len() > 4096 {
                return Err("Invalid or unpinned plugin catalog entry".into());
            }
            Ok(value.to_owned())
        };
        let id = text("id")?;
        if !catalog_id_ok(&id) || !ids.insert(id.clone()) {
            return Err("Invalid or unpinned plugin catalog entry".into());
        }
        let repository = text("repository")?;
        if !repository_ok(&repository) {
            return Err("Invalid or unpinned plugin catalog entry".into());
        }
        let commit = text("commit")?;
        if !is_hex_len(&commit, 40) {
            return Err("Invalid or unpinned plugin catalog entry".into());
        }
        let readme = text("readme")?;
        if !readme.ends_with(".md") || path_escapes(&readme) || path_escapes(&repository) {
            return Err("Invalid or unpinned README path".into());
        }
        let manifest_val = object
            .get("manifest")
            .cloned()
            .ok_or_else(|| "Catalog manifest is invalid".to_owned())?;
        let manifest = manifest_val
            .as_object()
            .ok_or_else(|| "Catalog manifest is invalid".to_owned())?;
        if manifest.get("id").and_then(|value| value.as_str()) != Some(id.as_str()) {
            return Err("Catalog manifest is invalid".into());
        }
        let artifact = if let Some(asset) = object.get("artifact") {
            if asset.is_null() {
                None
            } else {
                let asset = asset
                    .as_object()
                    .filter(|asset| asset.keys().all(|key| key == "url" || key == "sha256"))
                    .ok_or_else(|| "Invalid catalog artifact metadata".to_owned())?;
                let url = asset
                    .get("url")
                    .and_then(|value| value.as_str())
                    .ok_or_else(|| "Invalid catalog artifact metadata".to_owned())?;
                let sha256 = asset
                    .get("sha256")
                    .and_then(|value| value.as_str())
                    .ok_or_else(|| "Invalid catalog artifact metadata".to_owned())?;
                assert_download_url(url, origin)
                    .or_else(|_| assert_release_asset_url(url, &repository))?;
                if !is_hex_len(sha256, 64) {
                    return Err("Catalog artifact requires SHA-256".into());
                }
                Some(CatalogArtifact {
                    url: url.to_owned(),
                    sha256: sha256.to_ascii_lowercase(),
                })
            }
        } else {
            None
        };
        out.push(CatalogEntry {
            delivery_readme: None,
            readme_images: Vec::new(),
            delivery_icons: [None, None],
            id,
            version: text("version")?,
            name: text("name")?,
            description: text("description")?,
            author: text("author")?,
            repository,
            commit,
            license: text("license")?,
            readme,
            artifact,
            manifest_digest: manifest_digest(&manifest_val),
            manifest: manifest_val,
        });
    }
    Ok(out)
}

pub fn official_catalog() -> Result<Vec<CatalogEntry>, String> {
    validate_catalog(OFFICIAL_CATALOG_JSON, DISTRIBUTION_ORIGIN)
}

/// Case-insensitive filter across name, author, and description matching Electron `filterPluginCatalog`.
pub fn filter_catalog<'a>(entries: &'a [CatalogEntry], query: &str) -> Vec<&'a CatalogEntry> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return entries.iter().collect();
    }
    entries
        .iter()
        .filter(|entry| {
            format!("{} {} {}", entry.name, entry.author, entry.description)
                .to_lowercase()
                .contains(&needle)
        })
        .collect()
}

pub fn assert_download_url(value: &str, origin: &str) -> Result<(), String> {
    if value
        .chars()
        .any(|ch| ch.is_control() || ch.is_whitespace() || matches!(ch, '\\' | '%' | '?' | '#'))
    {
        return Err(
            "Catalog download URL is not an approved HTTPS static distribution source".into(),
        );
    }
    let rest = value.strip_prefix("https://").ok_or_else(|| {
        "Catalog download URL is not an approved HTTPS static distribution source".to_owned()
    })?;
    let (host, path) = rest.split_once('/').ok_or_else(|| {
        "Catalog download URL is not an approved HTTPS static distribution source".to_owned()
    })?;
    if host.contains('@')
        || host.contains(':')
        || path.split('/').any(|part| part == "." || part == "..")
    {
        return Err(
            "Catalog download URL is not an approved HTTPS static distribution source".into(),
        );
    }
    let origin_host = origin.trim_start_matches("https://").trim_end_matches('/');
    if !host.eq_ignore_ascii_case(origin_host) {
        return Err(
            "Catalog download URL is not an approved HTTPS static distribution source".into(),
        );
    }
    Ok(())
}

pub fn assert_release_asset_url(value: &str, repository: &str) -> Result<(), String> {
    let prefix = format!("https://github.com/{repository}/releases/download/");
    let rest = value.strip_prefix(&prefix).unwrap_or_default();
    if !rest.is_empty()
        && !path_escapes(rest)
        && !value
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace() || matches!(ch, '\\' | '%' | '?' | '#'))
    {
        Ok(())
    } else {
        Err("Catalog download URL is not an approved HTTPS static distribution source".into())
    }
}

fn catalog_id_ok(id: &str) -> bool {
    let mut chars = id.chars();
    matches!(chars.next(), Some(ch) if ch.is_ascii_lowercase() || ch.is_ascii_digit())
        && chars
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '.' || ch == '-')
        && id.len() > 1
}

fn repository_ok(repository: &str) -> bool {
    let mut parts = repository.split('/');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(owner), Some(repo), None) => github_name(owner) && github_name(repo),
        _ => false,
    }
}

fn github_name(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '-'))
}

pub(super) fn path_escapes(value: &str) -> bool {
    value.is_empty()
        || value
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
        || value
            .chars()
            .any(|ch| matches!(ch, '\\' | '%' | '?' | '#' | '\0'))
}

fn is_hex_len(value: &str, expected: usize) -> bool {
    value.len() == expected && value.chars().all(|ch| ch.is_ascii_hexdigit())
}

#[derive(Clone, Debug)]
pub struct CatalogBrowser {
    entries: Vec<CatalogEntry>,
    selected: Option<String>,
    scroll_top: f32,
    saved_scroll: f32,
    installed: BTreeSet<String>,
}

impl CatalogBrowser {
    pub fn new(entries: Vec<CatalogEntry>) -> Self {
        Self {
            entries,
            selected: None,
            scroll_top: 0.0,
            saved_scroll: 0.0,
            installed: BTreeSet::new(),
        }
    }

    pub fn entries(&self) -> &[CatalogEntry] {
        &self.entries
    }

    pub fn selected(&self) -> Option<&CatalogEntry> {
        let id = self.selected.as_deref()?;
        self.entries.iter().find(|entry| entry.id == id)
    }

    pub fn installed(&self, id: &str) -> bool {
        self.installed.contains(id)
    }

    pub fn mark_installed(&mut self, id: impl Into<String>) {
        self.installed.insert(id.into());
    }

    pub fn set_scroll(&mut self, top: f32) {
        self.scroll_top = top;
    }

    pub fn scroll_top(&self) -> f32 {
        self.scroll_top
    }

    /// Opening a card leaves the list, remembers its scroll, and shows that plugin.
    pub fn open(&mut self, id: &str) -> bool {
        if !self.entries.iter().any(|entry| entry.id == id) {
            return false;
        }
        self.saved_scroll = self.scroll_top;
        self.scroll_top = 0.0;
        self.selected = Some(id.to_owned());
        true
    }

    /// Back restores the list scroll and the card that was open.
    pub fn back(&mut self) -> Option<String> {
        let id = self.selected.take()?;
        self.scroll_top = self.saved_scroll;
        Some(id)
    }
}
