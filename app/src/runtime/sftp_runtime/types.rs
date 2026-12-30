use super::*;

pub(crate) fn save_editor_copy(path: &Path, text: &str, encoding: &str) -> anyhow::Result<()> {
    use std::io::Write;
    let bytes = encode_editor_contents(text, encoding)?;
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().ok_or_else(|| anyhow::anyhow!("Missing parent"))?)?;
    temp.write_all(&bytes)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path)?;
    Ok(())
}

pub(crate) fn encode_editor_contents(text: &str, encoding: &str) -> Result<Vec<u8>, TransportError> {
    if encoding.eq_ignore_ascii_case("ISO-8859-1") {
        return text
            .chars()
            .map(|c| {
                u8::try_from(u32::from(c)).map_err(|_| {
                    TransportError::Io(format!("Cannot represent {c:?} in {encoding}"))
                })
            })
            .collect();
    }
    let codec = encoding_rs::Encoding::for_label(encoding.as_bytes())
        .ok_or_else(|| TransportError::Io(format!("Unknown encoding {encoding}")))?;
    let (encoded, _, invalid) = codec.encode(text);
    if invalid {
        return Err(TransportError::Io(format!(
            "Some characters cannot be represented in {encoding}"
        )));
    }
    Ok(encoded.into_owned())
}

pub(super) fn decode_editor_contents(bytes: &[u8], encoding: &str) -> Result<String, TransportError> {
    if encoding.eq_ignore_ascii_case("ISO-8859-1") {
        return Ok(bytes.iter().map(|b| char::from(*b)).collect());
    }
    let codec = encoding_rs::Encoding::for_label(encoding.as_bytes())
        .ok_or_else(|| TransportError::Io(format!("Unknown encoding {encoding}")))?;
    codec
        .decode_without_bom_handling_and_without_replacement(bytes)
        .map(|s| s.into_owned())
        .ok_or_else(|| TransportError::Io(format!("File is not valid {encoding} text")))
}

/// Async runtime events emitted by `LiveSftpController` back to `SftpWorkspaceState`.
#[derive(Debug, Clone)]
pub enum SftpRuntimeEvent {
    Credentials { connection: Option<uuid::Uuid>, side:SftpPaneSide,host_id:String,prompt:netcatty_transport::AuthPrompt},
    HostKey {
        connection: Option<uuid::Uuid>,
        modal: crate::chrome::sftp::state::SftpModalState,
        reply: async_channel::Sender<netcatty_transport::types::HostKeyDecision>,
    },
    DirectoryListed {
        fs_key: String,
        dir_path: String,
        entries: Arc<Vec<SftpFileEntry>>,
    },
    ConflictDetected {
        item: SftpConflictItem,
        reply: async_channel::Sender<(SftpConflictResolution, bool)>,
    },
    RetryRowRefreshed(Box<PersistedTransferTask>),
    OpenResumePanel(String),
    ConnectionProgress {
        connection: Option<uuid::Uuid>,
        side: SftpPaneSide,
        host_id: String,
        line: String,
    },
    StatusBanner(String),
}

pub async fn forward_ssh_challenges(rx:async_channel::Receiver<netcatty_transport::types::TransportEvent>,tx:async_channel::Sender<SftpRuntimeEvent>,side:SftpPaneSide,host_id:String){
    forward_ssh_challenges_with_progress(rx,tx,side,host_id, |_|{}).await
}
pub async fn forward_ssh_challenges_with_progress(rx:async_channel::Receiver<netcatty_transport::types::TransportEvent>,tx:async_channel::Sender<SftpRuntimeEvent>,side:SftpPaneSide,host_id:String,progress:impl Fn(&str)){
    forward_connection_challenges(rx, tx, side, host_id, None, progress).await
}

