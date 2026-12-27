//! Session boot-epoch correlation & atomic slot claiming
//! (`electron/bridges/sessionBootEpoch.cjs`, `11b4-018`).
//!
//! Correlates overlapping terminal starts that share one UI `session_id`:
//! a higher `boot_epoch` owns the registry slot; late-arriving superseded boots
//! are atomically rejected and displaced older sessions have their resources
//! torn down without touching the replacement slot.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;
use tokio_util::sync::CancellationToken;

/// Trait implemented by any session entry stored in a boot-epoch registry so
/// displaced older sessions can be torn down cleanly without touching the new slot.
pub trait BootEpochSession: Send + Sync {
    fn boot_epoch(&self) -> Option<u64>;
    fn set_boot_epoch(&self, epoch: u64);
    fn mark_superseded(&self, by_epoch: u64);
    fn dispose_displaced(&self, session_id: &str);
}

#[derive(Debug, PartialEq, Eq)]
pub enum ClaimSlotResult<T> {
    Claimed { displaced: Option<T> },
    Superseded,
}

struct PendingBoot {
    cancel: CancellationToken,
    boot_epoch: Option<u64>,
}

/// Manages pending boot cancellation tokens, latest boot epochs, and atomic
/// slot claiming across reconnect generations (`sessionBootEpoch.cjs`).
pub struct SessionBootEpochRegistry<T: BootEpochSession> {
    pending_aborts: Mutex<HashMap<String, PendingBoot>>,
    latest_epochs: Mutex<HashMap<String, u64>>,
    sessions: Mutex<HashMap<String, Arc<T>>>,
}

impl<T: BootEpochSession> Default for SessionBootEpochRegistry<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: BootEpochSession> SessionBootEpochRegistry<T> {
    pub fn new() -> Self {
        Self {
            pending_aborts: Mutex::new(HashMap::new()),
            latest_epochs: Mutex::new(HashMap::new()),
            sessions: Mutex::new(HashMap::new()),
        }
    }

    /// Registers a `CancellationToken` for an in-flight start; any older pending
    /// boot for the same `session_id` is immediately cancelled.
    pub fn register_pending_boot_abort(
        &self,
        session_id: &str,
        boot_epoch: Option<u64>,
    ) -> CancellationToken {
        let token = CancellationToken::new();
        if session_id.is_empty() {
            return token;
        }
        if let Some(epoch) = boot_epoch {
            let mut latest = self.latest_epochs.lock();
            let entry = latest.entry(session_id.to_string()).or_insert(epoch);
            if epoch > *entry {
                *entry = epoch;
            }
        }
        let mut pending = self.pending_aborts.lock();
        if let Some(old) = pending.insert(
            session_id.to_string(),
            PendingBoot {
                cancel: token.clone(),
                boot_epoch,
            },
        ) {
            old.cancel.cancel();
        }
        token
    }

    /// Aborts a pending boot if its epoch is not newer than `boot_epoch`.
    pub fn abort_pending_boot(&self, session_id: &str, boot_epoch: Option<u64>) -> bool {
        if session_id.is_empty() {
            return false;
        }
        let mut pending = self.pending_aborts.lock();
        let Some(existing) = pending.get(session_id) else {
            return false;
        };
        if let (Some(req), Some(pend)) = (boot_epoch, existing.boot_epoch) {
            if pend > req {
                return false;
            }
        }
        let removed = pending.remove(session_id).unwrap();
        removed.cancel.cancel();
        true
    }

    pub fn has_pending_boot_after(&self, session_id: &str, boot_epoch: u64) -> bool {
        if session_id.is_empty() {
            return false;
        }
        self.pending_aborts
            .lock()
            .get(session_id)
            .and_then(|p| p.boot_epoch)
            .is_some_and(|pend| pend > boot_epoch)
    }

    pub fn has_newer_boot_epoch(&self, session_id: &str, boot_epoch: u64) -> bool {
        if session_id.is_empty() {
            return false;
        }
        self.latest_epochs
            .lock()
            .get(session_id)
            .is_some_and(|&latest| latest > boot_epoch)
    }

