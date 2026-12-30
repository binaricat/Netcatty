use super::*;

pub fn deserialize_sftp_transfer_center(
    raw: Option<&str>,
    restore_after_restart: bool,
    mut on_restored_packed_task: Option<&mut dyn FnMut(&str)>,
) -> PersistedSftpTransferCenter {
    let Some(raw) = raw.filter(|s| !s.trim().is_empty()) else {
        return PersistedSftpTransferCenter::default();
    };
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        return PersistedSftpTransferCenter::default();
    };
    let version_ok = val
        .get("version")
        .and_then(Value::as_f64)
        .is_some_and(|v| v == f64::from(SFTP_TRANSFER_CENTER_VERSION));
    let Some(arr) = val.get("tasks").and_then(Value::as_array) else {
        return PersistedSftpTransferCenter::default();
    };
    if !version_ok {
        return PersistedSftpTransferCenter::default();
    }

    let mut expanded = Vec::new();
    for row in arr {
        if let Some(children) = directory_checkpoint::expand(row) {
            expanded.extend(children);
        }
    }
    expanded.sort_unstable_by_key(|(index, _)| *index);
    let mut out = Vec::with_capacity(arr.len() + expanded.len());
    let mut remaining = arr.iter();
    let mut children = expanded.iter().peekable();
    for index in 0..(arr.len() + expanded.len()) {
        let item = if children.peek().is_some_and(|(i, _)| *i == index) {
            &children.next().unwrap().1
        } else if let Some(item) = remaining.next() {
            item
        } else {
            break;
        };
        if let Some(parsed) = task_from_json(item) {
            let cb = on_restored_packed_task.as_mut().map(|callback| &mut **callback as &mut dyn FnMut(&str));
            if let Some(clean) = sanitize_sftp_transfer_task(parsed, restore_after_restart, cb) {
                out.push(clean);
            }
        }
    }
    PersistedSftpTransferCenter {
        version: SFTP_TRANSFER_CENTER_VERSION,
        tasks: out,
    }
}

pub fn prune_sftp_transfer_history(
    tasks: &[PersistedTransferTask],
    now_ms: u64,
) -> Vec<PersistedTransferTask> {
    let mut rows = retain_sftp_transfer_journal(tasks, now_ms);
    directory_checkpoint::compact_indexed(&mut rows, |_| true);
    rows
}

/// Only file-count rows can represent the completed children in the UI.
/// Older byte-based rows still need their individual receipts on screen.
pub fn prune_sftp_transfer_view(tasks: &[PersistedTransferTask], now_ms: u64) -> Vec<PersistedTransferTask> {
    let mut rows = retain_sftp_transfer_journal(tasks, now_ms);
    directory_checkpoint::compact_indexed(&mut rows, |parent| parent.progress_mode.as_deref() == Some("files"));
    rows
}

/// Only fold groups whose writer lease is held by the caller. Native rows
/// without a complete scan or a verifiable endpoint still need the individual
/// records for later destination verification.
pub fn compact_idle_sftp_directories(tasks: &mut Vec<PersistedTransferTask>, idle: &HashSet<String>) {
    let endpoints: HashMap<_, _> = tasks.iter()
        .filter(|task| idle.contains(&task.id))
        .map(|task| (task.id.as_str(), task.target_connection_key.as_deref()))
        .collect();
    let mut counts = HashMap::<String, (usize, bool)>::new();
    for child in tasks.iter() {
        let Some(id) = child.parent_task_id.as_ref().filter(|id| idle.contains(*id)) else { continue };
        let (count, invalid) = counts.entry(id.clone()).or_default();
        *count += 1;
        *invalid |= child.is_directory || child.source_last_modified.is_none()
            || child.target_connection_key.as_deref() != endpoints.get(id.as_str()).copied().flatten()
            || child.status == TransferTaskStatus::Completed && child.transferred_bytes != child.total_bytes;
    }
    directory_checkpoint::compact_indexed(tasks, |parent| {
        counts.get(&parent.id).is_some_and(|&(count, invalid)| {
            !invalid && count as u64 == parent.total_bytes && parent.directory_checkpoint.is_none()
        })
    });
}

