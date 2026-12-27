use super::*;

impl<C: PoolConnection> SshTransportPool<C> {
    /// Waits for a `DialCoordination` (`Reuse` resolves immediately, `Join` awaits
    /// leader completion with optional cancellation without cancelling the leader).
    pub async fn wait_for_transport_dial(
        coordination: DialCoordination<C>,
        cancel: Option<CancellationToken>,
    ) -> Result<PooledTransportHandle<C>, String> {
        match coordination {
            DialCoordination::Reuse { transport, .. } => Ok(transport),
            DialCoordination::Leader { .. } => {
                Err("Leader must dial directly instead of calling wait_for_transport_dial".into())
            }
            DialCoordination::Join {
                endpoint,
                kind,
                mut rx,
                ..
            } => {
                if cancel.as_ref().is_some_and(CancellationToken::is_cancelled) {
                    return Err("SSH connection wait cancelled".into());
                }
                let cancel_fut = async {
                    match &cancel {
                        Some(t) => t.cancelled().await,
                        None => std::future::pending().await,
                    }
                };
                let result = tokio::select! {
                    biased;
                    _ = cancel_fut => return Err("SSH connection wait cancelled".into()),
                    msg = rx.recv() => msg.map_err(|_| "SSH dial leader dropped".to_string())??,
                };
                if let Some(have_ep) = &result.endpoint {
                    if !endpoint_allows_reuse(&endpoint, have_ep, kind) {
                        return Err("SSH dial completed with an incompatible endpoint".into());
                    }
                }
                Ok(result)
            }
        }
    }

    pub fn complete_transport_dial(
        &self,
        dial_id: &str,
        transport: PooledTransportHandle<C>,
    ) -> bool {
        if !transport.connection.is_healthy() {
            return self.fail_transport_dial(
                dial_id,
                "SSH dial completed without a healthy transport",
            );
        }
        let mut inner = self.inner.lock();
        let mut found_key = None;
        let mut sender = None;
        for (key, list) in &mut inner.pending_dials_by_endpoint {
            if let Some(pos) = list.iter().position(|r| r.id == dial_id && !r.settled) {
                let mut rec = list.remove(pos);
                rec.settled = true;
                sender = Some(rec.tx);
                if list.is_empty() {
                    found_key = Some(key.clone());
                }
                break;
            }
        }
        if let Some(key) = found_key {
            inner.pending_dials_by_endpoint.remove(&key);
        }
        if let Some(tx) = sender {
            let _ = tx.send(Ok(transport));
            true
        } else {
            false
        }
    }

    pub fn fail_transport_dial(&self, dial_id: &str, error: &str) -> bool {
        let mut inner = self.inner.lock();
        let mut found_key = None;
        let mut sender = None;
        for (key, list) in &mut inner.pending_dials_by_endpoint {
            if let Some(pos) = list.iter().position(|r| r.id == dial_id && !r.settled) {
                let mut rec = list.remove(pos);
                rec.settled = true;
                sender = Some(rec.tx);
                if list.is_empty() {
                    found_key = Some(key.clone());
                }
                break;
            }
        }
        if let Some(key) = found_key {
            inner.pending_dials_by_endpoint.remove(&key);
        }
        if let Some(tx) = sender {
            let _ = tx.send(Err(error.to_string()));
            true
        } else {
            false
        }
    }

    pub fn find_transport_by_id(&self, id: &str) -> Option<PooledTransportHandle<C>> {
        let mut inner = self.inner.lock();
        let (is_healthy, is_idle, handle) = {
            let entry = inner.transports_by_id.get(id)?;
            let healthy = entry.state != TransportState::Dead
                && entry.state != TransportState::Closing
                && entry.connection.as_ref().is_some_and(PoolConnection::is_healthy);
            let h = if healthy {
                Some(PooledTransportHandle {
                    id: entry.id.clone(),
                    connection: entry.connection.clone()?,
                    endpoint: entry.endpoint.clone(),
                    endpoint_key: entry.endpoint_key.clone(),
                })
            } else {
                None
            };
            (healthy, entry.state == TransportState::Idle, h)
        };
        if !is_healthy {
            return None;
        }
        if is_idle {
            inner.touch_lru(id);
        }
        handle
    }

    /// Finds a healthy live or idle transport matching `endpoint_input`, preferring
    /// live over idle, then fewer active leases; drops destroyed sockets; honors
    /// `singleChannelSsh`, `allowShellReuse`, and `endpoint_allows_reuse`.
    pub fn find_transport_by_endpoint(
        &self,
        endpoint_input: &PoolEndpointInput,
        kind: ReuseKind,
    ) -> Option<PooledTransportHandle<C>> {
        let normalized = normalize_endpoint(endpoint_input)?;
        self.find_transport_by_normalized(&normalized, kind)
    }

