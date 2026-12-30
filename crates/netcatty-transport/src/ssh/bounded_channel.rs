//! Bounded SSH channel opening (`electron/bridges/boundedSshChannelOpen.cjs`).
//!
//! Wraps SSH `shell`, `exec`, `sftp`, `forwardOut`, `forwardIn`, and `subsys`
//! channel opens with:
//! - A 30s default timeout (`DEFAULT_SSH_CHANNEL_OPEN_TIMEOUT_MS = 30_000`)
//! - Cooperative cancellation (`CancellationToken`) settling immediately with
//!   `SSH_CHANNEL_OPEN_ABORTED`
//! - Transport invalidation (`invalidate_ssh_transport`) when a channel open
//!   times out or aborts (unless preserved for best-effort callers)
//! - Immediate rejection on transport disconnect instead of waiting for the full timeout
//! - Late-arriving channel cleanup (`close_late`) if the open resolves after timeout/abort
//! - Bastion rate-limit detection (`channelOpen too offen` / `channelOpen too often`)
//!   and bounded exponential-backoff retry for shell opens.

use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::ssh::transport_invalidation::{
    invalidate_ssh_transport, is_invalidated_ssh_transport, InvalidatableTransport,
};
use crate::types::TransportError;

pub const DEFAULT_SSH_CHANNEL_OPEN_TIMEOUT_MS: u64 = 30_000;
pub const DEFAULT_SSH_CHANNEL_OPEN_RATE_LIMIT_RETRIES: usize = 3;
pub const DEFAULT_SSH_CHANNEL_OPEN_RATE_LIMIT_BACKOFF_MS: u64 = 150;

pub const CODE_CHANNEL_OPEN_TIMEOUT: &str = "SSH_CHANNEL_OPEN_TIMEOUT";
pub const CODE_SHELL_OPEN_TIMEOUT: &str = "SSH_SHELL_OPEN_TIMEOUT";
pub const CODE_FORWARD_OUT_TIMEOUT: &str = "SSH_FORWARD_OUT_TIMEOUT";
pub const CODE_FORWARD_IN_TIMEOUT: &str = "SSH_FORWARD_IN_TIMEOUT";
pub const CODE_SFTP_OPEN_TIMEOUT: &str = "SSH_SFTP_OPEN_TIMEOUT";
pub const CODE_CHANNEL_OPEN_ABORTED: &str = "SSH_CHANNEL_OPEN_ABORTED";

/// Typed error returned by bounded channel opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundedChannelError {
    pub code: &'static str,
    pub message: String,
    pub is_abort: bool,
    pub is_timeout: bool,
}

impl std::fmt::Display for BoundedChannelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} [{}]", self.message, self.code)
    }
}

impl std::error::Error for BoundedChannelError {}

impl From<BoundedChannelError> for TransportError {
    fn from(err: BoundedChannelError) -> Self {
        if err.is_abort {
            TransportError::Cancelled
        } else if err.is_timeout {
            TransportError::Timeout(err.to_string())
        } else {
            TransportError::Io(err.message)
        }
    }
}

/// Configuration for a bounded SSH channel open.
#[derive(Clone)]
pub struct BoundedChannelOpenOptions {
    pub label: String,
    pub timeout: Duration,
    pub timeout_code: &'static str,
    pub cancel: Option<CancellationToken>,
    pub invalidate_on_timeout: bool,
    pub invalidate_on_abort: bool,
    pub on_abandoned_open: Option<Arc<dyn Fn() + Send + Sync>>,
    pub on_abandoned_open_settled: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Default for BoundedChannelOpenOptions {
    fn default() -> Self {
        Self {
            label: "SSH channel open".to_string(),
            timeout: Duration::from_millis(DEFAULT_SSH_CHANNEL_OPEN_TIMEOUT_MS),
            timeout_code: CODE_CHANNEL_OPEN_TIMEOUT,
            cancel: None,
            invalidate_on_timeout: true,
            invalidate_on_abort: true,
            on_abandoned_open: None,
            on_abandoned_open_settled: None,
        }
    }
}

impl BoundedChannelOpenOptions {
    pub fn session() -> Self {
        Self {
            label: "SSH session channel open".to_string(),
            timeout_code: CODE_CHANNEL_OPEN_TIMEOUT,
            ..Self::default()
        }
    }

