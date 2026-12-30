//! Join in-flight server stat reads (`electron/bridges/sshBridge/sharedStats.cjs`).
//!
//! One physical connection keeps a single sample in flight. A full reader that
//! arrives during a lightweight sample waits, then upgrades. Cancelling the
//! lightweight reader does not abort a sample a terminal has already joined.
//! Failed samples leave the last good result in place.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use tokio::sync::{broadcast, Mutex};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, PartialEq)]
pub struct StatsPoint {
    pub at_ms: i64,
    pub cpu: Option<f64>,
    pub memory: Option<f64>,
    pub disk: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct StatsHistory {
    points: VecDeque<StatsPoint>,
}

impl StatsHistory {
    pub const WINDOW_MS: i64 = 30 * 60 * 1000;
    pub const MAX_POINTS: usize = 1800;

    pub fn push(&mut self, point: StatsPoint) {
        if self
            .points
            .back()
            .is_some_and(|last| point.at_ms.saturating_sub(last.at_ms) < 1000)
        {
            return;
        }
        self.points.push_back(point);
        self.prune(self.points.back().map(|point| point.at_ms).unwrap_or(0));
    }

    pub fn prune(&mut self, now_ms: i64) {
        while self
            .points
            .front()
            .is_some_and(|point| now_ms.saturating_sub(point.at_ms) > Self::WINDOW_MS)
        {
            self.points.pop_front();
        }
        while self.points.len() > Self::MAX_POINTS {
            self.points.pop_front();
        }
    }

    pub fn len(&self) -> usize {
        self.points.len()
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }
}

struct Cached<T> {
    at: Instant,
    full: bool,
    value: T,
}

struct Flight<T> {
    full: bool,
    terminal_joined: bool,
    cancel: CancellationToken,
    // Only the owner holds a sender across awaits. Dropping it closes all
    // subscriptions and makes this slot replaceable without async cleanup.
    result: broadcast::WeakSender<Result<T, String>>,
}

impl<T: Clone> Flight<T> {
    fn subscribe(&self) -> Option<broadcast::Receiver<Result<T, String>>> {
        Some(self.result.upgrade()?.subscribe())
    }
}

struct Entry<T> {
    flight: Option<Flight<T>>,
    cache: Option<Cached<T>>,
    history: StatsHistory,
}

pub struct SharedStats<T> {
    entries: Mutex<HashMap<String, Entry<T>>>,
}

impl<T> Default for SharedStats<T> {
    fn default() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
        }
    }
}

