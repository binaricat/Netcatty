//! Real SSH Local (`-L`), Remote (`-R`), and Dynamic SOCKS5 (`-D`) port-forwarding service
//! over `russh` channels with authoritative listener cleanup, live byte/connection telemetry,
//! and optional auto-reconnect.

use std::collections::HashMap;
mod remote;
mod socks5;
mod reconnect;
use reconnect::{retryable, backoff_seconds};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use parking_lot::RwLock;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::ssh::{HostKeyStore, InMemoryHostKeyStore, SshClientConnection};
use crate::traits::PortForwardService;
#[cfg(test)]
mod stop_tests;
use crate::types::{
    PortForwardKind, PortForwardRule, PortForwardRuntimeState, PortForwardStatus, SshConnectConfig,
    TransportError,
};

struct ForwardSshConnection {
    connection: Arc<SshClientConnection>,
    lease: Option<crate::ssh::SshChannelLease>,
    freshly_dialed: bool,
}

struct ActiveTunnel {
    cancel: CancellationToken,
    state: Arc<TunnelMetrics>,
    task: JoinHandle<Result<(), TransportError>>,
}

type StopReply = tokio::sync::oneshot::Sender<Result<(), TransportError>>;

struct TunnelMetrics {
    rule_id: String,
    auto_reconnect: AtomicBool,
    network_restored: tokio::sync::watch::Sender<()>,
    generation: u64,
    remote_stop: RwLock<Option<async_channel::Sender<StopReply>>>,
    status: RwLock<PortForwardStatus>,
    bound_port: RwLock<Option<u16>>,
    active_connections: AtomicU32,
    bytes_sent: AtomicU64,
    bytes_received: AtomicU64,
    error: RwLock<Option<String>>,
}

impl TunnelMetrics {
    fn new(rule_id: String) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            rule_id,
            auto_reconnect: AtomicBool::new(false),
            network_restored: tokio::sync::watch::channel(()).0,
            generation: NEXT.fetch_add(1, Ordering::Relaxed),
            remote_stop: RwLock::new(None),
            status: RwLock::new(PortForwardStatus::Connecting),
            bound_port: RwLock::new(None),
            active_connections: AtomicU32::new(0),
            bytes_sent: AtomicU64::new(0),
            bytes_received: AtomicU64::new(0),
            error: RwLock::new(None),
        }
    }

    fn snapshot(&self) -> PortForwardRuntimeState {
        PortForwardRuntimeState {
            rule_id: self.rule_id.clone(),
            generation: self.generation,
            status: *self.status.read(),
            bound_port: *self.bound_port.read(),
            active_connections: self.active_connections.load(Ordering::Relaxed),
            bytes_sent: self.bytes_sent.load(Ordering::Relaxed),
            bytes_received: self.bytes_received.load(Ordering::Relaxed),
            error: self.error.read().clone(),
        }
    }
}

/// Authoritative SSH Port Forwarding manager implementing `PortForwardService`.
/// Regression guard #15 (#3838, #682): reuses the exact same `SshClientConnection`
/// builder (proxy, jump chain, `legacy_algorithms`, `skip_ecdsa_host_key`, keepalive)
/// and guarantees TCP listener teardown on `stop()` / `Drop`.
pub struct SshPortForwardService {
    browser_loopback: bool,
    host_key_store: Arc<dyn HostKeyStore>,
    tunnels: Arc<RwLock<HashMap<String, ActiveTunnel>>>,
    updates_tx: async_channel::Sender<PortForwardRuntimeState>,
    updates_rx: async_channel::Receiver<PortForwardRuntimeState>,
    reconnect_nudge: Arc<tokio::sync::Notify>,
}

impl SshPortForwardService {
    pub fn new(host_key_store: Arc<dyn HostKeyStore>) -> Self {
        let (updates_tx, updates_rx) = async_channel::bounded(256);
        Self {
            browser_loopback: false,
            host_key_store,
            tunnels: Arc::default(),
            updates_tx,
            updates_rx,
            reconnect_nudge: Arc::new(tokio::sync::Notify::new()),
        }
    }