    pub fn shell() -> Self {
        Self {
            label: "SSH shell channel open".to_string(),
            timeout_code: CODE_SHELL_OPEN_TIMEOUT,
            ..Self::default()
        }
    }

    pub fn sftp() -> Self {
        Self {
            label: "SSH SFTP channel open".to_string(),
            timeout_code: CODE_SFTP_OPEN_TIMEOUT,
            ..Self::default()
        }
    }

    pub fn forward_out() -> Self {
        Self {
            label: "SSH forwardOut channel open".to_string(),
            timeout_code: CODE_FORWARD_OUT_TIMEOUT,
            ..Self::default()
        }
    }

    pub fn forward_in() -> Self {
        Self {
            label: "SSH forwardIn request".to_string(),
            timeout_code: CODE_FORWARD_IN_TIMEOUT,
            ..Self::default()
        }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout.max(Duration::from_millis(1));
        self
    }

    pub fn with_cancel(mut self, cancel: CancellationToken) -> Self {
        self.cancel = Some(cancel);
        self
    }
}

/// Rate-limit retry options for `open_bounded_shell_with_retry`.
#[derive(Clone)]
pub struct BoundedShellRetryOptions {
    pub open: BoundedChannelOpenOptions,
    pub rate_limit_retries: Option<usize>,
    pub rate_limit_retry_timeout: Option<Duration>,
    pub rate_limit_backoff: Duration,
}

impl Default for BoundedShellRetryOptions {
    fn default() -> Self {
        Self {
            open: BoundedChannelOpenOptions::shell(),
            rate_limit_retries: None,
            rate_limit_retry_timeout: None,
            rate_limit_backoff: Duration::from_millis(DEFAULT_SSH_CHANNEL_OPEN_RATE_LIMIT_BACKOFF_MS),
        }
    }
}

/// Detects bastion/jump-server channel rate-limit errors, including the common
/// wire typo `channelOpen too offen`.
pub fn is_ssh_channel_open_rate_limited_error(message: &str) -> bool {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)channelOpen\s+too\s+(?:offen|often)\b")
            .expect("valid rate-limit regex")
    });
    RE.is_match(message)
}

fn channel_abort_error(label: &str) -> BoundedChannelError {
    BoundedChannelError {
        code: CODE_CHANNEL_OPEN_ABORTED,
        message: format!("{label} was cancelled"),
        is_abort: true,
        is_timeout: false,
    }
}

