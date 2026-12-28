//! Per-stream desktop relay telemetry. Measure payloads after TLS and proxy
//! negotiation. A tunnel must never be bypassed to take a latency sample.
use super::*;
use crate::types::DesktopNetworkStats;
use std::{
    io,
    pin::Pin,
    task::{Context, Poll},
    time::Instant,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    task::JoinHandle,
};

const INTERVAL: Duration = Duration::from_millis(1500);

#[derive(Default)]
struct Counters {
    rx: u64,
    tx: u64,
    pending: Option<Instant>,
    rtt: Option<f64>,
}

impl Counters {
    fn sample(&mut self, elapsed: Duration, weight: f64) {
        let ms = elapsed.as_secs_f64() * 1000.;
        self.rtt = Some(
            self.rtt
                .map_or(ms, |prev| prev * (1. - weight) + ms * weight),
        );
    }
}

struct Period {
    last_rx: u64,
    last_tx: u64,
    rx: f64,
    tx: f64,
    initial: bool,
}
impl Default for Period {
    fn default() -> Self {
        Self {
            last_rx: 0,
            last_tx: 0,
            rx: 0.,
            tx: 0.,
            initial: true,
        }
    }
}
impl Period {
    fn snapshot(&mut self, c: &Counters, elapsed: Duration) -> DesktopNetworkStats {
        let rate = |old: f64, n: u64| {
            let speed = n as f64 / elapsed.as_secs_f64().max(0.05);
            let smooth = if self.initial {
                speed
            } else {
                old * 0.4 + speed * 0.6
            };
            if smooth < 1. {
                0.
            } else {
                smooth
            }
        };
        self.rx = rate(self.rx, c.rx - self.last_rx);
        self.tx = rate(self.tx, c.tx - self.last_tx);
        self.last_rx = c.rx;
        self.last_tx = c.tx;
        self.initial = false;
        DesktopNetworkStats {
            tls: false,
            ssh_tunnel: false,
            rtt_ms: c.rtt.map(f64::round),
            total_rx_bytes: c.rx,
            total_tx_bytes: c.tx,
            rx_bps: self.rx.round(),
            tx_bps: self.tx.round(),
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Fence(Arc<Mutex<FenceState>>);
#[derive(Default)]
struct FenceState {
    active: bool,
    seq: u32,
    pending: std::collections::VecDeque<(u32, Instant)>,
    counter: Option<Arc<Mutex<Counters>>>,
}
impl Fence {
    fn request(&self) -> Option<Vec<u8>> {
        let mut state = self.0.lock();
        if !state.active {
            return None;
        }
        state.seq = state.seq.wrapping_add(1);
        let seq = state.seq;
        if state.pending.len() >= 16 {
            state.pending.pop_front();
        }
        state.pending.push_back((seq, Instant::now()));
        let mut payload = b"NCFT".to_vec();
        payload.extend(seq.to_be_bytes());
        Some(packet(1 << 31, &payload))
    }
    pub(super) async fn receive(
        &self,
        reader: &mut (impl AsyncRead + Unpin),
        sender: &mpsc::Sender<Vec<u8>>,
    ) -> io::Result<()> {
        let mut header = [0; 8];
        reader.read_exact(&mut header).await?;
        let flags = u32::from_be_bytes(header[3..7].try_into().unwrap());
        let len = usize::from(header[7]);
        if len > 64 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "VNC Fence payload exceeds 64 bytes",
            ));
        }
        let mut payload = vec![0; len];
        reader.read_exact(&mut payload).await?;
        if flags & (1 << 31) != 0 {
            self.0.lock().active = true;
            sender.send(packet(flags & 3, &payload)).await
                .map_err(|_| io::ErrorKind::BrokenPipe)?;
        } else if len == 8 && payload.starts_with(b"NCFT") {
            let mut state = self.0.lock();
            let seq = u32::from_be_bytes(payload[4..].try_into().unwrap());
            if let Some(i) = state.pending.iter().position(|(s, _)| *s == seq) {
                let (_, start) = state.pending.remove(i).unwrap();
                if let Some(c) = &state.counter {
                    c.lock().sample(start.elapsed(), 0.4);
                }
            }
        }
        Ok(())
    }
}
fn packet(flags: u32, payload: &[u8]) -> Vec<u8> {
    let mut p = vec![248, 0, 0, 0];
    p.extend(flags.to_be_bytes());
    p.push(payload.len() as u8);
    p.extend(payload);
    p
}