    /// Finds a healthy live or idle non-single-channel transport matching `(hostname, port, username)`.
    pub fn find_live_connection_by_tuple(
        &self,
        hostname: &str,
        port: u16,
        username: &str,
    ) -> Option<C> {
        let target_host = hostname.trim().to_ascii_lowercase();
        let target_port = if port == 0 { 22 } else { port };
        let target_user = username.trim();
        let inner = self.inner.lock();
        let mut best: Option<(bool, usize, C)> = None;
        for entry in inner.transports_by_id.values() {
            if entry.state != TransportState::Live && entry.state != TransportState::Idle {
                continue;
            }
            let Some(ref conn) = entry.connection else {
                continue;
            };
            if !conn.is_healthy() {
                continue;
            }
            let Some(ref ep) = entry.endpoint else {
                continue;
            };
            if ep.single_channel_ssh || ep.hostname != target_host || ep.port != target_port {
                continue;
            }
            if !target_user.is_empty() && ep.username != target_user {
                continue;
            }
            let is_live = entry.state == TransportState::Live;
            let lease_count = entry.leases.len();
            let take = match &best {
                None => true,
                Some((best_live, best_leases, _)) => {
                    (is_live && !*best_live) || (is_live == *best_live && lease_count < *best_leases)
                }
            };
            if take {
                best = Some((is_live, lease_count, conn.clone()));
            }
        }
        best.map(|(_, _, conn)| conn)
    }

    pub fn find_transport_by_normalized(
        &self,
        normalized: &NormalizedEndpoint,
        kind: ReuseKind,
    ) -> Option<PooledTransportHandle<C>> {
        let key = build_endpoint_key(normalized);
        let mut inner = self.inner.lock();
        let ids: Vec<String> = inner
            .transport_ids_by_endpoint
            .get(&key)?
            .iter()
            .cloned()
            .collect();

        let mut unhealthy_ids = Vec::new();
        let mut candidates: Vec<(bool, usize, String)> = Vec::new();

        for id in ids {
            let Some(entry) = inner.transports_by_id.get(&id) else {
                continue;
            };
            let healthy = entry.state != TransportState::Dead
                && entry.state != TransportState::Closing
                && entry.connection.as_ref().is_some_and(PoolConnection::is_healthy);
            if !healthy {
                unhealthy_ids.push(id);
                continue;
            }
            if entry.state != TransportState::Live && entry.state != TransportState::Idle {
                continue;
            }
            if kind == ReuseKind::Shell && !entry.allow_shell_reuse {
                continue;
            }
            if let Some(existing_ep) = &entry.endpoint {
                if !endpoint_allows_reuse(normalized, existing_ep, kind) {
                    continue;
                }
            }
            candidates.push((entry.state == TransportState::Live, entry.leases.len(), id));
        }

        for bad_id in unhealthy_ids {
            inner.end_transport_locked(&bad_id, "unhealthy-lookup", false);
        }

        if candidates.is_empty() {
            return None;
        }
        // Prefer Live over Idle, then fewer active leases.
        candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let selected_id = &candidates[0].2;
        let is_idle = inner
            .transports_by_id
            .get(selected_id)
            .is_some_and(|e| e.state == TransportState::Idle);
        if is_idle {
            inner.touch_lru(selected_id);
        }
        let entry = inner.transports_by_id.get(selected_id)?;
        Some(PooledTransportHandle {
            id: entry.id.clone(),
            connection: entry.connection.clone()?,
            endpoint: entry.endpoint.clone(),
            endpoint_key: entry.endpoint_key.clone(),
        })
    }

    pub fn discard_transport(&self, transport_id: &str, reason: &str) -> bool {
        self.inner
            .lock()
            .end_transport_locked(transport_id, reason, false)
    }

    /// Evicts any pooled transport backed by a connection matching `predicate`
    /// (called by `invalidate_ssh_transport`).
    pub fn evict_where<F>(&self, reason: &str, skip_connection_close: bool, predicate: F) -> usize
    where
        F: Fn(&C) -> bool,
    {
        let mut inner = self.inner.lock();
        let matching: Vec<String> = inner
            .transports_by_id
            .iter()
            .filter_map(|(id, entry)| {
                entry
                    .connection
                    .as_ref()
                    .filter(|c| predicate(c))
                    .map(|_| id.clone())
            })
            .collect();
        let mut count = 0;
        for id in matching {
            if inner.end_transport_locked(&id, reason, skip_connection_close) {
                count += 1;
            }
        }
        count
    }