    /// An online edge resets backoff even when the next handshake is already
    /// running. A stopped or disabled rule must not be started by network recovery.
    pub fn network_restored(&self) {
        for tunnel in self.tunnels.read().values() {
            if tunnel.state.auto_reconnect.load(Ordering::Relaxed)
                && !tunnel.cancel.is_cancelled()
                && matches!(*tunnel.state.status.read(), PortForwardStatus::Reconnecting | PortForwardStatus::Connecting)
            {
                tunnel.state.network_restored.send_replace(());
            }
        }
    }

    /// A manual retry only wakes pending timers and keeps the backoff count.
    pub fn nudge_reconnecting(&self) {
        self.reconnect_nudge.notify_waiters();
    }

    pub(crate) fn for_host_browser(store: Arc<dyn HostKeyStore>) -> Self {
        let mut service = Self::new(store);
        service.browser_loopback = true;
        service
    }

    pub async fn start_interactive(
        &self,
        rule: &PortForwardRule,
        cfg: &SshConnectConfig,
        existing: Option<Arc<SshClientConnection>>,
        events: async_channel::Sender<crate::types::TransportEvent>,
    ) -> Result<PortForwardRuntimeState, TransportError> {
        self.begin_interactive(rule, cfg, existing, events)
            .await
            .unwrap_or(Err(TransportError::Cancelled))
    }

    pub fn begin_interactive(
        &self,
        rule: &PortForwardRule,
        cfg: &SshConnectConfig,
        existing: Option<Arc<SshClientConnection>>,
        events: async_channel::Sender<crate::types::TransportEvent>,
    ) -> tokio::sync::oneshot::Receiver<Result<PortForwardRuntimeState, TransportError>> {
        self.begin_interactive_with_store(rule, cfg, existing, events, self.host_key_store.clone())
    }

    pub fn tracked_rule_ids(&self) -> Vec<String> {
        self.tunnels.read().keys().cloned().collect()
    }

    /// Update a saved rule without interrupting an established tunnel.
    pub fn set_auto_reconnect(&self, id: &str, enabled: bool) {
        if let Some(tunnel) = self.tunnels.read().get(id) {
            tunnel.state.auto_reconnect.store(enabled, Ordering::Relaxed);
        }
    }

    pub fn rule_state(&self, id: &str) -> Option<PortForwardRuntimeState> {
        self.tunnels.read().get(id).map(|t| t.state.snapshot())
    }

