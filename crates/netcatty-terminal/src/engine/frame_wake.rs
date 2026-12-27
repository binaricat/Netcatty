//! Coalesce terminal changes into at most one outstanding UI wakeup.
//!
//! The dirty flag remains the authority for repainting; the channel is only
//! an edge notification that lets an idle session park without polling.

use std::sync::atomic::{AtomicBool, Ordering};

pub(super) struct FrameWake {
    dirty: AtomicBool,
    sender: async_channel::Sender<()>,
    receiver: async_channel::Receiver<()>,
}

impl FrameWake {
    pub(super) fn new() -> Self {
        let (sender, receiver) = async_channel::bounded(1);
        Self {
            // A new session still renders its initial state.
            dirty: AtomicBool::new(true),
            sender,
            receiver,
        }
    }

    pub(super) fn mark(&self) {
        if !self.dirty.swap(true, Ordering::AcqRel) {
            // Full means another notification is already pending. Never block
            // a PTY/SSH producer or enqueue one wake per output chunk.
            let _ = self.sender.try_send(());
        }
    }

    pub(super) fn is_dirty(&self) -> bool {
        self.dirty.load(Ordering::Acquire)
    }

    // Synchronized output has a watchdog even after its last byte, and
    // search refresh has a debounce deadline. Neither may be parked.
    pub(super) fn needs_tick(&self, synchronized_output: bool, pending_search: bool) -> bool {
        self.is_dirty() || synchronized_output || pending_search
    }

    pub(super) async fn wait(&self) {
        // Both channel ends live as long as this object, and the frame task is
        // owned by the session. Dropping the task cancels a parked receive.
        let _ = self.receiver.recv().await;
    }

    pub(super) fn take(&self) -> bool {
        // Drain BEFORE clearing dirty. A producer after the clear can enqueue
        // a new wake; draining afterward could consume that notification and
        // leave an idle frame task asleep. A racing producer before the clear
        // is included in this frame (or leaves a harmless stale notification).
        let _ = self.receiver.try_recv();
        self.dirty.swap(false, Ordering::AcqRel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::pin::pin;
    use std::sync::atomic::AtomicUsize;
    use std::sync::{Arc, Barrier};
    use std::task::{Context, Poll, Wake, Waker};

    #[derive(Default)]
    struct WakeCounter(AtomicUsize);

    impl Wake for WakeCounter {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn idle_receive_parks_and_first_dirty_edge_wakes_once() {
        let signal = FrameWake::new();
        assert!(signal.take());
        assert!(!signal.is_dirty());
        let counter = Arc::new(WakeCounter::default());
        let waker = Waker::from(counter.clone());
        let mut cx = Context::from_waker(&waker);
        let mut idle = pin!(signal.wait());
        assert_eq!(idle.as_mut().poll(&mut cx), Poll::Pending);
        assert_eq!(counter.0.load(Ordering::Relaxed), 0);
        for _ in 0..1000 {
            signal.mark();
        }
        assert_eq!(counter.0.load(Ordering::Relaxed), 1);
        assert_eq!(idle.as_mut().poll(&mut cx), Poll::Ready(()));
        assert!(signal.take());
        assert!(!signal.take());
        let mut next_idle = pin!(signal.wait());
        assert_eq!(next_idle.as_mut().poll(&mut cx), Poll::Pending);
        signal.mark();
        assert_eq!(next_idle.as_mut().poll(&mut cx), Poll::Ready(()));
        assert!(signal.take());
    }

    #[test]
    fn finite_deadlines_keep_the_frame_tick_alive() {
        let signal = FrameWake::new();
        assert!(signal.needs_tick(false, false));
        assert!(signal.take());
        assert!(!signal.needs_tick(false, false));
        assert!(signal.needs_tick(true, false));
        assert!(signal.needs_tick(false, true));
        assert!(signal.needs_tick(true, true));
        signal.mark();
        assert!(signal.needs_tick(false, false));
    }

    #[test]
    fn output_flood_has_at_most_one_pending_notification() {
        let signal = FrameWake::new();
        assert!(signal.take());
        for _ in 0..10_000 {
            signal.mark();
        }
        assert_eq!(signal.receiver.len(), 1);
        assert!(signal.take());
        assert!(signal.receiver.is_empty());
        assert!(!signal.is_dirty());
    }

    #[test]
    fn concurrent_mark_and_frame_take_never_lose_the_next_dirty_edge() {
        let signal = Arc::new(FrameWake::new());
        let barrier = Arc::new(Barrier::new(2));
        const ITERATIONS: usize = 2000;
        assert!(signal.take());
        let mut missed_wake = false;
        std::thread::scope(|scope| {
            let signal2 = signal.clone();
            let barrier2 = barrier.clone();
            scope.spawn(move || {
                for _ in 0..ITERATIONS {
                    barrier2.wait();
                    signal2.mark();
                    barrier2.wait();
                }
            });
            for _ in 0..ITERATIONS {
                barrier.wait();
                let painted = signal.take();
                barrier.wait();
                if !painted {
                    // A mark after take must have a notification waiting.
                    // Record a failure instead of panicking across the barrier;
                    // otherwise the producer would be stranded on next wait.
                    let dirty = signal.is_dirty();
                    let notified = signal.receiver.try_recv().is_ok();
                    missed_wake |= !dirty || !notified;
                }
                // Consume any post-clear change before the next iteration.
                signal.take();
                missed_wake |= signal.is_dirty();
                let _ = signal.receiver.try_recv();
            }
        });
        assert!(!missed_wake);
    }
}