impl<T: Clone + Send + 'static> SharedStats<T> {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn sample<F, Fut>(
        &self,
        key: &str,
        full: bool,
        cache_for: Duration,
        now: Instant,
        work: F,
    ) -> Result<T, String>
    where
        F: FnOnce(CancellationToken) -> Fut,
        Fut: std::future::Future<Output = Result<T, String>> + Send + 'static,
    {
        let mut entries = self.entries.lock().await;
        if let Some(entry) = entries.get(key) {
            if let Some(cached) = &entry.cache {
                if now.saturating_duration_since(cached.at) < cache_for && (!full || cached.full) {
                    return Ok(cached.value.clone());
                }
            }
        }
        if let Some(flight) = entries.get_mut(key).and_then(|entry| entry.flight.as_mut()) {
            if let Some(mut rx) = flight.subscribe() {
                flight.terminal_joined |= full;
                let upgrade = full && !flight.full;
                drop(entries);
                let result = rx.recv().await;
                if !upgrade {
                    return result.unwrap_or_else(|_| Err("stats sample ended".into()));
                }
                return Box::pin(self.sample(key, full, cache_for, Instant::now(), work)).await;
            }
        }
        let cancel = CancellationToken::new();
        let (tx, _) = broadcast::channel(1);
        entries.entry(key.to_owned()).or_insert_with(|| Entry {
            flight: None,
            cache: None,
            history: StatsHistory::default(),
        }).flight = Some(Flight {
            full,
            terminal_joined: full,
            cancel: cancel.clone(),
            result: tx.downgrade(),
        });
        drop(entries);
        let result = work(cancel).await;
        let mut entries = self.entries.lock().await;
        if let Some(entry) = entries.get_mut(key) {
            if let Some(flight) = entry.flight.take() {
                if let Ok(value) = &result {
                    entry.cache = Some(Cached {
                        at: Instant::now(),
                        full: flight.full,
                        value: value.clone(),
                    });
                }
            }
        }
        drop(entries);
        if tx.receiver_count() > 0 {
            let _ = tx.send(result.clone());
        }
        result
    }

    pub async fn cancel(&self, key: &str) {
        let entries = self.entries.lock().await;
        if let Some(flight) = entries.get(key).and_then(|entry| entry.flight.as_ref()) {
            if !flight.terminal_joined {
                flight.cancel.cancel();
            }
        }
    }

    pub async fn record(&self, key: &str, point: StatsPoint) {
        let mut entries = self.entries.lock().await;
        entries
            .entry(key.to_owned())
            .or_insert_with(|| Entry {
                flight: None,
                cache: None,
                history: StatsHistory::default(),
            })
            .history
            .push(point);
    }

    pub async fn history_len(&self, key: &str) -> usize {
        self.entries
            .lock()
            .await
            .get(key)
            .map(|entry| entry.history.len())
            .unwrap_or(0)
    }

    pub async fn cached(&self, key: &str) -> Option<T> {
        self.entries
            .lock()
            .await
            .get(key)
            .and_then(|entry| entry.cache.as_ref().map(|cached| cached.value.clone()))
    }

    pub async fn terminal_has_joined(&self, key: &str) -> bool {
        self.entries
            .lock()
            .await
            .get(key)
            .and_then(|entry| entry.flight.as_ref())
            .is_some_and(|flight| flight.terminal_joined && flight.result.strong_count() > 0)
    }

    /// Wait for a sample that is already running. Does not start a new one,
    /// and a monitor joining this way does not mark the sample as terminal-owned.
    pub async fn join_in_flight(&self, key: &str) -> Option<Result<T, String>> {
        let entries = self.entries.lock().await;
        let mut rx = entries.get(key)?.flight.as_ref()?.subscribe()?;
        drop(entries);
        Some(rx.recv().await.unwrap_or_else(|_| Err("stats sample ended".into())))
    }

    pub async fn fresh(&self, key: &str, max_age: Duration) -> Option<T> {
        let entries = self.entries.lock().await;
        let cached = entries.get(key)?.cache.as_ref()?;
        (cached.at.elapsed() <= max_age).then(|| cached.value.clone())
    }

    pub async fn waiter_count(&self, key: &str) -> usize {
        self.entries
            .lock()
            .await
            .get(key)
            .and_then(|entry| entry.flight.as_ref())
            .and_then(|flight| flight.result.upgrade())
            .map(|tx| tx.receiver_count())
            .unwrap_or(0)
    }
}

pub fn shared_server_stats_key(session_id: &str) -> String {
    format!("server-stats:{session_id}")
}