    pub fn begin_interactive_with_store(
        &self,
        rule: &PortForwardRule,
        cfg: &SshConnectConfig,
        existing: Option<Arc<SshClientConnection>>,
        events: async_channel::Sender<crate::types::TransportEvent>,
        store: Arc<dyn HostKeyStore>,
    ) -> tokio::sync::oneshot::Receiver<Result<PortForwardRuntimeState, TransportError>> {
        let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
        let cancel = CancellationToken::new();
        let metrics = Arc::new(TunnelMetrics::new(rule.id.clone()));
        metrics.auto_reconnect.store(rule.auto_reconnect, Ordering::Relaxed);
        {
            let mut tunnels = self.tunnels.write();
            if let Some(previous) = tunnels.get(&rule.id) {
                if !previous.task.is_finished()
                    && *previous.state.status.read() != PortForwardStatus::Error
                {
                    let _ = ready_tx.send(Ok(previous.state.snapshot()));
                    return ready_rx;
                }
                previous.cancel.cancel();
            }
            let run = TunnelRun {
                tunnels: Arc::downgrade(&self.tunnels),
                browser_loopback: self.browser_loopback,
                rule: rule.clone(),
                cfg: cfg.clone(),
                store,
                events,
                updates: self.updates_tx.clone(),
                cancel: cancel.clone(),
                metrics: metrics.clone(),
                reconnect_nudge: Arc::clone(&self.reconnect_nudge),
            };
            let task = tokio::spawn(run.supervise(existing, ready_tx));
            tunnels.insert(
                rule.id.clone(),
                ActiveTunnel {
                    cancel,
                    state: metrics,
                    task,
                },
            );
        }
        ready_rx
    }
}
impl Default for SshPortForwardService {
    fn default() -> Self {
        Self::new(Arc::new(InMemoryHostKeyStore::new()))
    }
}
#[async_trait]
impl PortForwardService for SshPortForwardService {
    async fn start(
        &self,
        rule: &PortForwardRule,
        cfg: &SshConnectConfig,
    ) -> Result<PortForwardRuntimeState, TransportError> {
        let (tx, rx) = async_channel::unbounded();
        tokio::spawn(async move {
            while let Ok(event) = rx.recv().await {
                // Noninteractive callers can only use configured credentials and trusted hosts.
                // Dropping an unanswered challenge releases its responder immediately.
                drop(event);
            }
        });
        self.start_interactive(rule, cfg, None, tx).await
    }
    async fn stop(&self, rule_id: &str) -> Result<(), TransportError> {
        self.stop_generation(rule_id, self.rule_state(rule_id).map(|s| s.generation)).await
    }
    async fn stop_all(&self) -> Result<(), TransportError> {
        let mut errors = vec![];
        for state in self.snapshot().await {
            if let Err(e) = self.stop_generation(&state.rule_id, Some(state.generation)).await {
                errors.push(e.to_string());
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(TransportError::Io(errors.join("\n")))
        }
    }
    async fn snapshot(&self) -> Vec<PortForwardRuntimeState> {
        self.tunnels.read().values().map(|t| t.state.snapshot()).collect()
    }
    fn subscribe(&self) -> async_channel::Receiver<PortForwardRuntimeState> {
        self.updates_rx.clone()
    }
}

impl SshPortForwardService {
    pub async fn stop_generation(&self, rule_id: &str, expected: Option<u64>) -> Result<(), TransportError> {
        let Some(state) = self.tunnels.read().get(rule_id).map(|t| t.state.clone()) else {
            return Ok(());
        };
        if expected != Some(state.generation) {
            return Err(TransportError::Cancelled);
        }
        let remote = state.remote_stop.read().clone();
        if let Some(remote) = remote {
            // Only the caller times out. The listener still owns the SSH reply.
            let wait = async move {
                let (reply, result) = tokio::sync::oneshot::channel();
                remote.send(reply).await.ok()?;
                drop(remote);
                result.await.ok()
            };
            if let Some(outcome) = tokio::time::timeout(Duration::from_secs(8), wait)
                .await
                .map_err(|_| TransportError::Timeout("cancel remote listener".into()))?
            {
                return outcome;
            }
        }
        let removed = {
            let mut tunnels = self.tunnels.write();
            if !tunnels.get(rule_id).is_some_and(|t| Arc::ptr_eq(&state, &t.state)) {
                return Ok(());
            }
            tunnels.remove(rule_id)
        };
        if let Some(t) = removed {
            t.cancel.cancel();
            t.task
                .await
                .map_err(|e| TransportError::Io(e.to_string()))??;
            *t.state.status.write() = PortForwardStatus::Inactive;
            *t.state.bound_port.write() = None;
            *t.state.error.write() = None;
            let _ = self.updates_tx.try_send(t.state.snapshot());
        }
        Ok(())
    }
}
struct TunnelRun {
    tunnels: std::sync::Weak<RwLock<HashMap<String, ActiveTunnel>>>,
    browser_loopback: bool,
    rule: PortForwardRule,
    cfg: SshConnectConfig,
    store: Arc<dyn HostKeyStore>,
    events: async_channel::Sender<crate::types::TransportEvent>,
    updates: async_channel::Sender<PortForwardRuntimeState>,
    cancel: CancellationToken,
    metrics: Arc<TunnelMetrics>,
    reconnect_nudge: Arc<tokio::sync::Notify>,
}
impl TunnelRun {
    fn status(&self, status: PortForwardStatus, message: Option<String>) {
        *self.metrics.status.write() = status;
        *self.metrics.error.write() = message;
        let _ = self.updates.try_send(self.metrics.snapshot());
    }
    fn finish_inactive(&self) {
        if let Some(registry) = self.tunnels.upgrade() {
            let mut tunnels = registry.write();
            if tunnels.get(&self.rule.id).is_some_and(|t| Arc::ptr_eq(&t.state, &self.metrics)) {
                tunnels.remove(&self.rule.id);
                *self.metrics.bound_port.write() = None;
                self.status(PortForwardStatus::Inactive, None);
            }
        }
    }

