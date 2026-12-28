//! Cooperative cancellation for one ordinary cloud sync per profile.
//!
//! Only read-only futures may be dropped. Once a publication/local commit
//! begins, finish that unit (all mirrors for replica sync) before stopping.
use netcatty_domain::DomainError;
use parking_lot::Mutex;
use std::{collections::BTreeMap, future::Future, path::{Path, PathBuf}, sync::{Arc, OnceLock, Weak}};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct State {
    stop: CancellationToken,
    committing: Mutex<bool>,
}

#[derive(Clone)]
pub(crate) struct Lease(Arc<State>);

static RUNS: OnceLock<Mutex<BTreeMap<PathBuf, Weak<State>>>> = OnceLock::new();
fn runs() -> &'static Mutex<BTreeMap<PathBuf, Weak<State>>> {
    RUNS.get_or_init(Default::default)
}

impl Lease {
    pub(crate) fn acquire(profile: &Path) -> Option<Self> {
        let mut runs = runs().lock();
        runs.retain(|_, state| state.strong_count() != 0);
        if runs.get(profile).and_then(Weak::upgrade).is_some() { return None; }
        let state = Arc::new(State::default());
        runs.insert(profile.into(), Arc::downgrade(&state));
        Some(Self(state))
    }

    pub(crate) fn requested(&self) -> bool { self.0.stop.is_cancelled() }
    pub(crate) fn next_unit(&self) -> Result<(), DomainError> {
        let mut committing = self.0.committing.lock();
        *committing = false;
        if self.requested() { Err(DomainError::SyncStopped) } else { Ok(()) }
    }
    fn checkpoint(&self) -> Result<(), DomainError> {
        if !*self.0.committing.lock() && self.requested() { Err(DomainError::SyncStopped) } else { Ok(()) }
    }
    fn begin_commit(&self) -> Result<(), DomainError> {
        let mut committing = self.0.committing.lock();
        if !*committing && self.requested() { return Err(DomainError::SyncStopped); }
        *committing = true;
        Ok(())
    }
}

/// None = no cancellable operation; Some(true) = waiting for an atomic unit.
pub(crate) fn status(profile: &Path) -> Option<bool> {
    runs().lock().get(profile).and_then(Weak::upgrade).map(|s| s.stop.is_cancelled())
}

pub(crate) fn request(profile: &Path) -> bool {
    let Some(state) = runs().lock().get(profile).and_then(Weak::upgrade) else { return false; };
    // Serialize the decision with the publication boundary, not network I/O.
    let _commit = state.committing.lock();
    state.stop.cancel();
    true
}

tokio::task_local! { static ACTIVE: Lease; }

pub(crate) async fn scope<F: Future>(lease: Option<Lease>, work: F) -> F::Output {
    match lease { Some(lease) => ACTIVE.scope(lease, work).await, None => work.await }
}
pub(super) fn checkpoint() -> Result<(), DomainError> {
    ACTIVE.try_with(Lease::checkpoint).unwrap_or(Ok(()))
}
pub(super) fn begin_commit() -> Result<(), DomainError> {
    ACTIVE.try_with(Lease::begin_commit).unwrap_or(Ok(()))
}
pub(super) fn next_unit() -> Result<(), DomainError> {
    ACTIVE.try_with(Lease::next_unit).unwrap_or(Ok(()))
}
pub(super) async fn read<F: Future>(work: F) -> Result<F::Output, DomainError> {
    let token = ACTIVE.try_with(|lease| {
        (!*lease.0.committing.lock()).then(|| lease.0.stop.clone())
    }).ok().flatten();
    if let Some(token) = token {
        tokio::select! { biased;
            _ = token.cancelled() => Err(DomainError::SyncStopped),
            value = work => Ok(value),
        }
    } else { Ok(work.await) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn stopped_read_releases_only_its_profile_after_atomic_unit() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let lease = Lease::acquire(a.path()).unwrap();
        let other = Lease::acquire(b.path()).unwrap();
        assert!(Lease::acquire(a.path()).is_none());
        scope(Some(lease.clone()), async {
            assert!(request(a.path()));
            assert!(!other.requested());
            assert!(matches!(read(std::future::pending::<()>()).await, Err(DomainError::SyncStopped)));
            assert!(matches!(begin_commit(), Err(DomainError::SyncStopped)));
        }).await;
        assert!(Lease::acquire(a.path()).is_none());
        drop(lease);
        let lease = Lease::acquire(a.path()).unwrap();
        scope(Some(lease.clone()), async {
            begin_commit().unwrap();
            assert!(request(a.path()));
            assert!(read(std::future::ready(7)).await.is_ok_and(|v| v == 7));
            assert!(Lease::acquire(a.path()).is_none());
            assert!(matches!(next_unit(), Err(DomainError::SyncStopped)));
        }).await;
        drop(lease);
        assert!(status(a.path()).is_none());
        assert!(Lease::acquire(a.path()).is_some());
    }
}
