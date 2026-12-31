use super::*;
use netcatty_sync_core::history::{self, HistoryProvider};
pub(crate) use netcatty_sync_core::history::{HistoryEvent, HistoryFailure};

pub(super) const HISTORY_FILE: &str = "webdav-history.json";

pub(super) fn load(dir: &Path) -> Vec<HistoryEvent> {
    let path = dir.join(HISTORY_FILE);
    if !fs::metadata(&path).is_ok_and(|meta| meta.len() <= 64 * 1024) {
        return Vec::new();
    }
    let mut rows = fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Vec<HistoryEvent>>(&bytes).ok())
        .unwrap_or_default();
    rows.truncate(history::HISTORY_LIMIT);
    rows
}

#[derive(Clone, PartialEq)]
pub(super) struct WebDavReview {
    path: PathBuf,
    generation: Vec<u8>,
}

impl WebDavReview {
    // Older, ambiguous and in-flight reservations stay paused. Only tag a
    // failed sibling probe after we know the target PUT was never sent.
    const CREATE_PROBE: &[u8] = b"create-probe:";

    pub(super) fn probe_failed(&self) -> bool {
        self.failed_create_probe() || self.generation.starts_with(b"replace-probe:")
    }

    fn probe_prefix(condition: &WebDavCondition) -> Option<Vec<u8>> {
        if condition.is_create() {
            return Some(Self::CREATE_PROBE.to_vec());
        }
        condition.replacement_fingerprint().map(|hash| format!("replace-probe:{hash}:").into_bytes())
    }

    pub(super) fn retryable(&self, condition: &WebDavCondition) -> bool {
        Self::probe_prefix(condition).is_some_and(|prefix| {
            self.generation.strip_prefix(prefix.as_slice()).is_some_and(|id| id.len() == 16)
        })
    }

    pub(super) fn failed_create_probe(&self) -> bool {
        self.generation.strip_prefix(Self::CREATE_PROBE).is_some_and(|id| id.len() == 16)
    }

    fn read(path: PathBuf) -> Result<Option<Self>, DomainError> {
        match fs::read(&path) {
            Ok(generation) => Ok(Some(Self { path, generation })),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(DomainError::Storage(e.to_string())),
        }
    }

    pub(super) fn complete(self, runtime: &SyncRuntime) -> Result<(), DomainError> {
        let _lock = runtime.state_lock()?;
        if Self::read(self.path.clone())?.as_ref() != Some(&self) {
            return Err(DomainError::SyncBlocked("WebDAV review changed. Review again.".into()));
        }
        fs::remove_file(self.path).map_err(|e| DomainError::Storage(e.to_string()))
    }
}

impl SyncRuntime {
    fn review_path(&self, provider: &dyn CloudSyncService) -> Option<PathBuf> {
        provider.webdav_review_id().map(|id| self.state.checkpoints_dir.join(format!("webdav-412-{id}")))
    }

    pub(super) fn webdav_review(&self, provider: &dyn CloudSyncService) -> Result<Option<WebDavReview>, DomainError> {
        match self.review_path(provider) {
            Some(path) => WebDavReview::read(path),
            None => Ok(None),
        }
    }

    pub(super) async fn push_checked(
        &mut self,
        provider: &dyn CloudSyncService,
        wire: &TransportSyncedFile,
        condition: Option<&WebDavCondition>,
        reviewed: Option<&WebDavReview>,
    ) -> Result<String, netcatty_transport::types::TransportError> {
        use netcatty_transport::types::TransportError;
        let io = |e: DomainError| TransportError::Io(e.to_string());
        let _publication = self.publication_guard().map_err(io)?;
        let (result, review_update) = self
            .push_checked_under_guard(provider, wire, condition, reviewed)
            .await;
        if let Some(required) = review_update {
            self.schedule.webdav_review_required = required;
        }
        result
    }

