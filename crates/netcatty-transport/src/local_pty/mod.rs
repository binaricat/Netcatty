//! Local PTY (`portable-pty`), OS shell discovery, CWD/Git probing,
//! and `mosh-client` / Eternal Terminal (`et`) PTY wrappers.

#[cfg(not(windows))]
use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use parking_lot::Mutex;
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use tokio::process::Command;

use crate::traits::TerminalTransport;
use crate::types::{
    EtConfig, ExecOutput, LocalCwdGitInfo, LocalPtyConfig, LocalShellInfo, MoshConfig,
    SessionStatus, TransportError, TransportEvent,
};

mod win32_cwd;
pub use win32_cwd::Win32Cwd;


mod pty_session;
mod shells_and_temp;

pub use pty_session::*;
pub use shells_and_temp::*;
#[allow(unused_imports)]
use self::{pty_session::*, shells_and_temp::*};

#[cfg(test)]
#[path = "local_pty_tests.rs"]
mod local_pty_tests;
