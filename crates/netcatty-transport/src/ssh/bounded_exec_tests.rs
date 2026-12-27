use std::sync::atomic::AtomicBool;

use tokio::sync::mpsc;

use super::*;

struct MockTransport {
    invalidated: AtomicBool,
    invalidations: AtomicUsize,
}

impl MockTransport {
    fn new() -> Self {
        Self {
            invalidated: AtomicBool::new(false),
            invalidations: AtomicUsize::new(0),
        }
    }
}

impl InvalidatableTransport for MockTransport {
    fn invalidate_transport(&self, _reason: &str) -> bool {
        self.invalidated.store(true, Ordering::Release);
        self.invalidations.fetch_add(1, Ordering::AcqRel);
        true
    }

    fn is_transport_invalidated(&self) -> bool {
        self.invalidated.load(Ordering::Acquire)
    }
}

struct MockExecStream {
    rx: mpsc::UnboundedReceiver<ExecStreamEvent>,
    terminated: Arc<AtomicUsize>,
    received_stdin: Arc<parking_lot::Mutex<Option<Vec<u8>>>>,
}

impl MockExecStream {
    fn pair() -> (
        mpsc::UnboundedSender<ExecStreamEvent>,
        Self,
        Arc<AtomicUsize>,
        Arc<parking_lot::Mutex<Option<Vec<u8>>>>,
    ) {
        let (tx, rx) = mpsc::unbounded_channel();
        let terminated = Arc::new(AtomicUsize::new(0));
        let received_stdin = Arc::new(parking_lot::Mutex::new(None));
        (
            tx,
            Self {
                rx,
                terminated: Arc::clone(&terminated),
                received_stdin: Arc::clone(&received_stdin),
            },
            terminated,
            received_stdin,
        )
    }
}

#[async_trait::async_trait]
impl BoundedExecStream for MockExecStream {
    async fn start_exec(&mut self, _command: &str, stdin: Option<&[u8]>) -> Result<(), String> {
        *self.received_stdin.lock() = stdin.map(|s| s.to_vec());
        Ok(())
    }

    async fn next_event(&mut self) -> Option<ExecStreamEvent> {
        self.rx.recv().await
    }

    async fn terminate(&mut self) {
        self.terminated.fetch_add(1, Ordering::AcqRel);
    }
}

#[tokio::test]
async fn open_timeout_invalidates_transport_and_terminates_late_stream() {
    let transport = MockTransport::new();
    let abandoned = Arc::new(AtomicUsize::new(0));
    let (open_tx, open_rx) = tokio::sync::oneshot::channel::<Result<MockExecStream, String>>();
    let (_ev_tx, late_stream, late_terminated, _) = MockExecStream::pair();

    let opts = BoundedExecOptions {
        opening_timeout: Duration::from_millis(15),
        ..Default::default()
    };
    let err = execute_bounded_ssh_command(
        &transport,
        None,
        &abandoned,
        "true",
        opts,
        async move { open_rx.await.unwrap_or_else(|_| Err("dropped".into())) },
    )
    .await
    .expect_err("must time out");

    assert!(err.is_timeout);
    assert_eq!(err.code, CODE_EXEC_OPEN_TIMEOUT);
    assert_eq!(transport.invalidations.load(Ordering::Acquire), 1);

    // Late stream must be terminated automatically.
    let _ = open_tx.send(Ok(late_stream));
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(late_terminated.load(Ordering::Acquire), 1);
}

#[tokio::test]
async fn run_timeout_terminates_stream_with_kill() {
    let transport = MockTransport::new();
    let abandoned = Arc::new(AtomicUsize::new(0));
    let (_tx, stream, terminated, _) = MockExecStream::pair();
    let opts = BoundedExecOptions {
        run_timeout: Duration::from_millis(20),
        ..Default::default()
    };

    let err = execute_bounded_ssh_command(
        &transport,
        None,
        &abandoned,
        "sleep 60",
        opts,
        async move { Ok(stream) },
    )
    .await
    .expect_err("must time out");

    assert!(err.is_timeout);
    assert_eq!(err.code, CODE_EXEC_RUN_TIMEOUT);
    assert_eq!(terminated.load(Ordering::Acquire), 1);
    assert_eq!(transport.invalidations.load(Ordering::Acquire), 0);
}

