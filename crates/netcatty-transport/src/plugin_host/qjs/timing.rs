//! Optional diagnostics for one package worker. Record only durations and
//! fixed labels, never source, paths, arguments, exceptions or view contents.
use std::{
    cell::Cell,
    io::Write,
    time::{Duration, Instant},
};

thread_local! {
    static ENABLED: bool = cfg!(any(debug_assertions, test))
        && std::env::var_os("NETCATTY_PLUGIN_TIMINGS").as_deref() == Some(std::ffi::OsStr::new("1"));
    static MODULE: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    static HOST: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

fn cpu_us() -> Option<u64> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let mut t = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: the OS fills this thread's local timespec during the call.
        if unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) } == 0 {
            return Some(t.tv_sec as u64 * 1_000_000 + t.tv_nsec as u64 / 1000);
        }
    }
    None
}

pub(super) enum Activity {
    Module,
    Host,
}

pub(super) fn nested<T>(kind: Activity, work: impl FnOnce() -> T) -> T {
    if !ENABLED.with(|enabled| *enabled) {
        return work();
    }
    let start = Instant::now();
    let result = work();
    let counter = match kind {
        Activity::Module => &MODULE,
        Activity::Host => &HOST,
    };
    counter.set(counter.get() + start.elapsed());
    result
}

struct Sample {
    phase: &'static str,
    wall: Instant,
    cpu: Option<u64>,
}

#[derive(Default)]
pub(super) struct Trace(Cell<Option<Sample>>);

impl Trace {
    pub fn step(&self, phase: &'static str) {
        if !ENABLED.with(|enabled| *enabled) {
            return;
        }
        let wall = Instant::now();
        let cpu = cpu_us();
        if let Some(last) = self.0.take() {
            let cpu = cpu
                .zip(last.cpu)
                .map_or(-1, |(end, start)| end.saturating_sub(start) as i64);
            let _ = writeln!(
                std::io::stderr().lock(),
                "qjs thread={:?} phase={} wall_us={} cpu_us={} module_io_us={} host_us={}",
                std::thread::current().id(),
                last.phase,
                (wall - last.wall).as_micros(),
                cpu,
                MODULE.take().as_micros(),
                HOST.take().as_micros()
            );
        }
        self.0.set(Some(Sample {
            phase,
            wall: Instant::now(),
            cpu: cpu_us(),
        }));
    }
}

impl Drop for Trace {
    fn drop(&mut self) {
        self.step("done");
    }
}
