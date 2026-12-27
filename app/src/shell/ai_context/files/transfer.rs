//! Reserve before queueing and release when the worker settles, even if the
//! caller has stopped waiting for its response.
use super::*;
use std::sync::LazyLock;

#[derive(Hash, PartialEq, Eq)]
pub(super) struct Transfer {
    session: String,
    download: bool,
    local: String,
    remote: String,
}

static ACTIVE: LazyLock<parking_lot::Mutex<HashSet<Arc<Transfer>>>> =
    LazyLock::new(Default::default);

pub(super) struct Reservation(Arc<Transfer>);

impl Reservation {
    pub(super) fn acquire(name: &str, args: &Value) -> Result<Option<Self>, String> {
        if !matches!(name, "sftp_download" | "sftp_upload") {
            return Ok(None);
        }
        let key = Arc::new(Transfer {
            session: required_str(args, "sessionId")?.into(),
            download: name == "sftp_download",
            local: required_path(args, "localPath")?.into(),
            remote: required_path(args, "remotePath")?.into(),
        });
        if !ACTIVE.lock().insert(key.clone()) {
            return Err("An identical SFTP transfer is already in progress.".into());
        }
        Ok(Some(Self(key)))
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        ACTIVE.lock().remove(&self.0);
    }
}

pub(super) type Recheck = async_channel::Sender<tokio::sync::oneshot::Sender<bool>>;

fn reset(error: &TransportError) -> bool {
    let (TransportError::Io(message)
    | TransportError::Connect(message)
    | TransportError::Protocol(message)) = error
    else {
        return false;
    };
    matches!(
        message.as_str(),
        "ECONNRESET" | "read ECONNRESET" | "Connection reset by peer"
    ) || message.starts_with("Connection reset by peer (os error ")
}

// Only opening the channel may be retried. Never replay a transfer, even
// when the error returned by the first write looks like an open failure.
pub(super) async fn open<F, Fut>(
    mut attach: F,
    recheck: &Recheck,
    live: impl Fn() -> bool,
) -> Result<String, TransportError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<String, TransportError>>,
{
    let verify = || async {
        let (tx, rx) = tokio::sync::oneshot::channel();
        if !live() || recheck.send(tx).await.is_err() || !rx.await.unwrap_or(false) || !live() {
            return Err(TransportError::PermissionDenied(SFTP_EXPIRED.into()));
        }
        Ok(())
    };
    tokio::time::timeout(Duration::from_secs(60), async {
        match attach().await {
            Err(error) if reset(&error) && live() => {
                verify().await?;
                let home = attach().await?;
                verify().await?;
                Ok(home)
            }
            result => result,
        }
    })
    .await
    .map_err(|_| TransportError::Timeout("SFTP open".into()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_transfer_stays_reserved_across_turns_until_worker_finishes() {
        let args = json!({"sessionId":"test-a", "localPath":"/tmp/x", "remotePath":"/file "});
        let active = Reservation::acquire("sftp_upload", &args).unwrap();
        assert!(Reservation::acquire("sftp_upload", &args).is_err());
        assert!(Reservation::acquire("sftp_download", &args).is_ok());
        for (key, value) in [
            ("sessionId", "test-b"),
            ("localPath", "/tmp/y"),
            ("remotePath", "/file"),
        ] {
            let mut other = args.clone();
            other[key] = value.into();
            assert!(Reservation::acquire("sftp_upload", &other).is_ok());
        }
        drop(active);
        assert!(Reservation::acquire("sftp_upload", &args).is_ok());
    }

    #[tokio::test]
    async fn open_retry_checks_scope_before_and_after_and_never_replays_twice() {
        for (allow, second_reset, calls, success) in [
            (0, false, 1, false),
            (1, false, 2, false),
            (2, false, 2, true),
            (2, true, 2, false),
        ] {
            let (tx, rx) = async_channel::bounded::<tokio::sync::oneshot::Sender<bool>>(1);
            tokio::spawn(async move {
                for n in 0..2 {
                    if let Ok(reply) = rx.recv().await {
                        let _ = reply.send(n < allow);
                    }
                }
            });
            let mut attempts = 0;
            let result = open(
                || {
                    attempts += 1;
                    std::future::ready(if attempts == 1 || second_reset {
                        Err(TransportError::Io("read ECONNRESET".into()))
                    } else {
                        Ok("/".into())
                    })
                },
                &tx,
                || true,
            )
            .await;
            assert_eq!(attempts, calls);
            assert_eq!(result.is_ok(), success);
        }
        assert!(!reset(&TransportError::Auth("ECONNRESET".into())));
    }
}
