//! Full SCP-mode file backend implementing `SftpSession` over `SshClientConnection`
//! (`electron/bridges/sftpBridge/scpBackend.cjs` + `openConnection.cjs` `activateScpMode`).
//!
//! Covers:
//! - `11c1-098` / `11c1-130`: Auto / SFTP / SCP file-protocol negotiation (`open_sftp_or_scp`)
//! - `11c1-117`: `activateScpMode` 15s bounded shell + `command -v scp || which scp` probe
//! - `11c1-126` / `11c1-133`: Contradictory `{ sudo: true, protocol: Scp }` & single-channel guard
//! - `11c1-101..110`, `11c1-114`: `list` (with `ls -la` fallback + symlink target probe + auto GB18030),
//!   `stat`, `lstat`, `mkdir`, `delete`, `rename`, `chmod`, `home_dir` (`B64:`/`RAW:`), `realpath`,
//!   `read_bytes_bounded` (header-level `max_bytes` / `SFTP_READ_TOO_LARGE`), `read_stream` (`scp -f`),
//!   `write_stream` / `upload_bytes` / `upload_file` (`scp -t` with 256 KiB chunks + ACK handshake),
//!   `download_file` (partial file cleanup on error/cancel), `close` (cancels active SCP channels
//!   without closing shared SSH sockets).

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine as _;
use bytes::Bytes;
use russh::ChannelMsg;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::scp_protocol::{
    build_ack, build_chmod_command, build_create_archive_command, build_delete_command,
    build_extract_command, build_file_control_line, build_home_b64_command, build_list_command,
    build_list_command_ls, build_mkdir_command, build_realpath_command, build_rename_command,
    build_scp_sink_command, build_scp_source_command, build_stat_command, build_unlink_command,
    consume_ack, extract_list_raw_names, ls_mode_to_number,
    parse_create_archive_result, parse_list_records, parse_ls_la_output, parse_stat_record,
    posix_parent_dir, shell_quote_path, ArchiveCreateOptions, ArchiveCreateResult,
    FileProtocolPreference, ScpAckStatus, ScpSourceStreamParser, ScpStreamEvent,
};
use crate::sftp::{format_unix_permissions, FilenameEncodingDetector, ResolvedCharset, RusshSftpSession};
use crate::ssh::SshClientConnection;
use crate::traits::SftpSession;
use crate::types::{
    ExecOneShotOptions, ExecOutput, SftpEntry, SftpEntryKind, SftpFilenameEncoding, TransportError,
};


mod session_core;
mod sftp_impl;

pub use session_core::*;
pub use sftp_impl::*;
#[allow(unused_imports)]
use self::{session_core::*, sftp_impl::*};

#[cfg(test)]
#[path = "scp_backend_tests.rs"]
mod scp_backend_tests;
