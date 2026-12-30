//! One active generation per plugin. Publication is an atomic metadata replacement.
//! All processes use the same lock; previous immutable versions remain available.
use super::package::{invalid, read_bounded, unpack, Purpose, ARCHIVE_LIMIT};
use crate::types::{PluginManifestSummary, TransportError};
use netcatty_domain::plugin_market::{
    assert_download_url, assert_release_asset_url, CatalogEntry, InstalledPluginSource,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
};
use tempfile::{Builder, NamedTempFile};

// Validate and extract the same immutable snapshot, even if the source is
// replaced concurrently. Never retain a package-sized Vec for a catalog scan.
fn snapshot(path: &Path, mut dest: fs::File) -> Result<(String, fs::File), TransportError> {
    let file = fs::File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > ARCHIVE_LIMIT {
        return Err(invalid("Invalid plugin archive size"));
    }
    let mut reader = file.take(ARCHIVE_LIMIT + 1);
    let mut hash = Sha256::new();
    let mut block = [0u8; 32768];
    let mut total = 0;
    loop {
        let n = reader.read(&mut block)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > ARCHIVE_LIMIT {
            return Err(invalid("Plugin archive exceeds size limit"));
        }
        hash.update(&block[..n]);
        dest.write_all(&block[..n])?;
    }
    dest.rewind()?;
    Ok((format!("{:x}", hash.finalize()), dest))
}

#[derive(Debug, Serialize, Deserialize)]
struct State {
    active: String,
    versions: BTreeMap<String, String>,
    enabled: bool,
    #[serde(default = "InstalledPluginSource::local")]
    source: InstalledPluginSource,
}

pub(super) enum Install {
    Import,
    Local,
    GitHub {
        origin: String,
        archive_sha256: String,
    },
    Catalog {
        source: InstalledPluginSource,
        entry: Box<CatalogEntry>,
    },
}

impl Install {
    fn verify(
        &self,
        manifest: &PluginManifestSummary,
        digest: &str,
    ) -> Result<InstalledPluginSource, TransportError> {
        match self {
            Self::Import | Self::Local => Ok(InstalledPluginSource::local()),
            Self::GitHub {
                origin,
                archive_sha256,
            } => {
                if archive_sha256 != digest {
                    return Err(invalid("Plugin package changed after GitHub review"));
                }
                Ok(InstalledPluginSource::github(origin))
            }
            Self::Catalog { source, entry } => {
                let fingerprint = manifest
                    .extras
                    .get("manifestSha256")
                    .and_then(|v| v.as_str());
                let authorized_asset = entry
                    .artifact
                    .as_ref()
                    .zip(source.origin.as_deref())
                    .is_some_and(|(artifact, origin)| {
                        assert_download_url(&artifact.url, origin)
                            .or_else(|_| assert_release_asset_url(&artifact.url, &entry.repository))
                            .is_ok()
                    });
                if source.catalog_id().is_none()
                    || !authorized_asset
                    || !entry.matches_package(
                        &manifest.id,
                        &manifest.version,
                        digest,
                        fingerprint.unwrap_or_default(),
                    )
                {
                    return Err(invalid(
                        "Plugin package does not match the selected catalog entry",
                    ));
                }
                Ok(source.clone())
            }
        }
    }
}

