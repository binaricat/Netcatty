//! Pure-Rust RFC 854 Telnet client with IAC/NAWS/TTYPE negotiation,
//! NVT CR/LF normalization, ECHO tracking, debounced NAWS, and auto-login.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use bytes::Bytes;
use netcatty_domain::terminal_encoding::{TerminalOutputDecoder, encode_terminal_input};
use parking_lot::Mutex;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::traits::{LoginStartup, TerminalTransport};
use crate::types::{ExecOutput, SessionStatus, TelnetConfig, TransportError, TransportEvent};


mod protocol;
mod transport;

pub use protocol::*;
pub use transport::*;
#[allow(unused_imports)]
use self::{protocol::*, transport::*};

#[cfg(test)]
#[path = "telnet_tests.rs"]
mod telnet_tests;

#[cfg(test)]
mod lifecycle_tests;
