use super::*;
use netcatty_domain::{BrowserBookmark, BrowserBookmarkScope, DomainError};

impl VaultRuntime {
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    pub(crate) fn bookmark_store(&self) -> FileVaultStore {
        self.store.clone()
    }

    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    pub(crate) fn recover_bookmarks(
        &mut self,
        plan: netcatty_domain::storage::BookmarkRecovery,
    ) -> Result<(), DomainError> {
        if self.snapshot != *self.last_saved.get_mut() {
            return Err(DomainError::Storage("Save changes and try again. / 请先保存更改再重试。".into()));
        }
        self.snapshot.payload.browser_bookmarks = Some(self.store.append_browser_bookmarks(plan)?);
        self.last_saved.get_mut().clone_from(&self.snapshot);
        Ok(())
    }

    pub(crate) fn change_browser_bookmarks(
        &mut self,
        owner: &str,
        add: Option<BrowserBookmark>,
        remove: Option<&str>,
        edit: Option<&str>,
    ) -> Result<(), DomainError> {
        self.save()?;
        let mut fresh = None;
        self.store.edit_snapshot(|snapshot| {
            let rows = snapshot
                .payload
                .browser_bookmarks
                .get_or_insert_with(Vec::new);
            if let Some((id, bookmark)) = edit.zip(add.as_ref()) {
                let saved = rows
                    .iter_mut()
                    .find(|b| {
                        b.id == id
                            && (b.scope == BrowserBookmarkScope::AllHosts
                                || b.host_id.as_deref() == Some(owner))
                    })
                    .ok_or_else(|| {
                        DomainError::Validation(
                            "Bookmark is no longer available for this host".into(),
                        )
                    })?;
                saved.title.clone_from(&bookmark.title);
                saved.url.clone_from(&bookmark.url);
                saved.icon.clone_from(&bookmark.icon);
                saved.icon_mode=bookmark.icon_mode;
                saved.icon_data_url.clone_from(&bookmark.icon_data_url);
                saved.color.clone_from(&bookmark.color);
                saved.scope = bookmark.scope;
                saved.host_id.clone_from(&bookmark.host_id);
                saved.updated_at = bookmark.updated_at;
            } else if let Some(bookmark) = &add {
                if rows.len() >= 1000 {
                    return Err(DomainError::Validation("Bookmark limit reached".into()));
                }
                let mut bookmark = bookmark.clone();
                bookmark.order = rows
                    .iter()
                    .filter(|b| {
                        b.scope == BrowserBookmarkScope::AllHosts
                            || b.host_id.as_deref() == Some(owner)
                    })
                    .count() as i64;
                rows.push(bookmark);
            }
            if let Some(id) = remove {
                rows.retain(|b| {
                    b.id != id
                        || (b.scope == BrowserBookmarkScope::Host
                            && b.host_id.as_deref() != Some(owner))
                });
            }
            fresh = Some(snapshot.clone());
            Ok(())
        })?;
        self.snapshot = fresh.expect("successful vault edit supplied a snapshot").into();
        self.last_saved.get_mut().clone_from(&self.snapshot);
        Ok(())
    }
}
