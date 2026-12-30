//! Session-backed SFTP dialing (`electron/bridges/sshBridge/sessionSftpDial.cjs`).
//!
//! Supports two complementary paths:
//! 1. **Pooled SFTP lease (`dial_session_sftp_on_pool`)**: opens an SFTP subsystem
//!    channel directly on an existing live SSH session's pooled transport, acquiring
//!    an `sftp` lease so the transport stays alive until the SFTP client closes.
//! 2. **Dedicated isolated SFTP dial (`SessionSftpDialProfile`)**: for single-channel
//!    SSH servers or isolated SFTP tabs, retains the authenticated route + accepted
//!    host keys in memory (never serialized), enforces current known-host trust
//!    (`ERR_HOST_KEY_UNVERIFIED` with reconnect guidance if revoked/changed), aborts
//!    if the owning terminal closes or the caller cancels, and cleans up any late
//!    completion without touching the terminal.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::ssh::pool::{
    endpoint_allows_reuse, normalize_endpoint, LeaseKind, NormalizedEndpoint, PoolConnection,
    PoolEndpointInput, ReuseKind, SshTransportPool,
};
use crate::types::{KnownHostRecord, TransportError};

pub const CODE_HOST_KEY_UNVERIFIED: &str = "ERR_HOST_KEY_UNVERIFIED";

/// Request options passed to `SessionSftpDialProfile::open_dedicated_sftp`.
#[derive(Clone, Default)]
pub struct DedicatedSftpRequest {
    pub file_protocol: Option<String>,
    pub sudo: bool,
    pub cancel: Option<CancellationToken>,
    /// Optional current endpoint snapshot whose `known_hosts` are checked against
    /// the keys accepted when the terminal connected.
    pub expected_endpoint: Option<PoolEndpointInput>,
}

/// Dial payload delivered to the SFTP opener for an isolated dedicated SFTP session.
#[derive(Clone)]
pub struct DedicatedSftpDialOptions {
    pub sftp_session_id: String,
    pub source_session_id: String,
    pub route: PoolEndpointInput,
    pub accepted_host_keys: Vec<KnownHostRecord>,
    pub host_key_unattended: bool,
    pub reuse_transport: bool,
    pub single_channel_ssh: bool,
    pub file_protocol: String,
    pub sudo: bool,
    pub cancel: CancellationToken,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DedicatedSftpError {
    pub code: &'static str,
    pub message: String,
    pub is_abort: bool,
}

impl std::fmt::Display for DedicatedSftpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for DedicatedSftpError {}

impl From<DedicatedSftpError> for TransportError {
    fn from(err: DedicatedSftpError) -> Self {
        if err.is_abort {
            TransportError::Cancelled
        } else if err.code == CODE_HOST_KEY_UNVERIFIED {
            TransportError::HostKeyRejected(err.message)
        } else {
            TransportError::Io(err.message)
        }
    }
}

/// Attached to an active terminal SSH session (`attachSessionSftpDial`).
/// Holds the authenticated route & accepted host keys in memory.
pub struct SessionSftpDialProfile {
    pub source_session_id: String,
    pub default_file_protocol: String,
    route_options: PoolEndpointInput,
    accepted_host_keys: Vec<KnownHostRecord>,
    original_route: Option<NormalizedEndpoint>,
    passwordless_route: Option<NormalizedEndpoint>,
    active_flag: Arc<AtomicBool>,
    session_closed_rx: watch::Receiver<bool>,
}

fn route_endpoint(profile: &PoolEndpointInput) -> Option<NormalizedEndpoint> {
    let mut adjusted = profile.clone();
    adjusted.ignore_known_host_trust_for_reuse = true;
    adjusted.single_channel_ssh = false;
    normalize_endpoint(&adjusted)
}

impl SessionSftpDialProfile {
    pub fn new(
        source_session_id: impl Into<String>,
        route_options: PoolEndpointInput,
        sftp_reuse_options: Option<&PoolEndpointInput>,
        accepted_host_keys: Vec<KnownHostRecord>,
        default_file_protocol: impl Into<String>,
        active_flag: Arc<AtomicBool>,
        session_closed_rx: watch::Receiver<bool>,
    ) -> Self {
        let original_route = route_endpoint(&route_options);
        let passwordless_route = sftp_reuse_options
            .filter(|opt| opt.password.is_empty())
            .and_then(route_endpoint);
        Self {
            source_session_id: source_session_id.into(),
            default_file_protocol: default_file_protocol.into(),
            route_options,
            accepted_host_keys,
            original_route,
            passwordless_route,
            active_flag,
            session_closed_rx,
        }
    }