    async fn acquire_connection(
        &self,
        source: Option<Arc<SshClientConnection>>,
        share: bool,
        force_fresh: bool,
    ) -> Result<ForwardSshConnection, TransportError> {
        use crate::ssh::pool::LeaseKind;

        if let Some(connection) = source.filter(|c| !c.is_disconnected()) {
            let lease = connection.channel_lease(LeaseKind::Forward, false)?;
            return Ok(ForwardSshConnection { connection, lease, freshly_dialed: false });
        }
        if share && !force_fresh && !self.cfg.single_channel_ssh {
            let known = self.store.records_for_reuse();
            let (connection, lease) = SshClientConnection::connect_or_reuse_leased(
                &self.cfg,
                self.store.clone(),
                &known,
                self.events.clone(),
                false,
                LeaseKind::Forward,
                format!("pf:{}", self.metrics.rule_id),
                Some(self.cancel.clone()),
            )
            .await?;
            return Ok(ForwardSshConnection {
                connection,
                lease: Some(lease),
                freshly_dialed: false,
            });
        }
        let connection = Arc::new(SshClientConnection::connect(
            &self.cfg, self.store.clone(), self.events.clone(),
        ).await?);
        Ok(ForwardSshConnection { connection, lease: None, freshly_dialed: true })
    }

