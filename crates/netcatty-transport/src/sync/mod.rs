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
