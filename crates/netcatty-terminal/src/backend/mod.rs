//! Decoupled byte-stream / byte-sink backend contracts and BroadcastBus.
//!
//! Keeps `netcatty-terminal` independent of `netcatty-transport` while bridging
//! effortlessly to any `TerminalTransport` (SSH, Local PTY, Serial, Telnet, Mosh, ET)
//! inside the `app/` shell.

use bytes::Bytes;
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use crate::autocomplete::{PathEntryKind, PathListingRequest};


mod types;
mod sink_and_bus;

pub use types::*;
pub use sink_and_bus::*;
#[allow(unused_imports)]
use self::{types::*, sink_and_bus::*};
