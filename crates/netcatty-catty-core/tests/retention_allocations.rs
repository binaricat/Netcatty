// Single-test binary: measure requested live allocation bytes, not process RSS.
// The old and projected outputs must be exactly equal.
use netcatty_catty_core::{project_retained_messages, retain_messages};
use serde_json::{json, Value};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::{
        atomic::{AtomicUsize, Ordering::Relaxed},
        Arc,
    },
};

struct CountingAllocator;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn allocated(bytes: usize) {
    let live = LIVE.fetch_add(bytes, Relaxed) + bytes;
    PEAK.fetch_max(live, Relaxed);
}

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            allocated(layout.size());
        }
        ptr
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            allocated(layout.size());
        }
        ptr
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(ptr, layout) };
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let next = unsafe { System.realloc(ptr, layout, size) };
        if !next.is_null() {
            if size >= layout.size() {
                allocated(size - layout.size());
            } else {
                LIVE.fetch_sub(layout.size() - size, Relaxed);
            }
        }
        next
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn measured<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let baseline = LIVE.load(Relaxed);
    PEAK.store(baseline, Relaxed);
    let result = std::hint::black_box(f());
    let peak = PEAK.load(Relaxed).saturating_sub(baseline);
    (result, peak)
}

fn old_projection(record: &Arc<Value>, limit: usize) -> Arc<Value> {
    let mut trimmed = (**record).clone();
    retain_messages(&mut trimmed, limit);
    Arc::new(trimmed)
}

#[test]
fn projection_does_not_allocate_discarded_message_bodies() {
    let content = "x".repeat(64 * 1024);
    let rows = (0..500)
        .map(|i| json!({"id":format!("m{i}"),
            "role":if i % 2 == 0 {"user"} else {"assistant"},
            "content":content.clone()}))
        .collect::<Vec<_>>();
    let record = Arc::new(json!({"id":"synthetic", "messages": rows,
        "contextCompaction":{"compactedMessageCount":350,"summary":"summary"}}));
    let (old, old_peak) = measured(|| old_projection(&record, 200));
    let (optimized, new_peak) = measured(|| project_retained_messages(record.clone(), Some(200)));
    assert!(old == optimized, "projection output changed");
    assert_eq!(optimized["messages"].as_array().unwrap().len(), 200);
    assert_eq!(optimized["contextCompaction"]["compactedMessageCount"], 50);
    eprintln!("peak extra requested live bytes: legacy={old_peak}, new={new_peak}");
    assert!(new_peak * 2 < old_peak, "discarded body clones were not avoided: {new_peak} vs {old_peak}");
    assert_eq!(record["messages"].as_array().unwrap().len(), 500);
}
