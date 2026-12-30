//! Plugin marketplace catalog, source safety, GitHub review, update checking,
//! and localized permission descriptions.

mod catalog;
mod github;
mod permissions;
#[cfg(test)]
mod tests;
mod updates;

pub use catalog::{
    CatalogArtifact, CatalogBrowser, CatalogEntry, DISTRIBUTION_ORIGIN, GITHUB_SOURCE_ID,
    LOCAL_SOURCE_ID, MAX_CATALOG_BYTES, MAX_README_BYTES, OFFICIAL_CATALOG_JSON,
    OFFICIAL_RAW_CATALOG_URL, OFFICIAL_REGISTRY_URL, OFFICIAL_SOURCE_ID, PluginSource,
    SnapshotPointer, SnapshotResourceRef, assert_download_url, assert_release_asset_url,
    canonical_third_party_origin, filter_catalog, host_label, is_public_ip, is_public_ipv4, manifest_digest,
    official_catalog, bind_catalog_assets, validate_catalog, validate_snapshot_pointer,
};
pub use updates::{
    CatalogInstallAction, InstalledPluginSource, PluginUpdateCandidate, PluginUpdateCheckSummary,
    compute_plugin_updates, is_valid_semver, resolve_catalog_action, semver_gt,
};
pub use github::{
    ByteProgress, GitHubInstallPreview, GitHubReleaseAsset, NCPKG_LIMIT_BYTES, accept_ncpkg_bytes,
    approved_github_url, byte_progress, encode_path_segment, hex_encode, next_github_download_url,
    package_sha256, parse_plugin_github_repository, plan_github_release,
};
pub use permissions::{
    ManifestInspection, ManifestPermissionSummary, PermissionDescription, PluginPermissionMode,
    describe_plugin_permission, describe_plugin_permission_localized, inspect_manifest_value,
};
