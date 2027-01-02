//! Tokio-based async transport and backend services for Netcatty GPUI:
//! SSH2 (`russh`), SFTP (`russh-sftp` + Local FS), Local PTY / Mosh / ET (`portable-pty`),
//! Serial + YMODEM (`serialport`), Telnet (RFC 854), Port Forwarding (`-L`/`-R`/`-D`),
//! System Manager probes, Remote Desktop (VNC RFB & RDP), Cloud Sync (Gist/WebDAV/S3/Drive/OneDrive),
//! Catty AI SSE + MCP, and isolated `.ncpkg` Plugin Host.

pub mod atomic_file;
mod compose_git;
pub mod ai;
pub mod ai_catalog;
#[path = "ai_context_manager/budget.rs"]
pub mod ai_context_budget;
pub mod ai_managed_agents;
pub mod ai_model_privacy;
pub mod host_browser;
pub mod http_proxy;
#[cfg(unix)]
mod local_account;
pub mod local_pty;
pub mod monitor;
mod openvpn;
pub mod plugin_host;
pub mod port_forward;
pub mod remote_desktop;
pub mod scp_protocol;
pub mod script_runner;
pub mod output_triggers;
pub mod external_agent;
pub mod external_mcp_loopback;
#[cfg(windows)]
pub mod windows_peer;
pub mod serial;
pub mod sftp;
pub mod ssh;
pub mod ssh_algorithms;
pub mod ssh_companion;
mod ssh_proxy_command;
pub mod sync;
pub mod system_manager;
pub mod telnet;
pub mod traits;
pub mod types;

pub use traits::{
    AiService, CloudSyncService, PluginHostService, PortForwardService, RemoteDesktopSession,
    SftpSession, SystemManagerService, TerminalTransport,
};
pub use types::*;

/// Workspace crate identifier.
pub const CRATE_NAME: &str = "netcatty-transport";

/// Ensure `rustls` has the `aws-lc-rs` crypto provider installed as process default.
/// Required when `reqwest` uses `rustls-tls-webpki-roots-no-provider` (no `ring`).
pub fn init_tls_crypto_provider() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

mod et_ssh;
#[cfg(windows)]
pub use et_ssh::run_helper as run_et_helper;
pub mod mosh_handshake;
pub mod roaming;
pub mod shared_stats;
pub mod url_fetch;
pub mod web_search;
