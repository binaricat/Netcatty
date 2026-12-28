use super::*;
use futures::{channel::oneshot, FutureExt};
use gpui_kit::TestAppContext;
use std::sync::mpsc;
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(5);

fn app() -> TestAppContext {
    let app = TestAppContext::single();
    app.update(TokioRuntime::init);
    app
}

#[test]
fn drop_cancels_started_worker_before_and_after_receiver_poll() {
    let app = app();
    for poll_first in [false, true] {
        let (started, ready) = mpsc::channel();
        let (gate, wait) = oneshot::channel::<()>();
        let task = app.update(|cx| TokioRuntime::spawn(cx, async move {
            started.send(()).unwrap();
            wait.await.unwrap();
        }));
        ready.recv_timeout(LIMIT).unwrap();
        if poll_first {
            app.run_until_parked();
        }
        drop(task);
        app.run_until_parked();
        let start = Instant::now();
        while !gate.is_canceled() {
            assert!(start.elapsed() < LIMIT, "poll_first={poll_first}");
            std::thread::yield_now();
        }
    }
    app.quit();
}

#[test]
fn results_keep_business_errors_separate_from_worker_panics() {
    let app = app();
    for case in 0..3 {
        let mut task = app.update(|cx| TokioRuntime::spawn(cx, async move {
            match case {
                0 => Ok(42),
                1 => Err("business"),
                _ => panic!("worker"),
            }
        }));
        let start = Instant::now();
        let result = loop {
            app.run_until_parked();
            if let Some(result) = (&mut task).now_or_never() {
                break result;
            }
            assert!(start.elapsed() < LIMIT);
            std::thread::yield_now();
        };
        match case {
            0 => assert_eq!(result.unwrap(), Ok(42)),
            1 => assert_eq!(result.unwrap(), Err("business")),
            _ => assert!(result.unwrap_err().is_panic()),
        }
    }
    app.quit();
}

#[test]
fn detach_runs_to_completion_and_racing_drop_releases_output() {
    let app = app();
    for i in 0..65 {
        let (gate, wait) = oneshot::channel();
        let (tx, rx) = mpsc::channel();
        let task = app.update(|cx| TokioRuntime::spawn(cx, async move {
            wait.await.unwrap();
            tx.send(()).unwrap();
            tx
        }));
        app.run_until_parked();
        if i == 0 {
            task.detach();
            gate.send(()).unwrap();
            rx.recv_timeout(LIMIT).unwrap();
        } else {
            gate.send(()).unwrap();
            drop(task);
        }
        let start = Instant::now();
        loop {
            app.run_until_parked();
            if matches!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected)) {
                break;
            }
            assert!(start.elapsed() < LIMIT);
            std::thread::yield_now();
        }
    }
    app.quit();
}

#[test]
fn quit_stops_pending_detached_work() {
    let app = app();
    let (started, ready) = mpsc::channel();
    let (gate, wait) = oneshot::channel::<()>();
    app.update(|cx| TokioRuntime::spawn(cx, async move {
        started.send(()).unwrap();
        wait.await.unwrap();
    })).detach();
    ready.recv_timeout(LIMIT).unwrap();
    app.run_until_parked();
    assert!(!gate.is_canceled());
    app.quit();
    drop(app);
    assert!(gate.is_canceled());
}