/// Opens an SSH channel with a hard deadline, cancellation support, disconnect
/// awareness, transport invalidation on wedged open, and late-result cleanup.
pub async fn open_bounded_ssh_channel<T, R, Fut, CloseFn, CloseFut>(
    transport: &T,
    disconnect_rx: Option<watch::Receiver<bool>>,
    options: BoundedChannelOpenOptions,
    invoke_fut: Fut,
    close_late: CloseFn,
) -> Result<R, BoundedChannelError>
where
    T: InvalidatableTransport + ?Sized,
    R: Send + 'static,
    Fut: Future<Output = Result<R, String>> + Send + 'static,
    CloseFn: FnOnce(R) -> CloseFut + Send + 'static,
    CloseFut: Future<Output = ()> + Send + 'static,
{
    let timeout = options.timeout.max(Duration::from_millis(1));
    let label = options.label.clone();

    if options.cancel.as_ref().is_some_and(CancellationToken::is_cancelled) {
        return Err(channel_abort_error(&label));
    }

    if is_invalidated_ssh_transport(transport) {
        return Err(BoundedChannelError {
            code: "SSH_TRANSPORT_INVALIDATED",
            message: format!("{label}: SSH transport is already closed or invalidated"),
            is_abort: false,
            is_timeout: false,
        });
    }

    // Spawn the underlying open so that if we time out or abort before it
    // completes, a late-arriving channel is still closed cleanly and
    // `on_abandoned_open_settled` fires.
    let (done_tx, done_rx) = tokio::sync::oneshot::channel::<Result<R, String>>();
    let settled_cb = options.on_abandoned_open_settled.clone();
    let abandoned_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let abandoned_flag_task = Arc::clone(&abandoned_flag);

    tokio::spawn(async move {
        let res = invoke_fut.await;
        match done_tx.send(res) {
            Ok(()) => {}
            Err(late_result) => {
                if let Ok(late_channel) = late_result {
                    close_late(late_channel).await;
                }
                if abandoned_flag_task.swap(false, std::sync::atomic::Ordering::AcqRel) {
                    if let Some(cb) = settled_cb {
                        cb();
                    }
                }
            }
        }
    });

    let cancel_fut = async {
        match &options.cancel {
            Some(token) => token.cancelled().await,
            None => std::future::pending().await,
        }
    };

    let disconnect_fut = async {
        match disconnect_rx {
            Some(mut rx) => {
                if *rx.borrow() {
                    return;
                }
                while rx.changed().await.is_ok() {
                    if *rx.borrow() {
                        return;
                    }
                }
            }
            None => std::future::pending().await,
        }
    };

    let timeout_fut = tokio::time::sleep(timeout);

    tokio::select! {
        biased;
        _ = cancel_fut => {
            let invalidate = options.invalidate_on_abort;
            if !invalidate {
                abandoned_flag.store(true, std::sync::atomic::Ordering::Release);
                if let Some(cb) = &options.on_abandoned_open {
                    cb();
                }
            } else {
                invalidate_ssh_transport(transport, "channel-open-aborted");
            }
            Err(channel_abort_error(&label))
        }
        res = done_rx => {
            match res {
                Ok(Ok(channel)) => Ok(channel),
                Ok(Err(msg)) => Err(BoundedChannelError {
                    code: "SSH_CHANNEL_OPEN_FAILED",
                    message: msg,
                    is_abort: false,
                    is_timeout: false,
                }),
                Err(_) => Err(BoundedChannelError {
                    code: "SSH_CHANNEL_OPEN_FAILED",
                    message: format!("{label} task dropped unexpectedly"),
                    is_abort: false,
                    is_timeout: false,
                }),
            }
        }
        _ = disconnect_fut => {
            Err(BoundedChannelError {
                code: "SSH_TRANSPORT_CLOSED",
                message: format!("{label}: SSH transport disconnected during channel open"),
                is_abort: false,
                is_timeout: false,
            })
        }
        _ = timeout_fut => {
            let invalidate = options.invalidate_on_timeout;
            if !invalidate {
                abandoned_flag.store(true, std::sync::atomic::Ordering::Release);
                if let Some(cb) = &options.on_abandoned_open {
                    cb();
                }
            } else {
                invalidate_ssh_transport(transport, "channel-open-timeout");
            }
            Err(BoundedChannelError {
                code: options.timeout_code,
                message: format!("{label} timed out after {} ms", timeout.as_millis()),
                is_abort: false,
                is_timeout: true,
            })
        }
    }
}

