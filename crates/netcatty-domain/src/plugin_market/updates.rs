//! Plugin install/update action state machine, SemVer 2.0 comparator, and update checker.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::catalog::{
    CatalogEntry, DISTRIBUTION_ORIGIN, GITHUB_SOURCE_ID, LOCAL_SOURCE_ID, OFFICIAL_SOURCE_ID,
    PluginSource, canonical_third_party_origin,
};

/// Source provenance of an installed plugin for cross-source conflict detection & update checks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledPluginSource {
    pub id: String,
    pub kind: String,
    pub origin: Option<String>,
    pub label: String,
}

impl InstalledPluginSource {
    /// A source label, a manifest field or a plugin ID cannot authorize an update.
    pub fn catalog_id(&self) -> Option<&str> {
        let origin = self.origin.as_deref()?;
        match self.kind.as_str() {
            "official" if self.id == OFFICIAL_SOURCE_ID && origin == DISTRIBUTION_ORIGIN => {
                Some(&self.id)
            }
            "third-party"
                if self.id.strip_prefix("third-party:")
                    == Some(canonical_third_party_origin(origin).ok()?.as_str()) =>
            {
                Some(&self.id)
            }
            _ => None,
        }
    }

    pub fn active_catalog(&self, sources: &[PluginSource]) -> bool {
        match self.catalog_id() {
            Some(OFFICIAL_SOURCE_ID) => true,
            Some(id) => sources.iter().any(|s| s.enabled && s.source_id() == id),
            None => false,
        }
    }

    /// Only installations bound to a live marketplace may cause a network lookup.
    pub fn update_target(
        &self,
        version: &str,
        sources: &[PluginSource],
    ) -> Option<(String, String)> {
        if !is_valid_semver(version) || !self.active_catalog(sources) {
            return None;
        }
        Some((self.id.clone(), self.origin.clone()?))
    }

    pub fn official() -> Self {
        Self {
            id: OFFICIAL_SOURCE_ID.into(),
            kind: "official".into(),
            origin: Some(DISTRIBUTION_ORIGIN.into()),
            label: "Official Marketplace".into(),
        }
    }

    pub fn third_party(source: &PluginSource) -> Self {
        Self {
            id: source.source_id(),
            kind: "third-party".into(),
            origin: Some(source.origin.clone()),
            label: source.selector_label(),
        }
    }

    pub fn github(origin: impl Into<String>) -> Self {
        let origin = origin.into();
        Self {
            id: format!("github:{origin}"),
            kind: GITHUB_SOURCE_ID.into(),
            origin: Some(origin),
            label: "GitHub".into(),
        }
    }

