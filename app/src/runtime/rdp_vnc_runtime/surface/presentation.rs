//! RFB and EGFX specify exact boundaries. The legacy bitmap path gives us
//! rectangles only. Keep the displayed surface immutable until a paint is due.
use super::{Arc, Compositor, DesktopSurface};
use netcatty_transport::types::RemoteDesktopEvent as Event;
use std::time::Duration;
use tokio::time::Instant;

pub(crate) enum Update {
    Paint(Arc<DesktopSurface>),
    Event(Event),
}

// Foreground presentation is driven by the window's refresh callback.
const BACKGROUND: Duration = Duration::from_millis(100);
const QUIET: Duration = Duration::from_millis(5);
const FIRST_BAND: Duration = Duration::from_millis(18);
const MAX_GAP: Duration = Duration::from_millis(24);
const MAX_SWEEP: Duration = Duration::from_millis(85);
const MAX_BURST: Duration = Duration::from_millis(32);

struct Burst {
    start: Instant,
    last: Instant,
    band_gap: Option<Duration>,
    earliest: Instant,
    latest: Instant,
    deadline: Instant,
    first_y: u32,
    last_y: u32,
    bottom: u32,
}

impl Burst {
    fn new(now: Instant, earliest: Instant, first_y: u32) -> Self {
        Self {
            start: now,
            last: now,
            band_gap: None,
            earliest,
            latest: (now + MAX_BURST).max(earliest),
            deadline: earliest,
            first_y,
            last_y: first_y,
            bottom: first_y,
        }
    }

    fn extend(&mut self, now: Instant, y: u32, h: u32, wide_band: bool) {
        // Extend the budget only for contiguous strips of the same sweep.
        // A slow link must not make an isolated pointer or text update wait.
        let gap = if wide_band {
            let interval = now.saturating_duration_since(self.last).min(MAX_GAP);
            let adjacent = y == self.bottom && y > self.last_y;
            let wait = match self.band_gap {
                Some(previous) if adjacent => {
                    let estimate = (previous + interval * 2) / 3;
                    let pacing = estimate.max(interval);
                    self.latest = self.latest.max(self.start + (pacing * 6).min(MAX_SWEEP));
                    self.band_gap = Some(estimate);
                    (pacing + pacing / 2 + Duration::from_millis(2)).clamp(QUIET, MAX_GAP)
                }
                _ => {
                    self.band_gap = Some(Duration::ZERO);
                    FIRST_BAND
                }
            };
            wait
        } else {
            self.band_gap = None;
            QUIET
        };
        self.last = now;
        self.last_y = y;
        self.bottom = self.bottom.max(y + h);
        self.deadline = (now + gap).clamp(self.earliest, self.latest);
    }

    // Don't overwrite the top of a completed sweep with the following one.
    fn restarts(&self, y: u32, height: u32) -> bool {
        self.last_y > self.first_y
            && y <= self.first_y
            && self.bottom - self.first_y >= height.div_ceil(4)
    }
}

#[derive(Default)]
pub(crate) struct Presenter {
    surface: Compositor,
    last_paint: Option<Instant>,
    pending: Option<Event>,
    burst: Option<Burst>,
    in_update: bool,
    changed: bool,
}

impl Presenter {
    fn earliest(&self, now: Instant, background: bool) -> Instant {
        if !background {
            return now;
        }
        let interval = BACKGROUND;
        self.last_paint
            .map_or(now, |last| (last + interval).max(now))
    }

    fn paint(&mut self) -> Option<Update> {
        self.burst = None;
        self.changed = false;
        let frame = self.surface.publish();
        self.last_paint = Some(Instant::now());
        Some(Update::Paint(frame))
    }

    fn new_canvas(&mut self) {
        self.surface.reset();
        self.changed = false;
        self.burst = None;
        self.last_paint = None;
    }

    pub(crate) async fn next(
        &mut self,
        rx: &async_channel::Receiver<Event>,
        background: impl Fn() -> bool,
    ) -> Option<Update> {
        let mut count = 0;
        loop {
            // An always-ready channel should neither starve input nor split a
            // large RFB update at an arbitrary packet count.
            count += 1;
            if count == 64 {
                tokio::task::yield_now().await;
                count = 0;
            }
            let event = if let Some(event) = self.pending.take() {
                event
            } else if let Some(burst) = &self.burst {
                // Check time even with a continuously readable channel.
                if Instant::now() >= burst.latest {
                    return self.paint();
                }
                match tokio::time::timeout_at(burst.deadline, rx.recv()).await {
                    Ok(Ok(event)) => event,
                    _ => return self.paint(),
                }
            } else {
                rx.recv().await.ok()?
            };
            match event {
                Event::FrameBegin => {
                    if self.burst.is_some() {
                        self.pending = Some(event);
                        return self.paint();
                    }
                    self.in_update = true;
                    self.changed = false;
                }
                Event::FrameEnd => {
                    self.in_update = false;
                    if self.changed {
                        // A complete RFB or EGFX update needs no further delay.
                        // The single-slot UI wakeup coalesces fast producers.
                        if background() {
                            let now = Instant::now();
                            let due = self.earliest(now, true);
                            if due > now {
                                tokio::time::sleep_until(due).await;
                            }
                        }
                        return self.paint();
                    }
                }
                Event::Frame(ref frame) if self.in_update => {
                    self.changed |= self.surface.apply(frame);
                }
                Event::Frame(ref frame) => {
                    let (width, height, dirty_rect) = (frame.width, frame.height, frame.dirty_rect);
                    let (_, y, w, h) = dirty_rect.unwrap_or((0, 0, width, height));
                    if let Some(burst) = &self.burst {
                        if (width, height) != (self.surface.width, self.surface.height)
                            || burst.restarts(y, height)
                        {
                            self.pending = Some(event);
                            return self.paint();
                        }
                    }
                    if self.surface.apply(frame) {
                        let now = Instant::now();
                        if self.burst.is_none() {
                            self.burst = Some(Burst::new(now, self.earliest(now, background()), y));
                        }
                        let wide_band = w >= width.div_ceil(4) && h <= height / 3 && y + h < height;
                        self.burst.as_mut().unwrap().extend(now, y, h, wide_band);
                    }
                }
                // Cursor rectangles and telemetry can arrive inside an RFB update.
                // Neither ends the frame nor invalidates its preceding pixels.
                Event::Cursor(_) | Event::NetworkStats(_) if self.in_update => {
                    return Some(Update::Event(event));
                }
                // Audio often arrives between two bands. It has its own clock.
                Event::Audio(_) => return Some(Update::Event(event)),
                _ if self.burst.is_some() => {
                    self.pending = Some(event);
                    return self.paint();
                }
                Event::Resized { .. } => {
                    self.new_canvas();
                    return Some(Update::Event(event));
                }
                _ => {
                    if self.in_update {
                        // A disconnected or failed RFB update is not a frame.
                        self.new_canvas();
                        self.in_update = false;
                    }
                    return Some(Update::Event(event));
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "presentation_tests.rs"]
mod tests;