/// Opens a shell channel with bastion rate-limit retry and backoff, matching
/// `openBoundedSshShell` in `boundedSshChannelOpen.cjs`.
pub async fn open_bounded_shell_with_retry<T, R, MakeFut, Fut, CloseFn, CloseFut>(
    transport: &T,
    disconnect_rx: Option<watch::Receiver<bool>>,
    options: BoundedShellRetryOptions,
    mut make_open: MakeFut,
    close_late: CloseFn,
) -> Result<R, BoundedChannelError>
where
    T: InvalidatableTransport + ?Sized,
    R: Send + 'static,
    MakeFut: FnMut() -> Fut,
    Fut: Future<Output = Result<R, String>> + Send + 'static,
    CloseFn: Fn(R) -> CloseFut + Clone + Send + 'static,
    CloseFut: Future<Output = ()> + Send + 'static,
{
    let retry_deadline = options
        .rate_limit_retry_timeout
        .map(|d| Instant::now() + d);
    let max_retries = match (options.rate_limit_retries, options.rate_limit_retry_timeout) {
        (Some(n), _) => n,
        (None, Some(_)) => usize::MAX,
        (None, None) => DEFAULT_SSH_CHANNEL_OPEN_RATE_LIMIT_RETRIES,
    };
    let backoff = options.rate_limit_backoff.max(Duration::from_millis(1));
    let configured_timeout = options.open.timeout.max(Duration::from_millis(1));

    let mut attempt: usize = 0;
    let mut last_rate_limit_error: Option<BoundedChannelError> = None;

    loop {
        let now = Instant::now();
        if let (Some(last_err), Some(deadline)) = (&last_rate_limit_error, retry_deadline) {
            if now >= deadline {
                return Err(last_err.clone());
            }
        }

        let is_retry = last_rate_limit_error.is_some();
        let attempt_timeout = match (retry_deadline, is_retry) {
            (Some(deadline), true) => {
                let remaining = deadline.saturating_duration_since(now).max(Duration::from_millis(1));
                configured_timeout.min(remaining)
            }
            _ => configured_timeout,
        };
        let retry_budget_constrains_attempt = is_retry && attempt_timeout < configured_timeout;

        let mut attempt_opts = options.open.clone();
        attempt_opts.timeout = attempt_timeout;
        attempt_opts.timeout_code = CODE_SHELL_OPEN_TIMEOUT;
        if retry_budget_constrains_attempt {
            attempt_opts.invalidate_on_timeout = false;
        }

        let close_late_clone = close_late.clone();
        match open_bounded_ssh_channel(
            transport,
            disconnect_rx.clone(),
            attempt_opts,
            make_open(),
            move |ch| close_late_clone(ch),
        )
        .await
        {
            Ok(channel) => return Ok(channel),
            Err(err) => {
                if retry_budget_constrains_attempt
                    && err.code == CODE_SHELL_OPEN_TIMEOUT
                {
                    if let Some(last_err) = last_rate_limit_error {
                        return Err(last_err);
                    }
                }
                let aborted = options
                    .open
                    .cancel
                    .as_ref()
                    .is_some_and(CancellationToken::is_cancelled);
                if !is_ssh_channel_open_rate_limited_error(&err.message) || aborted {
                    return Err(err);
                }

                last_rate_limit_error = Some(err.clone());
                let next_delay = backoff.saturating_mul((attempt + 1) as u32);
                let retry_timeout_expired = retry_deadline
                    .is_some_and(|deadline| Instant::now() + next_delay >= deadline);
                if attempt >= max_retries || retry_timeout_expired {
                    return Err(err);
                }
                attempt += 1;

                // Sleep with cancellation & disconnect awareness.
                let cancel_fut = async {
                    match &options.open.cancel {
                        Some(token) => token.cancelled().await,
                        None => std::future::pending().await,
                    }
                };
                let disc_fut = async {
                    match disconnect_rx.clone() {
                        Some(mut rx) => {
                            if *rx.borrow() {
                                return;
                            }
                            while rx.changed().await.is_ok() {
                                if *rx.borrow() {
                                    return;
                                }
                            }
                        }
                        None => std::future::pending().await,
                    }
                };
                tokio::select! {
                    biased;
                    _ = cancel_fut => return Err(channel_abort_error(&options.open.label)),
                    _ = disc_fut => return Err(BoundedChannelError {
                        code: "SSH_TRANSPORT_CLOSED",
                        message: format!("{}: SSH transport disconnected during rate-limit retry", options.open.label),
                        is_abort: false,
                        is_timeout: false,
                    }),
                    _ = tokio::time::sleep(next_delay) => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use super::*;

    struct TestTransport {
        invalidated: AtomicBool,
        invalidations: AtomicUsize,
    }

    impl TestTransport {
        fn new() -> Self {
            Self {
                invalidated: AtomicBool::new(false),
                invalidations: AtomicUsize::new(0),
            }
        }
    }

    impl InvalidatableTransport for TestTransport {
        fn invalidate_transport(&self, _reason: &str) -> bool {
            self.invalidated.store(true, Ordering::Release);
            self.invalidations.fetch_add(1, Ordering::AcqRel);
            true
        }

        fn is_transport_invalidated(&self) -> bool {
            self.invalidated.load(Ordering::Acquire)
        }
    }

    #[tokio::test]
    async fn unresponsive_channel_open_times_out_and_invalidates_transport() {
        let transport = TestTransport::new();
        let opts = BoundedChannelOpenOptions::shell().with_timeout(Duration::from_millis(15));
        let err = open_bounded_ssh_channel(
            &transport,
            None,
            opts,
            std::future::pending::<Result<u32, String>>(),
            |_| async {},
        )
        .await
        .expect_err("must time out");

        assert!(err.is_timeout);
        assert_eq!(err.code, CODE_SHELL_OPEN_TIMEOUT);
        assert_eq!(transport.invalidations.load(Ordering::Acquire), 1);
        assert!(transport.is_transport_invalidated());
    }

    #[tokio::test]
    async fn cancelled_channel_open_settles_immediately_invalidates_and_closes_late_channel() {
        let transport = TestTransport::new();
        let cancel = CancellationToken::new();
        let (tx, rx) = tokio::sync::oneshot::channel::<Result<u32, String>>();
        let closed_late = Arc::new(AtomicUsize::new(0));
        let closed_late_cb = Arc::clone(&closed_late);

        let opts = BoundedChannelOpenOptions::shell()
            .with_timeout(Duration::from_secs(30))
            .with_cancel(cancel.clone());

        let cancel_clone = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            cancel_clone.cancel();
        });

        let err = open_bounded_ssh_channel(
            &transport,
            None,
            opts,
            async move { rx.await.unwrap_or_else(|_| Err("dropped".into())) },
            move |_| {
                let c = Arc::clone(&closed_late_cb);
                async move {
                    c.fetch_add(1, Ordering::AcqRel);
                }
            },
        )
        .await
        .expect_err("must abort");

        assert!(err.is_abort);
        assert_eq!(err.code, CODE_CHANNEL_OPEN_ABORTED);
        assert_eq!(transport.invalidations.load(Ordering::Acquire), 1);

        // Now deliver a late channel and verify it gets closed cleanly.
        let _ = tx.send(Ok(42));
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(closed_late.load(Ordering::Acquire), 1);
    }

    #[tokio::test]
    async fn non_invalidating_cancel_reports_abandoned_open_until_late_callback_settles() {
        let transport = TestTransport::new();
        let cancel = CancellationToken::new();
        let (tx, rx) = tokio::sync::oneshot::channel::<Result<u32, String>>();
        let abandoned = Arc::new(AtomicUsize::new(0));
        let settled = Arc::new(AtomicUsize::new(0));
        let closed_late = Arc::new(AtomicUsize::new(0));

        let mut opts = BoundedChannelOpenOptions::shell()
            .with_timeout(Duration::from_secs(30))
            .with_cancel(cancel.clone());
        opts.invalidate_on_abort = false;
        let a = Arc::clone(&abandoned);
        opts.on_abandoned_open = Some(Arc::new(move || {
            a.fetch_add(1, Ordering::AcqRel);
        }));
        let s = Arc::clone(&settled);
        opts.on_abandoned_open_settled = Some(Arc::new(move || {
            s.fetch_add(1, Ordering::AcqRel);
        }));

        let cancel_clone = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            cancel_clone.cancel();
        });

        let c_late = Arc::clone(&closed_late);
        let err = open_bounded_ssh_channel(
            &transport,
            None,
            opts,
            async move { rx.await.unwrap_or_else(|_| Err("dropped".into())) },
            move |_| {
                let c = Arc::clone(&c_late);
                async move {
                    c.fetch_add(1, Ordering::AcqRel);
                }
            },
        )
        .await
        .expect_err("must abort");

        assert!(err.is_abort);
        assert_eq!(transport.invalidations.load(Ordering::Acquire), 0);
        assert_eq!(abandoned.load(Ordering::Acquire), 1);
        assert_eq!(settled.load(Ordering::Acquire), 0);

        let _ = tx.send(Ok(7));
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(closed_late.load(Ordering::Acquire), 1);
        assert_eq!(settled.load(Ordering::Acquire), 1);
    }

    #[tokio::test]
    async fn transport_disconnect_rejects_immediately_without_waiting_for_timeout() {
        let transport = TestTransport::new();
        let (disc_tx, disc_rx) = watch::channel(false);
        let opts = BoundedChannelOpenOptions::session().with_timeout(Duration::from_secs(30));

        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            let _ = disc_tx.send(true);
        });

        let start = Instant::now();
        let err = open_bounded_ssh_channel(
            &transport,
            Some(disc_rx),
            opts,
            std::future::pending::<Result<u32, String>>(),
            |_| async {},
        )
        .await
        .expect_err("must fail on disconnect");

        assert_eq!(err.code, "SSH_TRANSPORT_CLOSED");
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn rate_limit_error_detection_matches_offen_typo_and_often() {
        assert!(is_ssh_channel_open_rate_limited_error(
            "(SSH) Channel open failure: channelOpen too offen type=session"
        ));
        assert!(is_ssh_channel_open_rate_limited_error(
            "channel open failure: channelOpen too often type=session"
        ));
        assert!(!is_ssh_channel_open_rate_limited_error("Permission denied"));
    }

    #[tokio::test]
    async fn shell_open_retries_bastion_rate_limit_failures_with_backoff() {
        let transport = TestTransport::new();
        let attempts = Arc::new(AtomicUsize::new(0));
        let attempts_cb = Arc::clone(&attempts);
        let opts = BoundedShellRetryOptions {
            open: BoundedChannelOpenOptions::shell().with_timeout(Duration::from_secs(5)),
            rate_limit_retries: Some(3),
            rate_limit_retry_timeout: None,
            rate_limit_backoff: Duration::from_millis(5),
        };

        let val = open_bounded_shell_with_retry(
            &transport,
            None,
            opts,
            move || {
                let n = attempts_cb.fetch_add(1, Ordering::AcqRel) + 1;
                async move {
                    if n < 3 {
                        Err("(SSH) Channel open failure: channelOpen too offen type=session".into())
                    } else {
                        Ok(99u32)
                    }
                }
            },
            |_| async {},
        )
        .await
        .expect("should succeed on 3rd attempt");

        assert_eq!(val, 99);
        assert_eq!(attempts.load(Ordering::Acquire), 3);
    }

    #[tokio::test]
    async fn shell_open_does_not_retry_unrelated_errors() {
        let transport = TestTransport::new();
        let attempts = Arc::new(AtomicUsize::new(0));
        let attempts_cb = Arc::clone(&attempts);
        let opts = BoundedShellRetryOptions {
            open: BoundedChannelOpenOptions::shell().with_timeout(Duration::from_secs(5)),
            rate_limit_retries: Some(3),
            rate_limit_retry_timeout: Some(Duration::from_millis(50)),
            rate_limit_backoff: Duration::from_millis(5),
        };

        let err = open_bounded_shell_with_retry(
            &transport,
            None,
            opts,
            move || {
                attempts_cb.fetch_add(1, Ordering::AcqRel);
                async { Err::<u32, _>("Channel open failure: administratively prohibited".into()) }
            },
            |_: u32| async {},
        )
        .await
        .expect_err("must not retry");

        assert!(err.message.contains("administratively prohibited"));
        assert_eq!(attempts.load(Ordering::Acquire), 1);
    }
}
