use super::*;

impl<C: PoolConnection> SshTransportPool<C> {
    pub fn new(default_idle_ttl_ms: u64, max_idle_transports: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(PoolInner::new(
                default_idle_ttl_ms,
                max_idle_transports,
            ))),
        }
    }

    pub fn with_defaults() -> Self {
        let ttl = std::env::var("NETCATTY_SSH_TRANSPORT_IDLE_TTL_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(DEFAULT_SSH_TRANSPORT_IDLE_TTL_MS);
        Self::new(ttl, DEFAULT_MAX_IDLE_SSH_TRANSPORTS)
    }

    pub fn mark_endpoint_no_idle_park(&self, endpoint_key: &str) -> bool {
        if endpoint_key.is_empty() {
            return false;
        }
        self.inner
            .lock()
            .no_idle_park_endpoints
            .insert(endpoint_key.to_string());
        true
    }

    pub fn create_transport(
        &self,
        connection: C,
        chain_connections: Vec<Box<dyn ChainHopHandle>>,
        endpoint: Option<NormalizedEndpoint>,
        idle_ttl_ms: Option<u64>,
    ) -> PooledTransportHandle<C> {
        let id = Uuid::new_v4().to_string();
        let endpoint_key = endpoint.as_ref().map(build_endpoint_key);
        let remote_ver = connection.remote_ssh_version();

        let mut inner = self.inner.lock();
        let ttl = idle_ttl_ms.unwrap_or(inner.default_idle_ttl_ms);
        let is_single_channel = endpoint.as_ref().is_some_and(|e| e.single_channel_ssh);
        let allow_idle_park = !is_single_channel
            && inner.endpoint_allows_idle_park(endpoint_key.as_deref(), &remote_ver);
        if !allow_idle_park {
            if let Some(key) = &endpoint_key {
                inner.no_idle_park_endpoints.insert(key.clone());
            }
        }

        let entry = TransportEntry {
            id: id.clone(),
            connection: Some(connection.clone()),
            chain_connections,
            leases: HashMap::new(),
            endpoint: endpoint.clone(),
            endpoint_key: endpoint_key.clone(),
            state: TransportState::Live,
            idle_ttl_ms: ttl,
            idle_since_ms: None,
            idle_deadline_ms: None,
            idle_timer_cancel: None,
            pending_shell_reconnect_risk: None,
            closed_shell_pids: HashSet::new(),
            closed_shell_pid_unknown: false,
            shell_close_generation: 0,
            allow_idle_park,
            allow_shell_reuse: true,
            ended_reason: None,
        };
        inner.transports_by_id.insert(id.clone(), entry);
        if let Some(key) = &endpoint_key {
            inner
                .transport_ids_by_endpoint
                .entry(key.clone())
                .or_default()
                .insert(id.clone());
        }

        drop(inner);

        // An idle transport may have no expiry at all. Reap it (and any live
        // leases) on peer loss without holding a strong reference to the pool.
        if let (Some(mut signal), Ok(runtime)) = (
            connection.disconnect_signal(),
            tokio::runtime::Handle::try_current(),
        ) {
            let registry = Arc::downgrade(&self.inner);
            let transport_id = id.clone();
            runtime.spawn(async move {
                // Drop the watch guard before teardown can publish another close.
                let _ = signal.wait_for(|closed| *closed).await;
                if let Some(registry) = registry.upgrade() {
                    registry.lock().end_transport_locked(&transport_id, "disconnected", false);
                }
            });
        }

        PooledTransportHandle {
            id,
            connection,
            endpoint,
            endpoint_key,
        }
    }

    pub fn borrow_transport(
        &self,
        transport_id: &str,
        kind: LeaseKind,
        holder_id: Option<String>,
        active_shell_channel: bool,
        shell_pid: Option<String>,
    ) -> Result<(PooledTransportHandle<C>, String), String> {
        let mut inner = self.inner.lock();
        let healthy = match inner.transports_by_id.get(transport_id) {
            None => return Err("Cannot borrow a closed SSH transport".into()),
            Some(t)
                if t.state == TransportState::Dead || t.state == TransportState::Closing =>
            {
                return Err("Cannot borrow a closed SSH transport".into());
            }
            Some(t) => t.connection.as_ref().is_some_and(PoolConnection::is_healthy),
        };
        if !healthy {
            inner.end_transport_locked(transport_id, "unhealthy", false);
            return Err("SSH transport socket is not healthy".into());
        }

        // Wake from idle if needed.
        inner.remove_from_lru(transport_id);
        let now_ms = inner.now_ms();
        let lease_id = inner.allocate_lease_id(kind);

        let handle = {
            let entry = inner.transports_by_id.get_mut(transport_id).unwrap();
            if let Some(tok) = entry.idle_timer_cancel.take() {
                tok.cancel();
            }
            entry.state = TransportState::Live;
            entry.idle_since_ms = None;
            entry.idle_deadline_ms = None;
            entry.leases.insert(
                lease_id.clone(),
                LeaseRecord {
                    id: lease_id.clone(),
                    kind,
                    holder_id,
                    active_shell_channel,
                    shell_pid,
                    borrowed_at_ms: now_ms,
                },
            );
            PooledTransportHandle {
                id: entry.id.clone(),
                connection: entry.connection.clone().unwrap(),
                endpoint: entry.endpoint.clone(),
                endpoint_key: entry.endpoint_key.clone(),
            }
        };
        inner
            .leases_by_id
            .insert(lease_id.clone(), transport_id.to_string());

        Ok((handle, lease_id))
    }

    pub(in crate::ssh) fn mark_shell_open(&self, lease: &str, pid: Option<u32>) {
        let mut inner = self.inner.lock();
        let Some(id) = inner.leases_by_id.get(lease).cloned() else { return };
        if let Some(row) = inner.transports_by_id.get_mut(&id).and_then(|t| t.leases.get_mut(lease)) {
            row.active_shell_channel = true;
            row.shell_pid = pid.map(|pid| pid.to_string());
        }
    }

    /// Creates a transport and immediately borrows an initial shell lease (`createConnectionRef`).
    pub fn create_connection_ref(
        &self,
        holder: &mut ConnectionLeaseHolder,
        connection: C,
        chain_connections: Vec<Box<dyn ChainHopHandle>>,
        endpoint: Option<NormalizedEndpoint>,
    ) -> Result<PooledTransportHandle<C>, String> {
        let transport = self.create_transport(connection, chain_connections, endpoint, None);
        let (handle, lease_id) = self.borrow_transport(
            &transport.id,
            holder.kind,
            Some(holder.holder_id.clone()),
            holder.active_shell_channel,
            holder.shell_pid.clone(),
        )?;
        holder.transport_id = Some(handle.id.clone());
        holder.lease_id = Some(lease_id);
        Ok(handle)
    }

    /// Idempotently acquires an additional lease on an existing transport (`acquireConnectionRef`).
    pub fn acquire_connection_ref(
        &self,
        holder: &mut ConnectionLeaseHolder,
        transport_id: &str,
    ) -> Result<(), String> {
        if let Some(existing_lease) = &holder.lease_id {
            let inner = self.inner.lock();
            if inner
                .transports_by_id
                .get(transport_id)
                .is_some_and(|t| t.leases.contains_key(existing_lease))
            {
                return Ok(());
            }
        }
        let (_handle, lease_id) = self.borrow_transport(
            transport_id,
            holder.kind,
            Some(holder.holder_id.clone()),
            holder.active_shell_channel,
            holder.shell_pid.clone(),
        )?;
        holder.transport_id = Some(transport_id.to_string());
        holder.lease_id = Some(lease_id);
        Ok(())
    }

    /// Moves a lease from a temporary holder to the live session holder without
    /// changing the lease count (`transferConnectionRef`).
    pub fn transfer_connection_ref(
        &self,
        from: &mut ConnectionLeaseHolder,
        to: &mut ConnectionLeaseHolder,
    ) -> bool {
        let (Some(lease_id), Some(transport_id)) = (from.lease_id.clone(), from.transport_id.clone())
        else {
            return false;
        };
        let mut inner = self.inner.lock();
        let Some(entry) = inner.transports_by_id.get_mut(&transport_id) else {
            return false;
        };
        let Some(lease) = entry.leases.get_mut(&lease_id) else {
            return false;
        };
        lease.holder_id = Some(to.holder_id.clone());
        if lease.kind == LeaseKind::Shell && to.active_shell_channel {
            lease.active_shell_channel = true;
        }
        if to.shell_pid.is_some() {
            lease.shell_pid = to.shell_pid.clone();
        }
        from.transport_id = None;
        from.lease_id = None;
        to.transport_id = Some(transport_id);
        to.lease_id = Some(lease_id);
        true
    }

    /// Releases a holder's lease (`releaseConnectionRef`). Idempotent.
    pub fn release_connection_ref(&self, holder: &mut ConnectionLeaseHolder) -> bool {
        let Some(lease_id) = holder.lease_id.take() else {
            holder.transport_id = None;
            return false;
        };
        holder.transport_id = None;
        self.return_transport(&lease_id).ended
    }

    /// Returns a lease by ID; parks the transport idle when the last lease returns.
    pub fn return_transport(&self, lease_id: &str) -> ReturnOutcome {
        let timer_to_spawn: Option<(String, Duration, CancellationToken)>;
        let outcome: ReturnOutcome;

        {
            let mut inner = self.inner.lock();
            let Some(transport_id) = inner.leases_by_id.remove(lease_id) else {
                return ReturnOutcome {
                    released: false,
                    ended: false,
                    idle: false,
                    remaining: 0,
                };
            };
            let released_lease = inner
                .transports_by_id
                .get_mut(&transport_id)
                .and_then(|t| t.leases.remove(lease_id));

            if let Some(entry) = inner.transports_by_id.get_mut(&transport_id) {
                if let Some(lease) = &released_lease {
                    if lease.kind == LeaseKind::Shell && lease.active_shell_channel {
                        entry.shell_close_generation += 1;
                        if let Some(pid) = lease
                            .shell_pid
                            .as_deref()
                            .filter(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
                        {
                            entry.closed_shell_pids.insert(pid.to_string());
                        } else {
                            entry.closed_shell_pid_unknown = true;
                        }
                        let has_active_shell = entry
                            .leases
                            .values()
                            .any(|l| l.kind == LeaseKind::Shell && l.active_shell_channel);
                        if !has_active_shell {
                            let old_pids = entry.closed_shell_pids.drain().collect();
                            let has_unknown = entry.closed_shell_pid_unknown;
                            entry.closed_shell_pid_unknown = false;
                            entry.pending_shell_reconnect_risk = Some(PendingShellReconnectRisk {
                                old_shell_pids: old_pids,
                                has_unknown_old_shell: has_unknown,
                            });
                            let remote_ver = entry
                                .connection
                                .as_ref()
                                .map(PoolConnection::remote_ssh_version)
                                .unwrap_or_default();
                            if !remote_allows_idle_parked_shell_reuse(&remote_ver) {
                                entry.allow_shell_reuse = false;
                            }
                        }
                    }
                }

                let remaining = entry.leases.len();
                if remaining > 0 {
                    return ReturnOutcome {
                        released: true,
                        ended: false,
                        idle: false,
                        remaining,
                    };
                }
            }

            let (park_ended, park_idle, spawn_info) =
                Self::schedule_idle_end_locked(&mut inner, &transport_id, false, false);
            timer_to_spawn = spawn_info;
            outcome = ReturnOutcome {
                released: true,
                ended: park_ended,
                idle: park_idle,
                remaining: 0,
            };
        }

        if let Some((tid, dur, cancel)) = timer_to_spawn {
            self.spawn_idle_timer(tid, dur, cancel);
        }
        outcome
    }

    pub(super) fn schedule_idle_end_locked(
        inner: &mut PoolInner<C>,
        transport_id: &str,
        preserve_idle_since: bool,
        preserve_lru: bool,
    ) -> (bool, bool, Option<(String, Duration, CancellationToken)>) {
        let (healthy, allow_idle_park, ttl) = match inner.transports_by_id.get_mut(transport_id) {
            None => return (true, false, None),
            Some(entry) => {
                if let Some(tok) = entry.idle_timer_cancel.take() {
                    tok.cancel();
                }
                entry.idle_deadline_ms = None;
                let h = entry.state != TransportState::Dead
                    && entry.state != TransportState::Closing
                    && entry.connection.as_ref().is_some_and(PoolConnection::is_healthy);
                (h, entry.allow_idle_park, entry.idle_ttl_ms)
            }
        };

        if !healthy {
            inner.end_transport_locked(transport_id, "unhealthy-last-lease", false);
            return (true, false, None);
        }
        if !allow_idle_park {
            inner.end_transport_locked(transport_id, "no-idle-park", false);
            return (true, false, None);
        }

        let now = inner.now_ms();
        let idle_since = {
            let entry = inner.transports_by_id.get_mut(transport_id).unwrap();
            entry.state = TransportState::Idle;
            if !preserve_idle_since || entry.idle_since_ms.is_none() {
                entry.idle_since_ms = Some(now);
            }
            entry.idle_since_ms.unwrap()
        };

        if !preserve_lru || !inner.idle_lru.iter().any(|id| id == transport_id) {
            inner.touch_lru(transport_id);
        }
        inner.enforce_idle_limit_locked();

        if !inner
            .transports_by_id
            .get(transport_id)
            .is_some_and(|e| e.state == TransportState::Idle)
        {
            return (true, false, None);
        }

        // TTL == 0: park until app quit / discard (ControlPersist yes).
        if ttl == 0 {
            if let Some(entry) = inner.transports_by_id.get_mut(transport_id) {
                entry.idle_deadline_ms = None;
            }
            return (false, true, None);
        }

        let elapsed = now.saturating_sub(idle_since);
        let remaining = ttl.saturating_sub(elapsed);
        if remaining == 0 {
            inner.end_transport_locked(transport_id, "idle-ttl", false);
            return (true, false, None);
        }

        let cancel = CancellationToken::new();
        if let Some(entry) = inner.transports_by_id.get_mut(transport_id) {
            entry.idle_deadline_ms = Some(idle_since.saturating_add(ttl));
            entry.idle_timer_cancel = Some(cancel.clone());
        }
        (
            false,
            true,
            Some((
                transport_id.to_string(),
                Duration::from_millis(remaining),
                cancel,
            )),
        )
    }

    pub(super) fn spawn_idle_timer(&self, transport_id: String, duration: Duration, cancel: CancellationToken) {
        // Only spawn if inside a Tokio runtime; pure sync tests can drive expiration
        // via `advance_clock_and_reap`.
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let pool = self.clone();
        handle.spawn(async move {
            tokio::select! {
                _ = cancel.cancelled() => {}
                _ = tokio::time::sleep(duration) => {
                    let mut inner = pool.inner.lock();
                    let still_idle = inner.transports_by_id.get(&transport_id).is_some_and(|t| {
                        !cancel.is_cancelled() && t.state == TransportState::Idle && t.leases.is_empty()
                    });
                    if still_idle {
                        inner.end_transport_locked(&transport_id, "idle-ttl", false);
                    }
                }
            }
        });
    }

    /// Atomically chooses whether a caller should reuse an existing transport,
    /// join an in-flight physical dial, or become the leader of a new dial.
    pub fn begin_transport_dial(
        &self,
        endpoint_input: &PoolEndpointInput,
        kind: ReuseKind,
    ) -> Result<DialCoordination<C>, String> {
        let normalized = normalize_endpoint(endpoint_input)
            .ok_or_else(|| "Cannot coordinate SSH dial without a valid endpoint".to_string())?;

        if let Some(reusable) = self.find_transport_by_normalized(&normalized, kind) {
            return Ok(DialCoordination::Reuse {
                transport: reusable,
                endpoint: normalized,
                kind,
            });
        }

        let endpoint_key = build_endpoint_key(&normalized);
        let mut inner = self.inner.lock();

        if let Some(pending_list) = inner.pending_dials_by_endpoint.get(&endpoint_key) {
            for record in pending_list {
                if record.settled {
                    continue;
                }
                if endpoint_allows_reuse(&normalized, &record.endpoint, kind) {
                    return Ok(DialCoordination::Join {
                        dial_id: record.id.clone(),
                        endpoint: normalized,
                        kind,
                        rx: record.tx.subscribe(),
                    });
                }
            }
        }

        let dial_id = Uuid::new_v4().to_string();
        let (tx, _rx) = broadcast::channel(4);
        inner
            .pending_dials_by_endpoint
            .entry(endpoint_key)
            .or_default()
            .push(PendingDial {
                id: dial_id.clone(),
                endpoint: normalized.clone(),
                tx,
                settled: false,
            });

        Ok(DialCoordination::Leader {
            dial_id,
            endpoint: normalized,
            kind,
        })
    }

}
