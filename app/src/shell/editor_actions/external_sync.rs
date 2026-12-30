//! Keep the editor's original metadata across launch and watch installation.
//! Parent-directory events reduce latency. Polls also catch missed atomic renames.
use async_channel::Receiver;
use std::{
    fs::Metadata,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use tokio::time::{timeout_at, Instant};

#[derive(PartialEq, Debug)]
pub(super) struct Stamp(u64, Option<SystemTime>);
impl From<Metadata> for Stamp {
    fn from(m: Metadata) -> Self {
        Self(m.len(), m.modified().ok())
    }
}

pub(super) enum Feedback {
    Synced(Option<String>),
    Failed(String),
    WatchFailed(String),
}

impl Feedback {
    /// The sidebar toast follows SftpSidePanel. Desktop failures also identify
    /// the affected remote file when several editors are open at once.
    pub(super) fn report(
        self,
        hub: &crate::chrome::overlays::ToastHub,
        messages: netcatty_ui::i18n::Messages,
        remote_path: &str,
    ) -> Option<String> {
        use crate::chrome::overlays::ToastKind;
        let file = remote_path
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(remote_path);
        let (kind, message) = match self {
            Self::Synced(Some(warning)) if !warning.is_empty() => (ToastKind::Warning, warning),
            Self::Synced(_) => (
                ToastKind::Success,
                messages.format("sftp.autoSync.success", &[("fileName", file)]),
            ),
            Self::Failed(error) => (
                ToastKind::Error,
                messages.format("sftp.autoSync.error", &[("error", &error)]),
            ),
            Self::WatchFailed(error) => {
                let warning = messages.format("sftp.autoSync.error", &[("error", &error)]);
                hub.push(ToastKind::Warning, warning, None, None, None, None);
                return None;
            }
        };
        hub.push(kind, message.clone(), None, None, None, None);
        Some(if kind == ToastKind::Error {
            format!("{file}: {message}")
        } else {
            message
        })
    }
}

impl Stamp {
    fn changed_since(&self, previous: &Self) -> bool {
        self.0 != previous.0 || self.1 > previous.1
    }
}

// A duplicate notification for the failed write will be discarded by wait().
// Suppress its error only if the queued event can actually trigger a retry.
pub(super) async fn superseded(path: &Path, last: Option<&Stamp>) -> bool {
    let Some(previous) = last else { return false };
    tokio::fs::symlink_metadata(path)
        .await
        .is_ok_and(|metadata| Stamp::from(metadata).changed_since(previous))
}

#[derive(Debug, PartialEq)]
pub(super) enum Change {
    Saved,
    Deleted,
    Closed,
}

pub(super) async fn next(path: &Path, rx: &Receiver<PathBuf>, last: &mut Option<Stamp>) -> Change {
    wait(
        path,
        rx,
        last,
        Duration::from_secs(1),
        Duration::from_millis(500),
    )
    .await
}

async fn wait(
    path: &Path,
    rx: &Receiver<PathBuf>,
    last: &mut Option<Stamp>,
    poll: Duration,
    quiet: Duration,
) -> Change {
    let mut ready = None;
    let mut missing_until = None;
    loop {
        let deadline = missing_until
            .or(ready)
            .unwrap_or_else(|| Instant::now() + poll);
        if matches!(timeout_at(deadline, rx.recv()).await, Ok(Err(_))) {
            return Change::Closed;
        }
        while rx.try_recv().is_ok() {}
        if rx.is_closed() {
            return Change::Closed;
        }
        let current = match tokio::fs::symlink_metadata(path).await {
            Ok(m) => Stamp::from(m),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // Allow a replace-by-rename to finish before retiring the binding.
                if missing_until.is_some_and(|t| t <= Instant::now()) {
                    return Change::Deleted;
                }
                missing_until.get_or_insert_with(|| Instant::now() + quiet);
                continue;
            }
            Err(_) => {
                missing_until = None;
                if ready.is_some() {
                    ready = Some(Instant::now() + poll);
                }
                continue;
            }
        };
        missing_until = None;
        let changed = last
            .as_ref()
            .is_some_and(|prev| current.changed_since(prev));
        *last = Some(current);
        if changed {
            ready = Some(Instant::now() + quiet);
        } else if ready.is_some_and(|t| t <= Instant::now()) {
            return Change::Saved;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    const SHORT: Duration = Duration::from_millis(30);
    #[test]
    fn external_feedback_uses_remote_name_current_locale_and_warning_precedence() {
        use crate::chrome::overlays::{ToastHub, ToastKind};
        use netcatty_ui::i18n::Messages;
        let hub = ToastHub::new();
        let path = "/remote/private/笔记.md";
        let zh = Messages::for_locale("zh-CN");
        let en = Messages::for_locale("en");
        let success = Feedback::Synced(Some(String::new())).report(&hub, zh, path);
        assert_eq!(success.as_deref(), Some("文件已同步到远程：笔记.md"));
        assert_eq!(
            Feedback::Synced(Some("metadata".into()))
                .report(&hub, en, path)
                .as_deref(),
            Some("metadata")
        );
        let failure = Feedback::Failed("denied".into())
            .report(&hub, en, path)
            .unwrap();
        assert!(
            failure.contains("笔记.md")
                && failure.contains("denied")
                && !failure.contains("/remote")
        );
        assert!(Feedback::WatchFailed("watch".into())
            .report(&hub, en, path)
            .is_none());
        let items = hub.snapshot();
        assert_eq!(items.len(), 4);
        assert!(items
            .iter()
            .any(|t| t.kind == ToastKind::Success && t.message == success.as_deref().unwrap()));
        assert!(items
            .iter()
            .any(|t| t.kind == ToastKind::Warning && t.message == "metadata"));
        assert!(items
            .iter()
            .any(|t| t.kind == ToastKind::Error && t.message == "Failed to sync file: denied"));
    }

    #[tokio::test]
    async fn duplicate_events_do_not_hide_external_save_errors() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("draft");
        fs::write(&path, "first").unwrap();
        let last = Some(fs::metadata(&path).unwrap().into());
        assert!(!superseded(&path, last.as_ref()).await);
        fs::write(&path, "second").unwrap();
        assert!(superseded(&path, last.as_ref()).await);
        fs::remove_file(&path).unwrap();
        assert!(!superseded(&path, last.as_ref()).await);
    }

    #[tokio::test]
    async fn consecutive_saves_wait_for_final_write_and_ignore_duplicate_events() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("draft");
        fs::write(&path, "a").unwrap();
        let mut stamp = Some(fs::metadata(&path).unwrap().into());
        let (tx, rx) = async_channel::bounded(4);
        tx.send(path.clone()).await.unwrap();
        let write = async {
            tokio::time::sleep(SHORT).await;
            fs::write(&path, "ab").unwrap();
            tx.send(path.clone()).await.unwrap();
            tokio::time::sleep(SHORT / 2).await;
            fs::write(&path, "abc").unwrap();
            tx.send(path.clone()).await.unwrap();
            Instant::now()
        };
        let (last, change) = tokio::join!(write, wait(&path, &rx, &mut stamp, SHORT, SHORT));
        assert_eq!(change, Change::Saved);
        assert!(last.elapsed() >= SHORT);
        assert_eq!(stamp.as_ref().unwrap().0, 3);
        tx.send(path.clone()).await.unwrap();
        assert!(
            tokio::time::timeout(SHORT * 3, wait(&path, &rx, &mut stamp, SHORT, SHORT))
                .await
                .is_err()
        );
        drop(tx);
        assert_eq!(next(&path, &rx, &mut stamp).await, Change::Closed);
    }
    #[tokio::test]
    async fn poll_recovers_missed_replacement_and_retires_deleted_draft() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("draft");
        fs::write(&path, "a").unwrap();
        let mut stamp = Some(fs::metadata(&path).unwrap().into());
        let (_tx, rx) = async_channel::bounded(4);
        let replacement = tmp.path().join("new");
        fs::write(&replacement, "changed").unwrap();
        fs::rename(replacement, &path).unwrap();
        assert_eq!(
            wait(&path, &rx, &mut stamp, SHORT, SHORT).await,
            Change::Saved
        );
        fs::remove_file(&path).unwrap();
        assert_eq!(
            wait(&path, &rx, &mut stamp, SHORT, SHORT).await,
            Change::Deleted
        );
    }
}
