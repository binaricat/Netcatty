use block2::RcBlock;
use std::ffi::{c_char, c_void};
use std::ptr::NonNull;
use std::sync::{Arc, atomic::{AtomicBool, AtomicU8, Ordering}};

type Handle = *mut c_void;

#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    fn nw_path_monitor_create() -> Handle;
    fn nw_path_monitor_set_update_handler(monitor: Handle, block: Handle);
    fn nw_path_monitor_set_queue(monitor: Handle, queue: Handle);
    fn nw_path_monitor_start(monitor: Handle);
    fn nw_path_monitor_cancel(monitor: Handle);
    fn nw_release(object: Handle);
    fn nw_path_get_status(path: Handle) -> u32;
    fn nw_path_uses_interface_type(path: Handle, kind: u32) -> bool;
    fn dispatch_queue_create(label: *const c_char, attr: Handle) -> Handle;
    fn dispatch_release(queue: Handle);
}

const UNKNOWN: u8 = 0;
const OFFLINE: u8 = 1;
const ONLINE: u8 = 2;

#[derive(Default)]
struct Edge {
    last: AtomicU8,
    pending: AtomicBool,
    #[cfg(test)]
    sampled: AtomicBool,
}

impl Edge {
    // The monitor delivers snapshots on one serial queue, including the initial baseline.
    fn update(&self, state: u8) {
        let previous = self.last.swap(state, Ordering::Relaxed);
        if state != ONLINE || previous == OFFLINE {
            self.pending.store(state == ONLINE, Ordering::Release);
        }
        #[cfg(test)]
        self.sampled.store(true, Ordering::Release);
    }
}

pub(super) struct OnlineWatch {
    monitor: NonNull<c_void>,
    edge: Arc<Edge>,
}

pub(super) fn watch() -> Option<OnlineWatch> {
    let edge = Arc::new(Edge::default());
    let events = edge.clone();
    let handler = RcBlock::new(move |path: Handle| {
        // SAFETY: the path is borrowed only for the duration of Network's callback.
        let state = unsafe {
            match nw_path_get_status(path) {
                1 if (0..=3).any(|kind| nw_path_uses_interface_type(path, kind)) => ONLINE,
                1 if nw_path_uses_interface_type(path, 4) => OFFLINE, // loopback only
                2 => OFFLINE, // unsatisfied
                _ => UNKNOWN, // invalid or requires a connection
            }
        };
        events.update(state);
    });
    // SAFETY: the monitor copies the block and retains the serial dispatch queue.
    // Late callbacks own only the Arc, never a Shell or a borrowed monitor.
    unsafe {
        let monitor = NonNull::new(nw_path_monitor_create())?;
        let queue = dispatch_queue_create(c"netcatty.sync.path".as_ptr(), std::ptr::null_mut());
        if queue.is_null() {
            nw_release(monitor.as_ptr());
            return None;
        }
        nw_path_monitor_set_queue(monitor.as_ptr(), queue);
        nw_path_monitor_set_update_handler(monitor.as_ptr(), RcBlock::as_ptr(&handler).cast());
        nw_path_monitor_start(monitor.as_ptr());
        dispatch_release(queue);
        Some(OnlineWatch { monitor, edge })
    }
}

impl OnlineWatch {
    pub(super) fn take_online(&mut self) -> bool {
        self.edge.pending.swap(false, Ordering::AcqRel)
    }
}

impl Drop for OnlineWatch {
    fn drop(&mut self) {
        // SAFETY: this guard owns the sole create reference.
        unsafe {
            nw_path_monitor_cancel(self.monitor.as_ptr());
            nw_release(self.monitor.as_ptr());
        }
    }
}

#[test]
#[ignore = "requires a live macOS Network.framework path monitor"]
fn monitor_samples_without_signalling_and_releases_handler() {
    use std::time::{Duration, Instant};
    fn wait_for(ready: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ready() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    for _ in 0..12 {
        let mut monitor = watch().expect("register path monitor");
        let handler = Arc::downgrade(&monitor.edge);
        wait_for(|| monitor.edge.sampled.load(Ordering::Acquire));
        assert!(!monitor.take_online());
        drop(monitor);
        wait_for(|| handler.upgrade().is_none());
    }
}

#[test]
fn only_known_reconnections_signal_once() {
    let edge = Edge::default();
    for (state, expected) in [(ONLINE,false), (ONLINE,false), (OFFLINE,false), (UNKNOWN,false),
        (ONLINE,false), (OFFLINE,false), (ONLINE,true), (ONLINE,false)] {
        edge.update(state);
        assert_eq!(edge.pending.swap(false, Ordering::AcqRel), expected);
    }
    for state in [OFFLINE, ONLINE, ONLINE, OFFLINE, ONLINE, ONLINE] { edge.update(state); }
    assert!(edge.pending.swap(false, Ordering::AcqRel));
    assert!(!edge.pending.swap(false, Ordering::AcqRel));
    for state in [OFFLINE, ONLINE, OFFLINE] { edge.update(state); }
    assert!(!edge.pending.load(Ordering::Acquire));
}
