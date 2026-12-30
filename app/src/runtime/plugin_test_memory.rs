//! A snapshot of the test process only. Use after a complete event-loop turn.
//! Physical footprint includes more than the heap and can peak between samples.

pub(crate) fn sample() -> (libc::rusage_info_v4, libc::malloc_statistics_t) {
    let mut mem = std::mem::MaybeUninit::<libc::rusage_info_v4>::uninit();
    let mut heap = std::mem::MaybeUninit::<libc::malloc_statistics_t>::uninit();
    // SAFETY: both buffers use the Darwin structures corresponding to the
    // requested versions. A null malloc zone aggregates all allocator zones.
    unsafe {
        assert_eq!(
            libc::proc_pid_rusage(
                libc::getpid(),
                libc::RUSAGE_INFO_V4,
                mem.as_mut_ptr().cast()
            ),
            0
        );
        libc::malloc_zone_statistics(std::ptr::null_mut(), heap.as_mut_ptr());
        (mem.assume_init(), heap.assume_init())
    }
}

pub(crate) fn report() {
    let (mem, heap) = sample();
    eprintln!(
        "allocator blocks={} live={} reserved={} footprint={} peak={}",
        heap.blocks_in_use,
        heap.size_in_use,
        heap.size_allocated,
        mem.ri_phys_footprint,
        mem.ri_lifetime_max_phys_footprint
    );
}