    /// Mirrors `session._matchesDedicatedSftpEndpoint`.
    pub fn matches_dedicated_sftp_endpoint(&self, request: &PoolEndpointInput) -> bool {
        let (Some(requested), Some(original)) = (route_endpoint(request), &self.original_route)
        else {
            return false;
        };
        if endpoint_allows_reuse(&requested, original, ReuseKind::Channel) {
            return true;
        }
        if let Some(pwless) = &self.passwordless_route {
            let mut pwless_with_orig_auth = pwless.clone();
            pwless_with_orig_auth.auth_fingerprint = original.auth_fingerprint.clone();
            if endpoint_allows_reuse(&pwless_with_orig_auth, original, ReuseKind::Channel)
                && endpoint_allows_reuse(&requested, pwless, ReuseKind::Channel)
            {
                return true;
            }
        }
        false
    }

    /// Verifies that every hop requiring host-key verification still has its
    /// session-accepted host key trusted in the caller's current `known_hosts`.
    pub fn assert_current_trust(
        &self,
        expected_endpoint: Option<&PoolEndpointInput>,
    ) -> Result<(), DedicatedSftpError> {
        let Some(request) = expected_endpoint else {
            return Ok(());
        };
        let mut hops: Vec<&PoolEndpointInput> = Vec::with_capacity(1 + request.jump_hosts.len());
        hops.push(request);
        for hop in &request.jump_hosts {
            hops.push(hop);
        }

        let trusted = hops.iter().all(|hop| {
            if !hop.verify_host_keys {
                return true;
            }
            let hop_host = hop.hostname.trim().to_ascii_lowercase();
            let hop_port = if hop.port == 0 { 22 } else { hop.port };
            self.accepted_host_keys.iter().any(|accepted| {
                let acc_host = accepted.hostname.trim().to_ascii_lowercase();
                let acc_port = if accepted.port == 0 { 22 } else { accepted.port };
                acc_host == hop_host
                    && acc_port == hop_port
                    && request.known_hosts.iter().any(|kh| {
                        let kh_host = kh.hostname.trim().to_ascii_lowercase();
                        let kh_port = if kh.port == 0 { 22 } else { kh.port };
                        kh_host == acc_host
                            && kh_port == acc_port
                            && kh.key_type == accepted.key_type
                            && kh.fingerprint_sha256 == accepted.fingerprint_sha256
                    })
            })
        });

        if !trusted {
            return Err(DedicatedSftpError {
                code: CODE_HOST_KEY_UNVERIFIED,
                message: "The terminal host key is no longer trusted. Reconnect the terminal to verify the host key before transferring files.".to_string(),
                is_abort: false,
            });
        }
        Ok(())
    }

    fn assert_active(&self, cancel: Option<&CancellationToken>) -> Result<(), DedicatedSftpError> {
        if cancel.is_some_and(CancellationToken::is_cancelled) {
            return Err(DedicatedSftpError {
                code: "ABORT_ERR",
                message: "SFTP open cancelled".to_string(),
                is_abort: true,
            });
        }
        if !self.active_flag.load(Ordering::Acquire) || *self.session_closed_rx.borrow() {
            return Err(DedicatedSftpError {
                code: "SESSION_INACTIVE",
                message: "Source SSH session is no longer active".to_string(),
                is_abort: false,
            });
        }
        Ok(())
    }

