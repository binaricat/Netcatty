//! Local SSH Channel Multiplexer Bridge (`electron/bridges/sshChannelBridge.cjs`
//! + `electron/cli/netcatty-ssh-proxy.cjs`).
//!
//! Exposes a local-only authenticated IPC server (`0600` Unix socket on macOS/Linux,
//! `127.0.0.1` loopback TCP on Windows or when socket path exceeds 96 bytes) backed by
//! `russh::server`. External SSH clients (`zed`, `code`, `cursor`, `ssh`, `sftp`) connect
//! via OpenSSH `ProxyCommand` (`netcatty --ssh-bridge-proxy %h <discovery>`), authenticate
//! with a 256-bit per-instance token + pinned Ed25519 host key, and multiplex SSH channels
//! (`exec`, `shell`, `pty`, `env`, `window-change`, `signal`, `subsystem`, `direct-tcpip`,
//! `tcpip-forward`) directly onto Netcatty's already-authenticated `SshClientConnection`.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use parking_lot::{Mutex, RwLock};
use russh::keys::ssh_key::{self, private::Ed25519Keypair, LineEnding};
use russh::server::{self, ChannelOpenHandle};
use russh::{Channel, ChannelId, ChannelMsg, ChannelOpenFailure, Pty, Sig};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, Mutex as AsyncMutex};
use tokio_util::sync::CancellationToken;

use crate::ssh::bounded_channel::BoundedChannelOpenOptions;
use crate::ssh::pool::LeaseKind;
use crate::ssh::{PrefixedStream, SshChannelLease, SshClientConnection};
use crate::types::TransportError;


mod server_and_wire;
mod proxy_and_client;

pub use server_and_wire::*;
pub use proxy_and_client::*;
#[allow(unused_imports)]
use self::{server_and_wire::*, proxy_and_client::*};

#[cfg(test)]
#[path = "channel_bridge_tests.rs"]
mod channel_bridge_tests;