    async fn supervise(
        self,
        mut reusable: Option<Arc<SshClientConnection>>,
        ready: tokio::sync::oneshot::Sender<Result<PortForwardRuntimeState, TransportError>>,
    ) -> Result<(), TransportError> {
        // Dedicated owners (e.g. the SSH host browser) supply an unregistered
        // connection. Their retries must stay independent of the shared pool.
        let share = !self.browser_loopback;
        let mut ready = Some(ready);
        let mut attempt = 0u32;
        let mut recovery = self.metrics.network_restored.subscribe();
        let mut force_fresh = false;
        loop {
            self.status(PortForwardStatus::Connecting, None);
            let acquired = tokio::select! {
                biased;
                _ = self.cancel.cancelled() => break,
                result = self.acquire_connection(reusable.take(), share, force_fresh) => result,
            };
            let failure = match acquired {
                Ok(mut ssh) => {
                    let mut remote_bind_denied = false;
                    let result = self.listen(&mut ssh, &mut ready, &mut attempt, &mut remote_bind_denied).await;
                    if ssh.freshly_dialed && ssh.lease.is_none() && !ssh.connection.is_invalidated() {
                        let _ = ssh.connection.disconnect().await;
                    }
                    if share && !ssh.freshly_dialed && remote_bind_denied && !self.cancel.is_cancelled() {
                        // A new SSH may allow remote forwarding. Local bind errors cannot
                        // be repaired by fresh authentication and must keep the original error.
                        force_fresh = true;
                        continue;
                    }
                    result
                }
                Err(e) => e,
            };
            force_fresh = false;
            *self.metrics.bound_port.write() = None;
            if self.cancel.is_cancelled() {
                return match failure {
                    TransportError::Cancelled => Ok(()),
                    other => Err(other),
                };
            }
            let message = failure.to_string();
            let enabled = self.metrics.auto_reconnect.load(Ordering::Relaxed);
            if !enabled && *self.metrics.status.read() == PortForwardStatus::Active {
                self.finish_inactive();
                break;
            }
            let should_retry = enabled && retryable(&failure);
            if let Some(tx) = ready.take() {
                let _ = tx.send(Err(failure));
            }
            if !should_retry {
                self.status(PortForwardStatus::Error, Some(message));
                break;
            }
            // Consume recovery during a dial without starting a second dial.
            if recovery.borrow_and_update().has_changed() {
                attempt = 0;
            }
            attempt = attempt.saturating_add(1);
            let seconds = backoff_seconds(attempt);
            // A subscriber can nudge immediately after observing Reconnecting.
            let wake = self.reconnect_nudge.notified();
            self.status(
                PortForwardStatus::Reconnecting,
                Some(format!(
                    "{message}. Reconnecting (attempt #{attempt}, next in {seconds}s)…"
                )),
            );
            tokio::select! {
                biased;
                _ = self.cancel.cancelled() => break,
                _ = recovery.changed() => attempt = 0,
                _ = wake => {}
                _ = tokio::time::sleep(Duration::from_secs(seconds)) => {}
            }
            // The rule may have been edited during the backoff interval.
            if !self.metrics.auto_reconnect.load(Ordering::Relaxed) {
                self.finish_inactive();
                break;
            }
        }
        Ok(())
    }
    async fn listen(
        &self,
        ssh: &mut ForwardSshConnection,
        ready: &mut Option<
            tokio::sync::oneshot::Sender<Result<PortForwardRuntimeState, TransportError>>,
        >,
        attempt: &mut u32,
        remote_bind_denied: &mut bool,
    ) -> TransportError {
        let conn = &ssh.connection;
        let bind = if self.rule.bind_address.is_empty() {
            "127.0.0.1"
        } else {
            self.rule.bind_address.as_str()
        };
        let cancel = self.cancel.child_token();
        let target = self.rule.remote_host.as_deref().zip(self.rule.remote_port);
        let mut disc = conn.subscribe_disconnect();
        let mut remote_clients = None;
        let (port, mut task) = match self.rule.kind {
            PortForwardKind::Local | PortForwardKind::Dynamic => {
                let listener = match TcpListener::bind((bind, self.rule.local_port)).await {
                    Ok(v) => v,
                    Err(e) => {
                        return TransportError::Io(format!(
                            "bind {bind}:{}: {e}",
                            self.rule.local_port
                        ));
                    }
                };
                let port = match listener.local_addr() {
                    Ok(v) => v.port(),
                    Err(e) => return e.into(),
                };
                let task = if self.rule.kind == PortForwardKind::Local {
                    let Some((host, target_port)) = target else {
                        return TransportError::Protocol("Missing forwarding destination".into());
                    };
                    // portForwardingBridge reports the rule listener to the SSH
                    // server, not the address of the client that connected to it.
                    spawn_local_forward_loop(
                        listener,
                        (bind.into(), port),
                        conn.clone(),
                        host.into(),
                        target_port,
                        self.metrics.clone(),
                        self.updates.clone(),
                        cancel.clone(),
                    )
                } else {
                    spawn_dynamic_socks5_loop(
                        self.browser_loopback,
                        bind.into(),
                        listener,
                        conn.clone(),
                        self.metrics.clone(),
                        self.updates.clone(),
                        cancel.clone(),
                    )
                };
                (port, Some(task))
            }
            PortForwardKind::Remote => {
                let Some((target, port)) = target else {
                    return TransportError::Protocol("Missing forwarding destination".into());
                };
                let target = target.to_owned();
                // A pending SSH global request cannot be cancelled individually.
                // Discard the transport on Stop or timeout so a late success
                // cannot leave an untracked listener on the server.
                let options = crate::ssh::bounded_channel::BoundedChannelOpenOptions::forward_in()
                    .with_cancel(cancel.clone());
                let allocated = match conn
                    .open_forward_in_bounded(bind, self.rule.local_port.into(), options)
                    .await
                {
                    Ok(0) => self.rule.local_port,
                    Ok(v) => v as u16,
                    Err(TransportError::Io(reason)) if !conn.is_disconnected() => {
                        *remote_bind_denied = true;
                        return TransportError::Connect(format!("remote tcpip_forward: {reason}"));
                    }
                    Err(error) => return error,
                };
                let (handler, clients) = remote::client_handler(
                    target,
                    port,
                    self.metrics.clone(),
                    self.updates.clone(),
                    cancel.clone(),
                );
                remote_clients = Some(clients);
                conn.set_forwarded_tcpip_handler(bind, allocated.into(), Some(handler));
                (allocated, None)
            }
        };
        let mut registration_error = None;
        if ssh.freshly_dialed && !self.browser_loopback && conn.can_register_shared_channel() && !self.cancel.is_cancelled() {
            match conn.channel_lease(crate::ssh::pool::LeaseKind::Forward, true) {
                Ok(lease) => ssh.lease = lease,
                Err(error) => registration_error = Some(error),
            }
        }
        let mut confirmed = None;
        if registration_error.is_none() && !self.cancel.is_cancelled() {
            let (stop, requests) = async_channel::bounded(1);
            if self.rule.kind == PortForwardKind::Remote {
                *self.metrics.remote_stop.write() = Some(stop);
            }
            *attempt = 0;
            *self.metrics.bound_port.write() = Some(port);
            self.status(PortForwardStatus::Active, None);
            if let Some(tx) = ready.take() {
                let _ = tx.send(Ok(self.metrics.snapshot()));
            }
            if self.rule.kind == PortForwardKind::Remote {
                // Keep the handler and shared connection alive until the peer accepts Stop.
                while !*disc.borrow() {
                    let reply = tokio::select! {
                        _ = self.cancel.cancelled() => break,
                        _ = disc.changed() => break,
                        Ok(reply) = requests.recv() => reply,
                    };
                    if reply.is_closed() {
                        continue;
                    }
                    let handle = conn.handle();
                    let request = handle.cancel_tcpip_forward(bind, port.into());
                    tokio::pin!(request);
                    let result = tokio::select! {
                        result = &mut request => result,
                        _ = self.cancel.cancelled() => {
                            // Drop must not leave a permanently pending task.
                            match tokio::time::timeout(Duration::from_secs(8), request).await {
                                Ok(result) => result,
                                Err(_) => break,
                            }
                        }
                    };
                    match result {
                        Ok(()) => {
                            confirmed = Some(reply);
                            self.cancel.cancel();
                            break;
                        }
                        Err(e) => {
                            let error = TransportError::Io(format!("cancel remote listener: {e}"));
                            let _ = reply.send(Err(error));
                        }
                    }
                }
                self.metrics.remote_stop.write().take();
            } else if !*disc.borrow() {
                tokio::select! {
                    _=self.cancel.cancelled()=>{},_=disc.changed()=>{},
                    _=async{if let Some(t)=task.as_mut(){let _=t.await;}else{std::future::pending::<()>().await;}}=>{task=None;}
                }
            }
        }
        cancel.cancel();
        if let Some(t) = task {
            let _ = t.await;
        }
        if let Some(clients) = remote_clients {
            conn.set_forwarded_tcpip_handler(bind, port.into(), None);
            clients.close();
            clients.wait().await;
            if let Some(reply) = confirmed {
                self.finish_inactive();
                let _ = reply.send(Ok(()));
            } else if !conn.is_disconnected() {
                match tokio::time::timeout(
                    Duration::from_secs(8),
                    conn.handle().cancel_tcpip_forward(bind, port.into()),
                )
                .await
                {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => {
                        conn.invalidate("unforward-error");
                        return TransportError::Io(format!("cancel remote listener: {e}"));
                    }
                    Err(_) => {
                        conn.invalidate("unforward-timeout");
                        return TransportError::Timeout("cancel remote listener".into());
                    }
                }
            }
        }
        if let Some(error) = registration_error {
            return error;
        }
        if self.cancel.is_cancelled() {
            TransportError::Cancelled
        } else {
            TransportError::Connect("SSH tunnel disconnected".into())
        }
    }
}
impl Drop for SshPortForwardService {
    fn drop(&mut self) {
        for (_, tunnel) in self.tunnels.write().drain() {
            tunnel.cancel.cancel();
            // Allow a borrowed SSH connection to release its server-side listener.
        }
    }
}

// ---------------------------------------------------------------------------
// Local (-L) Forward Loop
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn spawn_local_forward_loop(
    listener: TcpListener,
    origin: (Arc<str>, u16),
    conn: Arc<SshClientConnection>,
    remote_host: String,
    remote_port: u16,
    metrics: Arc<TunnelMetrics>,
    updates_tx: async_channel::Sender<PortForwardRuntimeState>,
    cancel: CancellationToken,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut clients = tokio::task::JoinSet::new();
        loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => break,
                _ = clients.join_next(), if !clients.is_empty() => {}
                accept_res = listener.accept() => {
                    let Ok((mut inbound, _)) = accept_res else {
                        break;
                    };
                    let _ = inbound.set_nodelay(true);
                    let conn_c = Arc::clone(&conn);
                    let rh = remote_host.clone();
                    let (source, source_port) = origin.clone();
                    let m = Arc::clone(&metrics);
                    let utx = updates_tx.clone();
                    let child_cancel = cancel.child_token();

                    clients.spawn(async move {
                        m.active_connections.fetch_add(1, Ordering::Relaxed);
                        let _ = utx.try_send(m.snapshot());

                        // Cancellation abandons just this channel, not the shared
                        // SSH connection. The bounded opener closes any late reply.
                        let forward = async {
                            let ch = conn_c.open_direct_tcpip(
                                &rh, remote_port, &source, source_port
                            ).await.ok()?;
                            tokio::io::copy_bidirectional(&mut inbound, &mut ch.into_stream()).await.ok()
                        };
                        tokio::select! {
                            biased;
                            _ = child_cancel.cancelled() => {}
                            result = forward => {
                                if let Some((sent, recv)) = result {
                                    m.bytes_sent.fetch_add(sent, Ordering::Relaxed);
                                    m.bytes_received.fetch_add(recv, Ordering::Relaxed);
                                }
                            }
                        }
                        m.active_connections.fetch_sub(1, Ordering::Relaxed);
                        let _ = utx.try_send(m.snapshot());
                    });
                }
            }
        }
        // Stop accepting first, then publish Inactive only after the clients
        // have dropped their sockets and recorded the final connection count.
        drop(listener);
        cancel.cancel();
        while clients.join_next().await.is_some() {}
    })
}

