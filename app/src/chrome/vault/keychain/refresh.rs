use super::{KeychainAction, KeychainAside, KeychainContextTarget, KeychainState};

impl KeychainAside {
    /// Rebind an editor to the same record even if removing another row
    /// shifted its index. Only the removal of its own record discards a draft.
    fn rebind(
        self,
        key: impl FnOnce(usize) -> Option<usize>,
        identity: impl FnOnce(usize) -> Option<usize>,
    ) -> Option<Self> {
        match self {
            KeychainAside::Identity(Some(index)) => {
                identity(index).map(|i| KeychainAside::Identity(Some(i)))
            }
            KeychainAside::ViewPublic(index) => key(index).map(KeychainAside::ViewPublic),
            KeychainAside::Edit(index) => key(index).map(KeychainAside::Edit),
            KeychainAside::ExportToHost(index) => key(index).map(KeychainAside::ExportToHost),
            other => Some(other),
        }
    }
}

impl KeychainState {
    fn restore_editor(&mut self, next: Option<KeychainAside>) -> bool {
        let close = self.aside.is_some() && next.is_none();
        self.apply(KeychainAction::ClosePopovers);
        self.pending_delete = None;
        if close {
            self.apply(KeychainAction::CloseAside);
        } else {
            self.aside = next;
        }
        close
    }

    pub(super) fn removed_row(&mut self, target: KeychainContextTarget) {
        use KeychainContextTarget::{Identity, Key};
        let shift = |i: usize, removed: Option<usize>| match removed {
            Some(old) if i == old => None,
            Some(old) if i > old => Some(i - 1),
            _ => Some(i),
        };
        let (key, identity) = match target {
            Key(i) => (Some(i), None),
            Identity(i) => (None, Some(i)),
        };
        let next = self.aside.and_then(|aside| {
            aside.rebind(
                |i| shift(i, key),
                |i| shift(i, identity),
            )
        });
        self.restore_editor(next);
    }

    /// A refresh replaces the runtime snapshot used for optimistic writes. Check
    /// the fields submitted by the open form before losing that earlier snapshot.
    /// Order and host usage are independent of the edit. Passwords are checked
    /// against the credential store when saving.
    pub(crate) fn refresh_from_snapshot(
        &mut self,
        rows: KeychainState,
        before: &netcatty_domain::models::SyncPayload,
        after: &netcatty_domain::models::SyncPayload,
    ) -> bool {
        if let Some((id, _)) = &self.identity_origin {
            let old = before.identities.iter().find(|i| i.id == *id);
            let new = after.identities.iter().find(|i| i.id == *id);
            self.draft_conflict |= old.zip(new).is_none_or(|(a, b)| {
                a.label != b.label || a.username != b.username || a.domain != b.domain
                    || a.auth_method != b.auth_method || a.key_id != b.key_id
                    || a.created != b.created
            });
        }
        if let Some((id, _)) = &self.edit_origin {
            let old = before.keys.iter().find(|k| k.id == *id);
            let new = after.keys.iter().find(|k| k.id == *id);
            self.draft_conflict |= old.zip(new).is_none_or(|(a, b)| {
                a.label != b.label || a.private_key != b.private_key || a.public_key != b.public_key
                    || a.certificate != b.certificate || a.save_passphrase != b.save_passphrase
                    || a.source != b.source || a.created != b.created
            });
        }
        self.refresh_after_merge(rows)
    }

    /// Cloud merges and committed deletions can reorder all three collections.
    pub(crate) fn refresh_after_merge(&mut self, rows: KeychainState) -> bool {
        let next = self.aside.and_then(|aside| {
            aside.rebind(
                |index| {
                    let old = self.keys.get(index)?;
                    let new = rows.keys.iter().position(|row| row.id == old.id)?;
                    (self.key_file_paths.get(&old.id) == rows.key_file_paths.get(&old.id))
                        .then_some(new)
                },
                |index| {
                    let old = self.identities.get(index)?;
                    rows.identities.iter().position(|row| row.id == old.id)
                },
            )
        });
        let close = self.restore_editor(next);
        // Preserve the active editor only. All other PEMs must be dropped.
        let draft = match self.aside {
            Some(KeychainAside::Edit(index)) => {
                let id = rows.keys[index].id.clone();
                self.key_private_pems.remove(&id).map(|pem| (id, pem))
            }
            _ => None,
        };
        self.replace_key_rows(rows);
        if let Some((id, pem)) = draft {
            self.key_private_pems.insert(id, pem);
        }
        close
    }
}