/// Writers still addressing child IDs must retain their per-file receipts until
/// the snapshot is sealed. The export and restored view can fold them by index.
pub fn retain_sftp_transfer_journal(
    tasks: &[PersistedTransferTask],
    now_ms: u64,
) -> Vec<PersistedTransferTask> {
    let unfinished: Vec<PersistedTransferTask> = tasks
        .iter()
        .filter(|t| !t.status.is_terminal())
        .cloned()
        .collect();
    let unfinished_ids: HashSet<String> = unfinished.iter().map(|t| t.id.clone()).collect();

    let checkpoint_children: Vec<PersistedTransferTask> = tasks
        .iter()
        .filter(|t| {
            t.status.is_terminal()
                && t.parent_task_id
                    .as_ref()
                    .is_some_and(|pid| unfinished_ids.contains(pid))
        })
        .cloned()
        .collect();
    let checkpoint_ids: HashSet<String> =
        checkpoint_children.iter().map(|t| t.id.clone()).collect();

    let mut terminal: Vec<PersistedTransferTask> = tasks
        .iter()
        .filter(|t| t.status.is_terminal() && !checkpoint_ids.contains(&t.id))
        .filter(|t| {
            let ts = t.end_time.or(t.updated_at).unwrap_or(t.start_time);
            now_ms.saturating_sub(ts) <= SFTP_TRANSFER_HISTORY_MAX_AGE_MS
        })
        .cloned()
        .collect();
    terminal.sort_by(|a, b| {
        let b_ts = b.end_time.or(b.updated_at).unwrap_or(b.start_time);
        let a_ts = a.end_time.or(a.updated_at).unwrap_or(a.start_time);
        b_ts.cmp(&a_ts)
    });
    terminal.truncate(SFTP_TRANSFER_HISTORY_MAX);
    // Eviction can remove failed children. Never skip those entries on a retry.
    for task in &mut terminal {
        if task.status == TransferTaskStatus::Failed && task.is_directory && task.parent_task_id.is_none() {
            task.directory_checkpoint = None;
        }
    }

    let mut combined = Vec::with_capacity(unfinished.len() + checkpoint_children.len() + terminal.len());
    combined.extend(unfinished);
    combined.extend(checkpoint_children);
    combined.extend(terminal);
    combined.sort_by_key(|t| t.start_time);
    combined
}

#[derive(Debug, Clone, Copy)]
pub struct ResumeSourceStat {
    pub size: u64,
    pub last_modified: Option<u64>,
    pub size_known: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResumeSourceIssue {
    Modified,
    SizeChanged,
    CheckpointBeyondEnd,
}

impl ResumeSourceIssue {
    pub fn message(self) -> &'static str {
        match self {
            Self::Modified => "Source was modified while the transfer was paused",
            Self::SizeChanged => "Source size changed while the transfer was paused",
            Self::CheckpointBeyondEnd => "Saved checkpoint is beyond the current source size",
        }
    }
}

pub fn validate_transfer_resume_source(
    planned_total_bytes: Option<u64>,
    source_last_modified: Option<u64>,
    checkpoint_bytes: Option<u64>,
    source: ResumeSourceStat,
    allow_source_growth: bool,
) -> Option<&'static str> {
    check_resume_source(planned_total_bytes, source_last_modified, checkpoint_bytes, source, allow_source_growth)
        .map(ResumeSourceIssue::message)
}

pub fn check_resume_source(
    planned_total_bytes: Option<u64>,
    source_last_modified: Option<u64>,
    checkpoint_bytes: Option<u64>,
    source: ResumeSourceStat,
    allow_source_growth: bool,
) -> Option<ResumeSourceIssue> {
    // Both Electron and stat-less endpoints use zero for an absent timestamp.
    let modified = source_last_modified.zip(source.last_modified)
        .is_some_and(|(before, now)| before != 0 && now != 0 && before != now);
    use ResumeSourceIssue::*;
    if !source.size_known {
        return (!allow_source_growth && modified).then_some(Modified);
    }

    let checkpoint = checkpoint_bytes.unwrap_or(0);
    if checkpoint > source.size {
        return Some(CheckpointBeyondEnd);
    }

    if let Some(planned) = planned_total_bytes {
        if source.size < planned {
            return Some(SizeChanged);
        }
        if source.size > planned && !allow_source_growth {
            return Some(SizeChanged);
        }
    }

    let size_grew = allow_source_growth
        && planned_total_bytes.is_some_and(|planned| source.size > planned);
    (!size_grew && modified).then_some(Modified)
}