pub fn global_text_samples() -> &'static SharedStats<String> {
    use std::sync::OnceLock;
    static GATE: OnceLock<SharedStats<String>> = OnceLock::new();
    GATE.get_or_init(SharedStats::new)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::oneshot;

    #[tokio::test]
    async fn dropping_owner_releases_waiters_and_allows_a_fresh_sample() {
        use futures::{poll, FutureExt};

        let gate = SharedStats::new();
        let sample = |rx: oneshot::Receiver<u32>| {
            gate.sample("host", true, Duration::ZERO, Instant::now(), move |_| async move {
                Ok(rx.await.unwrap())
            })
        };
        let (old_tx, old_rx) = oneshot::channel();
        let mut owner = Box::pin(sample(old_rx));
        assert!(poll!(&mut owner).is_pending());
        let mut waiter = Box::pin(gate.join_in_flight("host"));
        assert!(poll!(&mut waiter).is_pending());
        assert_eq!(gate.waiter_count("host").await, 1);
        drop(owner);

        // Deliver the late response and drain the old waiter while the replacement runs.
        let (new_tx, new_rx) = oneshot::channel();
        let mut next = Box::pin(sample(new_rx));
        assert!(poll!(&mut next).is_pending());
        assert_eq!(old_tx.send(3), Err(3));
        let ended = waiter.now_or_never();
        assert_eq!(gate.cached("host").await, None);
        let delivered = new_tx.send(4);
        let result = next.now_or_never();
        assert_eq!(
            (ended, delivered, result),
            (Some(Some(Err("stats sample ended".into()))), Ok(()), Some(Ok(4)))
        );
        assert_eq!(gate.cached("host").await, Some(4));
        assert_eq!(gate.join_in_flight("host").now_or_never(), Some(None));
    }

    #[test]
    fn history_keeps_the_last_good_half_hour_and_drops_subsecond_duplicates() {
        let mut history = StatsHistory::default();
        history.push(StatsPoint { at_ms: 0, cpu: Some(1.0), memory: None, disk: None });
        history.push(StatsPoint { at_ms: 500, cpu: Some(9.0), memory: None, disk: None });
        history.push(StatsPoint { at_ms: 1_000, cpu: Some(2.0), memory: None, disk: None });
        assert_eq!(history.len(), 2);
        history.prune(StatsHistory::WINDOW_MS + 1_000);
        assert_eq!(history.len(), 1);
    }

    #[tokio::test]
    async fn concurrent_readers_share_one_sample_and_a_failure_keeps_the_last_good_value() {
        let gate = std::sync::Arc::new(SharedStats::new());
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel();
        let runs = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let runs_worker = runs.clone();
        let gate_worker = gate.clone();
        let worker = tokio::spawn(async move {
            gate_worker
                .sample("host", false, Duration::from_secs(30), Instant::now(), move |_| async move {
                    runs_worker.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let _ = started_tx.send(());
                    release_rx.await.ok();
                    Ok("light".to_owned())
                })
                .await
        });
        started_rx.await.unwrap();
        let runs_join = runs.clone();
        let gate_join = gate.clone();
        let joined = tokio::spawn(async move {
            gate_join
                .sample("host", false, Duration::from_secs(30), Instant::now(), move |_| async move {
                    runs_join.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    Ok("should-not-run".to_owned())
                })
                .await
        });
        while gate.waiter_count("host").await == 0 {
            tokio::task::yield_now().await;
        }
        let _ = release_tx.send(());
        assert_eq!(worker.await.unwrap().unwrap(), "light");
        assert_eq!(joined.await.unwrap().unwrap(), "light");
        assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 1);
        let failed = gate
            .sample("host", true, Duration::ZERO, Instant::now() + Duration::from_secs(5), |_| async {
                Err("collect failed".into())
            })
            .await;
        assert!(failed.is_err());
        assert_eq!(gate.cached("host").await.as_deref(), Some("light"));
    }

    #[tokio::test]
    async fn cancel_leaves_a_terminal_joined_sample_running() {
        let gate = std::sync::Arc::new(SharedStats::<String>::new());
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel();
        let gate_sample = gate.clone();
        let task = tokio::spawn(async move {
            gate_sample
                .sample("host", false, Duration::from_secs(4), Instant::now(), |cancel| async move {
                    let _ = started_tx.send(());
                    tokio::select! {
                        _ = cancel.cancelled() => Err("cancelled".into()),
                        _ = release_rx => Ok("done".into()),
                    }
                })
                .await
        });
        started_rx.await.unwrap();
        let gate_full = gate.clone();
        let full = tokio::spawn(async move {
            gate_full
                .sample("host", true, Duration::ZERO, Instant::now(), |_| async { Ok("full".into()) })
                .await
        });
        while !gate.terminal_has_joined("host").await {
            tokio::task::yield_now().await;
        }
        gate.cancel("host").await;
        let _ = release_tx.send(());
        assert_eq!(task.await.unwrap().as_deref(), Ok("done"));
        assert_eq!(full.await.unwrap().as_deref(), Ok("full"));
    }

    #[tokio::test]
    async fn monitor_joins_the_terminal_sample_without_starting_another() {
        let gate = std::sync::Arc::new(SharedStats::new());
        let key = shared_server_stats_key("session-1");
        let runs = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel();
        let runs_worker = runs.clone();
        let gate_worker = gate.clone();
        let key_worker = key.clone();
        let worker = tokio::spawn(async move {
            gate_worker
                .sample(&key_worker, true, Duration::from_secs(4), Instant::now(), move |_| async move {
                    runs_worker.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let _ = started_tx.send(());
                    release_rx.await.ok();
                    Ok("CPU 1 2 3 4".to_owned())
                })
                .await
        });
        started_rx.await.unwrap();
        let gate_monitor = gate.clone();
        let key_monitor = key.clone();
        let monitor = tokio::spawn(async move { gate_monitor.join_in_flight(&key_monitor).await });
        while gate.waiter_count(&key).await == 0 {
            tokio::task::yield_now().await;
        }
        let _ = release_tx.send(());
        assert_eq!(worker.await.unwrap().unwrap(), "CPU 1 2 3 4");
        assert_eq!(monitor.await.unwrap().unwrap().unwrap(), "CPU 1 2 3 4");
        assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(gate.fresh(&key, Duration::from_secs(4)).await.as_deref(), Some("CPU 1 2 3 4"));
        assert!(!gate.terminal_has_joined(&key).await);
    }
}
