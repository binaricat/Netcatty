//! Resilient SSH server stats polling controller (`10e2-096`, `10e2-097`, `10e2-098`).
//!
//! 1:1 port of Electron `application/state/useServerStats.ts` recovery and visibility rules:
//! - `10e2-096`: After `CONSECUTIVE_FAILURE_LIMIT = 3` failures, pauses polling and arms a
//!   `30_000ms` auto-recovery timer; pausing/disabling clears give-up so re-enable retries
//!   immediately; manual `refresh()` cancels backoff and probes immediately at `0ms`.
//! - `10e2-097`: Monotonic `fetch_generation` discards stale/late in-flight responses arriving
//!   after pause, disable, hide, or interval restart so stale data never publishes or re-arms timers.
//! - `10e2-098`: Pauses polling when window is hidden while preserving cached `stats` (no empty
//!   flash), and triggers an immediate `0ms` catch-up probe when visible again.

use std::collections::HashMap;
use std::future::Future;
use std::time::Duration;

use netcatty_terminal::backend::{ServerStats, TerminalByteEvent};
use netcatty_transport::ssh::{NetCpuSample, SshTransport};
use netcatty_transport::types::TransportError;

use super::{map_server_stats, now_millis};

/// Initial warmup delay before the first SSH server stats probe (`10e2-093`, Electron `2000ms`).
pub(crate) const SERVER_STATS_INITIAL_WARMUP_MS: u64 = 2000;
/// Number of consecutive probe failures before pausing for auto-recovery (`10e2-096`).
pub(crate) const SERVER_STATS_CONSECUTIVE_FAILURE_LIMIT: u32 = 3;
/// Auto-recovery backoff delay after `CONSECUTIVE_FAILURE_LIMIT` failures (`10e2-096`, 30s).
pub(crate) const SERVER_STATS_AUTO_RECOVERY_DELAY_MS: u64 = 30_000;

/// Live control signal pushed from `LiveTerminalAdapter` into the SSH server stats poller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ServerStatsControl {
    pub interval_secs: Option<u32>,
    pub hidden: bool,
    pub manual_refresh_seq: u64,
}

/// Shared TTL cache deduplicating SSH server stats probes between the terminal toolbar
/// stats strip and System Manager Overview (`10e2-094`).
pub(crate) struct SharedServerStatsCache {
    entries: parking_lot::Mutex<HashMap<String, (std::time::Instant, ServerStats)>>,
}

impl SharedServerStatsCache {
    pub(crate) fn new() -> Self {
        Self {
            entries: parking_lot::Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn global() -> &'static Self {
        static CACHE: std::sync::OnceLock<SharedServerStatsCache> = std::sync::OnceLock::new();
        CACHE.get_or_init(Self::new)
    }

    pub(crate) fn get_fresh(&self, key: &str, max_age: Duration) -> Option<ServerStats> {
        let guard = self.entries.lock();
        let (ts, stats) = guard.get(key)?;
        (ts.elapsed() <= max_age).then(|| stats.clone())
    }

    pub(crate) fn store(&self, key: String, stats: ServerStats) {
        self.entries
            .lock()
            .insert(key, (std::time::Instant::now(), stats));
    }
}

/// Result of recording a probe failure against `ServerStatsPollState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProbeFailureOutcome {
    /// Late response from an invalidated `fetch_generation`; ignored completely (`10e2-097`).
    Stale,
    /// Below `CONSECUTIVE_FAILURE_LIMIT`; retry at next scheduled interval.
    RetryAtNextInterval,
    /// Reached `CONSECUTIVE_FAILURE_LIMIT`; polling paused until `retry_at` (`10e2-096`).
    PausedForAutoRecovery(tokio::time::Instant),
}

/// Action returned by `ServerStatsPollState::reconcile`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReconcileOutcome {
    /// Polling is paused (disabled or window hidden); cached stats are preserved (`10e2-098`).
    Paused,
    /// Polling is currently backed off waiting for `retry_at` (`10e2-096`).
    BackedOff(tokio::time::Instant),
    /// Schedule the next probe at the given deadline (`0ms` for catch-up/manual refresh,
    /// `2000ms` for initial warmup, or `interval_secs` when already running).
    ScheduleProbe {
        deadline: tokio::time::Instant,
        force: bool,
    },
    /// Already polling with the same interval; no restart needed.
    KeepRunning,
}

/// Timing parameters for server stats polling (defaults to Electron `2000ms` warmup and
/// `30_000ms` auto-recovery backoff; tests may shorten durations to avoid slow sleeps).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ServerStatsTiming {
    pub warmup: Duration,
    pub auto_recovery: Duration,
    pub interval_unit: Duration,
}

