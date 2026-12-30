use super::*;
impl LiveSftpController {
    /// List a real directory via `LocalFsSession` or `RusshSftpSession`, updating the cache.
    pub async fn list_dir(
        &self,
        fs_key: &str,
        dir_path: &str,
    ) -> Result<Arc<Vec<SftpFileEntry>>, TransportError> {
        self.list_dir_for_session(fs_key, dir_path, self.session(fs_key)?)
            .await
    }

    pub(crate) async fn list_dir_for_session(
        &self,
        fs_key: &str,
        dir_path: &str,
        sess: Arc<dyn SftpSession>,
    ) -> Result<Arc<Vec<SftpFileEntry>>, TransportError> {
        let mapped = Self::read_listing(dir_path, sess.clone()).await?;
        self.publish_listing(fs_key, dir_path, &sess, &mapped)?;
        Ok(mapped)
    }

    /// The remembered directory can disappear between logins. Only initial
    /// listings may fall back, and all probes must use the original session.
    pub(crate) async fn list_initial_directory(
        &self,
        fs_key: &str,
        session: Arc<dyn SftpSession>,
        requested: String,
        home: String,
        user: &str,
    ) -> Result<(String, Arc<Vec<SftpFileEntry>>, bool), TransportError> {
        let mut candidates = vec![(requested, false), (home, false), ("/".to_owned(), false)];
        if !matches!(user, "" | "root" | "." | "..") && !user.contains(['/', '\\', '\0']) {
            candidates.push((format!("/home/{user}"), true));
        }
        candidates.push(("/root".to_owned(), true));
        let mut attempted = std::collections::HashSet::new();
        let mut first_error = None;
        for (path, new_home) in candidates {
            if path.is_empty() || !attempted.insert(path.clone()) {
                continue;
            }
            match self.list_dir_for_session(fs_key, &path, session.clone()).await {
                Ok(entries) => return Ok((path, entries, new_home)),
                Err(TransportError::Cancelled) => return Err(TransportError::Cancelled),
                Err(error) => { first_error.get_or_insert(error); }
            }
        }
        Err(first_error.expect("root is always attempted"))
    }

    /// Tree requests must check their tab and path generation before caching.
    pub(crate) async fn read_listing(
        dir_path: &str,
        sess: Arc<dyn SftpSession>,
    ) -> Result<Arc<Vec<SftpFileEntry>>, TransportError> {
        let normalized = absolute_sftp_path(dir_path);
        let raw = sess.list(&normalized).await?;
        if netcatty_sftp_core::path::windows_path(&normalized) {
            for entry in &raw {
                if !matches!(entry.name.as_str(), "." | "..") {
                    Self::entry_path(&normalized, &entry.name)?;
                }
            }
        }
        Ok(Arc::new(raw.into_iter().map(convert_entry).collect()))
    }

    pub(crate) fn publish_listing(
        &self,
        fs_key: &str,
        dir_path: &str,
        sess: &Arc<dyn SftpSession>,
        entries: &Arc<Vec<SftpFileEntry>>,
    ) -> Result<(), TransportError> {
        let sessions = self.sessions.read();
        if !sessions
            .get(fs_key)
            .is_some_and(|current| Arc::ptr_eq(current, sess))
        {
            return Err(TransportError::Cancelled);
        }
        let mut cache = self.cached_dirs.write();
        let key = (fs_key.to_owned(), absolute_sftp_path(dir_path));
        cache.shift_remove(&key);
        cache.insert(key, CachedListing {
            current: Arc::downgrade(entries),
            recent: (fs_key != LOCAL_FS_KEY).then(|| entries.clone()),
        });
        let mut slots = 8;
        let mut remaining = 12_000;
        for cached in cache.values_mut().rev() {
            if let Some(rows) = &cached.recent {
                if slots == 0 || rows.len() > remaining {
                    cached.recent = None;
                } else {
                    slots -= 1;
                    remaining -= rows.len();
                }
            }
        }
        // Keep identity checks valid for all in-flight replies, even when
        // the corresponding rows no longer fit the remote history budget.
        cache.retain(|_, cached| cached.current.strong_count() != 0);
        Ok(())
    }
}
