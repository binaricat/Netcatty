//! Cloud Sync storage providers implementing `CloudSyncService`:
//! - GitHub Gist (`GithubGistSyncProvider`)
//! - WebDAV with conditional reads and writes (`WebDavSyncProvider`)
//! - S3 / S3-compatible with AWS SigV4 signing (`S3SyncProvider`)
//! - Google Drive v3 (`GoogleDriveSyncProvider`)
//! - OneDrive Microsoft Graph (`OneDriveSyncProvider`)
//! - Plugin encrypted object storage (`PluginSyncProvider`)

use std::collections::HashMap;
use std::time::Duration;

use async_trait::async_trait;
use chrono::Utc;
use hmac::{Hmac, Mac};
use parking_lot::Mutex;
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, AUTHORIZATION, CONTENT_TYPE, ETAG, IF_NONE_MATCH, USER_AGENT};
use reqwest::{Client, Method, StatusCode};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::traits::CloudSyncService;
use crate::types::{
    CloudProviderKind, CloudSyncObjectInfo, ProviderAccountInfo, SyncedFile, TransportError,
};


mod oauth_clients;
mod loopback_and_gist;
mod provider_webdav;
mod webdav_auth;
mod provider_s3;
mod provider_cloud_drives;
mod plugin;

pub use oauth_clients::*;
pub use loopback_and_gist::*;
pub use provider_webdav::*;
pub use provider_s3::*;
pub use provider_cloud_drives::*;
pub use plugin::PluginSyncProvider;
#[allow(unused_imports)]
use self::{
    loopback_and_gist::*, oauth_clients::*, provider_cloud_drives::*, provider_s3::*, provider_webdav::*,
};

#[cfg(test)]
#[path = "sync_tests.rs"]
mod sync_tests;
#[cfg(test)]
mod gist_race_tests;

/// Validate a sibling object key used for multi-object domain sync.
/// Restricts keys to flat ASCII filenames (no slashes, no `..`) so S3, WebDAV,
/// Google Drive `appDataFolder`, and OneDrive `approot` all address them safely
/// without needing nested directory creation.
pub(super) fn validate_relative_object_key(key: &str) -> Result<(), TransportError> {
    if key.is_empty()
        || key.len() > 200
        || key.contains("..")
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return Err(TransportError::Protocol(format!(
            "Invalid sibling sync object key: '{key}'"
        )));
    }
    Ok(())
}

pub(super) const SIBLING_NAMESPACE_MARKER: &str = ".ncshard.";

/// Split a primary backup path into `(optional_parent_dir, full_primary_filename)`.
/// Preserves the complete filename (never stripping `.json` / `.ncvault.json`) so two
/// distinct primary backups in the same directory (e.g. `vault.json` and `vault.ncvault.json`)
/// always map to disjoint sibling namespaces.
pub(super) fn sibling_namespace(primary: &str) -> (Option<&str>, &str) {
    let trimmed = primary.trim_start_matches('/');
    let (dir, name) = match trimmed.rsplit_once('/') {
        Some((d, n)) if !d.is_empty() => (Some(d), n),
        Some((_, n)) => (None, n),
        None => (None, trimmed),
    };
    let owner = if name.is_empty() {
        "netcatty-vault.json"
    } else {
        name
    };
    (dir, owner)
}

pub(super) fn sibling_object_path(
    primary: &str,
    relative_key: &str,
) -> Result<String, TransportError> {
    validate_relative_object_key(relative_key)?;
    let (dir, owner) = sibling_namespace(primary);
    let sibling = format!("{owner}{SIBLING_NAMESPACE_MARKER}{relative_key}");
    Ok(match dir {
        Some(d) => format!("{d}/{sibling}"),
        None => sibling,
    })
}

pub(super) fn sibling_object_prefix(
    primary: &str,
    prefix: &str,
) -> Result<(String, String), TransportError> {
    if !prefix.is_empty() {
        validate_relative_object_key(prefix)?;
    }
    let (dir, owner) = sibling_namespace(primary);
    let base = match dir {
        Some(d) => format!("{d}/{owner}{SIBLING_NAMESPACE_MARKER}"),
        None => format!("{owner}{SIBLING_NAMESPACE_MARKER}"),
    };
    Ok((base.clone(), format!("{base}{prefix}")))
}