pub(super) struct Meter<T> {
    inner: T,
    counters: Arc<Mutex<Counters>>,
    passive: bool,
    fence: Fence,
    tasks: Vec<JoinHandle<()>>,
}
impl<T> Drop for Meter<T> {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

#[derive(Default, Clone, Copy)]
pub(super) struct Security {
    pub tls: bool,
    pub ssh_tunnel: bool,
}
pub(super) fn wrap<T>(
    inner: T,
    events: &async_channel::Sender<RemoteDesktopEvent>,
    direct: Option<(String, u16)>,
    initial: Duration,
    security: Security,
    vnc: Option<(Fence, mpsc::Sender<Vec<u8>>)>,
) -> Meter<T> {
    let counters = Arc::new(Mutex::new(Counters {
        rtt: Some(initial.as_secs_f64() * 1000.),
        ..Default::default()
    }));
    let fence = vnc.as_ref().map(|(f, _)| f.clone()).unwrap_or_default();
    fence.0.lock().counter = Some(counters.clone());
    let mut meter = Meter {
        inner,
        counters: counters.clone(),
        passive: direct.is_none(),
        fence: fence.clone(),
        tasks: Vec::new(),
    };
    let events = events.clone();
    let samples = counters.clone();
    let mut last = Instant::now();
    let first = DesktopNetworkStats {
        tls: security.tls,
        ssh_tunnel: security.ssh_tunnel,
        rtt_ms: samples.lock().rtt.map(f64::round),
        ..Default::default()
    };
    let _ = events.try_send(RemoteDesktopEvent::NetworkStats(first));
    meter.tasks.push(tokio::spawn(async move {
        let mut period = Period::default();
        let mut ticker = tokio::time::interval(INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        ticker.tick().await;
        loop {
            ticker.tick().await;
            if events.is_closed() {
                break;
            }
            let now = Instant::now();
            let mut stats = period.snapshot(&samples.lock(), now - last);
            stats.tls = security.tls;
            stats.ssh_tunnel = security.ssh_tunnel;
            last = now;
            let _ = events.try_send(RemoteDesktopEvent::NetworkStats(stats));
        }
    }));
    meter.tasks.push(tokio::spawn(async move {
        let mut last_tcp = Instant::now();
        loop {
            tokio::time::sleep(Duration::from_secs(if vnc.is_some() { 3 } else { 4 })).await;
            if let Some((f, tx)) = &vnc {
                // Do not start the RTT clock for a probe we cannot enqueue.
                let permit = match tx.try_reserve() {
                    Ok(permit) => permit,
                    Err(mpsc::error::TrySendError::Full(_)) => continue,
                    Err(mpsc::error::TrySendError::Closed(_)) => break,
                };
                if let Some(bytes) = f.request() {
                    permit.send(bytes);
                    continue;
                }
                if last_tcp.elapsed() < Duration::from_secs(15) {
                    continue;
                }
            }
            let Some((host, port)) = &direct else {
                continue;
            };
            last_tcp = Instant::now();
            if let Ok(Ok(_)) = tokio::time::timeout(
                Duration::from_secs(3),
                TcpStream::connect((host.as_str(), *port)),
            )
            .await
            {
                counters.lock().sample(last_tcp.elapsed(), 0.4);
            }
        }
    }));
    meter
}

impl<T: AsyncRead + Unpin> AsyncRead for Meter<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let result = Pin::new(&mut self.inner).poll_read(cx, buf);
        let n = buf.filled().len() - before;
        if n != 0 {
            let mut c = self.counters.lock();
            c.rx = c.rx.saturating_add(n as u64);
            if let Some(start) = c.pending.take() {
                let elapsed = start.elapsed();
                if elapsed <= Duration::from_secs(5) {
                    c.sample(elapsed, 0.3);
                }
            }
        }
        result
    }
}
impl<T: AsyncWrite + Unpin> AsyncWrite for Meter<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.inner).poll_write(cx, buf);
        if let Poll::Ready(Ok(n)) = result {
            let passive = self.passive && !self.fence.0.lock().active;
            let mut c = self.counters.lock();
            c.tx = c.tx.saturating_add(n as u64);
            if passive && n > 0 {
                c.pending.get_or_insert_with(Instant::now);
            }
        }
        result
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
#[path = "telemetry_tests.rs"]
mod tests;