    /// Execute a single checked provider upload assuming the caller already holds
    /// `publication_guard()`. Takes `&self` so multi-provider batches can push
    /// concurrently and apply any returned `webdav_review_required` state update
    /// once the batch finishes.
    pub(super) async fn push_checked_under_guard(
        &self,
        provider: &dyn CloudSyncService,
        wire: &TransportSyncedFile,
        condition: Option<&WebDavCondition>,
        reviewed: Option<&WebDavReview>,
    ) -> (
        Result<String, netcatty_transport::types::TransportError>,
        Option<bool>,
    ) {
        use netcatty_transport::types::TransportError;
        if self.state.checkpoints_dir.parent().is_some_and(netcatty_domain::FileVaultStore::desktop_sync_incomplete) {
            return (
                Err(TransportError::Protocol("Cloud uploads paused to protect records not yet verified on this device.".into())),
                None,
            );
        }
        // Reserve the pause before sending. A 412 must not need a second disk write.
        let io = |e: DomainError| TransportError::Io(e.to_string());
        let mut reservation = None;
        let creating = condition.is_some_and(WebDavCondition::is_create);
        let retry = reviewed.is_some_and(|r| condition.is_some_and(|c| r.retryable(c)));
        if let Some(path) = self.review_path(provider) {
            let _lock = match self.state_lock().map_err(io) {
                Ok(lock) => lock,
                Err(err) => return (Err(err), None),
            };
            match WebDavReview::read(path.clone()).map_err(io) {
                Ok(existing) if existing.as_ref() == reviewed => {}
                Ok(_) => {
                    return (
                        Err(TransportError::Protocol("Review the WebDAV conflict in Sync settings.".into())),
                        None,
                    );
                }
                Err(err) => return (Err(err), None),
            }
            // Consume a manual retry before sending, so a crash cannot replay it.
            if reviewed.is_none() || retry {
                let generation = uuid::Uuid::new_v4().as_bytes().to_vec();
                if let Err(err) = key_rotation::atomic_file(&path, &generation).map_err(io) {
                    return (Err(err), None);
                }
                reservation = Some(WebDavReview { path, generation });
            }
        }
        let result = provider.push_checked(wire, condition).await;
        let is_webdav = cloud_key_rotation::provider_key(provider) == "webdav";
        // A server error can arrive after a committed create. Keep the ordinary
        // reservation unless the transport positively identifies a probe failure.
        let failed_probe = matches!(result, Err(TransportError::WebDavProbe(_)));
        let webdav_review_pause = failed_probe || matches!(result, Err(TransportError::WebDavPreconditionFailed))
            || (is_webdav && (creating || retry) && result.is_err())
            || (is_webdav
                && matches!(
                    result,
                    Err(TransportError::Protocol(_) | TransportError::Unsupported(_))
                ));
        if webdav_review_pause {
            let previous = match &reservation {
                Some(pause) => failed_probe.then_some(pause),
                None => reviewed,
            };
            if let Some(previous) = previous {
                let _lock = match self.state_lock().map_err(io) {
                    Ok(lock) => lock,
                    Err(err) => return (Err(err), is_webdav.then_some(true)),
                };
                match WebDavReview::read(previous.path.clone()).map_err(io) {
                    Ok(existing) if existing.as_ref() == Some(previous) => {
                        let probe = condition
                            .filter(|_| failed_probe && reservation.is_some())
                            .and_then(WebDavReview::probe_prefix);
                        let generation = if let Some(prefix) = probe {
                            [prefix.as_slice(), &previous.generation].concat()
                        } else {
                            uuid::Uuid::new_v4().as_bytes().to_vec()
                        };
                        if let Err(err) = key_rotation::atomic_file(&previous.path, &generation).map_err(io) {
                            return (Err(err), is_webdav.then_some(true));
                        }
                    }
                    Ok(_) => {}
                    Err(err) => return (Err(err), is_webdav.then_some(true)),
                }
            }
            // A subsequent automatic round (including after restart) must not silently adopt a new validator.
            return (result, is_webdav.then_some(true));
        }
        let mut review_update = None;
        if let Some(reservation) = reservation {
            if let Err(err) = reservation.complete(self).map_err(io) {
                return (Err(err), None);
            }
            if retry && result.is_ok() {
                review_update = Some(false);
            }
        }
        (result, review_update)
    }

    pub(super) async fn push_with_history(
        &mut self,
        provider: &dyn CloudSyncService,
        wire: &TransportSyncedFile,
        condition: Option<&WebDavCondition>,
        reviewed: Option<&WebDavReview>,
    ) -> Result<String, DomainError> {
        let result = self.push_checked(provider, wire, condition, reviewed).await;
        let id = cloud_key_rotation::provider_key(provider);
        if HistoryProvider::from_key(id).is_some() {
            let failure = result
                .as_ref()
                .err()
                .map(|err| match err {
                    netcatty_transport::types::TransportError::CloudConflict(code) => HistoryFailure::Http(*code),
                    _ => HistoryFailure::transport(&err.to_string()),
                });
            let version = if failure.is_some() {
                self.state.local_version
            } else {
                wire.meta.version
            };
            self.record_history(id, SyncHistoryAction::Upload, version, failure, None);
        }
        result.map_err(|err| match err {
            netcatty_transport::types::TransportError::CloudConflict(_) => DomainError::SyncBlocked(err.to_string()),
            _ => DomainError::Storage(err.to_string()),
        })
    }