/// Multi-owner fair SFTP transfer center (`domain/sftpTransferCenter.ts:352-429`).
#[derive(Debug, Clone)]
pub struct SftpTransferCenter {
    pub(super) concurrency: usize,
    pub(super) tasks: Vec<PersistedTransferTask>,
    pub(super) priority_sequence: u64,
}

impl SftpTransferCenter {
    pub fn new(concurrency: usize) -> Self {
        Self {
            concurrency,
            tasks: Vec::new(),
            priority_sequence: 0,
        }
    }

    pub fn add(&mut self, owner_id: &str, incoming: Vec<PersistedTransferTask>) {
        let existing_ids: HashSet<String> = self.tasks.iter().map(|t| t.id.clone()).collect();
        for mut task in incoming {
            if !existing_ids.contains(&task.id) {
                task.owner_id = Some(owner_id.to_string());
                self.tasks.push(task);
            }
        }
    }

    pub fn update(&mut self, task_id: &str, f: impl FnOnce(&mut PersistedTransferTask)) {
        if let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id) {
            f(task);
        }
    }

    pub fn dismiss(&mut self, task_id: &str) {
        self.tasks.retain(|task| task.id != task_id);
    }

    pub fn dismiss_many(&mut self, ids: &HashSet<String>) {
        self.tasks.retain(|task| !ids.contains(&task.id));
    }

    pub fn pause(&mut self, task_id: &str) {
        if let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id) {
            if !task.status.is_terminal() {
                task.status = TransferTaskStatus::Paused;
                task.speed = 0;
            }
        }
    }

    pub fn resume(&mut self, task_id: &str) {
        if let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id) {
            if task.status.is_resumable_status() {
                task.status = TransferTaskStatus::Queued;
                task.error = None;
                task.end_time = None;
            }
        }
    }

    pub fn prioritize(&mut self, task_id: &str) {
        self.priority_sequence += 1;
        let seq = self.priority_sequence;
        if let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id) {
            task.priority = Some(seq);
        }
    }

    pub fn complete(&mut self, task_id: &str, now_ms: u64) {
        if let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id) {
            task.status = TransferTaskStatus::Completed;
            task.end_time = Some(now_ms);
            task.speed = 0;
        }
    }

    pub fn take_runnable(&mut self) -> Vec<PersistedTransferTask> {
        let running = self
            .tasks
            .iter()
            .filter(|t| t.status.is_running())
            .count();
        let open_slots = self.concurrency.saturating_sub(running);
        if open_slots == 0 {
            return Vec::new();
        }

        let mut queued_indices: Vec<usize> = self
            .tasks
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                t.status == TransferTaskStatus::Queued
                    && t.parent_task_id.as_deref().is_none_or(str::is_empty)
            })
            .map(|(i, _)| i)
            .collect();

        queued_indices.sort_by(|&a, &b| {
            let ta = &self.tasks[a];
            let tb = &self.tasks[b];
            tb.priority
                .unwrap_or(0)
                .cmp(&ta.priority.unwrap_or(0))
                .then_with(|| ta.start_time.cmp(&tb.start_time))
        });

        let mut selected_indices: Vec<usize> = Vec::new();
        // Skip repeat owners only while another queued owner has yet to get a turn.
        let owner_of = |idx: usize| self.tasks[idx].owner_id.as_deref().unwrap_or("global");
        let owner_count = queued_indices.iter().copied().map(owner_of).collect::<HashSet<_>>().len();
        let mut owners = HashSet::new();
        for &idx in &queued_indices {
            if owners.len() < owner_count && !owners.insert(owner_of(idx)) {
                continue;
            }
            selected_indices.push(idx);
            if selected_indices.len() >= open_slots {
                break;
            }
        }

        for &idx in &selected_indices {
            self.tasks[idx].status = TransferTaskStatus::Transferring;
        }

        selected_indices
            .into_iter()
            .map(|idx| self.tasks[idx].clone())
            .collect()
    }

    pub fn get_task(&self, task_id: &str) -> Option<&PersistedTransferTask> {
        self.tasks.iter().find(|t| t.id == task_id)
    }

    /// A running worker can outlive its history entry. Failed tasks still need the session for retry.
    pub fn keeps_browse_session(&self, task_id: &str, running: bool) -> bool {
        use TransferTaskStatus::{Cancelled, Completed};
        running || self.get_task(task_id).is_some_and(|task| !matches!(task.status, Completed | Cancelled))
    }

    pub fn tasks(&self) -> &[PersistedTransferTask] {
        &self.tasks
    }
}