pub(crate) async fn forward_connection_challenges(
    rx: async_channel::Receiver<netcatty_transport::types::TransportEvent>,
    tx: async_channel::Sender<SftpRuntimeEvent>,
    side: SftpPaneSide,
    host_id: String,
    connection: Option<uuid::Uuid>,
    progress: impl Fn(&str),
) {
    use netcatty_transport::types::{AuthPrompt,TransportEvent};
    let mut logs=std::collections::VecDeque::new();
    while let Ok(event)=rx.recv().await{
        let update=match event{
            TransportEvent::ConnectionProgress(p)=>{
                progress(&p.log_line);
                if logs.len()==200{logs.pop_front();}
                let line = p.log_line.clone();
                logs.push_back(p.log_line);
                if !line.ends_with(" - TCP connected") && !line.contains(" - Error") {
                    let _ = tx.try_send(SftpRuntimeEvent::ConnectionProgress {
                        connection,
                        side,
                        host_id: host_id.clone(),
                        line: line.replace(" - Authenticated", " - Connected"),
                    });
                }
                continue;
            }
            TransportEvent::Prompt(AuthPrompt::HostKeyVerify{hostname,port,key_type,fingerprint_sha256,disputed,previous_fingerprint,respond})=>{
                SftpRuntimeEvent::HostKey{connection,modal:crate::chrome::sftp::state::SftpModalState::HostKeyVerification{request:uuid::Uuid::new_v4(),side,host_id:host_id.clone(),hostname,port,key_type,fingerprint:fingerprint_sha256,disputed,previous_fingerprint,progress_logs:logs.iter().cloned().collect()},reply:respond}
            }
            TransportEvent::Prompt(AuthPrompt::FidoTouch{message,..})=>SftpRuntimeEvent::StatusBanner(message),
            TransportEvent::Prompt(prompt)=>SftpRuntimeEvent::Credentials{connection,side,host_id:host_id.clone(),prompt},
            _=>continue,
        };
        if tx.send(update).await.is_err(){break;}
    }
}

pub type ConnectionLog = Arc<parking_lot::Mutex<Vec<String>>>;

#[derive(Default)]
pub struct DeleteOutcome {
    pub listings: Vec<(String, Arc<Vec<SftpFileEntry>>)>,
    pub remaining: Vec<String>,
    pub errors: Vec<DeleteError>,
}

pub enum DeleteError {
    Delete(TransportError),
    Refresh(TransportError),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeleteMode {
    Pane,
    Sidebar,
}

// Match useSftpPaneDialogs.handleDelete and application/state/sftp/errors.ts.
// Do not interpret typed permission/path errors as a lost connection.
pub(crate) fn mutation_session_lost(error: &TransportError) -> bool {
    match error {
        TransportError::Connect(_) | TransportError::Timeout(_) | TransportError::Cancelled => true,
        TransportError::Io(reason) | TransportError::Protocol(reason) => {
            let reason = reason.to_ascii_lowercase();
            [
                "session not found",
                "sftp session",
                "sftp transport disconnected",
                "sftp connection lost",
                "closed channel",
                "session lost",
                "channel not ready",
                "readdir is not a function",
                "channel closed",
                "connection closed",
                "connection reset",
                "write after end",
                "no response",
                "not connected",
                "client disconnected",
                "timed out",
            ]
            .iter()
            .any(|marker| reason.contains(marker))
        }
        _ => false,
    }
}

// application/state/sftp/errors.ts unwrapSftpIpcError. Native SFTP status
// text usually needs no processing. Preserve it verbatim unless wrapped.
fn delete_reason(raw: &str) -> &str {
    static IPC: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)^Error invoking remote method 'netcatty:[^']+':\s*")
            .expect("valid SFTP IPC prefix")
    });
    let detail = IPC.find(raw).map_or(raw, |prefix| &raw[prefix.end()..]);
    let detail = detail.strip_prefix("Error:").unwrap_or(detail);
    if detail.len() == raw.len() || detail.trim().is_empty() {
        raw
    } else {
        detail.trim()
    }
}

impl DeleteError {
    pub fn message(&self, messages: crate::chrome::i18n::Messages) -> String {
        let (key, error) = match self {
            Self::Delete(error) => ("sftp.error.deleteFailed", error),
            Self::Refresh(error) => ("sftp.error.refreshFailed", error),
        };
        let title = messages.text(key);
        let raw = error.server_message();
        let reason = match self {
            Self::Delete(_) => delete_reason(&raw),
            Self::Refresh(_) => raw.as_str(),
        };
        if !reason.trim().is_empty() {
            format!("{title}: {reason}")
        } else if matches!(error, TransportError::PermissionDenied(_)) {
            format!("{title}: {}", messages.text("sftp.error.permissionDenied"))
        } else {
            title.to_owned()
        }
    }
}