impl Default for ServerStatsTiming {
    fn default() -> Self {
        Self {
            warmup: Duration::from_millis(SERVER_STATS_INITIAL_WARMUP_MS),
            auto_recovery: Duration::from_millis(SERVER_STATS_AUTO_RECOVERY_DELAY_MS),
            interval_unit: Duration::from_secs(1),
        }
    }
}

/// Pure, deterministic state machine governing server stats backoff, monotonic generation
/// invalidation, manual refresh, and hidden-window pause/0ms catch-up (`10e2-096..098`).
#[derive(Debug)]
pub(crate) struct ServerStatsPollState {
    pub timing: ServerStatsTiming,
    pub connected_at: tokio::time::Instant,
    pub has_fetched: bool,
    pub fetch_generation: u64,
    pub consecutive_failures: u32,
    pub given_up: bool,
    pub polling_active: bool,
    pub active_interval_secs: Option<u32>,
    pub retry_at: Option<tokio::time::Instant>,
    pub last_manual_refresh_seq: u64,
    pub last_error: Option<String>,
}

impl ServerStatsPollState {
    pub(crate) fn new(now: tokio::time::Instant) -> Self {
        Self::with_timing(now, ServerStatsTiming::default())
    }

    pub(crate) fn with_timing(now: tokio::time::Instant, timing: ServerStatsTiming) -> Self {
        Self {
            timing,
            connected_at: now,
            has_fetched: false,
            fetch_generation: 0,
            consecutive_failures: 0,
            given_up: false,
            polling_active: false,
            active_interval_secs: None,
            retry_at: None,
            last_manual_refresh_seq: 0,
            last_error: None,
        }
    }

    /// Reconcile live control flags (`interval_secs`, `hidden`, `manual_refresh_seq`).
    pub(crate) fn reconcile(
        &mut self,
        control: ServerStatsControl,
        now: tokio::time::Instant,
        has_inflight: bool,
    ) -> ReconcileOutcome {
        let manual_triggered = control.manual_refresh_seq != self.last_manual_refresh_seq;
        if manual_triggered {
            self.last_manual_refresh_seq = control.manual_refresh_seq;
        }

        // Pause when disabled or hidden (unless an explicit manual refresh was requested
        // while enabled). Preserves cached stats on the UI side (`10e2-098`).
        let disabled = control.interval_secs.is_none();
        if disabled || (control.hidden && !manual_triggered) {
            if self.polling_active || has_inflight || self.given_up {
                self.fetch_generation = self.fetch_generation.wrapping_add(1);
            }
            self.polling_active = false;
            self.active_interval_secs = None;
            self.given_up = false;
            self.consecutive_failures = 0;
            self.retry_at = None;
            return ReconcileOutcome::Paused;
        }

        let interval_secs = control.interval_secs.unwrap().max(1);

        if manual_triggered {
            // Manual `refresh()` cancels 30s backoff and forces an immediate 0ms probe (`10e2-096`).
            self.given_up = false;
            self.consecutive_failures = 0;
            self.retry_at = None;
            self.fetch_generation = self.fetch_generation.wrapping_add(1);
            self.polling_active = true;
            self.active_interval_secs = Some(interval_secs);
            return ReconcileOutcome::ScheduleProbe {
                deadline: now,
                force: true,
            };
        }

        if self.given_up {
            if let Some(deadline) = self.retry_at {
                if now < deadline {
                    return ReconcileOutcome::BackedOff(deadline);
                }
            }
            // Auto-recovery timer elapsed: clear backoff and resume immediately.
            self.given_up = false;
            self.consecutive_failures = 0;
            self.retry_at = None;
        }

        let should_restart = !self.polling_active || self.active_interval_secs != Some(interval_secs);
        if !should_restart {
            return ReconcileOutcome::KeepRunning;
        }

        self.fetch_generation = self.fetch_generation.wrapping_add(1);
        self.polling_active = true;
        self.active_interval_secs = Some(interval_secs);

        let connection_age = now.saturating_duration_since(self.connected_at);
        let needs_warmup = !self.has_fetched && connection_age < self.timing.warmup;
        let deadline = if needs_warmup {
            now + self.timing.warmup
        } else {
            // Immediate 0ms catch-up probe when returning from hidden or resuming (`10e2-098`).
            now
        };

        ReconcileOutcome::ScheduleProbe {
            deadline,
            force: false,
        }
    }

    /// Trigger automatic recovery after the 30s backoff timer expires (`10e2-096`).
    pub(crate) fn on_auto_recovery_elapsed(&mut self, now: tokio::time::Instant) -> tokio::time::Instant {
        self.given_up = false;
        self.consecutive_failures = 0;
        self.retry_at = None;
        self.fetch_generation = self.fetch_generation.wrapping_add(1);
        self.polling_active = true;
        now
    }

