//! Only the producer of an image can hand its private copy to the queue.
//! A pasted path (even one named netcatty-paste-*) never grants ownership.
use super::*;

fn identity(path: &str) -> Option<String> {
    let file = Path::new(path);
    if file.parent()? != netcatty_transport::local_pty::safe_netcatty_temp_dir().ok()? {
        return None;
    }
    let meta = file.symlink_metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    #[cfg(unix)]
    let node = {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino())
    };
    #[cfg(not(unix))]
    let node = meta.created().ok()?;
    Some(lock_name(&format!(
        "{path}:{node:?}:{}:{:?}",
        meta.len(),
        meta.modified().ok()?
    )))
}

fn candidate(row: &PersistedTransferTask) -> bool {
    row.source_connection_id == LOCAL_FS_KEY
        && !matches!(row.status, Status::Completed | Status::Cancelled)
        && row.source_path.contains("netcatty-paste-")
}

impl TransferHistory {
    fn receipt(&self, id: &str) -> PathBuf {
        self.0
            .with_file_name(format!(".sftp-image-{}", lock_name(id)))
    }

    pub(in crate::runtime::sftp_runtime) fn save_selection(
        &self,
        task: PersistedTransferTask,
        pause: Option<TransferController>,
        images: Option<Arc<ClipboardSources>>,
    ) -> Result<(), TransportError> {
        if let Some(images) = images.filter(|_| candidate(&task)) {
            let mut pending = images.0.lock();
            if let Some(stamp) = pending.get(&task.source_path) {
                // Claim only this exact staged source. Sidecars stay local and
                // contain no user paths, image bytes or transferable metadata.
                let receipt = self.receipt(&task.id);
                let source = task.source_path.clone();
                if let Some(parent) = receipt.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                use std::io::Write;
                let mut output = std::fs::File::create_new(&receipt)?;
                let written = output.write_all(stamp.as_bytes());
                drop(output);
                if let Err(error) = written
                    .map_err(TransportError::from)
                    .and_then(|_| self.save(task, pause))
                {
                    let _ = std::fs::remove_file(receipt);
                    return Err(error);
                }
                pending.remove(&source);
                return Ok(());
            }
        }
        self.save(task, pause)
    }

    pub(super) fn release_images(
        &self,
        old: Vec<(String, String)>,
        current: &[PersistedTransferTask],
    ) {
        if old.is_empty() {
            return;
        }
        let active: std::collections::HashSet<_> = current
            .iter()
            .filter(|t| candidate(t))
            .map(|t| (&t.id, &t.source_path))
            .collect();
        for (id, path) in old {
            if active.contains(&(&id, &path)) {
                continue;
            }
            let receipt = self.receipt(&id);
            let Ok(expected) = std::fs::read_to_string(&receipt) else {
                continue;
            };
            if identity(&path).as_ref() == Some(&expected) {
                let _ = std::fs::remove_file(&path);
            }
            let _ = std::fs::remove_file(receipt);
        }
    }
}

pub(super) fn tracked(tasks: &[PersistedTransferTask]) -> Vec<(String, String)> {
    tasks
        .iter()
        .filter(|t| candidate(t))
        .map(|t| (t.id.clone(), t.source_path.clone()))
        .collect()
}

impl ClipboardSources {
    pub(crate) fn staged(paths: &[String]) -> std::io::Result<Self> {
        let mut entries = HashMap::new();
        for path in paths {
            let stamp = identity(path)
                .ok_or_else(|| std::io::Error::other("Invalid staged clipboard image"))?;
            entries.insert(path.clone(), stamp);
        }
        Ok(Self(parking_lot::Mutex::new(entries)))
    }
}

impl Drop for ClipboardSources {
    fn drop(&mut self) {
        for (path, stamp) in self.0.get_mut().drain() {
            if identity(&path).as_ref() == Some(&stamp) {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_image_history_owns_only_staged_sources_until_retry_or_retirement() {
        let profile = tempfile::tempdir().unwrap();
        let temp = netcatty_transport::local_pty::safe_netcatty_temp_dir().unwrap();
        for outcome in ["complete", "cancel", "clear", "replacement", "ordinary"] {
            let path = temp.join(format!("netcatty-paste-{}.png", uuid::Uuid::new_v4()));
            let source = path.to_str().unwrap().to_string();
            std::fs::write(&path, b"original").unwrap();
            let data = serde_json::json!({"version":1,"tasks":[{
                "id":outcome, "fileName":"test.png", "sourcePath": source,
                "targetPath":"/dst/test.png", "startTime":now(),
                "sourceConnectionId":"local", "targetConnectionId":"host:test",
                "direction":"upload", "status":"failed"
            }]})
            .to_string();
            let mut task = deserialize_sftp_transfer_center(Some(&data), false, None)
                .tasks
                .remove(0);
            let images = (outcome != "ordinary").then(|| {
                Arc::new(ClipboardSources::staged(std::slice::from_ref(&source)).unwrap())
            });
            TransferHistory::new(profile.path())
                .save_selection(task.clone(), None, images)
                .unwrap();
            let reopened = TransferHistory::new(profile.path());
            assert_eq!(std::fs::read(&path).unwrap(), b"original");
            if outcome == "replacement" {
                std::fs::write(&path, b"replacement").unwrap();
            }
            match outcome {
                "clear" => reopened
                    .clear(&[outcome.to_owned()], &Default::default())
                    .unwrap(),
                "cancel" => {
                    // Only a live retry can be cancelled. Idle failures are cleared.
                    task.status = Status::Transferring;
                    reopened.save(task, None).unwrap();
                    assert!(reopened.mark_cancelled(outcome).unwrap());
                }
                _ => {
                    task.status = Status::Completed;
                    reopened.save(task, None).unwrap();
                }
            }
            assert!(!reopened.receipt(outcome).exists());
            if matches!(outcome, "ordinary" | "replacement") {
                let expected = if outcome == "ordinary" {
                    "original"
                } else {
                    "replacement"
                };
                assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
                std::fs::remove_file(&path).unwrap();
            } else {
                assert!(!path.exists(), "{outcome}");
            }
        }
    }
}
