//! Host-only byte stream broker for `network.byte-streams` and `network.host-byte-streams`.
//! Provides direct TCP/TLS streams and Vault SSH direct-tcpip tunnel streams with
//! credit-based backpressure, connection quotas, idle/lifetime timeouts, and clean teardown.

pub mod endpoint;
pub mod http;
mod stream_actor;
pub mod tls;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use serde_json::{Value as Json, json};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use self::endpoint::{StreamEndpoint, StreamTransport, canonicalize_stream_endpoint, resolve_and_validate_dns};
use self::stream_actor::{ActiveStream, ActorConfig, RawStream, StreamCommand, spawn_stream_actor};
use self::tls::{TlsConnectOptions, connect_tls};
use crate::ssh::{HostKeyStore, SshClientConnection, pool::LeaseKind};
use crate::types::{SshConnectConfig, TransportEvent};

#[derive(Debug, Clone, Copy)]
pub struct ByteStreamLimits {
    pub connections_per_runtime: usize,
    pub connections_total: usize,
    pub chunk_bytes: usize,
    pub window_bytes: usize,
    pub connection_bytes: u64,
    pub direct_connect_timeout: Duration,
    pub host_connect_timeout: Duration,
    pub idle_timeout: Duration,
    pub lifetime_timeout: Duration,
}

impl Default for ByteStreamLimits {
    fn default() -> Self {
        Self {
            connections_per_runtime: 24,
            connections_total: 128,
            chunk_bytes: 65_536,
            window_bytes: 262_144,
            connection_bytes: 536_870_912,
            direct_connect_timeout: Duration::from_secs(10),
            host_connect_timeout: Duration::from_secs(120),
            idle_timeout: Duration::from_secs(1_800),
            lifetime_timeout: Duration::from_secs(28_800),
        }
    }
}

#[derive(Debug, Clone)]
pub struct OpenedByteStream {
    pub handle_id: String,
    pub endpoint: String,
    pub window_bytes: usize,
    pub host_binding_token: Option<String>,
}

struct StreamEntry {
    plugin_id: String,
    runtime_id: u64,
    tx: mpsc::Sender<StreamCommand>,
    cancel: CancellationToken,
}

struct BrokerState {
    closed: bool,
    entries: HashMap<String, StreamEntry>,
}

/// Thread-safe host broker managing all active plugin byte streams.
pub struct ByteStreamBroker {
    limits: ByteStreamLimits,
    state: Arc<Mutex<BrokerState>>,
}

impl Default for ByteStreamBroker {
    fn default() -> Self {
        Self::new(ByteStreamLimits::default())
    }
}

impl ByteStreamBroker {
    pub fn new(limits: ByteStreamLimits) -> Self {
        Self {
            limits,
            state: Arc::new(Mutex::new(BrokerState {
                closed: false,
                entries: HashMap::new(),
            })),
        }
    }

    pub fn active_count(&self) -> usize {
        self.state.lock().entries.len()
    }

