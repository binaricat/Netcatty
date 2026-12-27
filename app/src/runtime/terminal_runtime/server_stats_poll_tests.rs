use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn fast_timing() -> ServerStatsTiming {
    ServerStatsTiming {
        warmup: Duration::from_millis(10),
        auto_recovery: Duration::from_millis(80),
        interval_unit: Duration::from_millis(5),
    }
}

#[test]
fn default_timing_matches_electron_2s_warmup_3_failures_and_30s_auto_recovery() {
    let timing = ServerStatsTiming::default();
    assert_eq!(timing.warmup, Duration::from_millis(2000));
    assert_eq!(timing.auto_recovery, Duration::from_millis(30_000));
    assert_eq!(SERVER_STATS_CONSECUTIVE_FAILURE_LIMIT, 3);

    let t0 = tokio::time::Instant::now();
    let mut state = ServerStatsPollState::new(t0);
    let ctrl = ServerStatsControl {
        interval_secs: Some(5),
        hidden: false,
        manual_refresh_seq: 0,
    };
    assert_eq!(
        state.reconcile(ctrl, t0, false),
        ReconcileOutcome::ScheduleProbe {
            deadline: t0 + Duration::from_millis(2000),
            force: false,
        }
    );
    let gen = state.fetch_generation;
    assert_eq!(
        state.on_probe_failure(gen, "err1", t0),
        ProbeFailureOutcome::RetryAtNextInterval
    );
    assert_eq!(
        state.on_probe_failure(gen, "err2", t0),
        ProbeFailureOutcome::RetryAtNextInterval
    );
    assert_eq!(
        state.on_probe_failure(gen, "err3", t0),
        ProbeFailureOutcome::PausedForAutoRecovery(t0 + Duration::from_millis(30_000))
    );
}

#[tokio::test]
async fn three_consecutive_failures_pause_and_auto_recover_after_backoff() {
    let (ctrl_tx, ctrl_rx) = tokio::sync::watch::channel(ServerStatsControl {
        interval_secs: Some(2),
        hidden: false,
        manual_refresh_seq: 0,
    });
    let (ui_tx, ui_rx) = async_channel::unbounded();
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_bg = Arc::clone(&calls);

    let task = tokio::spawn(async move {
        poll_stats_with_fetcher(ctrl_rx, &ui_tx, fast_timing(), move |_secs, _force| {
            let n = calls_bg.fetch_add(1, Ordering::SeqCst) + 1;
            async move {
                if n <= 3 {
                    StatsProbeOutcome::TransientError(format!("boom #{n}"))
                } else {
                    StatsProbeOutcome::Sample(ServerStats {
                        cpu_percent: 37.5,
                        ..Default::default()
                    })
                }
            }
        })
        .await;
    });

    // Wait for 3 failures to occur (warmup 10ms + 2 * 10ms = ~30ms), still well before 80ms backoff.
    tokio::time::sleep(Duration::from_millis(55)).await;
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    assert!(ui_rx.try_recv().is_err());

    // After the 80ms auto-recovery timer fires, probe #4 succeeds and publishes stats (`10e2-096`).
    let ev = tokio::time::timeout(Duration::from_millis(250), ui_rx.recv())
        .await
        .expect("auto-recovery probe must complete")
        .expect("stats event received");
    assert!(calls.load(Ordering::SeqCst) >= 4);
    assert!(matches!(ev, TerminalByteEvent::Stats(s) if (s.cpu_percent - 37.5).abs() < 0.01));

    drop(ctrl_tx);
    let _ = task.await;
}

#[tokio::test]
async fn manual_refresh_cancels_backoff_and_probes_immediately() {
    let (ctrl_tx, ctrl_rx) = tokio::sync::watch::channel(ServerStatsControl {
        interval_secs: Some(2),
        hidden: false,
        manual_refresh_seq: 0,
    });
    let (ui_tx, ui_rx) = async_channel::unbounded();
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_bg = Arc::clone(&calls);

    let long_backoff = ServerStatsTiming {
        warmup: Duration::from_millis(5),
        auto_recovery: Duration::from_secs(30),
        interval_unit: Duration::from_millis(5),
    };
    let task = tokio::spawn(async move {
        poll_stats_with_fetcher(ctrl_rx, &ui_tx, long_backoff, move |_secs, _force| {
            let n = calls_bg.fetch_add(1, Ordering::SeqCst) + 1;
            async move {
                if n <= 3 {
                    StatsProbeOutcome::TransientError("err".into())
                } else {
                    StatsProbeOutcome::Sample(ServerStats {
                        cpu_percent: 88.0,
                        ..Default::default()
                    })
                }
            }
        })
        .await;
    });

    // Hit 3 consecutive failures -> enters 30s backoff.
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(calls.load(Ordering::SeqCst), 3);

    // Manual refresh cancels the 30s backoff and fires immediately at 0ms (`10e2-096`).
    ctrl_tx.send_modify(|c| c.manual_refresh_seq += 1);
    let ev = tokio::time::timeout(Duration::from_millis(150), ui_rx.recv())
        .await
        .expect("manual refresh must not wait for 30s backoff")
        .expect("stats event received");
    assert!(matches!(ev, TerminalByteEvent::Stats(s) if (s.cpu_percent - 88.0).abs() < 0.01));

    drop(ctrl_tx);
    let _ = task.await;
}

