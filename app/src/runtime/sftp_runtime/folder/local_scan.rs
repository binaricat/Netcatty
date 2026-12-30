use super::*;
use netcatty_transport::sftp::{
    collect_local_tree_entries_streaming, LocalTreeEntry, LocalTreeTraversalBudget,
};

/// One look-ahead batch per root. Closing the receiver releases a blocked
/// producer even when the folder failed before the walker finished.
pub(super) struct LocalScan {
    batches: tokio::sync::mpsc::Receiver<Vec<LocalTreeEntry>>,
    worker: tokio::task::JoinHandle<Result<(), TransportError>>,
    stop: CancellationToken,
    prefix: Option<String>,
}

impl LocalScan {
    pub(super) fn start(root: PathBuf, parent: &CancellationToken, progressive: bool) -> Self {
        let stop = parent.child_token();
        let token = stop.clone();
        let (tx, batches) = tokio::sync::mpsc::channel(1);
        // Non-drop operations need the complete scan before publishing a
        // resume manifest or preparing a replacement.
        let size = if progressive { 128 } else { usize::MAX };
        let worker = tokio::task::spawn_blocking(move || {
            collect_local_tree_entries_streaming(
                &root,
                LocalTreeTraversalBudget::default(),
                size,
                Some(&token),
                |batch, _| {
                    if tx.blocking_send(batch).is_err() {
                        token.cancel();
                    }
                },
            )
            .map(|_| ())
        });
        Self {
            batches,
            worker,
            stop,
            prefix: None,
        }
    }

    pub(super) async fn next(&mut self) -> Result<Option<Vec<LocalTreeEntry>>, TransportError> {
        let Some(mut batch) = self.batches.recv().await else {
            (&mut self.worker)
                .await
                .map_err(|error| TransportError::Io(error.to_string()))??;
            return Ok(None);
        };
        // The first entry describes the root already prepared by the caller.
        if self.prefix.is_none() {
            self.prefix = Some(batch.remove(0).relative_path);
        }
        let prefix = self.prefix.as_deref().unwrap();
        for entry in &mut batch {
            let relative = entry
                .relative_path
                .strip_prefix(prefix)
                .and_then(|suffix| suffix.strip_prefix('/'))
                .ok_or_else(|| TransportError::Protocol("Invalid local tree entry".into()))?;
            entry.relative_path = relative.to_owned();
        }
        Ok(Some(batch))
    }
}

impl Drop for LocalScan {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}
