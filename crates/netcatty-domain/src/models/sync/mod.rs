//! Wire-compatible Cloud Sync & local VaultSnapshot structures.
//!
//! Covers `../netcatty/domain/sync.ts`, `../netcatty/domain/cloudProviderIds.ts`,
//! and `../netcatty/domain/browserBookmark.ts`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

use chrono::{Datelike, Local, TimeZone, Timelike};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use uuid::Uuid;

use crate::error::DomainError;
use crate::plugin_sync_sidecar::PluginSyncSidecarBundle;

use super::{
    AppSettings, ConnectionLog, EntityId, GroupConfig, Host, Identity, KnownHost, Note,
    PortForwardRule, ProxyProfile, RemoteDesktopCert, ShellHistoryEntry, Snippet, SnippetPackage,
    SshKey, TimestampMs,
};

// ============================================================================
// Browser Bookmark (`domain/browserBookmark.ts`)
// ============================================================================


mod payload_types;
mod meta_and_cloud;
pub(crate) mod legacy_rows;

pub use payload_types::*;
pub use meta_and_cloud::*;
#[allow(unused_imports)]
use self::{payload_types::*, meta_and_cloud::*};