// ---------------------------------------------------------------------------
// 5. Active Destination Path Conflict Reservation (`domain/sftpTransferConflicts.ts`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct TransferDestinationRef<'a> {
    pub id: &'a str,
    pub target_path: &'a str,
    pub target_connection_id: &'a str,
    pub target_host_id: Option<&'a str>,
    pub target_connection_key: Option<&'a str>,
    pub target_host_label: Option<&'a str>,
    pub is_directory: bool,
}

pub fn is_local_transfer_destination(
    target_connection_id: &str,
    target_host_id: Option<&str>,
    target_connection_key: Option<&str>,
    target_host_label: Option<&str>,
) -> bool {
    if target_connection_id == "local" || target_connection_key == Some("local") {
        return true;
    }
    target_host_label == Some("Local")
        && target_host_id.is_none_or(str::is_empty)
        && target_connection_key.is_none_or(str::is_empty)
}

pub fn same_transfer_destination_endpoint(
    a_conn_id: &str,
    a_host_id: Option<&str>,
    a_conn_key: Option<&str>,
    a_host_label: Option<&str>,
    b_conn_id: &str,
    b_host_id: Option<&str>,
    b_conn_key: Option<&str>,
    b_host_label: Option<&str>,
) -> bool {
    let a_local = is_local_transfer_destination(a_conn_id, a_host_id, a_conn_key, a_host_label);
    let b_local = is_local_transfer_destination(b_conn_id, b_host_id, b_conn_key, b_host_label);
    if a_local && b_local {
        return true;
    }
    if a_local || b_local {
        return false;
    }
    if let Some((ak, bk)) = a_conn_key.zip(b_conn_key).filter(|(a, b)| !a.is_empty() && !b.is_empty()) {
        return ak == bk;
    }
    if let Some((ah, bh)) = a_host_id.zip(b_host_id).filter(|(a, b)| !a.is_empty() && !b.is_empty()) {
        return ah == bh;
    }
    !a_conn_id.is_empty() && a_conn_id == b_conn_id
}

pub(super) fn is_windows_drive_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

pub fn normalize_transfer_target_path_for_compare(path: &str) -> String {
    if is_windows_drive_path(path) {
        let with_backslashes = path.replace('/', "\\");
        let lower = with_backslashes.to_lowercase();
        if lower.len() == 2 || (lower.len() == 3 && lower.ends_with('\\')) {
            return lower;
        }
        return lower.trim_end_matches('\\').to_string();
    }
    if path == "/" {
        return "/".to_string();
    }
    path.trim_end_matches('/').to_string()
}

pub(super) fn same_transfer_target_path(a: &str, b: &str) -> bool {
    normalize_transfer_target_path_for_compare(a) == normalize_transfer_target_path_for_compare(b)
}

pub(super) fn is_transfer_target_path_descendant(existing_path: &str, candidate_path: &str) -> bool {
    let existing = normalize_transfer_target_path_for_compare(existing_path);
    let candidate = normalize_transfer_target_path_for_compare(candidate_path);
    if existing.is_empty() || existing == candidate {
        return false;
    }
    let sep = if is_windows_drive_path(&existing) {
        '\\'
    } else {
        '/'
    };
    let prefix = if existing.ends_with(sep) {
        existing
    } else {
        format!("{existing}{sep}")
    };
    candidate.starts_with(&prefix)
}

pub(super) fn touches_target(task: &PersistedTransferTask, predicate: impl Fn(&str) -> bool) -> bool {
    if let Some(paths) = &task.packed_target_paths {
        paths.iter().any(|p| predicate(p))
    } else {
        predicate(&task.target_path)
    }
}