    pub fn local() -> Self {
        Self {
            id: LOCAL_SOURCE_ID.into(),
            kind: LOCAL_SOURCE_ID.into(),
            origin: None,
            label: "Local (.ncpkg)".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CatalogInstallAction {
    SourceExampleOnly,
    Install,
    Update {
        installed_version: String,
        available_version: String,
    },
    InstalledCurrent,
    SourceConflict {
        existing_source_label: String,
    },
}

/// Decide the install/update/conflict state for a catalog entry given installed plugins.
pub fn resolve_catalog_action(
    entry: &CatalogEntry,
    market_source_id: &str,
    installed_version: Option<&str>,
    installed_source: Option<&InstalledPluginSource>,
) -> CatalogInstallAction {
    if entry.artifact.is_none() {
        return CatalogInstallAction::SourceExampleOnly;
    }
    let Some(version) = installed_version else {
        return CatalogInstallAction::Install;
    };
    let same_source = match installed_source {
        Some(src) => src.catalog_id() == Some(market_source_id),
        // Legacy installations without recorded provenance default to "local"
        // (matches Electron `plugin.source?.id ?? 'local'`).
        None => market_source_id == LOCAL_SOURCE_ID,
    };
    if !same_source {
        let label = installed_source
            .and_then(|s| s.origin.clone().or_else(|| Some(s.label.clone())))
            .unwrap_or_else(|| "Local (.ncpkg)".to_owned());
        return CatalogInstallAction::SourceConflict {
            existing_source_label: label,
        };
    }
    if semver_gt(&entry.version, version) {
        CatalogInstallAction::Update {
            installed_version: version.to_owned(),
            available_version: entry.version.clone(),
        }
    } else {
        CatalogInstallAction::InstalledCurrent
    }
}

/// Pure SemVer 2.0 comparison (`a > b`) used for update detection.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    prerelease: Vec<String>,
}

fn parse_semver(raw: &str) -> Option<SemVer> {
    let trimmed = raw.trim().strip_prefix('v').unwrap_or(raw.trim());
    let without_build = trimmed.split('+').next()?;
    let (core, pre) = match without_build.split_once('-') {
        Some((c, p)) if !p.is_empty() => (c, p.split('.').map(str::to_owned).collect()),
        Some(_) => return None,
        None => (without_build, Vec::new()),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(SemVer {
        major,
        minor,
        patch,
        prerelease: pre,
    })
}

pub fn is_valid_semver(raw: &str) -> bool {
    parse_semver(raw).is_some()
}

pub fn semver_gt(candidate: &str, current: &str) -> bool {
    let (Some(a), Some(b)) = (parse_semver(candidate), parse_semver(current)) else {
        return false;
    };
    let core_cmp = (a.major, a.minor, a.patch).cmp(&(b.major, b.minor, b.patch));
    if core_cmp != std::cmp::Ordering::Equal {
        return core_cmp == std::cmp::Ordering::Greater;
    }
    match (a.prerelease.is_empty(), b.prerelease.is_empty()) {
        (true, true) => false,
        (true, false) => true,
        (false, true) => false,
        (false, false) => {
            for (pa, pb) in a.prerelease.iter().zip(b.prerelease.iter()) {
                if pa == pb {
                    continue;
                }
                return match (pa.parse::<u64>(), pb.parse::<u64>()) {
                    (Ok(na), Ok(nb)) => na > nb,
                    (Ok(_), Err(_)) => false,
                    (Err(_), Ok(_)) => true,
                    (Err(_), Err(_)) => pa > pb,
                };
            }
            a.prerelease.len() > b.prerelease.len()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginUpdateCandidate {
    pub plugin_id: String,
    pub source_id: String,
    pub installed_version: String,
    pub available_version: String,
    pub artifact_url: String,
    pub artifact_sha256: String,
}

impl PluginUpdateCandidate {
    /// Revalidate a cached update after a source, package, or catalog refresh.
    pub fn matches(
        &self,
        entry: &CatalogEntry,
        installed_version: &str,
        source: &InstalledPluginSource,
    ) -> bool {
        source.catalog_id() == Some(self.source_id.as_str())
            && self.plugin_id == entry.id
            && self.installed_version == installed_version
            && self.available_version == entry.version
            && entry.artifact.as_ref().is_some_and(|artifact| {
                self.artifact_url == artifact.url && self.artifact_sha256 == artifact.sha256
            })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginUpdateCheckSummary {
    pub checked: usize,
    pub skipped: usize,
    pub failed_sources: usize,
    pub updates: Vec<PluginUpdateCandidate>,
}

/// Compare installed plugins against live remote catalogs grouped by `source_id`.
/// Matches Electron's `checkPluginUpdates`: only checks plugins bound to an
/// active official/third-party catalog source (local/github/disabled sources are skipped).
pub fn compute_plugin_updates(
    installed: &[(String, String, Option<InstalledPluginSource>)],
    catalogs_by_source: &BTreeMap<String, Vec<CatalogEntry>>,
    failed_sources: usize,
) -> PluginUpdateCheckSummary {
    let mut checked = 0usize;
    let mut updates = Vec::new();
    for (plugin_id, version, source) in installed {
        if !is_valid_semver(version) {
            continue;
        }
        let Some(src) = source else {
            continue;
        };
        let Some(entries) = src.catalog_id().and_then(|id| catalogs_by_source.get(id)) else {
            continue;
        };
        let Some(entry) = entries
            .iter()
            .find(|item| item.id == *plugin_id && item.artifact.is_some())
        else {
            continue;
        };
        if !is_valid_semver(&entry.version) {
            continue;
        }
        checked += 1;
        if semver_gt(&entry.version, version) {
            if let Some(artifact) = &entry.artifact {
                updates.push(PluginUpdateCandidate {
                    plugin_id: plugin_id.clone(),
                    source_id: src.id.clone(),
                    installed_version: version.clone(),
                    available_version: entry.version.clone(),
                    artifact_url: artifact.url.clone(),
                    artifact_sha256: artifact.sha256.clone(),
                });
            }
        }
    }
    PluginUpdateCheckSummary {
        checked,
        skipped: installed.len().saturating_sub(checked),
        failed_sources,
        updates,
    }
}
