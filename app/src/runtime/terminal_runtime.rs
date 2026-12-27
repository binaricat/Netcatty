//! Live terminal runtime connecting `netcatty-terminal` (`TerminalSessionEntity`,
//! `TerminalEngine`, 198 themes) to real `netcatty-transport` backends (Local PTY, SSH2,
//! Telnet, Serial, Mosh, Eternal Terminal) via `TokioRuntime`.
//!
//! Enforces regression guards from `research/REGRESSION-PREVENTION.md`:
//! - #15 #2: priority `0x03` Ctrl+C interrupt lane bypassing queued writes + 16ms frame coalescing
//! - #15 #5/#6: host-key verification prompt bridging & isolated aux stats/distro probes
//! - #15 #11: `auto_close_on_exit = false` by default + clean transport teardown on close

#![allow(dead_code)]

pub(crate) mod environment;
mod compose_context;
mod visible_command;
mod transcript;
pub(crate) mod visible_jobs;
pub(crate) mod session_log;
use session_log::AttemptSessionLog;
pub(crate) mod upload;

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use gpui_kit::{App, AppContext, Entity};
use parking_lot::{Mutex, RwLock};
use tokio::runtime::Handle as TokioHandle;
use tokio_util::sync::CancellationToken;

use netcatty_terminal::{
    HostKeyDecision as TermHostKeyDecision, OscNotification, OscNotificationMode,
    ServerStats as TermServerStats, SessionStatus as TermSessionStatus, TerminalByteEvent,
    TerminalByteSink, TerminalConfig, TerminalConnectionProgress, TerminalConnectionStage,
    TerminalPrompt, TerminalSessionEntity, TerminalTheme,
};
use netcatty_terminal::input::serial_line::SerialLineEditor;
use netcatty_terminal::input::serial_character::SerialCharacterEditor;
use netcatty_terminal::input::TextInputKind;
use netcatty_transport::local_pty::{EtTransport, LocalPtyTransport, MoshTransport};
use netcatty_transport::script_runner::ScriptOutputBuffer;
use netcatty_transport::serial::SerialTransport;
use netcatty_transport::ssh::boot_epoch::{
    BootEpochSession, ClaimSlotResult, DisplacedGuard, SessionBootEpochRegistry,
};
use netcatty_transport::ssh::{
    HostKeyStore, InMemoryHostKeyStore, NetCpuSample, SshClientConnection, SshTransport,
};
use netcatty_transport::telnet::TelnetTransport;
use netcatty_transport::traits::LoginStartup;
use netcatty_transport::{
    format_connection_progress_log, resolve_hop_connection_progress, AuthPrompt,
    ConnectionProgressEvent, ConnectionStage, EtConfig,
    HostKeyDecision as TransportHostKeyDecision, LocalPtyConfig, MoshConfig, SerialConfig,
    ServerStats as TransportServerStats, SessionStatus as TransportSessionStatus, SshConnectConfig,
    TelnetConfig, TerminalTransport, TransportError, TransportEvent,
};

use crate::model::{HostEntry, HostProtocol};
use crate::tokio_bridge::TokioRuntime;


mod activity;
mod launch_spec;
mod adapter;
mod mapping_and_slot;
mod manager_lifecycle;
mod manager_transport;

pub use launch_spec::*;
pub use adapter::LiveTerminalAdapter;
pub use mapping_and_slot::{
    bridge_auth_prompt, map_connection_progress, map_connection_stage, map_server_stats,
    map_session_status,
};
#[allow(unused_imports)]
use self::{adapter::*, launch_spec::*, manager_transport::*, mapping_and_slot::*};

struct SessionLogin {
    // Per-session selection only. Two saved identities can use the same account.
    identity_id: Option<String>,
    saved_username: String,
    saved_auth_fingerprint: String,
    login: netcatty_domain::ssh_login::SshLogin,
}

fn profile_auth_fingerprint(cfg: &SshConnectConfig) -> String {
    use netcatty_transport::ssh::pool::{build_connection_reuse_endpoint, fingerprint_auth};
    fingerprint_auth(&build_connection_reuse_endpoint(cfg, &[], cfg.sftp_sudo))
}

type LoginEndpoint = (Option<String>, String, u16);

// The effective launch includes the profile's host-key policy for each hop.
// Compare file requests with that attempt, not the unadjusted vault template.
fn launch_policies(
    launch: &TerminalLaunchSpec,
) -> HashMap<LoginEndpoint, netcatty_transport::types::HostKeyPolicy> {
    let Some(target) = launch.ssh_config() else { return HashMap::new() };
    target.jump_chain.iter().chain(std::iter::once(target)).map(|cfg| {
        let key = (cfg.vault_host_id.clone(), cfg.hostname.to_ascii_lowercase(), cfg.port);
        (key, cfg.host_key_policy)
    }).collect()
}

struct ManagedTerminalSession {
    opening_identity: Option<[u8; 32]>,
    serial_open: Arc<tokio::sync::Mutex<()>>,
    launch_policies: HashMap<LoginEndpoint, netcatty_transport::types::HostKeyPolicy>,
    session_logins: HashMap<LoginEndpoint, SessionLogin>,
    auto_attempt:u32,
    manually_stopped:bool,
    mount_sequence: u64,
    boot_epoch: u64,
    slot_handle: Arc<RuntimeSlotHandle>,
    session_id: String,
    label: String,
    address: String,
    spec: TerminalLaunchSpec,
    entity: Entity<TerminalSessionEntity>,
    adapter: Arc<LiveTerminalAdapter>,
    callbacks: TerminalRuntimeCallbacks,
    ui_events: async_channel::Sender<TerminalByteEvent>,
    cancel: CancellationToken,
    started_at_ms: i64,
    script_output: Arc<ScriptOutputBuffer>,
}

/// Manages all live terminal sessions across all 6 protocols (Local, SSH, Telnet, Serial, Mosh, ET).
pub struct TerminalSessionManager {
    visible_jobs: visible_jobs::Registry,
    recording_attempts: Vec<std::sync::Weak<AttemptSessionLog>>,
    settings_profile:Option<std::path::PathBuf>,
    sessions: HashMap<String, ManagedTerminalSession>,
    host_key_store: Arc<dyn HostKeyStore>,
    boot_epochs: Arc<SessionBootEpochRegistry<RuntimeSlotHandle>>,
    next_boot_epoch: u64,
    fresh_shell_hosts: std::collections::HashSet<String>,
}

mod opening;
pub(crate) use opening::opening_identity;

pub(crate) fn apply_login_to_endpoint(
    cfg: &mut SshConnectConfig,
    hostname: &str,
    port: u16,
    login: &netcatty_domain::ssh_login::SshLogin,
) -> bool {
    let Some(node) = login_endpoint(cfg, hostname, port) else { return false };
    node.set_login(login);
    true
}

fn login_endpoint<'a>(cfg: &'a mut SshConnectConfig, hostname: &str, port: u16) -> Option<&'a mut SshConnectConfig> {
    let matches = |node: &SshConnectConfig| node.hostname.eq_ignore_ascii_case(hostname) && node.port == port;
    if matches(cfg) {
        Some(cfg)
    } else {
        cfg.jump_chain.iter_mut().find(|hop| matches(hop))
    }
}

impl Default for TerminalSessionManager {
    fn default() -> Self {
        Self::new(Arc::new(InMemoryHostKeyStore::new()))
    }
}


#[cfg(test)]
#[path = "terminal_runtime/terminal_runtime_tests.rs"]
mod terminal_runtime_tests;