    pub(super) fn record_pull_error(
        &mut self,
        provider: &dyn CloudSyncService,
        failure: HistoryFailure,
    ) {
        self.record_history(
            cloud_key_rotation::provider_key(provider),
            SyncHistoryAction::Download,
            self.state.local_version,
            Some(failure),
            None,
        );
    }

    pub(crate) fn visible_history(&self) -> Vec<HistoryEvent> {
        history::visible(&self.history, &self.state.device_name)
    }

    pub(super) fn restore_history_device(&mut self, id: &str, file: &SyncedFile) {
        if let Some(provider) = HistoryProvider::from_key(id) {
            history::restore_device(&mut self.history, provider, file);
        }
    }

    // WebDAV commits its own validator and history separately. Only publish
    // other provider downloads after the local vault accepts the merge.
    pub(super) fn pending_download(id: &str, file: SyncedFile) -> Option<(HistoryProvider, SyncedFile)> {
        let provider = HistoryProvider::from_key(id)?;
        (provider != HistoryProvider::WebDav).then_some((provider, file))
    }

    pub(crate) fn record_applied_download(&mut self, (provider, file): (HistoryProvider, SyncedFile)) {
        self.record_event(provider, SyncHistoryAction::Download, file.meta.version, None, Some(&file));
    }

    pub(super) fn record_history(
        &mut self,
        id: &str,
        action: SyncHistoryAction,
        version: u64,
        failure: Option<HistoryFailure>,
        download: Option<&SyncedFile>,
    ) {
        let Some(provider) = HistoryProvider::from_key(id) else { return };
        self.record_event(provider, action, version, failure, download);
    }

    fn record_event(
        &mut self,
        provider: HistoryProvider,
        action: SyncHistoryAction,
        version: u64,
        failure: Option<HistoryFailure>,
        download: Option<&SyncedFile>,
    ) {
        let Ok(_lock) = self.state_lock() else {
            return;
        };
        let dir = &self.state.checkpoints_dir;
        let mut rows = load(dir);
        history::record(
            &mut rows,
            &self.history,
            provider,
            Utc::now().timestamp_millis(),
            action,
            version,
            failure,
            download,
        );
        if let Ok(bytes) = serde_json::to_vec(&rows) {
            let _ = key_rotation::atomic_file(&dir.join(HISTORY_FILE), &bytes);
        }
        self.history = rows;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s3_history_preserves_provider_without_persisting_error_details() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(HISTORY_FILE);
        fs::write(&path, r#"[{"provider":"webdav","timestamp":1,"action":"upload","version":3,"failure":null}]"#).unwrap();
        let mut rt = SyncRuntime::new(dir.path().into());
        let error = HistoryFailure::transport("S3 PUT failed: HTTP 503 private-marker");
        rt.record_history("s3", SyncHistoryAction::Upload, 0, Some(error), None);
        let disk = fs::read_to_string(path).unwrap();
        assert!(!disk.contains("private-marker"));
        let rows = SyncRuntime::new(dir.path().into()).visible_history();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].provider, HistoryProvider::S3);
        assert_eq!(rows[0].failure, Some(HistoryFailure::Http(503)));
        assert_eq!(rows[1].provider, HistoryProvider::WebDav);
        assert_eq!(rows[1].version, 3);
    }

    #[test]
    fn webdav_history_limits_rows_and_drops_raw_errors_and_names() {
        let dir = tempfile::tempdir().unwrap();
        let mut rt = SyncRuntime::new(dir.path().into());
        assert!(rt.visible_history().is_empty());
        let failure = HistoryFailure::transport(
            "WebDAV push failed: HTTP 503 Service Unavailable, https://guest:private@invalid/",
        );
        assert_eq!(failure, HistoryFailure::Http(503));
        assert_eq!(
            HistoryFailure::transport("untrusted HTTP 503"),
            HistoryFailure::Other
        );
        rt.state.device_name = "Private workstation".into();
        for version in 0..52 {
            let id = if version % 2 == 0 { "webdav" } else { "s3" };
            rt.record_history(id, SyncHistoryAction::Upload, version, Some(failure), None);
        }
        let saved = fs::read_to_string(dir.path().join(HISTORY_FILE)).unwrap();
        assert!(!saved.to_lowercase().contains("private"));
        assert!(!saved.contains("guest"));
        let reopened = SyncRuntime::new(dir.path().into());
        assert_eq!(reopened.history.len(), 50);
        assert_eq!(reopened.history.last().unwrap().version, 2);
        let visible = reopened.visible_history();
        assert_eq!(visible[0].provider, HistoryProvider::S3);
        assert_eq!(visible[1].provider, HistoryProvider::WebDav);
        assert_eq!(visible.len(), 10);
        assert_eq!((visible[0].version, visible[9].version), (51, 42));
        assert_eq!(visible[0].failure, Some(failure));
    }
}