/// Active transfer handle enabling live pause, resume, cancel, and verified-checkpoint retry.
#[derive(Clone)]
pub struct ActiveTransferHandle {
    pub(super) selection: Option<SelectionControl>,
    pub transfer_id: String,
    pub direction: TransferDirection,
    pub source_fs_key: String,
    pub dest_fs_key: String,
    pub source_path: String,
    pub dest_path: String,
    pub source_label: String,
    pub target_label: String,
    pub endpoint_fingerprint: String,
    pub controller: TransferController,
    pub(super) publication_state:Option<Arc<parking_lot::Mutex<overwrite::PublicationState>>>,
    pub running: bool,
    pub details: TransferDetails,
    pub last_checkpoint: Option<TransferCheckpoint>,
}

pub struct LiveTransferUpdate {
    pub pause_guard: Option<tokio::sync::watch::Receiver<bool>>,
    pub progress: TransferProgress,
    pub source_label: String,
    pub target_label: String,
    pub details: TransferDetails,
}

/// Active external-editor watcher tracking a temp file downloaded from SFTP.
pub(super) struct ExternalEditBinding {
    pub(super) transfer_id: String,
    pub(super) fs_key: String,
    pub(super) endpoint: String,
    pub(super) remote_path: String,
    pub(super) source: Arc<dyn SftpSession>,
    pub(super) watcher: Option<ExternalEditWatcher>,
    pub(super) sync_cancel: CancellationToken,
}

pub type DedicatedResumeFuture = std::pin::Pin<
    Box<dyn std::future::Future<Output = Result<(Arc<dyn SftpSession>, String), TransportError>> + Send>,
>;
pub type DedicatedResumeOpener = Arc<dyn Fn(&str) -> DedicatedResumeFuture + Send + Sync>;

#[cfg(test)]
#[tokio::test]
async fn queued_priority_controls_actual_slots_and_cancelled_heads_do_not_block() {
    let gate = Arc::new(TransferConcurrencyGate::new(1));
    let cancel = CancellationToken::new();
    let held = gate.enqueue("held").acquire(&cancel).await.unwrap();
    let first = gate.enqueue("first");
    let second = gate.enqueue("second");
    let aborted = gate.enqueue("aborted");
    assert!(!gate.prioritize("held"));
    assert!(gate.prioritize("second"));
    assert!(gate.prioritize("aborted"));
    drop(aborted);
    drop(held);
    let first = first.acquire(&cancel);
    tokio::pin!(first);
    let selected = tokio::select! {
        biased;
        _ = &mut first => panic!("the earlier transfer bypassed the user's choice"),
        slot = second.acquire(&cancel) => slot.unwrap(),
        _ = tokio::time::sleep(std::time::Duration::from_secs(2)) => panic!("no runnable transfer"),
    };
    assert!(!gate.prioritize("second"));
    let cancelled = gate.enqueue("cancelled");
    assert!(gate.prioritize("cancelled"));
    let token = CancellationToken::new();
    token.cancel();
    assert!(matches!(cancelled.acquire(&token).await, Err(TransportError::Cancelled)));
    drop(selected);
    tokio::time::timeout(std::time::Duration::from_secs(2), first).await.unwrap().unwrap();
}

// The same selection can run via a normal file, a staged overwrite, a folder
// walk or a packed transfer. Bind intent to the actual handle, not its path:
// concurrent selections and retries may refer to the same source.
#[derive(Clone)]
pub(super) struct SelectionControl {
    pub(super) member: CancellationToken,
    pub(super) batch: CancellationToken,
    pub(super) upload_results: Option<Arc<parking_lot::Mutex<ExternalUploadResults>>>,
}

tokio::task_local! {
    pub(super) static SELECTION_CONTROL: SelectionControl;
    pub(super) static SELECTION_ENDPOINTS: Arc<SelectionEndpoints>;
}

impl SelectionControl {
    pub(super) fn current() -> Option<Self> {
        SELECTION_CONTROL.try_with(Clone::clone).ok()
    }
}