pub fn find_active_path_conflict<'a>(
    tasks: &'a [PersistedTransferTask],
    candidate: &TransferDestinationRef<'_>,
) -> Option<&'a PersistedTransferTask> {
    let conflicts_at_endpoint = |task: &PersistedTransferTask| {
        task.id != candidate.id
            && task.status.is_path_conflict_active()
            && same_transfer_destination_endpoint(
                &task.target_connection_id,
                task.target_host_id.as_deref(),
                task.target_connection_key.as_deref(),
                task.target_host_label.as_deref(),
                candidate.target_connection_id,
                candidate.target_host_id,
                candidate.target_connection_key,
                candidate.target_host_label,
            )
    };

    if let Some(exact) = tasks.iter().find(|task| {
        conflicts_at_endpoint(task)
            && touches_target(task, |path| same_transfer_target_path(path, candidate.target_path))
    }) {
        return Some(exact);
    }

    if let Some(parent_dir) = tasks.iter().find(|task| {
        conflicts_at_endpoint(task)
            && task.is_directory
            && touches_target(task, |path| {
                is_transfer_target_path_descendant(path, candidate.target_path)
            })
    }) {
        return Some(parent_dir);
    }

    if candidate.is_directory {
        return tasks.iter().find(|task| {
            conflicts_at_endpoint(task)
                && touches_target(task, |path| {
                    is_transfer_target_path_descendant(candidate.target_path, path)
                })
        });
    }

    None
}

pub fn path_conflict_message(file_name: &str, status: TransferTaskStatus) -> String {
    let label = if file_name.is_empty() { "file" } else { file_name };
    if status == TransferTaskStatus::Paused {
        format!("Another transfer for \"{label}\" is paused. Resume or cancel it first.")
    } else {
        format!("Another transfer for \"{label}\" is already in progress.")
    }
}

/// Group full paths by parent directory while preserving order of first appearance.
pub fn group_paths_by_parent(full_paths: &[String]) -> Vec<(String, Vec<String>)> {
    let mut order: Vec<String> = Vec::new();
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    for full in full_paths {
        let dir = parent_posix_path(full);
        let name = posix_basename(full);
        if !map.contains_key(&dir) {
            order.push(dir.clone());
        }
        map.entry(dir).or_default().push(name);
    }
    order
        .into_iter()
        .filter_map(|dir| map.remove(&dir).map(|names| (dir, names)))
        .collect()
}

// ---------------------------------------------------------------------------
// 6. Dedicated SFTP Login Policy (`domain/sftpDedicatedLogin.ts` +
//    `domain/singleChannelSshBanner.shared.cjs` + `domain/sshServerVendor.mjs`)
// ---------------------------------------------------------------------------

/// Official `SINGLE_CHANNEL_SOFTWARE_TOKENS` word-boundary case-insensitive matcher
/// (`domain/singleChannelSshBanner.shared.cjs:24-59`).
pub fn remote_software_requires_single_channel(remote_ssh_version: Option<&str>) -> bool {
    static TOKEN_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)(?:^|[^A-Za-z0-9])(?:BHostSSH|TERM-SSHD|CLOUDBILITY|CLOUDLINKER|russh)(?:[^A-Za-z0-9]|$)",
        )
        .expect("valid single-channel banner regex")
    });
    let software = remote_ssh_version.unwrap_or("").trim();
    if software.is_empty() {
        return false;
    }
    TOKEN_RE.is_match(software)
}

/// Official `detectVendorFromSshVersion` (`domain/sshServerVendor.mjs:2-50`).
pub fn detect_vendor_from_ssh_version(software_version: Option<&str>) -> &'static str {
    static PREFIX_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)^SSH-(?:2\.0|1\.99)-").expect("valid ssh prefix regex")
    });
    static CISCO_DASH_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)^(?:Cisco[-_]|CiscoIOS_)").expect("valid cisco regex")
    });
    static CISCO_WLC_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^CISCO_WLC\b").expect("valid cisco wlc regex")
    });
    static NETSCREEN_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^NetScreen\b").expect("valid netscreen regex")
    });
    static HUAWEI_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)^(?:HUAWEI[-_]|VRP-)").expect("valid huawei regex")
    });
    static H3C_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)^(?:H3C[-_\s]|Comware-|3Com\s*OS)").expect("valid h3c regex")
    });
    static HPE_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)^mpSSH_").expect("valid hpe regex")
    });
    static MIKROTIK_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^ROSSSH\b").expect("valid mikrotik regex")
    });
    static FORTI_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)^FortiSSH_").expect("valid forti regex")
    });
    static PALO_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)^PaloAltoNetworks[_-]").expect("valid paloalto regex")
    });
    static ZYXEL_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)^Zyxel\s*SSH").expect("valid zyxel regex")
    });
    static RUIJIE_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^RGOS_SSH\b").expect("valid ruijie regex")
    });

    let trimmed = software_version.unwrap_or("").trim();
    let s = PREFIX_RE.replace(trimmed, "");
    let s = s.as_ref();
    if s.is_empty() {
        return "";
    }
    if CISCO_DASH_RE.is_match(s) || CISCO_WLC_RE.is_match(s) {
        return "cisco";
    }
    if NETSCREEN_RE.is_match(s) {
        return "juniper";
    }
    if s == "-" || HUAWEI_RE.is_match(s) {
        return "huawei";
    }
    if H3C_RE.is_match(s) {
        return "h3c";
    }
    if HPE_RE.is_match(s) {
        return "hpe";
    }
    if MIKROTIK_RE.is_match(s) {
        return "mikrotik";
    }
    if FORTI_RE.is_match(s) {
        return "fortinet";
    }
    if PALO_RE.is_match(s) {
        return "paloalto";
    }
    if ZYXEL_RE.is_match(s) {
        return "zyxel";
    }
    if RUIJIE_RE.is_match(s) {
        return "ruijie";
    }
    ""
}