#[tokio::test]
async fn output_limit_caps_combined_stdout_and_stderr_and_terminates() {
    let transport = MockTransport::new();
    let abandoned = Arc::new(AtomicUsize::new(0));
    let (tx, stream, terminated, _) = MockExecStream::pair();
    tx.send(ExecStreamEvent::Stdout(vec![b'a'; 10])).unwrap();
    tx.send(ExecStreamEvent::Stderr(vec![b'b'; 10])).unwrap();

    let opts = BoundedExecOptions {
        max_output_bytes: 16,
        ..Default::default()
    };

    let err = execute_bounded_ssh_command(
        &transport,
        None,
        &abandoned,
        "flood",
        opts,
        async move { Ok(stream) },
    )
    .await
    .expect_err("must reject output limit");

    assert_eq!(err.code, CODE_EXEC_OUTPUT_LIMIT);
    assert_eq!(terminated.load(Ordering::Acquire), 1);
}

#[tokio::test]
async fn abort_during_execution_terminates_stream() {
    let transport = MockTransport::new();
    let abandoned = Arc::new(AtomicUsize::new(0));
    let (_tx, stream, terminated, _) = MockExecStream::pair();
    let cancel = CancellationToken::new();
    let cancel_clone = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(15)).await;
        cancel_clone.cancel();
    });

    let opts = BoundedExecOptions {
        cancel: Some(cancel),
        ..Default::default()
    };

    let err = execute_bounded_ssh_command(
        &transport,
        None,
        &abandoned,
        "long",
        opts,
        async move { Ok(stream) },
    )
    .await
    .expect_err("must abort");

    assert!(err.is_abort);
    assert!(err.aborted_in_flight);
    assert_eq!(err.code, CODE_EXEC_ABORTED);
    assert_eq!(terminated.load(Ordering::Acquire), 1);
}

#[tokio::test]
async fn abort_before_submission_or_after_exit_has_no_unknown_result() {
    for status in [None, Some(0), Some(7)] {
        let transport = MockTransport::new();
        let abandoned = Arc::new(AtomicUsize::new(0));
        let (tx, stream, _, started) = MockExecStream::pair();
        let cancel = CancellationToken::new();
        if let Some(code) = status {
            tx.send(ExecStreamEvent::ExitStatus(code)).unwrap();
        } else {
            cancel.cancel();
        }
        let opts = BoundedExecOptions {
            cancel: Some(cancel.clone()),
            stdin: Some(vec![]),
            require_exit_status: true,
            ..Default::default()
        };
        let run = execute_bounded_ssh_command(&transport, None, &abandoned, "test", opts, async move { Ok(stream) });
        // Poll the queued exit before cancelling while EOF is still outstanding.
        let (result, ()) = tokio::join!(biased; run, async {
            if status.is_some() {
                while started.lock().is_none() { tokio::task::yield_now().await; }
                cancel.cancel();
            }
        });
        let err = result.unwrap_err();
        assert_eq!(started.lock().is_some(), status.is_some());
        assert!(err.is_abort && !err.aborted_in_flight);
        assert!(matches!(TransportError::from(err), TransportError::Cancelled));
    }
}

#[tokio::test]
async fn preserves_utf8_split_across_chunks() {
    let transport = MockTransport::new();
    let abandoned = Arc::new(AtomicUsize::new(0));
    let (tx, stream, _, _) = MockExecStream::pair();
    let bytes = "hello-utf8-\u{4f60}\u{1f642}".as_bytes();
    tx.send(ExecStreamEvent::Stdout(bytes[..13].to_vec())).unwrap();
    tx.send(ExecStreamEvent::Stdout(bytes[13..16].to_vec())).unwrap();
    tx.send(ExecStreamEvent::Stdout(bytes[16..].to_vec())).unwrap();
    tx.send(ExecStreamEvent::Close(Some(0))).unwrap();

    let out = execute_bounded_ssh_command(
        &transport,
        None,
        &abandoned,
        "printf unicode",
        BoundedExecOptions::default(),
        async move { Ok(stream) },
    )
    .await
    .expect("must succeed");

    assert_eq!(out.stdout, "hello-utf8-\u{4f60}\u{1f642}");
    assert_eq!(out.stderr, "");
    assert_eq!(out.exit_code, Some(0));
}