pub(super) struct Store<'a> {
    root: &'a Path,
    _lock: fs::File,
}
impl<'a> Store<'a> {
    pub fn open(root: &'a Path) -> Result<Self, TransportError> {
        fs::create_dir_all(root)?;
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("store.lock"))?;
        lock.lock()?;
        let store = Self { root, _lock: lock };
        store.import_old_installations()?;
        Ok(store)
    }
    fn import_old_installations(&self) -> Result<(), TransportError> {
        let old = self.root.join("installed");
        if !old.is_dir() {
            return Ok(());
        }
        for item in fs::read_dir(old)? {
            let item = item?;
            if !item.file_type()?.is_dir() {
                continue;
            }
            if let Err(error) = self.import_old_package(&item.path()) {
                tracing::warn!(%error,"Keeping an unreadable previous plugin installation");
            }
        }
        Ok(())
    }

    fn import_old_package(&self, old: &Path) -> Result<(), TransportError> {
        let name = old
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| invalid("Invalid old plugin folder"))?;
        let manifest: PluginManifestSummary =
            serde_json::from_slice(&read_bounded(&old.join("manifest.json"), 1024 * 1024)?)
                .map_err(invalid)?;
        if name != manifest.id {
            return Err(invalid("Old plugin folder does not match its manifest"));
        }
        if self.state(name)?.is_none() {
            let temp = NamedTempFile::new_in(self.root)?;
            let mut archive = zip::ZipWriter::new(temp.reopen()?);
            let mut dirs = vec![old.to_path_buf()];
            let mut count = 0;
            let mut total = 0u64;
            while let Some(dir) = dirs.pop() {
                for item in fs::read_dir(dir)? {
                    let item = item?;
                    count += 1;
                    if count > 5000 {
                        return Err(invalid("Old plugin exceeds entry limit"));
                    }
                    let path = item.path();
                    let kind = item.file_type()?;
                    if kind.is_dir() {
                        dirs.push(path);
                        continue;
                    }
                    if !kind.is_file() {
                        return Err(invalid("Unsupported file in old plugin"));
                    }
                    let data = read_bounded(&path, 50 * 1024 * 1024)?;
                    total += data.len() as u64;
                    if total > 250 * 1024 * 1024 {
                        return Err(invalid("Old plugin exceeds size limit"));
                    }
                    let relative = path.strip_prefix(old).map_err(invalid)?;
                    archive
                        .start_file_from_path(relative, zip::write::SimpleFileOptions::default())
                        .map_err(invalid)?;
                    archive.write_all(&data)?;
                }
            }
            archive.finish().map_err(invalid)?;
            self.install(temp.path(), &Install::Import)?;
        }
        // Keep the previous extraction intact until its replacement is committed.
        fs::rename(old, self.folder(name)?.join("previous-installation"))?;
        Ok(())
    }

    fn folder(&self, id: &str) -> Result<PathBuf, TransportError> {
        super::validate_plugin_id(id)?;
        Ok(self.root.join("packages-v1").join(id))
    }
    fn state(&self, id: &str) -> Result<Option<State>, TransportError> {
        let path = self.folder(id)?.join("state.json");
        match fs::read(path) {
            Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes).map_err(invalid)?)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    /// The caller already verified the theme in this immutable archive. Only the
    /// enabled generation can change between the catalog read and the selection commit.
    pub(super) fn active_generation(
        &self,
        id: &str,
        version: &str,
        digest: &str,
    ) -> Result<bool, TransportError> {
        Ok(self.state(id)?.is_some_and(|state| {
            state.enabled
                && state.active == version
                && state.versions.get(version).is_some_and(|d| d == digest)
        }))
    }

    fn verified(&self, id: &str, digest: &str) -> Result<fs::File, TransportError> {
        let source = self.version_dir(id, digest)?.join("source.ncpkg");
        let (actual, archive) = snapshot(&source, tempfile::tempfile_in(self.root)?)?;
        if actual != digest {
            return Err(invalid("Installed plugin archive changed on disk"));
        }
        Ok(archive)
    }

    pub(super) fn enabled_archive(
        &self,
        id: &str,
    ) -> Result<Option<(String, fs::File, InstalledPluginSource)>, TransportError> {
        let Some(state) = self.state(id)? else {
            return Ok(None);
        };
        if !state.enabled {
            return Ok(None);
        }
        let digest = state
            .versions
            .get(&state.active)
            .ok_or_else(|| invalid("Missing active plugin version"))?
            .clone();
        let bytes = self.verified(id, &digest)?;
        Ok(Some((digest, bytes, state.source)))
    }

    fn save(&self, id: &str, state: &State) -> Result<(), TransportError> {
        let dir = self.folder(id)?;
        let mut f = NamedTempFile::new_in(&dir)?;
        serde_json::to_writer(&mut f, state).map_err(invalid)?;
        f.as_file().sync_all()?;
        f.persist(dir.join("state.json")).map_err(|e| e.error)?;
        Ok(())
    }
    fn version_dir(&self, id: &str, digest: &str) -> Result<PathBuf, TransportError> {
        if digest.len() != 64 || !digest.bytes().all(|v| v.is_ascii_hexdigit()) {
            return Err(invalid("Invalid plugin digest"));
        }
        Ok(self.folder(id)?.join("versions").join(digest))
    }
    fn read_version(
        &self,
        id: &str,
        state: &State,
        purpose: Purpose,
        inspect: &mut dyn FnMut(&PluginManifestSummary, &Path),
    ) -> Result<(PluginManifestSummary, String), TransportError> {
        let digest = state
            .versions
            .get(&state.active)
            .ok_or_else(|| invalid("Missing active plugin version"))?;
        let archive = self.verified(id, digest)?;
        // Revalidate the original bytes. An edited extraction must never supply theme values.
        let stage = Builder::new().prefix(".inspect-").tempdir_in(self.root)?;
        let mut summary = unpack(archive, stage.path(), digest, purpose)?;
        if summary.id != id || summary.version != state.active {
            return Err(invalid("Active plugin identity mismatch"));
        }
        // Package fields cannot set or inherit the origin of a prior install.
        summary
            .extras
            .insert("installSource".into(), serde_json::json!(&state.source));
        summary.enabled = state.enabled;
        inspect(&summary, stage.path());
        Ok((summary, digest.clone()))
    }
    pub fn list(&self) -> Result<Vec<(PluginManifestSummary, String)>, TransportError> {
        self.list_inspecting(|_, _| {})
    }

    pub(super) fn list_inspecting(
        &self,
        mut inspect: impl FnMut(&PluginManifestSummary, &Path),
    ) -> Result<Vec<(PluginManifestSummary, String)>, TransportError> {
        let dir = self.root.join("packages-v1");
        if !dir.is_dir() {
            return Ok(vec![]);
        }
        let mut entries = Vec::new();
        for e in fs::read_dir(dir)? {
            let e = e?;
            if !e.file_type()?.is_dir() {
                continue;
            }
            let id = e.file_name();
            let id = id
                .to_str()
                .ok_or_else(|| invalid("Invalid plugin folder"))?;
            if let Some(state) = self.state(id)? {
                entries.push(self.read_version(
                    id,
                    &state,
                    Purpose::InstalledMetadata,
                    &mut inspect,
                )?);
            }
        }
        entries.sort_by(|a, b| a.0.id.cmp(&b.0.id));
        Ok(entries)
    }
    pub fn install(
        &self,
        path: &Path,
        install: &Install,
    ) -> Result<(PluginManifestSummary, String), TransportError> {
        let stage = Builder::new().prefix(".install-").tempdir_in(self.root)?;
        let target = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(stage.path().join("source.ncpkg"))?;
        let (digest, archive) = snapshot(path, target)?;
        archive.sync_all()?;
        let assets = stage.path().join("assets");
        fs::create_dir(&assets)?;
        let mut manifest = unpack(archive, &assets, &digest, Purpose::Admission)?;
        if !matches!(install, Install::Import) && !assets.join("netcatty.plugin.json").is_file() {
            return Err(invalid(
                "The selected package is missing netcatty.plugin.json",
            ));
        }
        // Check the actual staged bytes before publishing a version. Validating
        // only the downloaded path leaves it possible to install a different ID.
        let source = install.verify(&manifest, &digest)?;
        let mut state = if let Some(state) = self.state(&manifest.id)? {
            state
        } else {
            let private = self.root.join("data").join(&manifest.id);
            let retained = if private.try_exists()? {
                let file = private.join(".retained-source.json");
                if file.try_exists()? {
                    serde_json::from_slice(&read_bounded(&file, 16 * 1024)?).map_err(invalid)?
                } else {
                    InstalledPluginSource::local()
                }
            } else {
                source.clone()
            };
            State {
                active: manifest.version.clone(),
                versions: BTreeMap::new(),
                enabled: manifest.enabled,
                source: retained,
            }
        };
        if state.source.id != source.id
            || state.source.kind != source.kind
            || state.source.origin != source.origin
        {
            return Err(invalid("Plugin data belongs to another source. Uninstall from that source and clear its private data before switching."));
        }
        state.source = source;
        manifest
            .extras
            .insert("installSource".into(), serde_json::json!(&state.source));
        if state
            .versions
            .get(&manifest.version)
            .is_some_and(|prev| prev != &digest)
        {
            return Err(invalid(format!(
                "Plugin {}@{} already exists with different contents",
                manifest.id, manifest.version
            )));
        }
        let dest = self.version_dir(&manifest.id, &digest)?;
        if dest.exists() {
            self.verified(&manifest.id, &digest)?;
        } else {
            fs::create_dir_all(dest.parent().unwrap())?;
            fs::rename(stage.path(), &dest)?;
        }
        state.active = manifest.version.clone();
        state
            .versions
            .insert(manifest.version.clone(), digest.clone());
        self.save(&manifest.id, &state)?;
        manifest.enabled = state.enabled;
        Ok((manifest, digest))
    }
    pub fn enable(
        &self,
        id: &str,
        enabled: bool,
    ) -> Result<(PluginManifestSummary, String), TransportError> {
        let mut state = self
            .state(id)?
            .ok_or_else(|| invalid(format!("Plugin {id} is not installed")))?;
        state.enabled = enabled;
        let purpose = if enabled {
            Purpose::Admission
        } else {
            Purpose::InstalledMetadata
        };
        let version = self.read_version(id, &state, purpose, &mut |_, _| {})?;
        if enabled && !runtime_enableable(&version.0) {
            return Err(TransportError::Unsupported(format!(
                "Plugin {id} needs a runtime that is not available yet; it stays disabled"
            )));
        }
        self.save(id, &state)?;
        Ok(version)
    }
    pub fn uninstall(&self, id: &str, clear_private: bool) -> Result<(), TransportError> {
        let dir = self.folder(id)?;
        let tombstone = Builder::new().prefix(".uninstall-").tempdir_in(self.root)?;
        let package = tombstone.path().join("removed");
        let removed = dir.exists();
        let state = self.state(id)?;
        if let Some(state) = state.as_ref().filter(|_| !clear_private) {
            // Keep the source reservation with the data that survives removal.
            // Publishing this before removing the package also covers a crash.
            let private = self.root.join("data").join(id);
            fs::create_dir_all(&private)?;
            let mut tmp = NamedTempFile::new_in(&private)?;
            serde_json::to_writer(&mut tmp, &state.source).map_err(invalid)?;
            tmp.as_file().sync_all()?;
            tmp.persist(private.join(".retained-source.json"))
                .map_err(|e| e.error)?;
        }
        if removed {
            fs::rename(&dir, &package)?;
        }
        if clear_private {
            let private = self.root.join("data").join(id);
            let audit = self.root.join("audit").join(format!("{id}.json"));
            let staged_audit = tombstone.path().join("audit.json");
            let result = (|| -> std::io::Result<()> {
                if audit.try_exists()? {
                    fs::rename(&audit, &staged_audit)?;
                }
                if private.try_exists()? {
                    fs::rename(&private, tombstone.path().join("private"))?;
                }
                if let Some(state) = &state {
                    super::permission_db::clear(self.root, id, &state.source).map_err(std::io::Error::other)?;
                }
                Ok(())
            })();
            if let Err(e) = result {
                if tombstone.path().join("private").exists() {
                    fs::rename(tombstone.path().join("private"), private)?;
                }
                if removed {
                    fs::rename(package, dir)?;
                }
                if staged_audit.exists() {
                    fs::rename(staged_audit, audit)?;
                }
                return Err(e.into());
            }
        }
        Ok(())
    }
}

