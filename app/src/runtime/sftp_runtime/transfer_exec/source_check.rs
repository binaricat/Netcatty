use super::*;
use crate::chrome::sftp::transfer_center::{
    ResumeSourceIssue, ResumeSourceStat, TransferTaskStatus, check_resume_source,
};

pub(super) enum ResumePlan {
    Continue,
    Restart,
    Attention(&'static str),
}

impl LiveSftpController {
    /// Classify the source before opening a writer. The transport checks it
    /// again after admission, including any changes made while queued.
    pub(super) async fn plan_source_resume(
        &self,
        task: &PersistedTransferTask,
        key: &str,
        cancel: &CancellationToken,
    ) -> Result<ResumePlan, TransportError> {
        if task.checkpoint_bytes.unwrap_or(0) == 0 {
            // An explicit second attempt after the user saw the modification
            // warning goes through normal destination conflict handling.
            return Ok(
                if task.status == TransferTaskStatus::Attention
                    && task.reconnect_required == Some(false)
                    && task.checkpoint_bytes == Some(0)
                    && task.retryable == Some(true)
                    && task.error.as_deref() == Some(ResumeSourceIssue::Modified.message())
                {
                    ResumePlan::Restart
                } else {
                    ResumePlan::Continue
                },
            );
        }
        let source = self.session(key)?;
        let remote = key != LOCAL_FS_KEY;
        let (entry, size) = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(TransportError::Cancelled),
            result = async {
                if remote {
                    source.download_stat(&task.source_path).await
                } else {
                    source.stat(&task.source_path).await.map(|entry| {
                        let size = entry.size;
                        (entry, Some(size))
                    })
                }
            } => result?,
        };
        if !Arc::ptr_eq(&source, &self.session(key)?) || cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        if entry.kind != TransportEntryKind::File {
            return Ok(ResumePlan::Continue);
        }
        let observed = ResumeSourceStat {
            size: size.unwrap_or_default(),
            size_known: size.is_some(),
            last_modified: entry.modified_ms.try_into().ok(),
        };
        let issue = check_resume_source(
            (task.total_bytes > 0).then_some(task.total_bytes),
            task.source_last_modified,
            task.checkpoint_bytes,
            observed,
            remote,
        );
        Ok(match issue {
            Some(ResumeSourceIssue::Modified) => {
                ResumePlan::Attention(ResumeSourceIssue::Modified.message())
            }
            Some(ResumeSourceIssue::SizeChanged | ResumeSourceIssue::CheckpointBeyondEnd) => {
                ResumePlan::Restart
            }
            None => ResumePlan::Continue,
        })
    }
}
