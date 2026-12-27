//! Real `russh 0.65` SSH2 transport with ProxyJump, HTTP/SOCKS5 proxies (`PrefixedStream`),
//! canonical host-key verification + synchronous rekey pinning, algorithm profiles,
//! TOTP/Keyboard-Interactive/Key/Agent auth, priority Ctrl+C, isolated aux exec,
//! distro detection, and live `ServerStats` collection.

mod agent_selection;
pub(crate) mod agent_socket;
#[cfg(any(windows, test))]
mod windows_agent;
mod auth_io;
pub mod boot_epoch;
pub mod bounded_channel;
pub mod bounded_exec;
pub mod channel_bridge;
pub mod diagnostics;
pub mod external_editor;
pub mod external_host_key_policy;
pub mod fido;
pub mod idle_park_policy;
pub mod pool;
pub mod ppk_converter;
pub mod session_sftp_dial;
pub mod system_known_hosts;
pub mod transport_invalidation;
pub mod x11_fd_guard;
pub mod x11_forwarding;
pub mod zmodem_conflicts;
pub use agent_socket::is_available as is_ssh_agent_available;
pub use channel_bridge::try_run_ssh_bridge_proxy;
pub use zmodem_conflicts::{ZmodemConflictProbe, ZmodemModeRestore};
mod credential_reentry;
use std::borrow::Cow;
mod remote_exit;
use std::collections::HashMap;
use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine as _;
use bytes::Bytes;
use parking_lot::{Mutex, RwLock};
use russh::client::{
    self, AuthResult, ChannelOpenHandle, Config, DisconnectReason, Handle, Handler,
    KeyboardInteractiveAuthResponse, Msg, Session,
};
use russh::keys::ssh_key::{self, Algorithm, HashAlg};
use russh::keys::{decode_secret_key, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{cipher, compression, kex, mac, Channel, ChannelMsg, Preferred};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use tokio::sync::{broadcast, mpsc, watch};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::traits::TerminalTransport;
use crate::types::{
    AUTH_ALL_METHODS_FAILED,
    AuthPrompt, ConnectionProgressEvent, ConnectionStage, ExecOneShotOptions, ExecOutput,
    HostAlgorithmOverrides, HostKeyDecision, HostKeyPolicy, KnownHostRecord, PassphraseOutcome,
    ProxyConfig, ProxyKind, ServerStats, SessionStatus, SshAuthMethod, SshConnectConfig,
    SshKeyMaterial, TransportError, TransportEvent, format_chain_hop_address,
};


mod auth_flow;
mod channels;
mod connect;
mod handler;
mod host_key;
mod stream_proxy;
mod transport;
mod utilities;
mod stats_command;
pub use stats_command::overview_stats_command_posix;

pub use channels::{find_remote_sftp_source_by_endpoint, MatchedRemoteSftpSource, RemoteSftpSourceCandidate};
pub use handler::{
    detect_vendor_from_ssh_version, directory_probe_supported, is_windows_ssh_banner,
    ForwardedTcpipHandler, NetcattySshHandler, SshChannelLease, SshClientConnection,
};
pub use host_key::{
    build_auth_attempt_plan, build_preferred_algorithms, classify_host_key, diagnose_ssh_error,
    format_known_host_id, generate_totp_code, is_totp_prompt, normalize_known_host_hostname,
    normalize_known_host_key, AuthStep, HostKeyClassification, HostKeyStore, InMemoryHostKeyStore,
    PinnedHostKey,
};
pub use stream_proxy::{
    connect_via_http_proxy, connect_via_socks5_proxy, AsyncByteStream, BoxedStream, PrefixedStream,
};
pub use transport::{is_reused_shell_liveness_error, SshTransport, REUSED_SHELL_LIVENESS_FAILED};
pub use utilities::{
    export_public_key_with_events, new_disconnect_broadcast, parse_distro_output,
    parse_optional_distro_output, parse_server_stats, ssh_copy_id, ssh_copy_id_to,
    test_ssh_connection, test_ssh_connection_with_events, ConnectionTestReport, NetCpuSample,
    SshCopyIdResult,
};

#[allow(unused_imports)]
use self::{
    auth_flow::*,
    channels::*,
    handler::*,
    host_key::*,
    stream_proxy::*,
    transport::*,
    utilities::*,
};

#[cfg(test)]
#[path = "ssh/ssh_tests.rs"]
mod tests;

#[cfg(test)]
mod jump_timeout_tests;