/// Browser plugins run only in the host-drawn isolate, so enabling them is limited to the
/// features that isolate serves. Features outside this set keep the package disabled.
pub(super) const HOST_DRAWN_BROWSER_FEATURES: &[&str] = &[
    "views.host-drawn",
    "views.host-drawn.v2",
    "views.vault-pages",
    "views.terminal-sidebar",
    "views.badges",
    "views.viewport",
    "views.visibility",
    "metadata.brand-icon",
    "vault.host-actions",
    "vault.host-exec",
    "vault.host-probe",
    "vault.host-sftp",
    "vault.port-forwarding",
    "vault.snippets",
    "terminal.session-control",
    "terminal.selection-sharing",
    "terminal.input-drafts",
    "workspace.tabs",
    "host.interactions",
    "commands.interactive",
    "network.byte-streams",
    "network.credential-lease",
    "network.host-byte-streams",
    "ai.model-invocation",
    "ai.agent-sessions",
    "ai.sidebar-tools",
    "context.selected-read",
    "filesystem.directory-enumeration",
];

fn runtime_enableable(summary: &PluginManifestSummary) -> bool {
    match summary
        .extras
        .get("runtime")
        .and_then(serde_json::Value::as_str)
    {
        Some("theme") => true,
        Some("browser") => summary
            .extras
            .get("requiredFeatures")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|features| {
                features.iter().all(|feature| {
                    feature
                        .as_str()
                        .is_some_and(|feature| HOST_DRAWN_BROWSER_FEATURES.contains(&feature))
                })
            }),
        _ => false,
    }
}

