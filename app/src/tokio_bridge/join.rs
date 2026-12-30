use std::future::Future;
use tokio::{runtime::Handle, task::JoinError};

pub(super) fn spawn_guarded<F, R>(
    handle: &Handle,
    fut: F,
) -> impl Future<Output = Result<R, JoinError>> + Send + 'static
where
    F: Future<Output = R> + Send + 'static,
    R: Send + 'static,
{
    let join_handle = handle.spawn(fut);
    let abort_handle = join_handle.abort_handle();
    struct AbortOnDrop(tokio::task::AbortHandle);
    impl Drop for AbortOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    // Construct the abort guard before the external executor polls. Tokio's
    // JoinHandle is itself a Send future and reports cancellation when its
    // runtime shuts down. A relay task on that same runtime could be canceled
    // before forwarding its result, turning normal shutdown into a panic.
    let guard = AbortOnDrop(abort_handle);
    async move {
        let _guard = guard;
        join_handle.await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::{executor::block_on, FutureExt};
    use std::{future::pending, sync::mpsc, time::Duration};

    const LIMIT: Duration = Duration::from_secs(5);

    #[test]
    fn runtime_shutdown_returns_cancelled_before_and_after_external_poll() {
        for poll_first in [false, true] {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .build()
                .unwrap();
            let (started, ready) = mpsc::channel();
            let mut bridge = Box::pin(spawn_guarded(runtime.handle(), async move {
                started.send(()).unwrap();
                pending::<()>().await;
            }));
            ready.recv_timeout(LIMIT).unwrap();
            if poll_first {
                assert!(bridge.as_mut().now_or_never().is_none());
            }
            // GPUI's executor outlives the Tokio Global during shutdown.
            // Its waiting task must resolve to cancellation, never panic.
            drop(runtime);
            let error = block_on(bridge).unwrap_err();
            assert!(error.is_cancelled(), "poll_first={poll_first}");
        }
    }

    #[test]
    fn dropping_bridge_aborts_inner_task_even_before_first_poll() {
        struct Signal(mpsc::Sender<()>);
        impl Drop for Signal {
            fn drop(&mut self) {
                let _ = self.0.send(());
            }
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .build()
            .unwrap();
        for poll_first in [false, true] {
            let (started, ready) = mpsc::channel();
            let (done, stopped) = mpsc::channel();
            let mut bridge = Box::pin(spawn_guarded(runtime.handle(), async move {
                let _signal = Signal(done);
                started.send(()).unwrap();
                pending::<()>().await;
            }));
            ready.recv_timeout(LIMIT).unwrap();
            if poll_first {
                assert!(bridge.as_mut().now_or_never().is_none());
            }
            drop(bridge);
            stopped.recv_timeout(LIMIT).unwrap();
        }
    }

    #[test]
    fn outside_runtime_join_preserves_success_business_error_and_task_panic() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .build()
            .unwrap();
        let handle = runtime.handle();
        assert_eq!(
            block_on(spawn_guarded(handle, async { Ok::<_, &str>(42) })).unwrap(),
            Ok(42)
        );
        assert_eq!(
            block_on(spawn_guarded(handle, async { Err::<i32, _>("business") })).unwrap(),
            Err("business")
        );
        assert!(block_on(spawn_guarded(handle, async { panic!("worker panic"); }))
            .unwrap_err()
            .is_panic());
    }
}