    pub fn discard_all_transports(&self, reason: &str) -> usize {
        let mut inner = self.inner.lock();
        // Fail all pending dials first.
        let all_dials: Vec<PendingDial<C>> = inner
            .pending_dials_by_endpoint
            .drain()
            .flat_map(|(_, v)| v)
            .collect();
        for dial in all_dials {
            if !dial.settled {
                let _ = dial.tx.send(Err(reason.to_string()));
            }
        }
        let ids: Vec<String> = inner.transports_by_id.keys().cloned().collect();
        let mut ended = 0;
        for id in ids {
            if inner.end_transport_locked(&id, reason, false) {
                ended += 1;
            }
        }
        ended
    }

    pub fn set_default_idle_ttl_ms(&self, ms: u64) -> u64 {
        let mut timers = Vec::new();
        let updated = {
            let mut inner = self.inner.lock();
            if ms == inner.default_idle_ttl_ms {
                return ms;
            }
            inner.default_idle_ttl_ms = ms;
            let ids: Vec<String> = inner.transports_by_id.keys().cloned().collect();
            for id in ids {
                let is_idle_unleased = {
                    let Some(entry) = inner.transports_by_id.get_mut(&id) else {
                        continue;
                    };
                    entry.idle_ttl_ms = ms;
                    entry.state == TransportState::Idle && entry.leases.is_empty()
                };
                if is_idle_unleased {
                    let (_, _, spawn_info) =
                        Self::schedule_idle_end_locked(&mut inner, &id, true, true);
                    if let Some(info) = spawn_info {
                        timers.push(info);
                    }
                }
            }
            ms
        };
        for (tid, dur, cancel) in timers {
            self.spawn_idle_timer(tid, dur, cancel);
        }
        updated
    }

    pub fn get_default_idle_ttl_ms(&self) -> u64 {
        self.inner.lock().default_idle_ttl_ms
    }

    pub fn get_transport_stats(&self) -> TransportStats {
        let inner = self.inner.lock();
        let mut live = 0;
        let mut idle = 0;
        let mut leases = 0;
        for entry in inner.transports_by_id.values() {
            match entry.state {
                TransportState::Live => live += 1,
                TransportState::Idle => idle += 1,
                _ => {}
            }
            leases += entry.leases.len();
        }
        let pending_dials = inner
            .pending_dials_by_endpoint
            .values()
            .map(Vec::len)
            .sum();
        TransportStats {
            transports: inner.transports_by_id.len(),
            pending_dials,
            live,
            idle,
            leases,
            default_idle_ttl_ms: inner.default_idle_ttl_ms,
        }
    }

    pub fn consume_pending_shell_reconnect_risk(
        &self,
        transport_id: &str,
    ) -> Option<PendingShellReconnectRisk> {
        self.inner
            .lock()
            .transports_by_id
            .get_mut(transport_id)
            .and_then(|t| t.pending_shell_reconnect_risk.take())
    }

    pub fn transport_state(&self, transport_id: &str) -> Option<TransportState> {
        self.inner
            .lock()
            .transports_by_id
            .get(transport_id)
            .map(|t| t.state)
    }

    #[cfg(test)]
    pub(super) fn set_test_clock_ms(&self, ms: u64) {
        self.inner.lock().clock_override_ms = Some(ms);
    }

    #[cfg(test)]
    pub(super) fn reap_expired_idle_for_tests(&self) {
        let mut inner = self.inner.lock();
        let now = inner.now_ms();
        let expired: Vec<String> = inner
            .transports_by_id
            .iter()
            .filter_map(|(id, t)| {
                if t.state == TransportState::Idle
                    && t.leases.is_empty()
                    && t.idle_deadline_ms.is_some_and(|d| now >= d)
                {
                    Some(id.clone())
                } else {
                    None
                }
            })
            .collect();
        for id in expired {
            inner.end_transport_locked(&id, "idle-ttl", false);
        }
    }
}

/// Process-wide SSH transport pool shared across terminal tabs, SFTP, transfers,
/// port forwards, monitors, and channel bridge.
pub fn global_ssh_pool() -> &'static SshTransportPool<Arc<SshClientConnection>> {
    static POOL: OnceLock<SshTransportPool<Arc<SshClientConnection>>> = OnceLock::new();
    POOL.get_or_init(SshTransportPool::with_defaults)
}