// ---------------------------------------------------------------------------
// Dynamic SOCKS5 (-D) Server Loop (RFC 1928)
// ---------------------------------------------------------------------------

fn spawn_dynamic_socks5_loop(
    browser_loopback: bool,
    bind: Arc<str>,
    listener: TcpListener,
    conn: Arc<SshClientConnection>,
    metrics: Arc<TunnelMetrics>,
    updates_tx: async_channel::Sender<PortForwardRuntimeState>,
    cancel: CancellationToken,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut clients = tokio::task::JoinSet::new();
        loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => break,
                _ = clients.join_next(), if !clients.is_empty() => {}
                accept_res = listener.accept() => {
                    let Ok((stream, peer)) = accept_res else { break; };
                    // The host browser uses a private SOCKS endpoint. Vault
                    // dynamic rules always advertise their bind address and 0.
                    let origin = if browser_loopback {
                        (Arc::from(peer.ip().to_string()), peer.port())
                    } else {
                        (bind.clone(), 0)
                    };
                    let conn_c = Arc::clone(&conn);
                    let m = Arc::clone(&metrics);
                    let utx = updates_tx.clone();
                    let child_cancel = cancel.child_token();
                    clients.spawn(async move {
                        m.active_connections.fetch_add(1, Ordering::Relaxed);
                        let _ = utx.try_send(m.snapshot());
                        let _ = handle_socks5_client(stream, origin, conn_c, Arc::clone(&m), child_cancel,browser_loopback).await;
                        m.active_connections.fetch_sub(1, Ordering::Relaxed);
                        let _ = utx.try_send(m.snapshot());
                    });
                }
            }
        }
        // Stop accepting first, then publish Inactive only after the clients
        // have dropped their sockets and recorded the final connection count.
        drop(listener);
        cancel.cancel();
        while clients.join_next().await.is_some() {}
    })
}

