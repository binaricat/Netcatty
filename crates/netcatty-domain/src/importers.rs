//! Vault importers & exporters for OpenSSH `~/.ssh/config`, CSV, PuTTY `.reg`,
//! MobaXterm `.mxtsessions`, SecureCRT, FinalShell, `.rdp`, and Netcatty JSON.
//!
//! Regression guard #15 #9:
//! - Repeated `Host` blocks in `~/.ssh/config` merge with the original vault's first-value rules for repeated literal aliases.
//! - Unmanaging a `~/.ssh/config` source ONLY clears `managed_source_id` metadata; it NEVER
//!   deletes or truncates the user's `~/.ssh/config` file.

mod destination;
pub mod plugin;
pub use destination::import_group_name;
mod host_csv;
pub(crate) use host_csv::host_merge_identity_key;
mod ssh_export;
pub mod managed_sources;
mod vault_export;
pub use vault_export::{export_vault_ssh_config, HostExport};
pub use host_csv::{csv_key_path, export_csv_with_stats, get_vault_csv_template};
mod ssh_import;
pub use ssh_export::{matches_managed_ssh_projection,merge_managed_ssh_config,safe_ssh_alias,serialize_ssh_hosts};
pub use host_csv::export_csv;

use std::collections::{BTreeMap, BTreeSet};

use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use base64::engine::DecodePaddingMode;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha512};
use uuid::Uuid;

use crate::error::DomainError;
use crate::models::{
    BuiltInHostProtocol, GroupConfig, Host, HostAuthMethod, HostProtocol, Identity, KnownHost,
    Note, ProxyConfig, ProxyProfile, ProxyType, RdpConfig, Snippet, SnippetPackage, SshKey,
    SyncPayload, VncConfig,
};

pub use host_csv::{
    apply_vault_host_import, apply_vault_host_import_as, import_csv_with_existing, retarget_jump_host_ids,
    AppliedVaultHostImport,
};


mod core_importers;
mod mobaxterm_crypto;
mod mobaxterm_parser;
mod other_formats;

pub use core_importers::*;
pub use mobaxterm_crypto::*;
pub use mobaxterm_parser::*;
pub use other_formats::*;
#[allow(unused_imports)]
use self::{core_importers::*, mobaxterm_crypto::*, mobaxterm_parser::*, other_formats::*};

#[cfg(test)]
#[path = "importers/importers_tests.rs"]
mod importers_tests;