#[tokio::test]
async fn hidden_window_pauses_polling_and_catches_up_at_0ms_on_visible() {
    let (ctrl_tx, ctrl_rx) = tokio::sync::watch::channel(ServerStatsControl {
        interval_secs: Some(200),
        hidden: false,
        manual_refresh_seq: 0,
    });
    let (ui_tx, ui_rx) = async_channel::unbounded();
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_bg = Arc::clone(&calls);

    let task = tokio::spawn(async move {
        poll_stats_with_fetcher(ctrl_rx, &ui_tx, fast_timing(), move |_secs, _force| {
            let n = calls_bg.fetch_add(1, Ordering::SeqCst) + 1;
            async move {
                StatsProbeOutcome::Sample(ServerStats {
                    cpu_percent: n as f32 * 10.0,
                    ..Default::default()
                })
            }
        })
        .await;
    });

    // Initial warmup fetch completes (interval is 200 * 5ms = 1000ms).
    let first = tokio::time::timeout(Duration::from_millis(150), ui_rx.recv())
        .await
        .expect("initial sample")
        .unwrap();
    assert!(matches!(first, TerminalByteEvent::Stats(s) if (s.cpu_percent - 10.0).abs() < 0.01));

    // Hide window: pauses polling and emits no empty/reset stats (`10e2-098`).
    ctrl_tx.send_modify(|c| c.hidden = true);
    tokio::time::sleep(Duration::from_millis(40)).await;
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(ui_rx.try_recv().is_err());

    // Become visible again: immediate 0ms catch-up probe fires well before the 1000ms interval!
    ctrl_tx.send_modify(|c| c.hidden = false);
    let catchup = tokio::time::timeout(Duration::from_millis(150), ui_rx.recv())
        .await
        .expect("0ms catch-up probe must fire immediately on visible")
        .unwrap();
    assert!(matches!(catchup, TerminalByteEvent::Stats(s) if (s.cpu_percent - 20.0).abs() < 0.01));

    drop(ctrl_tx);
    let _ = task.await;
}

#[test]
fn fetch_generation_discards_stale_responses_and_pause_clears_giveup() {
    let t0 = tokio::time::Instant::now();
    let mut state = ServerStatsPollState::new(t0);
    let ctrl = ServerStatsControl {
        interval_secs: Some(5),
        hidden: false,
        manual_refresh_seq: 0,
    };
    let _ = state.reconcile(ctrl, t0, false);
    let gen1 = state.fetch_generation;

    // Pausing increments fetch_generation so a late response from gen1 is rejected (`10e2-097`).
    let paused = state.reconcile(
        ServerStatsControl {
            interval_secs: None,
            hidden: false,
            manual_refresh_seq: 0,
        },
        t0 + Duration::from_secs(1),
        true,
    );
    assert_eq!(paused, ReconcileOutcome::Paused);
    assert!(state.fetch_generation > gen1);
    assert!(!state.on_probe_success(gen1));
    assert_eq!(
        state.on_probe_failure(gen1, "late err", t0 + Duration::from_secs(2)),
        ProbeFailureOutcome::Stale
    );
    assert_eq!(state.consecutive_failures, 0);
    assert!(!state.given_up);

    // Re-enabling after 3 failures clears give_up so retry happens immediately (`10e2-096`).
    let t3 = t0 + Duration::from_secs(5);
    let _ = state.reconcile(ctrl, t3, false);
    let gen2 = state.fetch_generation;
    assert_eq!(
        state.on_probe_failure(gen2, "e1", t3),
        ProbeFailureOutcome::RetryAtNextInterval
    );
    assert_eq!(
        state.on_probe_failure(gen2, "e2", t3),
        ProbeFailureOutcome::RetryAtNextInterval
    );
    assert!(matches!(
        state.on_probe_failure(gen2, "e3", t3),
        ProbeFailureOutcome::PausedForAutoRecovery(_)
    ));
    assert!(state.given_up);

    // Disable -> clears give_up; re-enable -> schedules immediate 0ms probe (past warmup).
    let _ = state.reconcile(
        ServerStatsControl {
            interval_secs: None,
            hidden: false,
            manual_refresh_seq: 0,
        },
        t3 + Duration::from_secs(1),
        false,
    );
    assert!(!state.given_up);
    assert_eq!(state.consecutive_failures, 0);
    let resume_t = t3 + Duration::from_secs(2);
    assert_eq!(
        state.reconcile(ctrl, resume_t, false),
        ReconcileOutcome::ScheduleProbe {
            deadline: resume_t,
            force: false,
        }
    );
}