#[tokio::test]
async fn settles_on_exit_plus_eof_without_waiting_for_close_and_hangs_up_relay() {
    let transport = MockTransport::new();
    let abandoned = Arc::new(AtomicUsize::new(0));
    let (tx, stream, terminated, _) = MockExecStream::pair();
    // Relay never sends Close, only data + stderr EOF + exit + stdout EOF.
    tx.send(ExecStreamEvent::Stdout(b"out\n".to_vec())).unwrap();
    tx.send(ExecStreamEvent::Stderr(b"err\n".to_vec())).unwrap();
    tx.send(ExecStreamEvent::StderrEof).unwrap();
    tx.send(ExecStreamEvent::ExitStatus(0)).unwrap();
    tx.send(ExecStreamEvent::StdoutEof).unwrap();

    let out = execute_bounded_ssh_command(
        &transport,
        None,
        &abandoned,
        "relay exec",
        BoundedExecOptions {
            run_timeout: Duration::from_secs(60),
            ..Default::default()
        },
        async move { Ok(stream) },
    )
    .await
    .expect("must settle immediately");

    assert_eq!(out.stdout, "out\n");
    assert_eq!(out.stderr, "err\n");
    assert_eq!(out.exit_code, Some(0));
    assert_eq!(terminated.load(Ordering::Acquire), 1);
}

#[tokio::test]
async fn does_not_settle_before_eof_when_only_exit_status_arrives() {
    let transport = MockTransport::new();
    let abandoned = Arc::new(AtomicUsize::new(0));
    let (tx, stream, terminated, _) = MockExecStream::pair();

    tx.send(ExecStreamEvent::ExitStatus(0)).unwrap();
    let tx_clone = tx.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        let _ = tx_clone.send(ExecStreamEvent::Stdout(b"trailing".to_vec()));
        let _ = tx_clone.send(ExecStreamEvent::ChannelEof);
    });

    let out = execute_bounded_ssh_command(
        &transport,
        None,
        &abandoned,
        "bg child",
        BoundedExecOptions {
            run_timeout: Duration::from_secs(60),
            ..Default::default()
        },
        async move { Ok(stream) },
    )
    .await
    .expect("must capture trailing output before settling");

    assert_eq!(out.stdout, "trailing");
    assert_eq!(out.exit_code, Some(0));
    assert_eq!(terminated.load(Ordering::Acquire), 1);
}

#[tokio::test]
async fn honors_close_when_no_exit_status_arrives() {
    let transport = MockTransport::new();
    let abandoned = Arc::new(AtomicUsize::new(0));
    let (tx, stream, _, _) = MockExecStream::pair();
    tx.send(ExecStreamEvent::Stdout(b"done".to_vec())).unwrap();
    tx.send(ExecStreamEvent::Close(Some(7))).unwrap();

    let out = execute_bounded_ssh_command(
        &transport,
        None,
        &abandoned,
        "weird server",
        BoundedExecOptions::default(),
        async move { Ok(stream) },
    )
    .await
    .expect("must honor close");

    assert_eq!(out.stdout, "done");
    assert_eq!(out.exit_code, Some(7));
}

