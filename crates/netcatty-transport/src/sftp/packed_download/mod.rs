//! Packed folder/multi-item download stream validation, staging extraction, and
//! atomic destination publication (`electron/bridges/sftpBridge/packedDownload.cjs`).

use std::collections::{HashMap, HashSet};
use std::fs::{File, Metadata, OpenOptions};
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use flate2::read::GzDecoder;
use tokio_util::sync::CancellationToken;

use crate::scp_protocol::shell_quote_path;
use crate::ssh::SshClientConnection;
use crate::types::{ExecOneShotOptions, TransportError};


mod probe_and_stage;
mod publish;

pub use probe_and_stage::*;
pub use publish::*;
#[allow(unused_imports)]
use self::{probe_and_stage::*, publish::*};

#[cfg(test)]
#[path = "packed_download_tests.rs"]
mod packed_download_tests;
