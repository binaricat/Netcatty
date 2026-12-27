//! Internal Tokio runtime bridge stored as a GPUI `Global`.
//!
//! Mirrors Zed's `gpui_tokio` design so `russh`, `russh-sftp`, `reqwest`, and other
//! Tokio-native async tasks run on a dedicated multi-threaded Tokio runtime while
//! seamlessly bridging results back onto GPUI's `App` / `BackgroundExecutor`.

use std::future::Future;

use futures::channel::oneshot;
use gpui_kit::{App, Global, Task};
use tokio::runtime::{Handle, Runtime};
use tokio::task::JoinError;

/// Global wrapper around the application's shared Tokio runtime.
pub struct TokioRuntime {
    runtime: Runtime,
}

impl Global for TokioRuntime {}

impl TokioRuntime {
    /// Initialize and register the global Tokio runtime on the GPUI `App`.
    pub fn init(cx: &mut App) {
        if cx.has_global::<Self>() {
            return;
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("netcatty-tokio")
            .enable_all()
            .build()
            .expect("Failed to initialize Netcatty Tokio runtime");
        cx.set_global(Self { runtime });
    }

    /// Borrow a cloneable Tokio runtime [`Handle`] from the GPUI `App`.
    #[allow(dead_code)]
    pub fn handle(cx: &App) -> Handle {
        cx.global::<Self>().runtime.handle().clone()
    }

    /// Spawn a Tokio future and return a GPUI [`Task`] that resolves when it finishes.
    ///
    /// Dropping the returned GPUI [`Task`] aborts the underlying Tokio task.
    #[allow(dead_code)]
    pub fn spawn<F, R>(cx: &App, fut: F) -> Task<Result<R, JoinError>>
    where
        F: Future<Output = R> + Send + 'static,
        R: Send + 'static,
    {
        let handle = Self::handle(cx);
        let join_handle = handle.spawn(fut);
        let abort_handle = join_handle.abort_handle();
        let (tx, rx) = oneshot::channel();

        handle.spawn(async move {
            let result = join_handle.await;
            let _ = tx.send(result);
        });

        struct AbortOnDrop(tokio::task::AbortHandle);
        impl Drop for AbortOnDrop {
            fn drop(&mut self) {
                self.0.abort();
            }
        }

        // GPUI can cancel before the first poll. Aborting after join is a no-op.
        let guard = AbortOnDrop(abort_handle);
        cx.background_executor().spawn(async move {
            let _guard = guard;
            rx.await.expect("tokio bridge supervisor dropped unexpectedly")
        })
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests;