    /// Record a successful probe result. Returns `false` if `generation` is stale (`10e2-097`).
    pub(crate) fn on_probe_success(&mut self, generation: u64) -> bool {
        if generation != self.fetch_generation {
            return false;
        }
        self.has_fetched = true;
        self.consecutive_failures = 0;
        self.given_up = false;
        self.retry_at = None;
        self.last_error = None;
        true
    }

    /// Record a failed probe result. Discards stale generations (`10e2-097`); after 3 consecutive
    /// failures pauses polling and arms the 30s auto-recovery timer (`10e2-096`).
    pub(crate) fn on_probe_failure(
        &mut self,
        generation: u64,
        message: impl Into<String>,
        now: tokio::time::Instant,
    ) -> ProbeFailureOutcome {
        if generation != self.fetch_generation {
            return ProbeFailureOutcome::Stale;
        }
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        self.last_error = Some(message.into());
        if self.consecutive_failures >= SERVER_STATS_CONSECUTIVE_FAILURE_LIMIT {
            self.given_up = true;
            self.polling_active = false;
            let retry_at = now + self.timing.auto_recovery;
            self.retry_at = Some(retry_at);
            ProbeFailureOutcome::PausedForAutoRecovery(retry_at)
        } else {
            ProbeFailureOutcome::RetryAtNextInterval
        }
    }
}

/// Probe outcome returned by an injectable stats fetcher (for production SSH and unit tests).
pub(crate) enum StatsProbeOutcome {
    Sample(ServerStats),
    Unsupported,
    TransientError(String),
}

/// Generic resilient polling loop driven by `ServerStatsControl` watch channel (`10e2-096..098`).
pub(crate) async fn poll_stats_with_fetcher<F, Fut>(
    mut control_rx: tokio::sync::watch::Receiver<ServerStatsControl>,
    ui: &async_channel::Sender<TerminalByteEvent>,
    timing: ServerStatsTiming,
    mut fetch: F,
) where
    F: FnMut(u32, bool) -> Fut,
    Fut: Future<Output = StatsProbeOutcome>,
{
    let mut state = ServerStatsPollState::with_timing(tokio::time::Instant::now(), timing);
    let mut next_probe_at: Option<tokio::time::Instant> = None;
    let mut force_next = false;

    let initial_ctrl = *control_rx.borrow_and_update();
    match state.reconcile(initial_ctrl, tokio::time::Instant::now(), false) {
        ReconcileOutcome::ScheduleProbe { deadline, force } => {
            next_probe_at = Some(deadline);
            force_next = force;
        }
        ReconcileOutcome::Paused | ReconcileOutcome::BackedOff(_) | ReconcileOutcome::KeepRunning => {}
    }

    loop {
        // Wait for either a control update, the scheduled probe deadline, or the 30s auto-recovery timer.
        if let Some(retry_at) = state.retry_at {
            tokio::select! {
                biased;
                changed = control_rx.changed() => {
                    if changed.is_err() { return; }
                    let ctrl = *control_rx.borrow_and_update();
                    match state.reconcile(ctrl, tokio::time::Instant::now(), false) {
                        ReconcileOutcome::ScheduleProbe { deadline, force } => {
                            next_probe_at = Some(deadline);
                            force_next = force;
                        }
                        ReconcileOutcome::Paused | ReconcileOutcome::BackedOff(_) => {
                            next_probe_at = None;
                            force_next = false;
                        }
                        ReconcileOutcome::KeepRunning => {}
                    }
                    continue;
                }
                _ = tokio::time::sleep_until(retry_at) => {
                    let now = tokio::time::Instant::now();
                    let deadline = state.on_auto_recovery_elapsed(now);
                    next_probe_at = Some(deadline);
                    force_next = false;
                }
            }
        } else if let Some(deadline) = next_probe_at {
            tokio::select! {
                biased;
                changed = control_rx.changed() => {
                    if changed.is_err() { return; }
                    let ctrl = *control_rx.borrow_and_update();
                    match state.reconcile(ctrl, tokio::time::Instant::now(), false) {
                        ReconcileOutcome::ScheduleProbe { deadline, force } => {
                            next_probe_at = Some(deadline);
                            force_next = force;
                        }
                        ReconcileOutcome::Paused | ReconcileOutcome::BackedOff(_) => {
                            next_probe_at = None;
                            force_next = false;
                        }
                        ReconcileOutcome::KeepRunning => {}
                    }
                    continue;
                }
                _ = tokio::time::sleep_until(deadline) => {}
            }
        } else {
            if control_rx.changed().await.is_err() {
                return;
            }
            let ctrl = *control_rx.borrow_and_update();
            match state.reconcile(ctrl, tokio::time::Instant::now(), false) {
                ReconcileOutcome::ScheduleProbe { deadline, force } => {
                    next_probe_at = Some(deadline);
                    force_next = force;
                }
                ReconcileOutcome::Paused | ReconcileOutcome::BackedOff(_) => {
                    next_probe_at = None;
                    force_next = false;
                }
                ReconcileOutcome::KeepRunning => {}
            }
            continue;
        }

        // Execute one in-flight probe, aborting/invalidating if control pauses or restarts mid-flight (`10e2-097`).
        let Some(interval_secs) = state.active_interval_secs else {
            next_probe_at = None;
            continue;
        };
        let generation = state.fetch_generation;
        let force = std::mem::take(&mut force_next);
        let probe_start = tokio::time::Instant::now();
        let probe_fut = fetch(interval_secs, force);
        tokio::pin!(probe_fut);

        let outcome = loop {
            tokio::select! {
                biased;
                changed = control_rx.changed() => {
                    if changed.is_err() { return; }
                    let ctrl = *control_rx.borrow_and_update();
                    match state.reconcile(ctrl, tokio::time::Instant::now(), true) {
                        ReconcileOutcome::ScheduleProbe { deadline, force } => {
                            next_probe_at = Some(deadline);
                            force_next = force;
                        }
                        ReconcileOutcome::Paused | ReconcileOutcome::BackedOff(_) => {
                            next_probe_at = None;
                            force_next = false;
                        }
                        ReconcileOutcome::KeepRunning => {
                            // Keep waiting for the still-current probe if generation didn't change.
                            if state.fetch_generation == generation {
                                continue;
                            }
                        }
                    }
                    // Generation invalidated mid-flight: discard the in-flight probe cleanly (`10e2-097`).
                    break None;
                }
                res = &mut probe_fut => {
                    break Some(res);
                }
            }
        };

        let Some(outcome) = outcome else {
            continue;
        };

        match outcome {
            StatsProbeOutcome::Sample(stats) => {
                if state.on_probe_success(generation) {
                    if ui.send(TerminalByteEvent::Stats(stats)).await.is_err() {
                        return;
                    }
                    next_probe_at = Some(probe_start + state.timing.interval_unit.saturating_mul(interval_secs));
                }
            }
            StatsProbeOutcome::Unsupported => return,
            StatsProbeOutcome::TransientError(err) => {
                match state.on_probe_failure(generation, err, tokio::time::Instant::now()) {
                    ProbeFailureOutcome::Stale => {}
                    ProbeFailureOutcome::RetryAtNextInterval => {
                        next_probe_at =
                            Some(probe_start + state.timing.interval_unit.saturating_mul(interval_secs));
                    }
                    ProbeFailureOutcome::PausedForAutoRecovery(_) => {
                        next_probe_at = None;
                    }
                }
            }
        }
    }
}

