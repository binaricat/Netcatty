//! Reclaim abandoned file transfers and native requests when another process
//! withdraws authority. Synchronous checks still guard each operation.
use super::*;

pub(super) struct PendingPicker {
    pub(super) generation: Generation,
    pub(super) revoked: CancellationToken,
}

impl PluginFiles {
    pub(in crate::plugin_host) fn observe_revocations(
        self: &Arc<Self>,
        runtime: &tokio::runtime::Handle,
    ) {
        let weak = Arc::downgrade(self);
        let stop = self.stop.clone();
        runtime.spawn(async move {
            loop {
                tokio::select! {
                    _ = stop.cancelled() => break,
                    _ = tokio::time::sleep(std::time::Duration::from_millis(500)) => {}
                }
                let Some(files) = weak.upgrade() else { break };
                if files.handles.lock().is_empty() && files.pickers.lock().is_empty() {
                    continue;
                }
                if tokio::task::spawn_blocking(move || files.check_revocations())
                    .await
                    .is_err()
                {
                    break;
                }
            }
        });
    }

    // Snapshot IDs before reading disk. A concurrent fresh choice must never
    // be compared against the previous generation or an older registry.
    pub(super) fn check_revocations(&self) {
        let waiting: Vec<_> = {
            let mut pending = self.pickers.lock();
            pending.retain(|p| p.strong_count() != 0);
            pending.iter().filter_map(Weak::upgrade).collect()
        };
        let handles: Vec<_> = self
            .handles
            .lock()
            .iter()
            .map(|(id, entry)| (id.clone(), entry.binding.clone(), entry.path.clone()))
            .collect();
        let marker = std::cell::OnceCell::new();
        let registry = std::cell::OnceCell::new();
        let picker_valid = |expected| {
            *marker.get_or_init(|| {
                self.records
                    .parent()
                    .and_then(|dir| generation(dir).ok().flatten())
            }) == Some(expected)
        };
        for picker in waiting {
            if !picker_valid(picker.generation) {
                picker.revoked.cancel();
            }
        }
        let mut expired = Vec::new();
        for (id, binding, path) in handles {
            let valid = match &binding.source {
                Source::Picker(generation) => picker_valid(*generation),
                Source::Saved(key) => registry
                    .get_or_init(|| self.load().ok())
                    .as_ref()
                    .is_some_and(|r| r.entries.get(key) == Some(&path)),
            };
            if !valid {
                expired.push(id);
            }
        }
        for id in expired {
            // Drop the staged file outside the handle table lock.
            let removed = self.handles.lock().remove(&id);
            drop(removed);
        }
    }
}