/// Official `sftpRequiresDedicatedLogin` (`domain/sftpDedicatedLogin.ts:20-25`):
/// - Returns `true` immediately when `device_type == Some("network")` (before any banner).
/// - Returns `true` for one-channel bastion banners (`BHostSSH`, `TERM-SSHD`, `CLOUDBILITY`,
///   `CLOUDLINKER`, `russh`) and network-vendor SSH banners (`-`, `SSH-2.0--`, `RGOS_SSH`, etc.).
/// - Ordinary SSH servers (OpenSSH, JumpServer, empty banner) share the terminal transport.
pub fn sftp_requires_dedicated_login(
    device_type: Option<&str>,
    remote_ssh_version: Option<&str>,
) -> bool {
    if device_type.is_some_and(|dt| dt.eq_ignore_ascii_case("network")) {
        return true;
    }
    let version = remote_ssh_version.filter(|s| !s.is_empty());
    remote_software_requires_single_channel(version)
        || !detect_vendor_from_ssh_version(version).is_empty()
}

// ---------------------------------------------------------------------------
// 7. Terminal Path Control-Char Guard & Shell Quoting (`domain/sftpTerminalPath.ts`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpTerminalShellKind {
    Posix,
    Fish,
    UnixPortable,
    PowerShell,
    Cmd,
}

/// Official `hasUnsafeTerminalControlChars` (`domain/sftpTerminalPath.ts:47-60`):
/// rejects all C0 (`<= 0x1f`), DEL/C1 (`0x7f..=0x9f`), and Unicode line
/// separators (`U+2028`, `U+2029`).
pub fn has_unsafe_terminal_control_chars(value: &str) -> bool {
    value
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}

pub(super) fn is_windows_drive_with_sep(path: &str) -> bool {
    let b = path.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'/' | b'\\')
}

pub(super) fn is_openssh_windows_drive(path: &str) -> bool {
    path.strip_prefix('/').is_some_and(is_windows_drive_with_sep)
}

pub(super) fn is_unc_path(path: &str) -> bool {
    path.strip_prefix(r"\\")
        .and_then(|p| p.split_once('\\'))
        .is_some_and(|(s, r)| !s.is_empty() && !r.is_empty() && !r.starts_with('\\'))
}

pub(super) fn normalize_windows_shell_path(path: &str, shell: SftpTerminalShellKind) -> String {
    if matches!(shell, SftpTerminalShellKind::PowerShell | SftpTerminalShellKind::Cmd)
        && is_openssh_windows_drive(path)
    {
        return path[1..].replace('/', "\\");
    }
    if shell == SftpTerminalShellKind::Cmd && is_windows_drive_with_sep(path) {
        return path.replace('/', "\\");
    }
    path.to_string()
}