    /// Mirrors `session._openDedicatedSftp`: checks liveness + current trust,
    /// binds cancellation to both caller token and terminal close, calls `open_sftp`,
    /// and cleans up via `close_sftp` if cancelled while completing.
    pub async fn open_dedicated_sftp<OpenFn, OpenFut, CloseFn, CloseFut>(
        &self,
        request: DedicatedSftpRequest,
        open_sftp: OpenFn,
        close_sftp: CloseFn,
    ) -> Result<(String, String), DedicatedSftpError>
    where
        OpenFn: FnOnce(DedicatedSftpDialOptions) -> OpenFut,
        OpenFut: Future<Output = Result<String, DedicatedSftpError>>,
        CloseFn: FnOnce(String) -> CloseFut,
        CloseFut: Future<Output = ()>,
    {
        self.assert_active(request.cancel.as_ref())?;
        self.assert_current_trust(request.expected_endpoint.as_ref())?;

        let combined_cancel = CancellationToken::new();
        let watcher_cancel = combined_cancel.clone();
        let caller_cancel = request.cancel.clone();
        let mut closed_rx = self.session_closed_rx.clone();
        let stop_watcher = CancellationToken::new();
        let stop_watcher_clone = stop_watcher.clone();

        tokio::spawn(async move {
            let caller_fut = async {
                match &caller_cancel {
                    Some(tok) => tok.cancelled().await,
                    None => std::future::pending().await,
                }
            };
            let closed_fut = async {
                if *closed_rx.borrow() {
                    return;
                }
                while closed_rx.changed().await.is_ok() {
                    if *closed_rx.borrow() {
                        return;
                    }
                }
            };
            tokio::select! {
                _ = stop_watcher_clone.cancelled() => {}
                _ = caller_fut => { watcher_cancel.cancel(); }
                _ = closed_fut => { watcher_cancel.cancel(); }
            }
        });

        let sftp_session_id = Uuid::new_v4().to_string();
        let mut route = self.route_options.clone();
        route.known_hosts = self.accepted_host_keys.clone();
        route.single_channel_ssh = true;

        let dial_opts = DedicatedSftpDialOptions {
            sftp_session_id: sftp_session_id.clone(),
            source_session_id: self.source_session_id.clone(),
            route,
            accepted_host_keys: self.accepted_host_keys.clone(),
            host_key_unattended: true,
            reuse_transport: false,
            single_channel_ssh: true,
            file_protocol: request
                .file_protocol
                .unwrap_or_else(|| self.default_file_protocol.clone()),
            sudo: request.sudo,
            cancel: combined_cancel.clone(),
        };

        let result = open_sftp(dial_opts).await;
        stop_watcher.cancel();

        match result {
            Ok(opened_id) => {
                if let Err(err) = self.assert_active(Some(&combined_cancel)) {
                    close_sftp(opened_id).await;
                    return Err(err);
                }
                Ok((opened_id, self.source_session_id.clone()))
            }
            Err(mut err) => {
                if err.code == CODE_HOST_KEY_UNVERIFIED
                    || err.message.contains("Host denied (verification failed)")
                    || err.message.contains("Host key rejected")
                {
                    err.code = CODE_HOST_KEY_UNVERIFIED;
                    if !err.message.contains("Reconnect the terminal") {
                        err.message.push_str(
                            ". Reconnect the terminal to verify the host key before transferring files.",
                        );
                    }
                }
                Err(err)
            }
        }
    }
}

/// Acquires an `sftp` lease on an existing live pooled SSH transport and opens
/// an SFTP subsystem channel on it. Releases the lease automatically if opening
/// the SFTP channel fails.
pub async fn dial_session_sftp_on_pool<C, S, OpenFn, OpenFut>(
    pool: &SshTransportPool<C>,
    transport_id: &str,
    holder_id: impl Into<String>,
    open_sftp_channel: OpenFn,
) -> Result<(S, String), TransportError>
where
    C: PoolConnection,
    OpenFn: FnOnce(C) -> OpenFut,
    OpenFut: Future<Output = Result<S, TransportError>>,
{
    let (handle, lease_id) = pool
        .borrow_transport(transport_id, LeaseKind::Sftp, Some(holder_id.into()), false, None)
        .map_err(TransportError::Connect)?;

    match open_sftp_channel(handle.connection).await {
        Ok(sftp_channel) => Ok((sftp_channel, lease_id)),
        Err(err) => {
            pool.return_transport(&lease_id);
            Err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;
    use crate::ssh::pool::{normalize_endpoint, ConnectionLeaseHolder};

    fn sample_known_host(hostname: &str, port: u16, fp: &str) -> KnownHostRecord {
        KnownHostRecord {
            hostname: hostname.into(),
            port,
            key_type: "ssh-ed25519".into(),
            fingerprint_sha256: fp.into(),
            public_key_openssh: format!("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5-{fp}"),
        }
    }

    #[tokio::test]
    async fn dedicated_sftp_preserves_route_isolates_transport_and_pins_accepted_keys() {
        let active = Arc::new(AtomicBool::new(true));
        let (_tx, rx) = watch::channel(false);
        let kh = sample_known_host("gateway.example", 22, "SHA256:accepted");
        let route = PoolEndpointInput {
            hostname: "gateway.example".into(),
            port: 22,
            username: "alice".into(),
            password: "ephemeral".into(),
            verify_host_keys: true,
            known_hosts: vec![kh.clone()],
            ..Default::default()
        };
        let profile = SessionSftpDialProfile::new(
            "terminal-1",
            route,
            None,
            vec![kh.clone()],
            "sftp",
            active,
            rx,
        );

        let captured = Arc::new(parking_lot::Mutex::new(None));
        let cap_clone = Arc::clone(&captured);
        let (sftp_id, source_id) = profile
            .open_dedicated_sftp(
                DedicatedSftpRequest::default(),
                move |opts| async move {
                    let id = opts.sftp_session_id.clone();
                    *cap_clone.lock() = Some(opts);
                    Ok(id)
                },
                |_| async {},
            )
            .await
            .expect("must succeed");

        let opts = captured.lock().take().unwrap();
        assert_eq!(source_id, "terminal-1");
        assert_ne!(sftp_id, "terminal-1");
        assert!(opts.host_key_unattended);
        assert!(!opts.reuse_transport);
        assert!(opts.single_channel_ssh);
        assert_eq!(opts.file_protocol, "sftp");
        assert_eq!(opts.accepted_host_keys, vec![kh]);
    }

    #[tokio::test]
    async fn closing_terminal_aborts_pending_dedicated_sftp_and_cleans_up_late_open() {
        let active = Arc::new(AtomicBool::new(true));
        let (closed_tx, closed_rx) = watch::channel(false);
        let profile = SessionSftpDialProfile::new(
            "terminal-1",
            PoolEndpointInput {
                hostname: "gateway.example".into(),
                port: 22,
                verify_host_keys: false,
                ..Default::default()
            },
            None,
            vec![],
            "auto",
            Arc::clone(&active),
            closed_rx,
        );

        let closed_late = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let closed_late_cb = Arc::clone(&closed_late);
        let err = profile
            .open_dedicated_sftp(
                DedicatedSftpRequest::default(),
                move |opts| async move {
                    let _ = closed_tx.send(true);
                    opts.cancel.cancelled().await;
                    Ok("late-sftp-id".to_string())
                },
                move |id| async move {
                    closed_late_cb.lock().push(id);
                },
            )
            .await
            .expect_err("must abort when terminal closes");

        assert!(err.is_abort);
        assert_eq!(*closed_late.lock(), vec!["late-sftp-id".to_string()]);
    }

    #[tokio::test]
    async fn revoked_known_host_trust_fails_closed_with_reconnect_instruction() {
        let active = Arc::new(AtomicBool::new(true));
        let (_tx, rx) = watch::channel(false);
        let accepted = sample_known_host("target.example", 22, "SHA256:old");
        let current = sample_known_host("target.example", 22, "SHA256:new");

        let route = PoolEndpointInput {
            hostname: "target.example".into(),
            port: 22,
            verify_host_keys: true,
            known_hosts: vec![accepted.clone()],
            ..Default::default()
        };
        let profile = SessionSftpDialProfile::new(
            "term-1",
            route,
            None,
            vec![accepted],
            "auto",
            active,
            rx,
        );

        let expected = PoolEndpointInput {
            hostname: "target.example".into(),
            port: 22,
            verify_host_keys: true,
            known_hosts: vec![current],
            ..Default::default()
        };

        let err = profile
            .open_dedicated_sftp(
                DedicatedSftpRequest {
                    expected_endpoint: Some(expected),
                    ..Default::default()
                },
                |_| async { panic!("must not dial when trust is revoked") },
                |_| async {},
            )
            .await
            .expect_err("must fail closed");

        assert_eq!(err.code, CODE_HOST_KEY_UNVERIFIED);
        assert!(err.message.contains("Reconnect the terminal"));
    }

    #[test]
    fn dedicated_route_matching_enforces_boundaries_and_otp_alias() {
        let active = Arc::new(AtomicBool::new(true));
        let (_tx, rx) = watch::channel(false);
        let saved = PoolEndpointInput {
            host_id: "vault".into(),
            hostname: "gateway.example".into(),
            port: 22,
            username: "root".into(),
            auth_method: "password".into(),
            password: String::new(),
            verify_host_keys: true,
            ..Default::default()
        };
        let mut live = saved.clone();
        live.password = "captured-otp".into();

        let profile = SessionSftpDialProfile::new(
            "term-1",
            live.clone(),
            Some(&saved),
            vec![],
            "auto",
            active,
            rx,
        );
        assert!(profile.matches_dedicated_sftp_endpoint(&saved));
        assert!(profile.matches_dedicated_sftp_endpoint(&live));

        let mut wrong_host = saved.clone();
        wrong_host.hostname = "other.example".into();
        assert!(!profile.matches_dedicated_sftp_endpoint(&wrong_host));

        let mut wrong_fwd = saved.clone();
        wrong_fwd.agent_forwarding = true;
        assert!(!profile.matches_dedicated_sftp_endpoint(&wrong_fwd));
    }

    #[tokio::test]
    async fn dial_session_sftp_on_pool_acquires_and_releases_sftp_lease() {
        #[derive(Clone)]
        struct DummyConn(Arc<AtomicUsize>);
        impl PoolConnection for DummyConn {
            fn is_healthy(&self) -> bool {
                true
            }
            fn remote_ssh_version(&self) -> String {
                "SSH-2.0-OpenSSH_9.6".into()
            }
            fn close_connection(&self, _reason: &str) {
                self.0.fetch_add(1, Ordering::AcqRel);
            }
        }

        let pool = SshTransportPool::<DummyConn>::new(60_000, 24);
        let conn = DummyConn(Arc::new(AtomicUsize::new(0)));
        let ep = PoolEndpointInput {
            hostname: "sftp-pool.example".into(),
            port: 22,
            username: "user".into(),
            ..Default::default()
        };
        let mut sh = ConnectionLeaseHolder::new("term-1", LeaseKind::Shell);
        let handle = pool
            .create_connection_ref(&mut sh, conn, vec![], normalize_endpoint(&ep))
            .unwrap();

        // Successful SFTP subsystem open keeps an sftp lease (total = 2).
        let (chan, lease_id) =
            dial_session_sftp_on_pool(&pool, &handle.id, "sftp-1", |_| async { Ok("sftp-ok") })
                .await
                .unwrap();
        assert_eq!(chan, "sftp-ok");
        assert_eq!(pool.get_transport_stats().leases, 2);

        // Failed SFTP subsystem open releases its sftp lease immediately.
        let err = dial_session_sftp_on_pool(&pool, &handle.id, "sftp-2", |_| async {
            Err::<&str, _>(TransportError::Io("subsystem rejected".into()))
        })
        .await
        .expect_err("must propagate error");
        assert!(err.to_string().contains("subsystem rejected"));
        assert_eq!(pool.get_transport_stats().leases, 2);

        pool.return_transport(&lease_id);
        assert_eq!(pool.get_transport_stats().leases, 1);
    }
}
