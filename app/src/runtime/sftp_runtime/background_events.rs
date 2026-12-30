//! Unified background / AI-agent SFTP transfer event ingestion and multi-window
//! live progress mirroring (`11c1-179`, `10d2-101`, `10d2-122`, `globaltransfer-008`).

use std::collections::HashMap;

use parking_lot::Mutex;

use crate::chrome::sftp::state::{SftpTransferDirection, SftpTransferStatus};

/// Origin of a transfer admitted into the process-global Transfer Center.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferOrigin {
    Panel,
    Sidebar,
    Agent,
    ExternalEdit,
}

impl TransferOrigin {
    pub const fn is_background_agent(self) -> bool {
        matches!(self, Self::Agent)
    }
}

/// Lifecycle event kinds matching `sftpTransferCenterStore.ts:2253` (`ingestBackgroundEvent`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackgroundTransferEventKind {
    Queued,
    Started,
    Progress,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

impl BackgroundTransferEventKind {
    pub const fn status(self) -> SftpTransferStatus {
        match self {
            Self::Queued => SftpTransferStatus::Queued,
            Self::Started | Self::Progress => SftpTransferStatus::Active,
            Self::Paused => SftpTransferStatus::Paused,
            Self::Completed => SftpTransferStatus::Completed,
            Self::Failed => SftpTransferStatus::Failed,
            Self::Cancelled => SftpTransferStatus::Cancelled,
        }
    }

    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
}

/// Unified transfer lifecycle / progress event emitted by panel, sidebar, or AI-agent transfers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundTransferEvent {
    pub transfer_id: String,
    pub parent_id: Option<String>,
    pub lifecycle_epoch: u64,
    pub origin: TransferOrigin,
    pub kind: BackgroundTransferEventKind,
    pub direction: SftpTransferDirection,
    pub source_path: String,
    pub dest_path: String,
    pub bytes_transferred: u64,
    pub total_bytes: Option<u64>,
    pub bytes_per_sec: u64,
    pub phase: Option<String>,
    pub error: Option<String>,
    pub checkpoint_bytes: Option<u64>,
}

#[derive(Debug, Clone)]
struct IngestedTaskState {
    epoch: u64,
    terminal: bool,
    latest: BackgroundTransferEvent,
}

/// Monotonic `lifecycle_epoch` gate + real-time multi-window progress mirror.
///
/// Guarantees:
/// - Stale events with `event.lifecycle_epoch < current.epoch` are dropped.
/// - Non-terminal events (`Progress`/`Started`/`Paused`) on an already-terminal task
///   within the same epoch cannot reopen a cancelled/completed transfer.
/// - A strictly higher `lifecycle_epoch` (explicit retry/restart) re-arms the task.
/// - Every accepted event is immediately fanned out to all live peer window mirrors
///   (pruning closed receivers automatically).
#[derive(Default)]
pub struct BackgroundTransferIngestor {
    tasks: Mutex<HashMap<String, IngestedTaskState>>,
    mirrors: Mutex<Vec<async_channel::Sender<BackgroundTransferEvent>>>,
}

impl BackgroundTransferIngestor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a peer window subscriber to receive real-time mirrored transfer events (`10d2-101`).
    pub fn subscribe_mirror(&self) -> async_channel::Receiver<BackgroundTransferEvent> {
        let (tx, rx) = async_channel::unbounded();
        self.mirrors.lock().push(tx);
        rx
    }

    /// Ingest a background/agent/panel transfer event with monotonic `lifecycle_epoch`
    /// gating (`10d2-122`). Returns `true` if accepted and broadcast, `false` if dropped as stale.
    pub fn ingest(&self, event: BackgroundTransferEvent) -> bool {
        let accepted = {
            let mut map = self.tasks.lock();
            match map.get_mut(&event.transfer_id) {
                Some(entry) => {
                    if event.lifecycle_epoch < entry.epoch {
                        false
                    } else if event.lifecycle_epoch == entry.epoch && entry.terminal {
                        // Never reopen a terminal task within the same epoch.
                        false
                    } else {
                        entry.epoch = event.lifecycle_epoch;
                        entry.terminal = event.kind.is_terminal();
                        entry.latest = event.clone();
                        true
                    }
                }
                None => {
                    map.insert(
                        event.transfer_id.clone(),
                        IngestedTaskState {
                            epoch: event.lifecycle_epoch,
                            terminal: event.kind.is_terminal(),
                            latest: event.clone(),
                        },
                    );
                    true
                }
            }
        };

        if accepted {
            let mut mirrors = self.mirrors.lock();
            mirrors.retain(|tx| tx.try_send(event.clone()).is_ok());
        }
        accepted
    }

    /// Snapshot the latest accepted event for `transfer_id`.
    pub fn latest(&self, transfer_id: &str) -> Option<BackgroundTransferEvent> {
        self.tasks.lock().get(transfer_id).map(|s| s.latest.clone())
    }

    /// Snapshot all accepted background/agent tasks (e.g. when a new peer window opens).
    pub fn snapshot(&self) -> Vec<BackgroundTransferEvent> {
        self.tasks
            .lock()
            .values()
            .map(|s| s.latest.clone())
            .collect()
    }

    pub fn mirror_count(&self) -> usize {
        self.mirrors.lock().len()
    }
}