/// Live SSH toolbar server stats poller with 2s warmup, shared TTL dedup, 3-failure / 30s
/// auto-recovery backoff, generation invalidation, and hidden-window pause + 0ms catch-up.
pub(crate) async fn poll_toolbar_stats(
    ssh: &SshTransport,
    session_id: &str,
    control: tokio::sync::watch::Receiver<ServerStatsControl>,
    ui: &async_channel::Sender<TerminalByteEvent>,
) {
    let previous = std::sync::Arc::new(tokio::sync::Mutex::new(NetCpuSample::default()));
    let cache_key = session_id.to_string();
    poll_stats_with_fetcher(control, ui, ServerStatsTiming::default(), |seconds, force| {
        let ttl = Duration::from_secs(u64::from(seconds).min(2));
        let cached = (!force)
            .then(|| SharedServerStatsCache::global().get_fresh(&cache_key, ttl))
            .flatten();
        let cache_key_ref = cache_key.clone();
        let prev = std::sync::Arc::clone(&previous);
        async move {
            if let Some(hit) = cached {
                return StatsProbeOutcome::Sample(hit);
            }
            let mut guard = prev.lock().await;
            let baseline = guard.cpu_total;
            match ssh.collect_server_stats(Some(&mut *guard)).await {
                Ok(sample) => {
                    let pending =
                        !sample.cpu_instant && (baseline == 0 || guard.cpu_total <= baseline);
                    drop(guard);
                    let mut stats = map_server_stats(sample);
                    stats.last_updated_ms = Some(now_millis() as u64);
                    stats.cpu_pending = pending;
                    SharedServerStatsCache::global().store(cache_key_ref, stats.clone());
                    StatsProbeOutcome::Sample(stats)
                }
                Err(TransportError::Unsupported(_)) => StatsProbeOutcome::Unsupported,
                Err(err) => StatsProbeOutcome::TransientError(err.to_string()),
            }
        }
    })
    .await;
}

#[cfg(test)]
#[path = "server_stats_poll_tests.rs"]
mod tests;
