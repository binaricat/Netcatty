//! Shared SSH transport registry (`electron/bridges/sshConnectionPool.cjs`).
//!
//! OpenSSH ControlPersist-style lifecycle model:
//! - Consumers borrow typed leases (`shell`, `sftp`, `transfer`, `forward`, `monitor`, `channel`).
//! - Returning a lease drops the count; when no leases remain, the transport enters
//!   idle park for a configurable TTL (5 min default; 0 = keep until app quit / discard).
//! - A later borrow against a compatible canonical endpoint wakes an idle transport.
//! - Concurrent compatible dials coalesce via `begin_transport_dial` / `wait_for_transport_dial`
//!   / `complete_transport_dial` / `fail_transport_dial`.
//! - Jump-host `chain_connections` are torn down ONLY when the final shared transport dies.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use sha2::{Digest, Sha256};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::ssh::idle_park_policy::remote_allows_idle_parked_shell_reuse;
use crate::ssh::SshClientConnection;
use crate::types::{
    HostAlgorithmOverrides, HostKeyPolicy, KnownHostRecord, ProxyConfig, SshAuthMethod,
    SshConnectConfig,
};


mod endpoint;
mod inner;
mod operations_a;
mod operations_b;

pub use endpoint::*;
pub use inner::{
    ConnectionLeaseHolder, DialCoordination, LeaseRecord, PendingShellReconnectRisk,
    PooledTransportHandle, ReturnOutcome, TransportStats,
};
pub use operations_b::global_ssh_pool;
#[allow(unused_imports)]
use self::{endpoint::*, inner::*};

/// Thread-safe SSH transport pool with ControlPersist idle parking, LRU eviction,
/// concurrent dial coalescing, and jump-chain lifecycle ownership.
pub struct SshTransportPool<C: PoolConnection> {
    inner: Arc<Mutex<PoolInner<C>>>,
}

/// A connection points back to its registry without keeping that registry alive.
#[derive(Clone)]
pub(super) struct ConnectionRegistration {
    pub(super) id: String,
    pool: std::sync::Weak<Mutex<PoolInner<Arc<SshClientConnection>>>>,
}

impl ConnectionRegistration {
    pub(super) fn pool(&self) -> Option<SshTransportPool<Arc<SshClientConnection>>> {
        self.pool.upgrade().map(|inner| SshTransportPool { inner })
    }

    pub(super) fn resolve(self) -> Option<(SshTransportPool<Arc<SshClientConnection>>, String)> {
        Some((self.pool()?, self.id))
    }
}

impl SshTransportPool<Arc<SshClientConnection>> {
    pub(super) fn registration(&self, id: String) -> ConnectionRegistration {
        ConnectionRegistration { id, pool: Arc::downgrade(&self.inner) }
    }
}

impl<C: PoolConnection> Clone for SshTransportPool<C> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}


#[cfg(test)]
mod live_channels;


#[cfg(test)]
#[path = "pool/pool_tests.rs"]
mod pool_tests;
