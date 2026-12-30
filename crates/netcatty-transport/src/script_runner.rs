//! Real Automation Script Engine, Snippet Executor, Trigger Engine, and Script Recorder.
//!
//! Runs automation in embedded QuickJS with a per-session command queue.
//! Scripts can use both the terminal and nct namespaces.
//! - `terminal.send(text)` / `nct.screen.send(text)`
//! - `terminal.sendLine(text)` / `nct.screen.sendLine(text)`
//! - `terminal.sendCtrlC()`
//! - `terminal.waitFor(pattern, timeoutMs)` / `nct.screen.waitForText` / `nct.screen.waitForRegex`
//! - `terminal.waitForPrompt(timeoutMs)` / `nct.screen.waitForPrompt(timeoutMs)`
//! - `terminal.readOutput(maxBytes)` / `nct.screen.getText()`
//! - `terminal.clearBuffer()` / `nct.screen.clear()`
//! - `sleep(ms)` / `nct.session.sleep(ms)`
//! - `log(msg)` / `nct.log(msg)`
//! - `notify(title, body)` / `nct.notify(title, body)`
//! - `host` metadata (`label`, `hostname`, `username`, `port`, `protocol`)

mod activity;
pub use activity::{ScriptActivity, ScriptProgress};
mod lifecycle;
pub use lifecycle::{list_runs_reply, run_action, RunAction};

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use chrono::Utc;
use parking_lot::Mutex;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::traits::TerminalTransport;
use crate::types::{TimestampMs, TransportError};


mod buffer_and_snippets;
mod snapshot;
mod stream;
mod types;
mod runner;
mod javascript;
mod syntax;
pub use syntax::javascript_diagnostic;
mod js_pattern;
mod rpc_and_shims;
mod triggers_and_recorder;

pub use buffer_and_snippets::*;
pub use types::*;
pub use runner::ScriptRunner;
pub use triggers_and_recorder::*;
#[allow(unused_imports)]
use self::{
    buffer_and_snippets::*, rpc_and_shims::*, runner::*, triggers_and_recorder::*, types::*,
};

#[cfg(test)]
#[path = "script_runner/script_runner_tests.rs"]
mod script_runner_tests;
