use super::*;

impl LiveSftpController {
    /// The picker validates the session on the UI thread. Validate it again
    /// when Tokio starts and keep the same constraint across awaited work.
    pub(crate) async fn with_download_source<T>(
        &self,
        key: &str,
        original: &Arc<dyn SftpSession>,
        task: impl std::future::Future<Output = Result<T, TransportError>>,
    ) -> Result<T, TransportError> {
        let captured = self.checked_transfer_endpoints("", key, LOCAL_FS_KEY)?;
        if !Arc::ptr_eq(original, &captured.source) {
            return Err(TransportError::Io(
                "The SFTP connection changed before download.".into(),
            ));
        }
        let pin = Arc::new(SelectionEndpoints {
            source: key.into(),
            target: LOCAL_FS_KEY.into(),
            captured,
        });
        SELECTION_ENDPOINTS.scope(pin, task).await
    }

    /// Capture both ends before dispatch. A single item, duplicate, or failed
    /// conflict probe must never defer session selection to the first write.
    pub(crate) fn bind_batch(
        &self,
        source: &str,
        target: &str,
        duplicate: bool,
    ) -> Result<SftpBatchConflicts, TransportError> {
        let captured = self.checked_transfer_endpoints("", source, target)?;
        let batch = if duplicate {
            SftpBatchConflicts::duplicate()
        } else {
            SftpBatchConflicts::default()
        };
        batch.endpoints.get_or_init(|| {
            Arc::new(SelectionEndpoints {
                source: source.into(),
                target: target.into(),
                captured,
            })
        });
        Ok(batch)
    }

    pub(crate) async fn probe_bound_batch(
        &self,
        mut batch: SftpBatchConflicts,
        dir: &str,
        paths: &[String],
        cut: bool,
        dialog: bool,
    ) -> Result<SftpBatchConflicts, TransportError> {
        if !dialog && paths.len() < 2 {
            return Ok(batch);
        }
        let pin = batch.endpoints.get().expect("batch bound before dispatch");
        let probe =
            self.checked_batch_conflicts(&pin.source, &pin.target, dir, paths, cut, dialog && cut);
        match SELECTION_ENDPOINTS.scope(pin.clone(), probe).await {
            Ok(prepared) => Ok(prepared),
            Err(err) if dialog => Err(err),
            Err(_) => {
                // Write-only destinations may reject preflight. Serialize the
                // normal per-item checks without dropping the captured sessions.
                batch.serial = true;
                Ok(batch)
            }
        }
    }

    /// A reconnect between the final write and the listing must not redirect
    /// the original directory read to a new session under the same key.
    pub(crate) async fn list_batch_dir(
        &self,
        batch: &SftpBatchConflicts,
        key: &str,
        dir: &str,
    ) -> Result<Arc<Vec<SftpFileEntry>>, TransportError> {
        let listing = self.list_dir(key, dir);
        match batch.endpoints.get() {
            Some(pin) => SELECTION_ENDPOINTS.scope(pin.clone(), listing).await,
            None => listing.await,
        }
    }
}
