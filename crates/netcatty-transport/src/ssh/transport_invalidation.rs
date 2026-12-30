//! SSH transport invalidation (`electron/bridges/sshTransportInvalidation.cjs`).
//!
//! A timed-out or aborted SSH channel-open request cannot always be cancelled cleanly
//! on a wedged physical connection. Invalidating the physical transport marks it dead,
//! disconnects its `russh` handle (tearing down jump-host chains as well), and removes
//! it from every reuse index in the shared SSH transport pool.

use std::sync::Arc;

/// Abstraction over a physical SSH client transport that can be invalidated.
pub trait InvalidatableTransport: Send + Sync {
    /// Marks this transport invalid, begins closing it, and returns whether an
    /// invalidation/close attempt was performed.
    fn invalidate_transport(&self, reason: &str) -> bool;

    /// Returns true once this transport has been invalidated or disconnected.
    fn is_transport_invalidated(&self) -> bool;
}

/// Marks a wedged or failed SSH connection dead, detaches it from future reuse,
/// and triggers clean socket teardown.
pub fn invalidate_ssh_transport<T: InvalidatableTransport + ?Sized>(
    transport: &T,
    reason: &str,
) -> bool {
    transport.invalidate_transport(reason)
}

/// Synchronous check allowing channel openers and pool lookups to skip
/// already-invalidated transports immediately.
pub fn is_invalidated_ssh_transport<T: InvalidatableTransport + ?Sized>(transport: &T) -> bool {
    transport.is_transport_invalidated()
}

impl<T: InvalidatableTransport + ?Sized> InvalidatableTransport for Arc<T> {
    fn invalidate_transport(&self, reason: &str) -> bool {
        (**self).invalidate_transport(reason)
    }

    fn is_transport_invalidated(&self) -> bool {
        (**self).is_transport_invalidated()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use super::*;

    struct MockTransport {
        invalidated: AtomicBool,
        close_calls: AtomicUsize,
    }

    impl MockTransport {
        fn new() -> Self {
            Self {
                invalidated: AtomicBool::new(false),
                close_calls: AtomicUsize::new(0),
            }
        }
    }

    impl InvalidatableTransport for MockTransport {
        fn invalidate_transport(&self, _reason: &str) -> bool {
            let was = self.invalidated.swap(true, Ordering::AcqRel);
            if !was {
                self.close_calls.fetch_add(1, Ordering::AcqRel);
            }
            true
        }

        fn is_transport_invalidated(&self) -> bool {
            self.invalidated.load(Ordering::Acquire)
        }
    }

    #[test]
    fn invalidate_marks_transport_dead_and_is_idempotent() {
        let transport = MockTransport::new();
        assert!(!is_invalidated_ssh_transport(&transport));
        assert!(invalidate_ssh_transport(&transport, "channel-open-timeout"));
        assert!(is_invalidated_ssh_transport(&transport));
        assert_eq!(transport.close_calls.load(Ordering::Acquire), 1);

        // Repeated invalidation stays marked dead without double-closing.
        assert!(invalidate_ssh_transport(&transport, "second-reason"));
        assert!(is_invalidated_ssh_transport(&transport));
        assert_eq!(transport.close_calls.load(Ordering::Acquire), 1);
    }
}