async fn handle_socks5_client(
    mut stream: TcpStream,
    origin: (Arc<str>, u16),
    conn: Arc<SshClientConnection>,
    metrics: Arc<TunnelMetrics>,
    cancel: CancellationToken,
    browser_loopback: bool,
) -> Result<(), TransportError> {
    let _ = stream.set_nodelay(true);

    let (dest_host, dest_port) = socks5::handshake(&mut stream, &cancel, Duration::from_secs(15)).await?;
    let dest_host = if browser_loopback {
        crate::host_browser::remote_loopback_destination(&dest_host).unwrap_or(&dest_host)
    } else {
        &dest_host
    };

    let (source, source_port) = origin;
    let opened = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(TransportError::Cancelled),
        result = conn.open_direct_tcpip(dest_host, dest_port, &source, source_port) => result,
    };
    let channel = match opened {
        Ok(ch) => ch,
        Err(err) => {
            let _ = stream
                .write_all(&[0x05, 0x05, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
                .await;
            return Err(err);
        }
    };

    stream
        .write_all(&[0x05, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
        .await?;
    stream.flush().await?;

    let mut ch_stream = channel.into_stream();
    tokio::select! {
        _ = cancel.cancelled() => {}
        res = tokio::io::copy_bidirectional(&mut stream, &mut ch_stream) => {
            if let Ok((sent, recv)) = res {
                metrics.bytes_sent.fetch_add(sent, Ordering::Relaxed);
                metrics.bytes_received.fetch_add(recv, Ordering::Relaxed);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ssh::InMemoryHostKeyStore;
    use crate::types::{HostKeyPolicy, PortForwardKind, PortForwardRule};

    #[tokio::test]
    async fn pf02_nudge_reconnecting_wakes_backoff_under_500ms() {
        // Bind and immediately drop a TCP listener so we get a guaranteed-refused loopback port.
        let probe = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dead_port = probe.local_addr().unwrap().port();
        drop(probe);

        let svc = SshPortForwardService::new(Arc::new(InMemoryHostKeyStore::new()));
        let updates = svc.subscribe();
        let (ev_tx, _ev_rx) = async_channel::bounded(16);
        let rule = PortForwardRule {
            id: "pf02-nudge-rule".into(),
            label: "PF02".into(),
            kind: PortForwardKind::Local,
            bind_address: "127.0.0.1".into(),
            local_port: 0,
            remote_host: Some("127.0.0.1".into()),
            remote_port: Some(8080),
            auto_reconnect: true,
        };
        let cfg = SshConnectConfig {
            hostname: "127.0.0.1".into(),
            port: dead_port,
            username: "nobody".into(),
            host_key_policy: HostKeyPolicy::AcceptAll,
            connect_timeout_secs: 2,
            ..Default::default()
        };

        let _ready = svc.begin_interactive(&rule, &cfg, None, ev_tx);

        // Wait for attempt #1 to enter Reconnecting (3s backoff).
        let first = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let st = updates.recv().await.unwrap();
                if st.status == PortForwardStatus::Reconnecting
                    && st.error.as_deref().is_some_and(|e| e.contains("attempt #1"))
                {
                    return st;
                }
            }
        })
        .await
        .expect("rule should enter Reconnecting attempt #1");
        assert!(first.error.as_deref().unwrap_or("").contains("next in 3s"));

        // Nudge! Attempt #2 must fire immediately (<500ms instead of sleeping 3s).
        let start = tokio::time::Instant::now();
        svc.nudge_reconnecting();
        let second = tokio::time::timeout(Duration::from_millis(500), async {
            loop {
                let st = updates.recv().await.unwrap();
                if st.status == PortForwardStatus::Reconnecting
                    && st.error.as_deref().is_some_and(|e| e.contains("attempt #2"))
                {
                    return st;
                }
            }
        })
        .await
        .expect("nudge_reconnecting must wake sleeping backoff within 500ms");
        assert!(start.elapsed() < Duration::from_millis(500));
        assert!(second.error.as_deref().unwrap_or("").contains("next in 6s"));

        let _ = svc.stop(&rule.id).await;
    }
}