pub(super) fn quote_unix_shell(path: &str, shell: SftpTerminalShellKind) -> String {
    match shell {
        SftpTerminalShellKind::Posix => format!("'{}'", path.replace('\'', "'\\''")),
        SftpTerminalShellKind::Fish => {
            format!("'{}'", path.replace('\\', "\\\\").replace('\'', "\\'"))
        }
        _ => {
            let mut out = String::new();
            let mut in_single = false;
            for c in path.chars() {
                if matches!(c, '\'' | '\\') {
                    if in_single {
                        out.push('\'');
                        in_single = false;
                    }
                    out.push('\\');
                    out.push(c);
                } else {
                    if !in_single {
                        out.push('\'');
                        in_single = true;
                    }
                    out.push(c);
                }
            }
            if in_single {
                out.push('\'');
            }
            if out.is_empty() {
                out.push_str("''");
            }
            out
        }
    }
}

pub(super) fn quote_powershell_path(path: &str) -> String {
    let mut out = String::from("'");
    for c in path.chars() {
        out.push(c);
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}') {
            out.push(c);
        }
    }
    out.push('\'');
    out
}

pub fn quote_sftp_path_for_shell(path: &str, shell: SftpTerminalShellKind) -> Option<String> {
    if path.trim().is_empty() || has_unsafe_terminal_control_chars(path) {
        return None;
    }
    let normalized = normalize_windows_shell_path(path, shell);
    match shell {
        SftpTerminalShellKind::Posix
        | SftpTerminalShellKind::Fish
        | SftpTerminalShellKind::UnixPortable => Some(quote_unix_shell(&normalized, shell)),
        SftpTerminalShellKind::PowerShell => Some(quote_powershell_path(&normalized)),
        SftpTerminalShellKind::Cmd => {
            if normalized.contains(['"', '%', '!']) {
                return None;
            }
            Some(format!("\"{normalized}\""))
        }
    }
}

pub fn format_sftp_path_for_terminal_insert(
    path: Option<&str>,
    shell: SftpTerminalShellKind,
) -> Option<String> {
    let path = path?.trim_matches(|_| false);
    if path.trim().is_empty() || has_unsafe_terminal_control_chars(path) {
        return None;
    }
    let normalized = normalize_windows_shell_path(path, shell);
    let windows = matches!(shell, SftpTerminalShellKind::PowerShell | SftpTerminalShellKind::Cmd);
    if shell == SftpTerminalShellKind::Cmd && normalized.contains(['"', '%', '!']) {
        return None;
    }
    let plain = normalized.bytes().enumerate().all(|(i, c)| {
        c.is_ascii_alphanumeric()
            || b"._/:+".contains(&c)
            || (i > 0 && c == b'-')
            || (windows && c == b'\\')
            || (!windows && c == b'@')
    });
    let token = if plain {
        normalized
    } else {
        quote_sftp_path_for_shell(&normalized, shell)?
    };
    Some(format!("{token} "))
}

pub fn format_sftp_cd_command(
    dir_path: Option<&str>,
    shell: SftpTerminalShellKind,
) -> Option<String> {
    let dir_path = dir_path?;
    if dir_path.trim().is_empty() || has_unsafe_terminal_control_chars(dir_path) {
        return None;
    }
    let normalized = normalize_windows_shell_path(dir_path, shell);
    match shell {
        SftpTerminalShellKind::Posix
        | SftpTerminalShellKind::Fish
        | SftpTerminalShellKind::UnixPortable => {
            if normalized == "~" || normalized == "~/" {
                return Some("cd -- ~".to_string());
            }
            if let Some(rest) = normalized.strip_prefix("~/") {
                return Some(format!("cd -- ~/{}", quote_unix_shell(rest, shell)));
            }
            if normalized.starts_with('/') && !is_openssh_windows_drive(&normalized) {
                return Some(format!("cd -- {}", quote_unix_shell(&normalized, shell)));
            }
            None
        }
        SftpTerminalShellKind::PowerShell => {
            if normalized == "~" {
                return Some("cd ~".to_string());
            }
            if is_windows_drive_with_sep(&normalized)
                || is_unc_path(&normalized)
                || normalized.starts_with('/')
                || normalized.starts_with("~/")
                || normalized.starts_with("~\\")
            {
                return Some(format!("cd -LiteralPath {}", quote_powershell_path(&normalized)));
            }
            None
        }
        SftpTerminalShellKind::Cmd => {
            if !is_windows_drive_with_sep(&normalized) || normalized.contains(['"', '%', '!']) {
                return None;
            }
            Some(format!("cd /d \"{normalized}\""))
        }
    }
}

// ---------------------------------------------------------------------------
// Ported Official Unit Tests (`*.test.ts` parity)
// ---------------------------------------------------------------------------

