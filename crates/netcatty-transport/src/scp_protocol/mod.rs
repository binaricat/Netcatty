//! Pure OpenSSH-style SCP wire protocol, POSIX/BusyBox shell command builders,
//! and SFTP/Local archive creation & extraction command planners.
//!
//! Direct Rust port of official:
//! - `electron/bridges/sftpBridge/scpProtocol.cjs`
//! - `electron/bridges/sftpBridge/scpShell.cjs`
//! - `electron/bridges/sftpBridge/archiveCreate.cjs`
//! - `electron/bridges/sftpBridge/archiveExtract.cjs`

use base64::Engine as _;
use std::collections::HashSet;
use std::path::Path;

use crate::types::TransportError;

// ---------------------------------------------------------------------------
// SCP Wire Protocol (`electron/bridges/sftpBridge/scpProtocol.cjs`)
// ---------------------------------------------------------------------------


mod commands;
mod parsers_and_archives;

pub use commands::*;
pub use parsers_and_archives::*;
#[allow(unused_imports)]
use self::{commands::*, parsers_and_archives::*};

#[cfg(test)]
#[path = "scp_protocol_tests.rs"]
mod scp_protocol_tests;