#[tokio::test]
async fn preserved_open_timeout_fences_retries_until_late_callback_settles() {
    let transport = MockTransport::new();
    let abandoned = Arc::new(AtomicUsize::new(0));
    let (open_tx, open_rx) = tokio::sync::oneshot::channel::<Result<MockExecStream, String>>();

    let err = execute_bounded_ssh_command(
        &transport,
        None,
        &abandoned,
        "probe",
        BoundedExecOptions {
            opening_timeout: Duration::from_millis(10),
            invalidate_on_open_timeout: false,
            ..Default::default()
        },
        async move { open_rx.await.unwrap_or_else(|_| Err("dropped".into())) },
    )
    .await
    .expect_err("must time out");
    assert_eq!(err.code, CODE_EXEC_OPEN_TIMEOUT);
    assert_eq!(transport.invalidations.load(Ordering::Acquire), 0);

    // Subsequent exec must be fenced with SSH_EXEC_OPEN_PENDING.
    let (_, dummy_stream, _, _) = MockExecStream::pair();
    let fenced = execute_bounded_ssh_command(
        &transport,
        None,
        &abandoned,
        "probe",
        BoundedExecOptions::default(),
        async move { Ok(dummy_stream) },
    )
    .await
    .expect_err("must be fenced");
    assert_eq!(fenced.code, CODE_EXEC_OPEN_PENDING);

    // Settle the late open; the fence clears and a new exec succeeds.
    let (_late_tx, late_stream, late_terminated, _) = MockExecStream::pair();
    let _ = open_tx.send(Ok(late_stream));
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(late_terminated.load(Ordering::Acquire), 1);

    let (tx, stream, _, _) = MockExecStream::pair();
    tx.send(ExecStreamEvent::Stdout(b"recovered".to_vec())).unwrap();
    tx.send(ExecStreamEvent::Close(Some(0))).unwrap();
    let out = execute_bounded_ssh_command(
        &transport,
        None,
        &abandoned,
        "probe",
        BoundedExecOptions::default(),
        async move { Ok(stream) },
    )
    .await
    .expect("should recover after fence clears");
    assert_eq!(out.stdout, "recovered");
}

#[test]
fn remote_watchdog_wraps_command_and_cleans_up_timer_pid() {
    let wrapped = with_remote_watchdog("echo 'hi'", 30);
    assert!(wrapped.contains("sleep 30"));
    assert!(wrapped.contains("nc_tree="));
    assert!(wrapped.contains("kill -9 $nc_tree \"$$\""));
    assert!(wrapped.contains("kill -9 $nc_kids \"$nc_watchdog_pid\""));
    assert!(wrapped.contains("exit $nc_status"));

    let posix = with_posix_remote_watchdog("uname -s", AUXILIARY_EXEC_TIMEOUT_MS);
    assert!(posix.starts_with("exec sh -c '"));
    assert!(posix.contains("sleep 15"));
}

#[cfg(unix)]
#[test]
fn posix_remote_watchdog_cleans_up_fast_and_kills_descendant_tree_on_timeout() {
    use std::process::Command;
    use std::time::Instant;

    // Fast path: 30s watchdog must NOT delay a fast command.
    let fast_cmd = with_posix_remote_watchdog("printf ok", 30_000);
    let started = Instant::now();
    let out = Command::new("/bin/sh")
        .args(["-c", &fast_cmd])
        .output()
        .expect("run fast watchdog command");
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "ok");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "fast probe should not wait for watchdog sleep"
    );

    // Timeout path: descendant sleep process must be killed when 1s watchdog fires.
    let tmp = tempfile::tempdir().unwrap();
    let pid_file = tmp.path().join("child.pid");
    let hang_cmd = with_posix_remote_watchdog(
        &format!("sleep 60 & echo $! > '{}'; wait", pid_file.display()),
        1_000,
    );
    let started = Instant::now();
    let out = Command::new("/bin/sh")
        .args(["-c", &hang_cmd])
        .output()
        .expect("run hanging watchdog command");
    assert!(!out.status.success(), "watchdog should terminate hanging shell");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "watchdog should kill probe well before child sleep completes"
    );
    if let Ok(pid_text) = std::fs::read_to_string(&pid_file) {
        if let Ok(child_pid) = pid_text.trim().parse::<u32>() {
            std::thread::sleep(Duration::from_millis(100));
            let still_alive = Command::new("kill")
                .args(["-0", &child_pid.to_string()])
                .status()
                .is_ok_and(|s| s.success());
            assert!(!still_alive, "descendant process {child_pid} must be SIGKILLed by watchdog");
        }
    }
}

