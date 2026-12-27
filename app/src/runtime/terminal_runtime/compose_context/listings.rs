//! Short-lived completion listings, including requests still in flight.
//! Relative lookups must resolve the current shell directory on every request.
use super::{PathEntryKind, PathListingRequest, clamp_path_listing_limit};
use futures::{
    FutureExt,
    future::{BoxFuture, Shared},
};
use parking_lot::Mutex;
use std::{
    collections::VecDeque,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};

const TTL: Duration = Duration::from_secs(5);
type Rows = Vec<(String, PathEntryKind)>;
type Pending = Shared<BoxFuture<'static, Option<Arc<(Instant, Rows)>>>>;

struct Entry {
    directory: String,
    folders_only: bool,
    prefix: String,
    limit: usize,
    pending: Pending,
}

#[derive(Default)]
struct State {
    owner: Option<Weak<dyn Send + Sync>>,
    full: VecDeque<Entry>,
    filtered: VecDeque<Entry>,
}

#[derive(Default)]
pub(in crate::runtime::terminal_runtime) struct Listings(Mutex<State>);

impl State {
    fn lookup(
        &mut self,
        request: &PathListingRequest,
        prefix: &str,
        limit: usize,
    ) -> Option<(Pending, usize)> {
        let entries = if prefix.is_empty() {
            &mut self.full
        } else {
            &mut self.filtered
        };
        entries.retain(|entry| match entry.pending.peek() {
            None => true,
            Some(None) => false,
            Some(Some(result)) => result.0.elapsed() < TTL,
        });
        let entry = entries.iter().find(|entry| {
            entry.directory == request.directory
                && entry.folders_only == request.folders_only
                && entry.prefix == prefix
                && (entry.limit == limit || prefix.is_empty() && entry.limit >= limit)
        })?;
        Some((entry.pending.clone(), entry.limit))
    }
}

impl Listings {
    pub(super) async fn read(
        &self,
        owner: Weak<dyn Send + Sync>,
        request: PathListingRequest,
        fetch: impl FnOnce(PathListingRequest) -> BoxFuture<'static, Option<Rows>>,
    ) -> Rows {
        let dir = &request.directory;
        if !dir.starts_with('/') && dir != "~" && !dir.starts_with("~/") {
            return fetch(request).await.unwrap_or_default();
        }

        let prefix = request.prefix.to_lowercase();
        let limit = clamp_path_listing_limit(request.limit);
        let current = || {
            let mut state = self.0.lock();
            if !state.owner.as_ref().is_some_and(|old| old.ptr_eq(&owner)) {
                *state = State {
                    owner: Some(owner.clone()),
                    ..State::default()
                };
            }
            state
        };
        if !prefix.is_empty() {
            let full = current().lookup(&request, "", 1);
            if let Some((pending, budget)) = full {
                if let Some(result) = pending.await {
                    // A capped response may not contain all prefix matches.
                    if result.1.len() < budget {
                        return result
                            .1
                            .iter()
                            .filter(|(name, _)| name.to_lowercase().starts_with(&prefix))
                            .take(limit)
                            .cloned()
                            .collect();
                    }
                }
            }
        }
        let pending = {
            let mut state = current();
            if let Some((pending, _)) = state.lookup(&request, &prefix, limit) {
                pending
            } else {
                let (entries, capacity) = if prefix.is_empty() {
                    (&mut state.full, 30)
                } else {
                    (&mut state.filtered, 60)
                };
                if entries.len() >= capacity {
                    entries.pop_front();
                }
                let directory = request.directory.clone();
                let folders_only = request.folders_only;
                let pending = fetch(request)
                    .map(|rows| rows.map(|rows| Arc::new((Instant::now(), rows))))
                    .boxed()
                    .shared();
                entries.push_back(Entry {
                    directory,
                    folders_only,
                    prefix,
                    limit,
                    pending: pending.clone(),
                });
                pending
            }
        };
        pending
            .await
            .map(|result| result.1.iter().take(limit).cloned().collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
