use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingShellReconnectRisk {
    pub old_shell_pids: Vec<String>,
    pub has_unknown_old_shell: bool,
}

#[derive(Debug, Clone)]
pub struct LeaseRecord {
    pub id: String,
    pub kind: LeaseKind,
    pub holder_id: Option<String>,
    pub active_shell_channel: bool,
    pub shell_pid: Option<String>,
    pub borrowed_at_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReturnOutcome {
    pub released: bool,
    pub ended: bool,
    pub idle: bool,
    pub remaining: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportStats {
    pub transports: usize,
    pub pending_dials: usize,
    pub live: usize,
    pub idle: usize,
    pub leases: usize,
    pub default_idle_ttl_ms: u64,
}

/// Snapshot of a pooled transport entry returned to callers.
#[derive(Clone)]
pub struct PooledTransportHandle<C: PoolConnection> {
    pub id: String,
    pub connection: C,
    pub endpoint: Option<NormalizedEndpoint>,
    pub endpoint_key: Option<String>,
}

/// Handle representing a single borrowed lease (supports `release_connection_ref`
/// / `return_transport` and `transfer_connection_ref`).
#[derive(Debug, Clone)]
pub struct ConnectionLeaseHolder {
    pub holder_id: String,
    pub transport_id: Option<String>,
    pub lease_id: Option<String>,
    pub kind: LeaseKind,
    pub active_shell_channel: bool,
    pub shell_pid: Option<String>,
}

impl ConnectionLeaseHolder {
    pub fn new(holder_id: impl Into<String>, kind: LeaseKind) -> Self {
        Self {
            holder_id: holder_id.into(),
            transport_id: None,
            lease_id: None,
            kind,
            active_shell_channel: kind == LeaseKind::Shell,
            shell_pid: None,
        }
    }
}

/// Result of `begin_transport_dial`.
pub enum DialCoordination<C: PoolConnection> {
    Reuse {
        transport: PooledTransportHandle<C>,
        endpoint: NormalizedEndpoint,
        kind: ReuseKind,
    },
    Join {
        dial_id: String,
        endpoint: NormalizedEndpoint,
        kind: ReuseKind,
        rx: broadcast::Receiver<Result<PooledTransportHandle<C>, String>>,
    },
    Leader {
        dial_id: String,
        endpoint: NormalizedEndpoint,
        kind: ReuseKind,
    },
}

pub(super) struct TransportEntry<C: PoolConnection> {
    pub(super) id: String,
    pub(super) connection: Option<C>,
    pub(super) chain_connections: Vec<Box<dyn ChainHopHandle>>,
    pub(super) leases: HashMap<String, LeaseRecord>,
    pub(super) endpoint: Option<NormalizedEndpoint>,
    pub(super) endpoint_key: Option<String>,
    pub(super) state: TransportState,
    pub(super) idle_ttl_ms: u64,
    pub(super) idle_since_ms: Option<u64>,
    pub(super) idle_deadline_ms: Option<u64>,
    pub(super) idle_timer_cancel: Option<CancellationToken>,
    pub(super) pending_shell_reconnect_risk: Option<PendingShellReconnectRisk>,
    pub(super) closed_shell_pids: HashSet<String>,
    pub(super) closed_shell_pid_unknown: bool,
    pub(super) shell_close_generation: u64,
    pub(super) allow_idle_park: bool,
    pub(super) allow_shell_reuse: bool,
    pub(super) ended_reason: Option<String>,
}

pub(super) struct PendingDial<C: PoolConnection> {
    pub(super) id: String,
    pub(super) endpoint: NormalizedEndpoint,
    pub(super) tx: broadcast::Sender<Result<PooledTransportHandle<C>, String>>,
    pub(super) settled: bool,
}

pub(super) struct PoolInner<C: PoolConnection> {
    pub(super) transports_by_id: HashMap<String, TransportEntry<C>>,
    pub(super) transport_ids_by_endpoint: HashMap<String, HashSet<String>>,
    pub(super) leases_by_id: HashMap<String, String>, // lease_id -> transport_id
    pub(super) pending_dials_by_endpoint: HashMap<String, Vec<PendingDial<C>>>,
    pub(super) idle_lru: VecDeque<String>, // oldest at front, newest at back
    pub(super) no_idle_park_endpoints: HashSet<String>,
    pub(super) default_idle_ttl_ms: u64,
    pub(super) max_idle_transports: usize,
    pub(super) next_lease_seq: u64,
    pub(super) clock_override_ms: Option<u64>,
}

impl<C: PoolConnection> PoolInner<C> {
    pub(super) fn new(default_idle_ttl_ms: u64, max_idle_transports: usize) -> Self {
        Self {
            transports_by_id: HashMap::new(),
            transport_ids_by_endpoint: HashMap::new(),
            leases_by_id: HashMap::new(),
            pending_dials_by_endpoint: HashMap::new(),
            idle_lru: VecDeque::new(),
            no_idle_park_endpoints: HashSet::new(),
            default_idle_ttl_ms,
            max_idle_transports,
            next_lease_seq: 0,
            clock_override_ms: None,
        }
    }

    pub(super) fn now_ms(&self) -> u64 {
        if let Some(ms) = self.clock_override_ms {
            return ms;
        }
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    pub(super) fn allocate_lease_id(&mut self, kind: LeaseKind) -> String {
        self.next_lease_seq += 1;
        let uuid = Uuid::new_v4().to_string();
        format!("{}-{}-{}", kind.as_str(), self.next_lease_seq, &uuid[..8])
    }

    pub(super) fn remove_from_lru(&mut self, transport_id: &str) {
        self.idle_lru.retain(|id| id != transport_id);
    }

    pub(super) fn touch_lru(&mut self, transport_id: &str) {
        let is_eligible = self
            .transports_by_id
            .get(transport_id)
            .is_some_and(|t| t.state == TransportState::Idle && t.leases.is_empty());
        self.remove_from_lru(transport_id);
        if is_eligible {
            self.idle_lru.push_back(transport_id.to_string());
        }
    }

    pub(super) fn unregister_transport(&mut self, transport_id: &str) {
        self.remove_from_lru(transport_id);
        if let Some(entry) = self.transports_by_id.remove(transport_id) {
            if let Some(key) = &entry.endpoint_key {
                if let Some(set) = self.transport_ids_by_endpoint.get_mut(key) {
                    set.remove(transport_id);
                    if set.is_empty() {
                        self.transport_ids_by_endpoint.remove(key);
                    }
                }
            }
        }
    }

    pub(super) fn end_transport_locked(
        &mut self,
        transport_id: &str,
        reason: &str,
        skip_connection_close: bool,
    ) -> bool {
        let (conn, chains) = {
            let Some(entry) = self.transports_by_id.get_mut(transport_id) else {
                return false;
            };
            if entry.state == TransportState::Dead || entry.state == TransportState::Closing {
                return false;
            }
            entry.state = TransportState::Closing;
            if let Some(tok) = entry.idle_timer_cancel.take() {
                tok.cancel();
            }
            entry.idle_deadline_ms = None;
            let lease_ids: Vec<String> = entry.leases.keys().cloned().collect();
            for lid in lease_ids {
                self.leases_by_id.remove(&lid);
                entry.leases.remove(&lid);
            }
            let conn = entry.connection.take();
            let chains = std::mem::take(&mut entry.chain_connections);
            entry.state = TransportState::Dead;
            entry.ended_reason = Some(reason.to_string());
            (conn, chains)
        };

        self.unregister_transport(transport_id);

        if !skip_connection_close {
            if let Some(c) = conn {
                c.close_connection(reason);
            }
        }
        // Close underlying jump-host chain connections ONLY here when the final
        // shared transport dies (`11b1-059`).
        for hop in chains {
            hop.close_hop(reason);
        }
        true
    }

    pub(super) fn enforce_idle_limit_locked(&mut self) {
        let mut stale_ids = Vec::new();
        for id in &self.idle_lru {
            let valid = self
                .transports_by_id
                .get(id)
                .is_some_and(|t| t.state == TransportState::Idle && t.leases.is_empty());
            if !valid {
                stale_ids.push(id.clone());
            }
        }
        for id in stale_ids {
            self.remove_from_lru(&id);
        }

        while self.idle_lru.len() > self.max_idle_transports {
            let Some(oldest) = self.idle_lru.pop_front() else {
                break;
            };
            let should_evict = self
                .transports_by_id
                .get(&oldest)
                .is_some_and(|t| t.state == TransportState::Idle && t.leases.is_empty());
            if should_evict {
                self.end_transport_locked(&oldest, "idle-cap", false);
            }
        }
    }

    pub(super) fn endpoint_allows_idle_park(&self, endpoint_key: Option<&str>, remote_ver: &str) -> bool {
        if !remote_allows_idle_parked_shell_reuse(remote_ver) {
            return false;
        }
        if let Some(key) = endpoint_key {
            if self.no_idle_park_endpoints.contains(key) {
                return false;
            }
        }
        true
    }
}

