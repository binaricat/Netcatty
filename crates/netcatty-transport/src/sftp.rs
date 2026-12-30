//! Real `russh-sftp 4.0` (`RusshSftpSession`) and local filesystem (`LocalFsSession`)
//! implementing `SftpSession`, plus sticky-GB18030 UTF-8 demotion, `<= 32 KiB` pipelined
//! streaming transfers, verified resume checkpoints, tar.gz archive create/extract, and
//! `notify` external-editor watching.

pub mod adoption;
pub mod compressed_upload;
mod editor;
pub mod packed_download;
pub mod scp_backend;
pub mod transfer_paths;
mod sudo_channel;

pub use editor::EditorCopyError;
pub use scp_backend::{open_sftp_or_scp, ActiveFileProtocol, ScpSftpSession, SftpOpenOptions};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

use async_trait::async_trait;
use bytes::Bytes;
use flate2::write::GzEncoder;
use flate2::Compression;
use futures::FutureExt;
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use parking_lot::Mutex;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::client::RawSftpSession;
use russh_sftp::protocol::{FileAttributes, OpenFlags, SftpString, StatusCode};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::scp_protocol::{
    build_create_archive_command, build_extract_command, build_local_extract_plan,
    parse_create_archive_result, resolve_listing_owner, shell_quote_path,
    ArchiveCreateFormat, ArchiveCreateOptions, ArchiveCreateResult, LocalExtractPlan,
};
use crate::ssh::SshClientConnection;
use crate::traits::SftpSession;
use crate::types::{
    SftpEntry, SftpEntryKind, SftpFilenameEncoding, TimestampMs, TransferCheckpoint,
    TransferDirection, TransferProgress, TransferState, TransportError,
};


mod charset_and_helpers;
pub mod fingerprint;
pub mod range_frontier;
mod russh_session;
mod local_session;
pub mod rpc_guard;
mod transfer_controller;
mod leases_and_publish;

pub use charset_and_helpers::*;
pub use fingerprint::*;
pub use range_frontier::*;
pub use russh_session::RusshSftpSession;
pub use local_session::LocalFsSession;
pub use rpc_guard::*;
pub use transfer_controller::*;
pub use leases_and_publish::*;
#[allow(unused_imports)]
use self::{
    charset_and_helpers::*, fingerprint::*, leases_and_publish::*, local_session::*,
    range_frontier::*, rpc_guard::*, russh_session::*, transfer_controller::*,
};

#[cfg(test)]
#[path = "sftp/sftp_tests.rs"]
mod sftp_tests;

#[cfg(test)]
#[path = "sftp/rpc_and_fingerprint_tests.rs"]
mod rpc_and_fingerprint_tests;
