use super::Arc;
use parking_lot::Mutex;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

pub enum DesktopInput {
    VncReadOnly(bool),
    VncEncoding(netcatty_transport::types::VncEncoding),
    Refresh,
    Pointer(u16, u16, u8),
    Wheel { x: u16, y: u16, buttons: u8, vertical: bool, units: i16 },
    Key(u32, bool, Option<char>),
    LockKeys { caps: bool, num: bool, scroll: bool },
    Clipboard(String),
    ClipboardFiles(Vec<String>),
    Layout(Vec<netcatty_transport::types::DesktopMonitor>),
    Resize(u32, u32),
}

// Consecutive mouse moves with unchanged button state (hover or drag) share one slot,
// even if the peer stops reading. Button transitions, scroll ticks, keys and all other
// commands are barriers.
type Position = Arc<Mutex<Option<(u16, u16, u8)>>>;
pub(super) enum Queued {
    Exact(DesktopInput),
    Motion(Position),
}
impl Queued {
    pub(super) fn take(self) -> DesktopInput {
        match self {
            Self::Exact(input) => input,
            Self::Motion(slot) => {
                let (x, y, buttons) = slot.lock().take().unwrap();
                DesktopInput::Pointer(x, y, buttons)
            }
        }
    }
}
#[derive(Default)]
struct Tail {
    buttons: u8,
    motion: Option<Position>,
}
pub(super) struct InputQueue {
    tx: UnboundedSender<Queued>,
    tail: Mutex<Tail>,
}
impl InputQueue {
    pub(super) fn new() -> (Self, UnboundedReceiver<Queued>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (
            Self {
                tx,
                tail: Mutex::default(),
            },
            rx,
        )
    }
    pub(super) fn send(&self, input: DesktopInput) {
        let mut tail = self.tail.lock();
        if let DesktopInput::Pointer(x, y, buttons) = input {
            let previous = std::mem::replace(&mut tail.buttons, buttons);
            if previous == buttons && (buttons & !7) == 0 {
                if let Some(last) = &tail.motion {
                    let mut pos = last.lock();
                    if pos.is_some() {
                        *pos = Some((x, y, buttons));
                        return;
                    }
                }
                let slot = Arc::new(Mutex::new(Some((x, y, buttons))));
                tail.motion = Some(slot.clone());
                let _ = self.tx.send(Queued::Motion(slot));
                return;
            }
        }
        tail.motion = None;
        let _ = self.tx.send(Queued::Exact(input));
    }
}

// Keep at most one pending motion for a 120 Hz desktop. A click/key wakes us
// immediately so its preceding move cannot be delayed or reordered.
pub(super) async fn next(
    rx: &mut UnboundedReceiver<Queued>,
    deferred: &mut Option<Queued>,
    next_motion: &mut tokio::time::Instant,
) -> Option<DesktopInput> {
    let command = match deferred.take() {
        Some(command) => command,
        None => rx.recv().await?,
    };
    if matches!(command, Queued::Motion(_)) {
        if tokio::time::Instant::now() < *next_motion {
            *deferred = tokio::time::timeout_at(*next_motion, rx.recv())
                .await
                .ok()
                .flatten();
        }
        *next_motion = tokio::time::Instant::now() + std::time::Duration::from_millis(8);
    }
    Some(command.take())
}
