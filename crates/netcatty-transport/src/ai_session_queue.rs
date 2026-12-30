//! Per-session FIFO execution queue ported 1:1 from
//! `infrastructure/ai/shared/sessionExecutionQueue.ts`.

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};

use parking_lot::Mutex;
use tokio::sync::oneshot;

struct QueueTail {
    id: u64,
    ready: tokio::sync::watch::Receiver<bool>,
}

/// Thread-safe per-session FIFO execution queue.
/// Calling `reserve_session_slot(key)` synchronously snaps a place in line so
/// parallel tool calls can do concurrent pre-work (e.g. approval prompts) while
/// still executing serially in emission order.
pub struct SessionExecutionQueue {
    tails: Arc<Mutex<HashMap<String, QueueTail>>>,
    next_id: AtomicU64,
}

impl Default for SessionExecutionQueue {
    fn default() -> Self {
        Self::new()
    }
}

pub struct SessionExecutionSlot {
    key: String,
    slot_id: u64,
    prev_ready: Option<tokio::sync::watch::Receiver<bool>>,
    done_tx: Option<tokio::sync::watch::Sender<bool>>,
    tails: Arc<Mutex<HashMap<String, QueueTail>>>,
    released: AtomicBool,
}

impl SessionExecutionSlot {
    /// Wait until every previously reserved slot for the same session key has released.
    pub async fn ready(&mut self) {
        if let Some(mut rx) = self.prev_ready.take() {
            if !*rx.borrow() {
                // If sender dropped or sent `true`, previous slot is finished.
                let _ = rx.wait_for(|done| *done).await;
            }
        }
    }

    /// Release this slot, allowing the next queued waiter to proceed. Idempotent.
    pub fn release(&self) {
        if self.released.swap(true, Ordering::AcqRel) {
            return;
        }
        if let Some(tx) = &self.done_tx {
            let _ = tx.send(true);
        }
        let mut guard = self.tails.lock();
        if guard.get(&self.key).is_some_and(|t| t.id == self.slot_id) {
            guard.remove(&self.key);
        }
    }
}

impl Drop for SessionExecutionSlot {
    fn drop(&mut self) {
        self.release();
    }
}

impl SessionExecutionQueue {
    pub fn new() -> Self {
        Self {
            tails: Arc::new(Mutex::new(HashMap::new())),
            next_id: AtomicU64::new(1),
        }
    }

    /// Synchronously reserve a FIFO slot in `key`'s queue.
    pub fn reserve_session_slot(&self, key: impl Into<String>) -> SessionExecutionSlot {
        let key = key.into();
        let slot_id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (done_tx, done_rx) = tokio::sync::watch::channel(false);

        let prev_ready = {
            let mut guard = self.tails.lock();
            let prev = guard.insert(
                key.clone(),
                QueueTail {
                    id: slot_id,
                    ready: done_rx,
                },
            );
            prev.map(|t| t.ready)
        };

        SessionExecutionSlot {
            key,
            slot_id,
            prev_ready,
            done_tx: Some(done_tx),
            tails: self.tails.clone(),
            released: AtomicBool::new(false),
        }
    }

    /// Run `task` after every previously reserved slot with the same `key` has released.
    /// Failures/panics never poison subsequent slots because `Drop` releases the slot.
    pub async fn chain_by_session_key<T, F, Fut>(&self, key: impl Into<String>, task: F) -> T
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = T>,
    {
        let mut slot = self.reserve_session_slot(key);
        slot.ready().await;
        let result = task().await;
        slot.release();
        result
    }

    pub fn active_queue_count(&self) -> usize {
        self.tails.lock().len()
    }

    pub fn reset_for_tests(&self) {
        self.tails.lock().clear();
    }
}

static GLOBAL_SESSION_QUEUE: LazyLock<SessionExecutionQueue> =
    LazyLock::new(SessionExecutionQueue::new);

#[cfg(test)]
pub(super) fn tail_id(key: &str) -> Option<u64> {
    GLOBAL_SESSION_QUEUE.tails.lock().get(key).map(|tail| tail.id)
}

pub fn reserve_session_slot(key: impl Into<String>) -> SessionExecutionSlot {
    GLOBAL_SESSION_QUEUE.reserve_session_slot(key)
}

pub async fn chain_by_session_key<T, F, Fut>(key: impl Into<String>, task: F) -> T
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = T>,
{
    GLOBAL_SESSION_QUEUE.chain_by_session_key(key, task).await
}

#[allow(dead_code)]
fn _assert_send_sync() {
    fn assert_send<T: Send>() {}
    assert_send::<SessionExecutionSlot>();
    assert_send::<oneshot::Sender<()>>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn preserves_fifo_reservation_order_despite_out_of_order_prework() {
        let queue = Arc::new(SessionExecutionQueue::new());
        let order = Arc::new(Mutex::new(Vec::<usize>::new()));

        let mut slot1 = queue.reserve_session_slot("sess-a");
        let mut slot2 = queue.reserve_session_slot("sess-a");
        let mut slot3 = queue.reserve_session_slot("sess-a");

        let o1 = order.clone();
        let t1 = tokio::spawn(async move {
            // Slower pre-work (e.g. user approval)
            tokio::time::sleep(Duration::from_millis(40)).await;
            slot1.ready().await;
            o1.lock().push(1);
            slot1.release();
            slot1.release(); // idempotent
        });

        let o2 = order.clone();
        let t2 = tokio::spawn(async move {
            // Faster pre-work, must still wait for slot 1
            tokio::time::sleep(Duration::from_millis(5)).await;
            slot2.ready().await;
            o2.lock().push(2);
            slot2.release();
        });

        let o3 = order.clone();
        let t3 = tokio::spawn(async move {
            slot3.ready().await;
            o3.lock().push(3);
            slot3.release();
        });

        t1.await.unwrap();
        t2.await.unwrap();
        t3.await.unwrap();

        assert_eq!(*order.lock(), vec![1, 2, 3]);
        assert_eq!(queue.active_queue_count(), 0);
    }

    #[tokio::test]
    async fn dropped_or_failed_task_does_not_poison_next_waiter() {
        let queue = Arc::new(SessionExecutionQueue::new());
        let q1 = queue.clone();
        let res1: Result<(), &'static str> = q1
            .chain_by_session_key("sess-b", || async { Err("boom") })
            .await;
        assert!(res1.is_err());

        // Panic in a queued task still releases on Drop
        let q2 = queue.clone();
        let panicked = tokio::spawn(async move {
            q2.chain_by_session_key("sess-b", || async {
                panic!("simulated failure");
            })
            .await;
        })
        .await;
        assert!(panicked.is_err());

        // Next caller runs cleanly
        let next = queue
            .chain_by_session_key("sess-b", || async { 42usize })
            .await;
        assert_eq!(next, 42);
        assert_eq!(queue.active_queue_count(), 0);
    }
}
