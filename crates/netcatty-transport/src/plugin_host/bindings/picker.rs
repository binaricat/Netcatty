//! Bind a host approval to the revocation generation visible when the
//! prompt opened, even if this plugin has never saved a host.
use super::*;
use std::sync::{Arc, Weak};

const MARKER: &str = ".host-picker-generation";

pub struct HostPicker {
    owner: Weak<HostBindings>,
    generation: [u8; 16],
    cancelled: CancellationToken,
}

impl HostPicker {
    pub fn cancellation(&self) -> CancellationToken {
        self.cancelled.clone()
    }

    pub(super) fn verify(&self, owner: &HostBindings) -> Result<(), &'static str> {
        if self.cancelled.is_cancelled()
            || !std::ptr::eq(self.owner.as_ptr(), owner)
            || read_file(&owner.path.with_file_name(MARKER))?.as_deref() != Some(&self.generation)
        {
            return Err(BAD);
        }
        Ok(())
    }
}

pub(super) fn clear(directory: &std::path::Path) -> Result<(), String> {
    match std::fs::remove_file(directory.join(MARKER)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(BAD.into()),
    }
}

impl HostBindings {
    pub fn begin_picker(self: &Arc<Self>) -> Result<Arc<HostPicker>, &'static str> {
        use std::io::Write;
        let directory = self.path.parent().ok_or(BAD)?;
        // Same lock order as publish. Reconcile a cleared registry before
        // showing a fresh picker, never while submitting an old one.
        let mut records = self.records.lock();
        let _guard = PUBLISH.lock();
        let _lock = lock_file(directory)?;
        if self.stop.is_cancelled() {
            return Err(BAD);
        }
        if records.revision.is_some() && read_file(&self.path)?.is_none() {
            records.revision = None;
            records.selection = None;
            for (digest, entry) in std::mem::take(&mut records.entries) {
                entry.revoked.cancel();
                self.sftp.evict_digest(&digest);
            }
        }
        let marker = directory.join(MARKER);
        let generation = match read_file(&marker)? {
            Some(bytes) => bytes.try_into().map_err(|_| BAD)?,
            None => {
                let next = uuid::Uuid::new_v4().into_bytes();
                let mut temp = tempfile::NamedTempFile::new_in(directory).map_err(|_| BAD)?;
                temp.write_all(&next).map_err(|_| BAD)?;
                temp.persist_noclobber(marker).map_err(|_| BAD)?;
                next
            }
        };
        let picker = Arc::new(HostPicker {
            owner: Arc::downgrade(self),
            generation,
            cancelled: self.stop.child_token(),
        });
        let mut pending = self.pickers.lock();
        pending.retain(|p| p.strong_count() != 0);
        pending.push(Arc::downgrade(&picker));
        Ok(picker)
    }

    /// Resolve a temporary target on the IO executor, including before a
    /// tunnel dial. A saved host or a target from a previous batch is invalid.
    pub fn verified_selection(&self, handle: &str) -> Result<Arc<HostPicker>, &'static str> {
        let selection = {
            let records = self.records.lock();
            let entry = records.entries.get(&key(handle)).ok_or(BAD)?;
            if entry.expires <= now() || entry.tunnel.is_some() {
                return Err(BAD);
            }
            records.selection.clone().ok_or(BAD)?
        };
        selection.verify(self)?;
        Ok(selection)
    }

    pub(super) fn check_pickers(&self) {
        let active: Vec<_> = {
            let mut pending = self.pickers.lock();
            pending.retain(|p| p.strong_count() != 0);
            pending.iter().filter_map(Weak::upgrade).collect()
        };
        if active.is_empty() {
            return;
        }
        let current = read_file(&self.path.with_file_name(MARKER)).ok().flatten();
        for picker in active {
            if current.as_deref() != Some(&picker.generation) {
                picker.cancelled.cancel();
            }
        }
        let mut records = self.records.lock();
        if let Some(issued) = &records.selection {
            let cancelled = issued.cancelled.is_cancelled();
            let clock = now();
            records
                .entries
                .retain(|_, entry| entry.expires == 0 || (!cancelled && entry.expires > clock));
            if !records.entries.values().any(|entry| entry.expires != 0) {
                records.selection = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_picker_cannot_recreate_grants_even_before_the_watcher_runs() {
        let root = tempfile::tempdir().unwrap();
        let owner = Arc::new(HostBindings::load(
            root.path(),
            "one",
            CancellationToken::new(),
        ));
        let stale = owner.begin_picker().unwrap();
        let hosts = vec![("east".to_owned(), "host".to_owned())];
        assert!(!owner.path.exists());
        super::super::clear(root.path()).unwrap();
        let new = owner.begin_picker().unwrap();
        for durable in [false, true] {
            assert!(owner
                .select_for_picker(&hosts, durable, &[], &stale)
                .is_err());
            assert!(!owner.path.exists());
            assert!(owner.records.lock().entries.is_empty());
        }
        owner.check_pickers();
        assert!(stale.cancellation().is_cancelled());
        assert!(!new.cancellation().is_cancelled());
        let token = owner
            .select_for_picker(&hosts, true, &[], &new)
            .unwrap()
            .remove(0)
            .2
            .unwrap();
        assert!(owner.matches(&token, "east", "host"));
    }

    #[tokio::test]
    async fn picker_watch_without_any_grant_releases_pending_requests() {
        let root = tempfile::tempdir().unwrap();
        let load = || {
            Arc::new(HostBindings::load(
                root.path(),
                "one",
                CancellationToken::new(),
            ))
        };
        let owner = load();
        owner.observe_revocations(&tokio::runtime::Handle::current());
        for _ in 0..100 {
            drop(owner.begin_picker().unwrap());
        }
        let picker = owner.begin_picker().unwrap();
        assert_eq!(owner.pickers.lock().len(), 1);
        let hosts = vec![("east".to_owned(), "host".to_owned())];
        assert!(load()
            .select_for_picker(&hosts, false, &[], &picker)
            .is_err());
        super::super::clear(root.path()).unwrap();
        tokio::time::timeout(
            std::time::Duration::from_secs(3),
            picker.cancellation().cancelled(),
        )
        .await
        .unwrap();
        let next = owner.begin_picker().unwrap();
        let handle = owner
            .select_for_picker(&hosts, false, &[], &next)
            .unwrap()
            .remove(0)
            .0;
        assert!(owner.matches(&handle, "east", "host"));
        assert!(!owner.path.exists());
    }

    #[test]
    fn fresh_choice_after_revoke_all_does_not_need_a_second_submission() {
        let root = tempfile::tempdir().unwrap();
        let owner = Arc::new(HostBindings::load(
            root.path(),
            "one",
            CancellationToken::new(),
        ));
        let first = owner.begin_picker().unwrap();
        let old = owner
            .select_for_picker(&[("old".into(), "east".into())], true, &[], &first)
            .unwrap()
            .remove(0)
            .2
            .unwrap();
        let watch = owner.watch_host(&old).unwrap();
        super::super::clear(root.path()).unwrap();
        let fresh = owner.begin_picker().unwrap();
        let new = owner
            .select_for_picker(&[("new".into(), "west".into())], true, &[&old], &fresh)
            .unwrap()
            .remove(0)
            .2
            .unwrap();
        assert!(watch.is_cancelled());
        assert!(owner.resolve(&old, true).is_none());
        let reopened = HostBindings::load(root.path(), "one", CancellationToken::new());
        assert!(reopened.matches(&new, "new", "west"));
        assert!(reopened.resolve(&old, true).is_none());
    }
    #[test]
    fn withdrawn_temporary_target_cannot_become_a_saved_tunnel_before_polling() {
        let root = tempfile::tempdir().unwrap();
        let owner = Arc::new(HostBindings::load(
            root.path(),
            "one",
            CancellationToken::new(),
        ));
        let hosts = vec![("east".to_owned(), "server".to_owned())];
        let picker = owner.begin_picker().unwrap();
        let handle = owner
            .select_for_picker(&hosts, false, &[], &picker)
            .unwrap()
            .remove(0)
            .0;
        drop(picker);
        super::super::clear(root.path()).unwrap();
        assert!(owner.remember_tunnel(&handle, "tcp://db:443").is_err());
        assert!(!owner.path.exists());
    }

    #[tokio::test]
    async fn external_revoke_invalidates_returned_targets_after_picker_closes() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("temporary-selection.fixture"), []).unwrap();
        let owner = Arc::new(HostBindings::load(
            root.path(),
            "one",
            CancellationToken::new(),
        ));
        owner.observe_revocations(&tokio::runtime::Handle::current());
        let hosts = vec![("east".to_owned(), "server".to_owned())];
        for durable in [false, true] {
            let picker = owner.begin_picker().unwrap();
            let (handle, expires, saved) = owner
                .select_for_picker(&hosts, durable, &[], &picker)
                .unwrap()
                .remove(0);
            drop(picker);
            let expected = serde_json::json!(handle);
            let target = serde_json::json!({"kind":"host.selection","scope":"metadata","revision":handle,"handle":handle,"expiresAt":expires});
            assert!(owner.valid_selection(&target, &expected));
            super::super::revoke_in_child(root.path(), "clear-fixture");
            tokio::time::timeout(std::time::Duration::from_secs(3), async {
                while owner.resolve(&handle, false).is_some()
                    || saved
                        .as_ref()
                        .is_some_and(|s| owner.resolve(s, true).is_some())
                {
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("withdrawn selection still accepted");
            assert!(!owner.valid_selection(&target, &expected));
            assert!(!owner.matches(&handle, "east", "server"));
            assert!(owner.remember_tunnel(&handle, "tcp://db:443").is_err());
            assert!(!owner.path.exists());
        }
    }
}