#[cfg(test)]
#[test]
fn catalog_install_checks_the_staged_archive_before_publication() {
    verify_catalog_install(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/forest-theme-pack.ncpkg"),
    );
}

#[cfg(test)]
#[test]
#[ignore = "set NETCATTY_MARKET_PACKAGES to SDK-built package paths"]
fn reviewed_catalog_package_matrix() {
    let paths = std::env::var_os("NETCATTY_MARKET_PACKAGES").unwrap();
    let packages: Vec<_> = std::env::split_paths(&paths).collect();
    assert!(!packages.is_empty());
    for path in packages {
        verify_catalog_install(path);
    }
}

#[cfg(test)]
fn verify_catalog_install(fixture: PathBuf) {
    use netcatty_domain::plugin_market::{validate_catalog, DISTRIBUTION_ORIGIN};
    use serde_json::{json, Value};
    let bytes = fs::read(&fixture).unwrap();
    let digest = super::package::hash(&bytes);
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
    let manifest: Value =
        serde_json::from_reader(zip.by_name("netcatty.plugin.json").unwrap()).unwrap();
    let descriptor = json!({
        "id": manifest["id"], "version": manifest["version"], "manifest": manifest,
        "name": "Example", "author": "Example", "description": "Fixture",
        "repository": "example/forest", "commit": "a".repeat(40),
        "license": "MIT", "readme": "README.md",
        "artifact": {"url":format!("{DISTRIBUTION_ORIGIN}/example.ncpkg"), "sha256": digest}
    });
    let entry = |value| {
        validate_catalog(&json!([value]).to_string(), DISTRIBUTION_ORIGIN)
            .unwrap()
            .remove(0)
    };
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let mut other = descriptor.clone();
    other["manifest"]["publisher"] = json!("Unrelated");
    let mut wrong_archive = descriptor.clone();
    wrong_archive["artifact"]["sha256"] = json!("a".repeat(64));
    let mut wrong_id = descriptor.clone();
    wrong_id["id"] = json!("com.example.other");
    wrong_id["manifest"]["id"] = wrong_id["id"].clone();
    let from_catalog = |entry| Install::Catalog {
        source: InstalledPluginSource::official(),
        entry: Box::new(entry),
    };
    for invalid in [other, wrong_archive, wrong_id] {
        assert!(store
            .install(&fixture, &from_catalog(entry(invalid)))
            .is_err());
        assert!(store.list().unwrap().is_empty());
        assert!(!fs::read_dir(root.path()).unwrap().any(|file| file
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".install-")));
    }
    let catalog = entry(descriptor.clone());
    let third = netcatty_domain::plugin_market::PluginSource::from_url("https://example.org");
    let from_third = |entry| Install::Catalog {
        source: InstalledPluginSource::third_party(&third),
        entry: Box::new(entry),
    };
    assert!(store
        .install(&fixture, &from_third(catalog.clone()))
        .is_err());
    let mut external = descriptor;
    external["artifact"]["url"] = json!("https://example.org/example.ncpkg");
    let third_catalog = validate_catalog(&json!([external]).to_string(), &third.origin)
        .unwrap()
        .remove(0);
    let (external, _) = store.install(&fixture, &from_third(third_catalog)).unwrap();
    assert_eq!(external.extras["installSource"]["id"], third.source_id());
    assert!(store
        .install(&fixture, &from_catalog(catalog.clone()))
        .is_err());
    store.uninstall(&external.id, true).unwrap();
    store
        .install(&fixture, &from_catalog(catalog.clone()))
        .unwrap();
    drop(store);
    let store = Store::open(root.path()).unwrap();
    assert!(store.install(&fixture, &Install::Local).is_err());
    let (summary, installed_sha) = store.list().unwrap().remove(0);
    assert_eq!(summary.extras["archiveSha256"], installed_sha);
    assert_eq!(summary.extras["installSource"]["kind"], "official");
    store.uninstall(&summary.id, false).unwrap();
    assert!(store.list().unwrap().is_empty());
    assert!(store.install(&fixture, &Install::Local).is_err());
    store
        .install(&fixture, &from_catalog(catalog.clone()))
        .unwrap();
    store.uninstall(&summary.id, true).unwrap();
    assert!(!root.path().join("data").join(&summary.id).exists());
    let (local, _) = store.install(&fixture, &Install::Local).unwrap();
    assert_eq!(local.extras["installSource"]["kind"], "local");
    assert!(store
        .install(&fixture, &from_catalog(catalog.clone()))
        .is_err());
    store.uninstall(&summary.id, true).unwrap();
    let github = |archive_sha256| Install::GitHub {
        origin: "https://github.com/example/forest".into(),
        archive_sha256,
    };
    assert!(store
        .install(&fixture, &github("different".into()))
        .is_err());
    let (repo, _) = store
        .install(&fixture, &github(installed_sha.clone()))
        .unwrap();
    assert_eq!(repo.extras["installSource"]["kind"], "github");
    assert!(catalog.matches_package(
        &summary.id,
        &summary.version,
        &installed_sha,
        summary.extras["manifestSha256"].as_str().unwrap()
    ));
}