    fn reserve_slot(&self, plugin_id: &str, runtime_id: u64) -> Result<(), &'static str> {
        let guard = self.state.lock();
        if guard.closed {
            return Err("Byte stream broker stopped");
        }
        let runtime_count = guard
            .entries
            .values()
            .filter(|e| e.plugin_id == plugin_id && e.runtime_id == runtime_id)
            .count();
        if runtime_count >= self.limits.connections_per_runtime
            || guard.entries.len() >= self.limits.connections_total
        {
            return Err("Byte stream connection limit exceeded");
        }
        Ok(())
    }

    fn insert_stream(
        &self,
        plugin_id: &str,
        runtime_id: u64,
        endpoint: &StreamEndpoint,
        stream: ActiveStream,
        connect_timeout: Duration,
        stop: &CancellationToken,
        host_binding_token: Option<String>,
    ) -> Result<OpenedByteStream, &'static str> {
        let handle_id = format!("bs_{}", uuid::Uuid::new_v4().simple());
        let child_cancel = stop.child_token();
        let state_ref = Arc::clone(&self.state);
        let cleanup_id = handle_id.clone();
        let actor_cfg = ActorConfig {
            chunk_bytes: self.limits.chunk_bytes,
            connection_bytes: self.limits.connection_bytes,
            connect_timeout,
            idle_timeout: self.limits.idle_timeout,
            lifetime_timeout: self.limits.lifetime_timeout,
        };
        let tx = spawn_stream_actor(
            stream,
            endpoint.host.clone(),
            actor_cfg,
            child_cancel.clone(),
            Box::new(move || {
                state_ref.lock().entries.remove(&cleanup_id);
            }),
        );
        let mut guard = self.state.lock();
        if guard.closed || stop.is_cancelled() {
            child_cancel.cancel();
            return Err("Byte stream connection cancelled");
        }
        let runtime_count = guard
            .entries
            .values()
            .filter(|e| e.plugin_id == plugin_id && e.runtime_id == runtime_id)
            .count();
        if runtime_count >= self.limits.connections_per_runtime
            || guard.entries.len() >= self.limits.connections_total
        {
            child_cancel.cancel();
            return Err("Byte stream connection limit exceeded");
        }
        guard.entries.insert(
            handle_id.clone(),
            StreamEntry {
                plugin_id: plugin_id.to_owned(),
                runtime_id,
                tx,
                cancel: child_cancel,
            },
        );
        Ok(OpenedByteStream {
            handle_id,
            endpoint: endpoint.endpoint.clone(),
            window_bytes: self.limits.window_bytes,
            host_binding_token,
        })
    }

    /// Open a direct TCP or TLS byte stream with DNS pinning, SSRF guards, and timeout.
    /// `local_approved` MUST come from a host-verified user decision, NEVER from plugin params.
    pub async fn connect_direct(
        &self,
        plugin_id: &str,
        runtime_id: u64,
        params: &Json,
        local_approved: bool,
        stop: CancellationToken,
    ) -> Result<OpenedByteStream, &'static str> {
        let raw_endpoint = params["endpoint"]
            .as_str()
            .ok_or("Byte stream endpoint is invalid")?;
        let target = canonicalize_stream_endpoint(raw_endpoint)?;
        self.reserve_slot(plugin_id, runtime_id)?;

        let tls_opts = parse_tls_options(params);
        let timeout = self.limits.direct_connect_timeout;

        let active = tokio::select! {
            biased;
            _ = stop.cancelled() => return Err("Byte stream connection cancelled"),
            res = tokio::time::timeout(timeout, async {
                let addr = resolve_and_validate_dns(&target, local_approved, &stop).await?;
                let tcp = TcpStream::connect(addr)
                    .await
                    .map_err(|_| "Byte stream transport failed")?;
                let _ = tcp.set_nodelay(true);
                let raw = RawStream::Tcp(tcp);
                if target.transport == StreamTransport::Tls {
                    let (tls_stream, _) = connect_tls(raw, &target.host, &tls_opts).await?;
                    Ok::<ActiveStream, &'static str>(ActiveStream::Tls(Box::new(tls_stream)))
                } else {
                    Ok(ActiveStream::Plain(raw))
                }
            }) => match res {
                Ok(inner) => inner?,
                Err(_) => return Err("Byte stream connect timeout"),
            }
        };

        self.insert_stream(plugin_id, runtime_id, &target, active, timeout, &stop, None)
    }

    /// Open a byte stream tunneled over a Vault SSH host via `direct-tcpip`.
    /// Reuses GPUI's SSH connection pool and NEVER exposes SSH credentials to plugins.
    pub async fn connect_via_ssh(
        &self,
        plugin_id: &str,
        runtime_id: u64,
        config: SshConnectConfig,
        store: Arc<dyn HostKeyStore>,
        params: &Json,
        host_binding_token: Option<String>,
        stop: CancellationToken,
    ) -> Result<OpenedByteStream, &'static str> {
        let raw_endpoint = params["endpoint"]
            .as_str()
            .ok_or("Host stream destination is invalid")?;
        let target = canonicalize_stream_endpoint(raw_endpoint)?;
        self.reserve_slot(plugin_id, runtime_id)?;

        let tls_opts = parse_tls_options(params);
        let timeout = self.limits.host_connect_timeout;
        let known = store.records_for_reuse();
        let (event_tx, event_rx) = async_channel::bounded(32);
        let dial_cancel = stop.child_token();
        let _drop_guard = dial_cancel.clone().drop_guard();

        let dial_fut = SshClientConnection::connect_or_reuse_leased(
            &config,
            store,
            &known,
            event_tx,
            false,
            LeaseKind::Forward,
            format!("plugin-stream-{}", uuid::Uuid::new_v4()),
            Some(dial_cancel.clone()),
        );
        tokio::pin!(dial_fut);
        let timer = tokio::time::sleep(timeout);
        tokio::pin!(timer);

        let (conn, lease) = loop {
            tokio::select! {
                biased;
                _ = stop.cancelled() => return Err("Byte stream connection cancelled"),
                _ = &mut timer => return Err("Byte stream connect timeout"),
                res = &mut dial_fut => break res.map_err(|_| "SSH tunnel connection failed")?,
                Ok(event) = event_rx.recv() => {
                    if matches!(event, TransportEvent::Prompt(_)) {
                        return Err("Open this host in a terminal to complete SSH verification first");
                    }
                }
            }
        };

        if conn.is_single_channel() || stop.is_cancelled() {
            return Err("SSH channel unavailable");
        }

        let channel = tokio::select! {
            biased;
            _ = stop.cancelled() => return Err("Byte stream connection cancelled"),
            _ = &mut timer => return Err("Byte stream connect timeout"),
            res = conn.open_direct_tcpip(&target.host, target.port, "127.0.0.1", 0) => {
                res.map_err(|_| "SSH tunnel destination refused connection")?
            }
        };

        let raw = RawStream::Ssh {
            stream: channel.into_stream(),
            _lease: Some(Box::new(lease)),
        };
        let active = if target.transport == StreamTransport::Tls {
            let (tls_stream, _) = tokio::select! {
                biased;
                _ = stop.cancelled() => return Err("Byte stream connection cancelled"),
                _ = &mut timer => return Err("Byte stream connect timeout"),
                res = connect_tls(raw, &target.host, &tls_opts) => res?,
            };
            ActiveStream::Tls(Box::new(tls_stream))
        } else {
            ActiveStream::Plain(raw)
        };

        self.insert_stream(
            plugin_id,
            runtime_id,
            &target,
            active,
            timeout,
            &stop,
            host_binding_token,
        )
    }

    fn lookup_tx(
        &self,
        plugin_id: &str,
        runtime_id: u64,
        handle_id: &str,
    ) -> Result<mpsc::Sender<StreamCommand>, &'static str> {
        let guard = self.state.lock();
        let entry = guard
            .entries
            .get(handle_id)
            .filter(|e| e.plugin_id == plugin_id && e.runtime_id == runtime_id)
            .ok_or("Byte stream handle does not belong to this runtime")?;
        Ok(entry.tx.clone())
    }

    pub async fn read(
        &self,
        plugin_id: &str,
        runtime_id: u64,
        handle_id: &str,
    ) -> Result<Option<Vec<u8>>, &'static str> {
        let tx = self.lookup_tx(plugin_id, runtime_id, handle_id)?;
        let (reply_tx, reply_rx) = oneshot::channel();
        tx.send(StreamCommand::Read(reply_tx))
            .await
            .map_err(|_| "Byte stream closed")?;
        reply_rx.await.map_err(|_| "Byte stream closed")?
    }

    pub async fn write(
        &self,
        plugin_id: &str,
        runtime_id: u64,
        handle_id: &str,
        data: Vec<u8>,
    ) -> Result<(), &'static str> {
        if data.is_empty() {
            return Err("Byte stream chunk size is invalid");
        }
        let tx = self.lookup_tx(plugin_id, runtime_id, handle_id)?;
        // Chunk writes exceeding chunk_bytes cleanly so large DB packets succeed under bounded memory.
        for chunk in data.chunks(self.limits.chunk_bytes) {
            let (reply_tx, reply_rx) = oneshot::channel();
            tx.send(StreamCommand::Write(chunk.to_vec(), reply_tx))
                .await
                .map_err(|_| "Byte stream closed")?;
            reply_rx.await.map_err(|_| "Byte stream closed")??;
        }
        Ok(())
    }

    pub async fn end_write(
        &self,
        plugin_id: &str,
        runtime_id: u64,
        handle_id: &str,
    ) -> Result<(), &'static str> {
        let tx = self.lookup_tx(plugin_id, runtime_id, handle_id)?;
        let (reply_tx, reply_rx) = oneshot::channel();
        tx.send(StreamCommand::EndWrite(reply_tx))
            .await
            .map_err(|_| "Byte stream closed")?;
        reply_rx.await.map_err(|_| "Byte stream closed")?
    }

    pub async fn upgrade_tls(
        &self,
        plugin_id: &str,
        runtime_id: u64,
        handle_id: &str,
        params: &Json,
    ) -> Result<Json, &'static str> {
        let tx = self.lookup_tx(plugin_id, runtime_id, handle_id)?;
        let opts = parse_tls_options(params);
        let (reply_tx, reply_rx) = oneshot::channel();
        tx.send(StreamCommand::UpgradeTls(opts, reply_tx))
            .await
            .map_err(|_| "Byte stream closed")?;
        let info = reply_rx.await.map_err(|_| "Byte stream closed")??;
        let mut out = json!({
            "upgraded": info.upgraded,
            "authorized": info.authorized,
        });
        if let Some(proto) = info.protocol {
            out["protocol"] = json!(proto);
        }
        if let Some(fp) = info.fingerprint256 {
            out["fingerprint256"] = json!(fp);
        }
        Ok(out)
    }

    /// Attach a durable SSH grant after the broker has opened the stream.
    /// A new grant can only be issued after a successful connection.
    pub fn bind_revocation(
        &self,
        plugin_id: &str,
        runtime_id: u64,
        handle_id: &str,
        revoked: CancellationToken,
    ) -> Result<(), &'static str> {
        self.attach_revocation(plugin_id, runtime_id, handle_id, revoked, None)
    }

    /// Keep monitoring the generation of an accepted one-off connection
    /// even after a later picker replaces the short-lived target list.
    pub fn bind_selection(
        &self,
        plugin_id: &str,
        runtime_id: u64,
        handle_id: &str,
        selection: Arc<super::HostPicker>,
    ) -> Result<(), &'static str> {
        self.attach_revocation(plugin_id, runtime_id, handle_id, selection.cancellation(), Some(selection))
    }

    fn attach_revocation(
        &self,
        plugin_id: &str,
        runtime_id: u64,
        handle_id: &str,
        revoked: CancellationToken,
        selection: Option<Arc<super::HostPicker>>,
    ) -> Result<(), &'static str> {
        let cancel = self.state.lock().entries.get(handle_id)
            .filter(|e| e.plugin_id == plugin_id && e.runtime_id == runtime_id)
            .map(|e| e.cancel.clone()).ok_or("Byte stream closed")?;
        if revoked.is_cancelled() {
            cancel.cancel();
            return Err("Tunnel binding revoked");
        }
        tokio::spawn(async move {
            tokio::select! {
                _ = cancel.cancelled() => {},
                _ = revoked.cancelled() => cancel.cancel(),
            }
            drop(selection);
        });
        Ok(())
    }

    pub fn close(&self, plugin_id: &str, runtime_id: u64, handle_id: &str) {
        let entry = {
            let mut guard = self.state.lock();
            match guard.entries.get(handle_id) {
                Some(e) if e.plugin_id == plugin_id && e.runtime_id == runtime_id => {
                    guard.entries.remove(handle_id)
                }
                _ => None,
            }
        };
        if let Some(entry) = entry {
            let _ = entry.tx.try_send(StreamCommand::Close);
            entry.cancel.cancel();
        }
    }

    pub fn release_plugin(&self, plugin_id: &str) {
        let to_close: Vec<StreamEntry> = {
            let mut guard = self.state.lock();
            let keys: Vec<String> = guard
                .entries
                .iter()
                .filter(|(_, e)| e.plugin_id == plugin_id)
                .map(|(k, _)| k.clone())
                .collect();
            keys.into_iter()
                .filter_map(|k| guard.entries.remove(&k))
                .collect()
        };
        for entry in to_close {
            let _ = entry.tx.try_send(StreamCommand::Close);
            entry.cancel.cancel();
        }
    }

    pub fn release_runtime(&self, plugin_id: &str, runtime_id: u64) {
        let to_close: Vec<StreamEntry> = {
            let mut guard = self.state.lock();
            let keys: Vec<String> = guard
                .entries
                .iter()
                .filter(|(_, e)| e.plugin_id == plugin_id && e.runtime_id == runtime_id)
                .map(|(k, _)| k.clone())
                .collect();
            keys.into_iter()
                .filter_map(|k| guard.entries.remove(&k))
                .collect()
        };
        for entry in to_close {
            let _ = entry.tx.try_send(StreamCommand::Close);
            entry.cancel.cancel();
        }
    }

    pub fn release_all(&self) {
        let entries: Vec<StreamEntry> = {
            let mut guard = self.state.lock();
            guard.entries.drain().map(|(_, e)| e).collect()
        };
        for entry in entries {
            let _ = entry.tx.try_send(StreamCommand::Close);
            entry.cancel.cancel();
        }
    }

    pub fn shutdown(&self) {
        let entries: Vec<StreamEntry> = {
            let mut guard = self.state.lock();
            guard.closed = true;
            guard.entries.drain().map(|(_, e)| e).collect()
        };
        for entry in entries {
            let _ = entry.tx.try_send(StreamCommand::Close);
            entry.cancel.cancel();
        }
    }
}

fn parse_tls_options(params: &Json) -> TlsConnectOptions {
    TlsConnectOptions {
        servername: params["servername"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 255)
            .map(str::to_owned),
        allow_self_signed: params["allowSelfSigned"].as_bool().unwrap_or(false),
        ca_pem: params["caPem"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned),
    }
}

#[cfg(test)]
mod byte_streams_tests;