    pub fn forget_boot_epoch(&self, session_id: &str, boot_epoch: Option<u64>) {
        if session_id.is_empty() {
            return;
        }
        let mut latest = self.latest_epochs.lock();
        let should_remove = match (boot_epoch, latest.get(session_id).copied()) {
            (None, _) => true,
            (_, None) => true,
            (Some(req), Some(cur)) => cur <= req,
        };
        if should_remove {
            latest.remove(session_id);
        }
    }

    pub fn clear_pending_boot_abort(&self, session_id: &str, token: &CancellationToken) {
        if session_id.is_empty() {
            return;
        }
        let mut pending = self.pending_aborts.lock();
        if pending
            .get(session_id)
            .is_some_and(|p| std::ptr::eq(&p.cancel as *const _, token as *const _) || p.cancel.is_cancelled() == token.is_cancelled() && p.boot_epoch.is_none())
        {
            pending.remove(session_id);
        }
    }

    /// Atomically claims `session_id` for `session` at `boot_epoch` (`11b4-018`):
    /// - Rejects with `Superseded` if an existing session in the slot (or a newer
    ///   registered boot) has a strictly higher `boot_epoch`.
    /// - When replacing an older session (`normalized > existing.boot_epoch`),
    ///   marks the displaced session superseded, stores the replacement first,
    ///   and invokes `dispose_displaced` on the old session outside the lock.
    pub fn claim_session_slot(
        &self,
        session_id: &str,
        session: Arc<T>,
        boot_epoch: Option<u64>,
    ) -> ClaimSlotResult<Arc<T>> {
        let displaced: Option<Arc<T>> = {
            let mut sessions = self.sessions.lock();
            if let Some(existing) = sessions.get(session_id) {
                if !Arc::ptr_eq(existing, &session) {
                    if let (Some(existing_ep), Some(req_ep)) = (existing.boot_epoch(), boot_epoch) {
                        if req_ep < existing_ep {
                            return ClaimSlotResult::Superseded;
                        }
                    }
                }
            }

            if let Some(ep) = boot_epoch {
                session.set_boot_epoch(ep);
                let mut latest = self.latest_epochs.lock();
                let entry = latest.entry(session_id.to_string()).or_insert(ep);
                if ep > *entry {
                    *entry = ep;
                }
            }

            let mut displaced = None;
            if let Some(existing) = sessions.get(session_id) {
                if !Arc::ptr_eq(existing, &session) {
                    if let (Some(existing_ep), Some(req_ep)) = (existing.boot_epoch(), boot_epoch) {
                        if req_ep > existing_ep {
                            existing.mark_superseded(req_ep);
                            displaced = Some(Arc::clone(existing));
                        }
                    }
                }
            }
            sessions.insert(session_id.to_string(), session);
            displaced
        };

        if let Some(ref old) = displaced {
            old.dispose_displaced(session_id);
        }
        ClaimSlotResult::Claimed { displaced }
    }

    pub fn get(&self, session_id: &str) -> Option<Arc<T>> {
        self.sessions.lock().get(session_id).cloned()
    }

    pub fn remove_if_epoch(&self, session_id: &str, boot_epoch: Option<u64>) -> Option<Arc<T>> {
        let mut sessions = self.sessions.lock();
        let matches = sessions.get(session_id).is_some_and(|s| {
            session_matches_boot_epoch(s.as_ref(), boot_epoch)
        });
        if matches {
            sessions.remove(session_id)
        } else {
            None
        }
    }
}

pub fn session_matches_boot_epoch<T: BootEpochSession + ?Sized>(
    session: &T,
    boot_epoch: Option<u64>,
) -> bool {
    match (session.boot_epoch(), boot_epoch) {
        (Some(se), Some(req)) => se == req,
        _ => true,
    }
}

/// Reusable guard helper ensuring a displaced session disposes resources at most once.
#[derive(Debug, Default)]
pub struct DisplacedGuard {
    disposed: AtomicBool,
}

impl DisplacedGuard {
    pub fn mark_once(&self) -> bool {
        !self.disposed.swap(true, Ordering::AcqRel)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, AtomicUsize};

    use super::*;