// A decision belongs to the sessions which produced the conflict, even when
// a later connection is registered under the same pane key.
pub(super) struct SelectionEndpoints {
    pub(super) source: String,
    pub(super) target: String,
    pub(super) captured: retry::TransferEndpoints,
}

pub(crate) struct ClipboardSources(pub(super) parking_lot::Mutex<HashMap<String, String>>);

// A regular folder contributes its individual file results. A compressed
// folder never enters the recursive walk and contributes one root result.
#[derive(Default)]
pub(crate) struct ExternalUploadResults {
    pub(crate) images: std::sync::Weak<ClipboardSources>,
    pub(crate) warnings: Vec<String>,
    pub(crate) file_name: Option<String>,
    pub(crate) completed_roots: usize,
    pub(crate) files: usize,
    pub(crate) cancelled: bool,
}

#[derive(Default)]
pub(crate) struct SftpBatchConflicts {
    /// The download picker already considered packing the entire selection.
    pub(crate) ordinary_download: bool,
    pub(crate) upload_results: Option<Arc<parking_lot::Mutex<ExternalUploadResults>>>,
    pub(super) endpoints: Arc<std::sync::OnceLock<Arc<SelectionEndpoints>>>,
    pub(super) stop: CancellationToken,
    pub(super) counts: HashMap<String, usize>,
    pub(super) serial: bool,
    pub(super) decisions: HashMap<String, SftpConflictResolution>,
    pub(super) pending: std::collections::BTreeMap<String, (bool, u64, Option<String>)>,
}

impl SftpBatchConflicts {
    pub(crate) fn parallel_member(&self) -> Self {
        Self {
            upload_results: self.upload_results.clone(),
            ordinary_download: self.ordinary_download,
            endpoints: self.endpoints.clone(),
            stop: self.stop.clone(),
            decisions: self.decisions.clone(),
            ..Self::default()
        }
    }

    pub(crate) fn duplicate() -> Self {
        let mut batch = Self::default();
        for source in ["file", "directory"] {
            for target in ["file", "directory", "symlink", "unknown"] {
                batch.decisions.insert(format!("{source}:{target}"), SftpConflictResolution::Rename);
            }
        }
        batch
    }

    pub(crate) fn has_pending_conflicts(&self) -> bool {
        self.serial
    }
}

pub(crate) fn transfer_host_id(key: &str) -> Option<String> {
    let id = retry::durable_endpoint(key).strip_prefix("host:")?.split("#sftp=").next()?.split("#sidebar=").next()?;
    (!id.is_empty()).then(||id.to_string())
}

pub(super) fn original_host_key(key: &str) -> Option<&str> {
    let (host, digest) = key.rsplit_once("#sftp=")?;
    (host.starts_with("host:") && digest.len()==64 && digest.bytes().all(|b|b.is_ascii_hexdigit())).then_some(host)
}

pub(super) fn transfer_endpoint_fingerprint(known: &HashMap<String,String>, source: &str, target: &str) -> String {
    let fingerprint = |key: &str| known.get(key).cloned().unwrap_or_else(||key.to_owned());
    match (source == LOCAL_FS_KEY, target == LOCAL_FS_KEY) {
        (true, _) => fingerprint(target),
        (_, true) => fingerprint(source),
        _ => format!("{} → {}", fingerprint(source), fingerprint(target)),
    }
}

pub(super) fn recover_connection_keys(known: &HashMap<String,String>, source: &str, target: &str, expected: &str) -> Result<(String,String),TransportError> {
    let candidates = |key: &str| {
        if known.contains_key(key) { vec![key.to_owned()] }
        else { known.keys().filter(|entry|original_host_key(entry)==Some(key)).cloned().collect() }
    };
    let mut matched = None;
    let targets = candidates(target);
    for src in candidates(source) {
        for dst in &targets {
            if transfer_endpoint_fingerprint(known,&src,dst) != expected {continue;}
            if matched.is_some() {
                return Err(TransportError::Io("Multiple connected endpoints match this older transfer. Keep only the original connections open before resuming.".into()));
            }
            matched=Some((src.clone(),dst.clone()));
        }
    }
    matched.ok_or_else(||TransportError::Io(RECONNECT_ENDPOINTS.into()))
}