    struct FakeSession {
        name: &'static str,
        epoch: AtomicU64,
        has_epoch: AtomicBool,
        superseded_by: AtomicU64,
        disposed_count: AtomicUsize,
        guard: DisplacedGuard,
    }

    impl FakeSession {
        fn new(name: &'static str, epoch: Option<u64>) -> Arc<Self> {
            Arc::new(Self {
                name,
                epoch: AtomicU64::new(epoch.unwrap_or(0)),
                has_epoch: AtomicBool::new(epoch.is_some()),
                superseded_by: AtomicU64::new(0),
                disposed_count: AtomicUsize::new(0),
                guard: DisplacedGuard::default(),
            })
        }
    }

    impl BootEpochSession for FakeSession {
        fn boot_epoch(&self) -> Option<u64> {
            self.has_epoch
                .load(Ordering::Acquire)
                .then(|| self.epoch.load(Ordering::Acquire))
        }

        fn set_boot_epoch(&self, epoch: u64) {
            self.epoch.store(epoch, Ordering::Release);
            self.has_epoch.store(true, Ordering::Release);
        }

        fn mark_superseded(&self, by_epoch: u64) {
            self.superseded_by.store(by_epoch, Ordering::Release);
        }

        fn dispose_displaced(&self, _session_id: &str) {
            if self.guard.mark_once() {
                self.disposed_count.fetch_add(1, Ordering::AcqRel);
            }
        }
    }

    #[test]
    fn claim_session_slot_rejects_superseded_and_disposes_displaced_older_session() {
        let reg = SessionBootEpochRegistry::<FakeSession>::new();
        let s1 = FakeSession::new("boot-1", Some(1));
        let s2 = FakeSession::new("boot-2", Some(2));
        let s_stale = FakeSession::new("boot-1-late", Some(1));

        // Claim boot 1
        assert!(matches!(
            reg.claim_session_slot("tab-1", Arc::clone(&s1), Some(1)),
            ClaimSlotResult::Claimed { displaced: None }
        ));
        assert_eq!(reg.get("tab-1").unwrap().name, "boot-1");

        // Claim boot 2 displaces and disposes boot 1
        match reg.claim_session_slot("tab-1", Arc::clone(&s2), Some(2)) {
            ClaimSlotResult::Claimed {
                displaced: Some(old),
            } => {
                assert_eq!(old.name, "boot-1");
            }
            _ => panic!("expected boot-1 to be displaced"),
        }
        assert_eq!(s1.superseded_by.load(Ordering::Acquire), 2);
        assert_eq!(s1.disposed_count.load(Ordering::Acquire), 1);
        assert_eq!(reg.get("tab-1").unwrap().name, "boot-2");

        // Late-arriving boot 1 is atomically rejected and never overwrites boot 2
        assert!(matches!(
            reg.claim_session_slot("tab-1", Arc::clone(&s_stale), Some(1)),
            ClaimSlotResult::Superseded
        ));
        assert_eq!(reg.get("tab-1").unwrap().name, "boot-2");

        // Mismatched epoch remove is a no-op; matching epoch removes cleanly
        assert!(reg.remove_if_epoch("tab-1", Some(1)).is_none());
        assert_eq!(reg.remove_if_epoch("tab-1", Some(2)).unwrap().name, "boot-2");
    }

    #[test]
    fn pending_boot_abort_respects_epoch_ordering() {
        let reg = SessionBootEpochRegistry::<FakeSession>::new();
        let tok1 = reg.register_pending_boot_abort("tab-1", Some(1));
        let tok2 = reg.register_pending_boot_abort("tab-1", Some(2));
        assert!(tok1.is_cancelled());
        assert!(!tok2.is_cancelled());
        assert!(reg.has_pending_boot_after("tab-1", 1));
        assert!(reg.has_newer_boot_epoch("tab-1", 1));

        // Stale abort for epoch 1 must not cancel epoch 2
        assert!(!reg.abort_pending_boot("tab-1", Some(1)));
        assert!(!tok2.is_cancelled());

        // Matching abort for epoch 2 cancels cleanly
        assert!(reg.abort_pending_boot("tab-1", Some(2)));
        assert!(tok2.is_cancelled());
    }
}
