//! Catty SFTP and session tools for the workspace that submitted the turn.
//!
//! SFTP calls reuse an already attached filesystem or open one on the session's
//! SSH connection. Session tools only see sessions that belong to that workspace.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{App, Context};
use netcatty_domain::models::SftpFilenameEncoding as HostEncoding;
use netcatty_terminal::SessionStatus;
use netcatty_transport::sftp::SftpOpenOptions;
use netcatty_transport::ssh::SshClientConnection;
use netcatty_transport::types::{SftpFilenameEncoding, TransportError};
use netcatty_transport::SftpSession;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::chrome::sftp::state::{LOCAL_FS_KEY, SftpEntryKind, join_posix_path};
use crate::model::{SFTP_TAB_ID, VAULT_TAB_ID};
use crate::runtime::sftp_runtime::LiveSftpController;

use super::super::NetcattyShell;

// Electron's fileOps.cjs bounds in-memory reads at 10 MiB. Keep writes
// within the local MCP request budget, before any truncating open.
const READ_LIMIT: usize = 10 * 1024 * 1024;
const WRITE_LIMIT: usize = netcatty_transport::external_mcp_loopback::http_security::MAX_BODY_BYTES;

pub(crate) const SFTP_EXPIRED: &str = "The SFTP connection changed or closed. Please submit the request again.";

struct Target {
    generation: u64,
    ssh: Option<std::sync::Weak<SshClientConnection>>,
}

pub(crate) struct SftpTurn {
    shell: gpui_kit::WeakEntity<NetcattyShell>,
    workspace: String,
    targets: HashMap<String, Target>,
    controller: std::sync::OnceLock<Arc<LiveSftpController>>,
    attach_locks: parking_lot::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl super::ReadToolBridge {
    pub(crate) fn sftp_turn(&self, workspace: &str, cx: &App) -> Option<Arc<SftpTurn>> {
        let weak = self.3.clone()?;
        let entity = weak.upgrade()?;
        let shell = entity.read(cx);
        let controller = &shell.workspace_controller;
        let ids = if super::external_scope::live(workspace) {shell.external_ids(workspace, cx)} else {controller.get_workspace(workspace)?.read(cx).root.collect_session_ids()};
        let targets = ids.into_iter().filter_map(|id| {
            let target = shell.sftp_target(&id, cx)?;
            Some((id, target))
        }).collect();
        Some(Arc::new(SftpTurn {
            shell: weak,
            workspace: workspace.into(),
            targets,
            controller: Default::default(),
            attach_locks: Default::default(),
        }))
    }
}

impl SftpTurn {
    pub(crate) fn current(&self, id: &str, cx: &App) -> bool {
        let Some(entity) = self.shell.upgrade() else { return false };
        let shell = entity.read(cx);
        shell.ensure_session_scope(&self.workspace, id, cx).is_ok() && self.matches(shell, id, cx)
    }

    fn matches(&self, shell: &NetcattyShell, id: &str, cx: &App) -> bool {
        let Some(old) = self.targets.get(id) else { return false };
        let Some(now) = shell.sftp_target(id, cx) else { return false };
        old.generation == now.generation && match (&old.ssh, &now.ssh) {
            (Some(a), Some(b)) => a.ptr_eq(b),
            (None, None) => true,
            _ => false,
        }
    }

    fn attach_lock(&self, key: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.attach_locks
            .lock()
            .entry(key.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }
}

pub(super) fn is_sftp_tool(name: &str) -> bool {
    matches!(
        name,
        "sftp_list"
            | "sftp_read_file"
            | "sftp_write_file"
            | "sftp_download"
            | "sftp_upload"
            | "sftp_stat"
            | "sftp_home"
            | "sftp_mkdir"
            | "sftp_delete"
            | "sftp_rename"
            | "sftp_chmod"
    )
}

pub(super) fn is_session_tool(name: &str) -> bool {
    matches!(name, "session_reconnect" | "session_recover" | "session_close")
}

pub(super) struct SftpAttach {
    pub connection: Arc<SshClientConnection>,
    pub options: SftpOpenOptions,
    pub replaced: Option<Arc<dyn SftpSession>>,
    /// The SSH connection still matches, but the SFTP subsystem may have closed on its own.
    pub probe_cached: bool,
    pub attach_lock: Arc<tokio::sync::Mutex<()>>,
}

mod transfer;

pub(super) struct SftpJob {
    _reservation: Option<transfer::Reservation>,
    pub recheck: Option<transfer::Recheck>,
    pub controller: Arc<LiveSftpController>,
    pub fs_key: String,
    pub attach: Option<SftpAttach>,
    pub name: String,
    pub arguments: Value,
    pub cancel: CancellationToken,
}

fn stopped(cancel: &CancellationToken) -> bool {
    cancel.is_cancelled()
}

fn reuse_cached_filesystem(cached: Option<&Arc<SshClientConnection>>, current: &Arc<SshClientConnection>) -> bool {
    cached.is_some_and(|live| Arc::ptr_eq(live, current) && !current.is_disconnected())
}

fn remote_filesystem(session: &str, args: &Value, host: Option<HostEncoding>) -> Result<(String, SftpFilenameEncoding), String> {
    let encoding = match args.get("encoding") {
        None | Some(Value::Null) => host.unwrap_or_default(),
        Some(Value::String(s)) if s.is_empty() => host.unwrap_or_default(),
        Some(Value::String(s)) => SftpFilenameEncoding::from_label(s)
            .ok_or("Unsupported SFTP filename encoding.")?,
        _ => return Err("SFTP filename encoding must be a string.".into()),
    };
    // Each cached subsystem owns its path codec and auto-detection state.
    // An override must not send a later write to a different encoded name.
    Ok((format!("catty-sftp:{}:{session}", encoding.as_str()), encoding))
}

async fn until_stopped<T>(
    cancel: &CancellationToken,
    fut: impl Future<Output = Result<T, TransportError>>,
) -> Result<T, TransportError> {
    if stopped(cancel) {
        return Err(TransportError::Cancelled);
    }
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(TransportError::Cancelled),
        result = fut => result,
    }
}

fn tool_error(message: impl Into<String>) -> Value {
    json!({"ok": false, "error": message.into()})
}

fn required_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{key} is required."))
}

/// Filesystem paths keep significant whitespace. Trimming would point a delete at a different name.
fn required_path<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    match args.get(key).and_then(Value::as_str) {
        Some(value) if !value.is_empty() => Ok(value),
        _ => Err(format!("{key} is required.")),
    }
}

fn parse_mode(raw: &str) -> Result<u32, String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 4 || !raw.bytes().all(|byte| (b'0'..=b'7').contains(&byte)) {
        return Err("mode must be an octal string such as 644 or 755.".into());
    }
    u32::from_str_radix(raw, 8).map_err(|_| "mode must be an octal string such as 644 or 755.".into())
}

fn kind_name(kind: SftpEntryKind) -> &'static str {
    match kind {
        SftpEntryKind::Directory => "directory",
        SftpEntryKind::File => "file",
        SftpEntryKind::Symlink => "symlink",
    }
}

fn entry_json(directory: &str, entry: &crate::chrome::sftp::state::SftpFileEntry) -> Value {
    json!({
        "name": entry.name,
        "path": join_posix_path(directory, &entry.name),
        "kind": kind_name(entry.kind),
        "size": entry.size,
        "mode": format!("{:04o}", entry.mode),
        "modified": entry.modified_label,
        "lastModified": chrono::DateTime::from_timestamp_millis(entry.modified_ts as i64)
            .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)),
        "permissions": netcatty_transport::sftp::format_unix_permissions(entry.mode.into()),
        "owner": entry.owner_label(),
        "group": entry.group,
    })
}

pub(super) async fn execute_sftp_tool(job: SftpJob) -> Value {
    if stopped(&job.cancel) {
        return tool_error("Turn stopped.");
    }
    let fs_key = if let Some(attach) = job.attach {
        let _guard = tokio::select! {
            biased;
            _ = job.cancel.cancelled() => return tool_error("Turn stopped."),
            guard = attach.attach_lock.lock() => guard,
        };
        let cached = job
            .controller
            .session(&job.fs_key)
            .ok()
            .and_then(|session| session.ssh_connection());
        let should_probe = attach.probe_cached || reuse_cached_filesystem(cached.as_ref(), &attach.connection);
        let keep_cached = if should_probe {
            if stopped(&job.cancel) {
                return tool_error("Turn stopped.");
            }
            let alive = job.controller.check_session(&job.fs_key).await;
            if stopped(&job.cancel) {
                return tool_error("Turn stopped.");
            }
            alive
        } else {
            false
        };
        if keep_cached {
            job.fs_key
        } else {
            if let Some(old) = attach.replaced.or_else(|| job.controller.take_session(&job.fs_key)) {
                let _ = old.close().await;
            }
            if stopped(&job.cancel) {
                return tool_error("Turn stopped.");
            }
            let open = || job.controller.attach_ssh_filesystem_with_options(
                &job.fs_key, attach.connection.clone(), attach.options.clone(),
            );
            let result = until_stopped(&job.cancel, async {
                if let Some(check) = job.recheck.as_ref() {
                    transfer::open(open, check, || {
                        !job.cancel.is_cancelled() && !attach.connection.is_disconnected()
                            && !attach.options.single_channel_ssh && !attach.connection.is_single_channel()
                    }).await
                } else {
                    open().await
                }
            }).await;
            match result {
                Ok(_) => job.fs_key,
                Err(TransportError::Cancelled) => return tool_error("Turn stopped."),
                Err(error) => return tool_error(error.to_string()),
            }
        }
    } else {
        job.fs_key
    };
    if stopped(&job.cancel) {
        return tool_error("Turn stopped.");
    }
    let controller = job.controller;
    let args = &job.arguments;
    let result = match job.name.as_str() {
        "sftp_home" => until_stopped(&job.cancel, controller.home_dir(&fs_key)).await.map(|path| json!({"ok": true, "path": path})),
        "sftp_list" => {
            let path = match required_path(args, "path") {
                Ok(path) => path.to_string(),
                Err(error) => return tool_error(error),
            };
            let listed_path = match canonical_list_path(&controller, &fs_key, &path, &job.cancel).await {
                Ok(path) => path,
                Err(error) => return tool_error(error.to_string()),
            };
            until_stopped(&job.cancel, controller.list_dir(&fs_key, &listed_path)).await.map(|entries| {
                let listed: Vec<_> = entries.iter().map(|entry| entry_json(&listed_path, entry)).collect();
                json!({"ok": true, "path": listed_path, "entries": listed})
            })
        }
        "sftp_stat" => {
            let path = match required_path(args, "path") {
                Ok(path) => path.to_string(),
                Err(error) => return tool_error(error),
            };
            match controller.session(&fs_key) {
                Ok(session) => until_stopped(&job.cancel, session.stat(&path)).await.map(|entry| {
                    json!({
                        "ok": true,
                        "path": path,
                        "name": entry.name,
                        "kind": match entry.kind {
                            netcatty_transport::types::SftpEntryKind::Directory => "directory",
                            netcatty_transport::types::SftpEntryKind::File => "file",
                            netcatty_transport::types::SftpEntryKind::Symlink => "symlink",
                        },
                        "size": entry.size,
                        // SCP can substitute zero when stat omits size.
                        "sizeKnown": entry.size != 0 || controller.active_protocol(&fs_key)
                            != Some(netcatty_transport::sftp::ActiveFileProtocol::Scp),
                        "lastModified": entry.modified_ms,
                        "mode": format!("{:04o}", entry.mode & 0o7777),
                        "permissions": entry.permissions,
                    })
                }),
                Err(error) => Err(error),
            }
        }
        "sftp_read_file" => {
            let path = match required_path(args, "path") {
                Ok(path) => path.to_string(),
                Err(error) => return tool_error(error),
            };
            until_stopped(&job.cancel, controller.read_file_bytes_until(&fs_key, &path, READ_LIMIT, job.cancel.clone())).await.map(|bytes| {
                // Match Node Buffer.toString(): UTF-8 with replacement, including
                // a leading BOM. The interactive editor keeps strict decoding.
                let content = String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
                json!({"ok": true, "path": path, "content": content})
            })
        }
        "sftp_write_file" => {
            let path = match required_path(args, "path") {
                Ok(path) => path.to_string(),
                Err(error) => return tool_error(error),
            };
            let Some(content) = args.get("content").and_then(Value::as_str) else {
                return tool_error("content is required.");
            };
            if content.len() > WRITE_LIMIT {
                return tool_error(format!("content exceeds the {WRITE_LIMIT} byte write limit."));
            }
            // Opening the destination truncates it. The remote stat that reads the
            // previous mode is still before that open, and a stop during the stat
            // does not touch the file. Once opened, the bounded write runs to completion.
            if stopped(&job.cancel) {
                return tool_error("Turn stopped.");
            }
            controller.write_text_file_until(&fs_key, &path, content, job.cancel.clone()).await.map(|bytes| {
                json!({"ok": true, "path": path, "bytesWritten": bytes})
            })
        }
        "sftp_mkdir" => {
            let path = match required_path(args, "path") {
                Ok(path) => path.to_string(),
                Err(error) => return tool_error(error),
            };
            until_stopped(&job.cancel, controller.mkdir(&fs_key, &path)).await.map(|()| json!({"ok": true, "path": path}))
        }
        "sftp_delete" => {
            let path = match required_path(args, "path") {
                Ok(path) => path.to_string(),
                Err(error) => return tool_error(error),
            };
            let recursive = match controller.session(&fs_key) {
                Ok(session) => match until_stopped(&job.cancel, session.lstat(&path)).await {
                    Ok(entry) => entry.kind == netcatty_transport::types::SftpEntryKind::Directory,
                    Err(TransportError::Cancelled) => return tool_error("Turn stopped."),
                    Err(error) => return tool_error(error.to_string()),
                },
                Err(error) => return tool_error(error.to_string()),
            };
            until_stopped(&job.cancel, controller.delete(&fs_key, &path, recursive)).await.map(|()| json!({"ok": true, "path": path}))
        }
        "sftp_rename" => {
            let from = match required_path(args, "oldPath") {
                Ok(path) => path.to_string(),
                Err(error) => return tool_error(error),
            };
            let to = match required_path(args, "newPath") {
                Ok(path) => path.to_string(),
                Err(error) => return tool_error(error),
            };
            until_stopped(&job.cancel, controller.rename(&fs_key, &from, &to)).await.map(|()| {
                json!({"ok": true, "oldPath": from, "newPath": to})
            })
        }
        "sftp_chmod" => {
            let path = match required_path(args, "path") {
                Ok(path) => path.to_string(),
                Err(error) => return tool_error(error),
            };
            let mode = match required_str(args, "mode").and_then(parse_mode) {
                Ok(mode) => mode,
                Err(error) => return tool_error(error),
            };
            until_stopped(&job.cancel, controller.chmod(&fs_key, &path, mode)).await.map(|()| {
                json!({"ok": true, "path": path, "mode": format!("{:04o}", mode)})
            })
        }
        "sftp_download" | "sftp_upload" => {
            let local = match required_path(args, "localPath") {
                Ok(path) => path.to_string(),
                Err(error) => return tool_error(error),
            };
            let remote = match required_path(args, "remotePath") {
                Ok(path) => path.to_string(),
                Err(error) => return tool_error(error),
            };
            if !std::path::Path::new(&local).is_absolute() {
                return tool_error("localPath must be an absolute path.");
            }
            if stopped(&job.cancel) {
                return tool_error("Turn stopped.");
            }
            let download = job.name == "sftp_download";
            let (source_key, dest_key, source_path, dest_path) = if download {
                (fs_key.as_str(), LOCAL_FS_KEY, remote.as_str(), local.as_str())
            } else {
                (LOCAL_FS_KEY, fs_key.as_str(), local.as_str(), remote.as_str())
            };
            let transfer_id = uuid::Uuid::new_v4().to_string();
            let watcher = {
                let controller = controller.clone();
                let cancel = job.cancel.clone();
                let transfer_id = transfer_id.clone();
                tokio::spawn(async move {
                    cancel.cancelled().await;
                    controller.cancel_transfer(&transfer_id);
                })
            };
            let transferred = controller
                .transfer_file(
                    transfer_id,
                    source_key,
                    dest_key,
                    source_path,
                    dest_path,
                    source_path,
                    dest_path,
                    None,
                )
                .await;
            watcher.abort();
            transferred
                .map(|progress| {
                    json!({
                        "ok": true,
                        "localPath": local,
                        "remotePath": remote,
                        "bytesTransferred": progress.bytes_transferred,
                    })
                })
        }
        _ => return tool_error("Tool unavailable."),
    };
    match result {
        Ok(value) => value,
        Err(TransportError::Cancelled) => tool_error("Turn stopped."),
        Err(error) => tool_error(error.to_string()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RecoverPoll {
    Ready,
    Wait,
}

impl NetcattyShell {
    pub(super) fn ensure_session_scope(&self, workspace: &str, session_id: &str, cx: &App) -> Result<(), String> {
        if self.app_locked {
            return Err("The vault is locked.".into());
        }
        if super::external_scope::live(workspace) {
            self.catty_opened_sessions.validate(workspace, session_id)?;
            return self.session_tab(session_id,cx).map(|_|()).ok_or_else(|| "Session is closed.".into());
        }
        let open = self.tabs.iter().any(|tab| tab.id == workspace)
            || matches!(workspace, VAULT_TAB_ID | SFTP_TAB_ID);
        if !open {
            return Err("The originating workspace is closed.".into());
        }
        let ids = self
            .tabs
            .iter()
            .find(|tab| tab.id == workspace)
            .and_then(|tab| self.workspace_controller.get_workspace(&tab.id))
            .map(|workspace| workspace.read(cx).root.collect_session_ids())
            .unwrap_or_default();
        if ids.iter().any(|id| id == session_id) {
            Ok(())
        } else {
            Err(format!("Session \"{session_id}\" is not in the current AI scope."))
        }
    }

    fn sftp_target(&self, id: &str, cx: &App) -> Option<Target> {
        let sessions = &self.workspace_controller.sessions;
        let generation = sessions.session_generation(id)?;
        let session = sessions.get_session(id)?;
        let session = session.read(cx);
        if session.display_status() != SessionStatus::Connected { return None; }
        let ssh = if session.protocol == "local" {
            None
        } else {
            let connection = sessions.get_ssh_connection(id).filter(|c| !c.is_disconnected())?;
            Some(Arc::downgrade(&connection))
        };
        Some(Target { generation, ssh })
    }

    pub(super) fn prepare_sftp_job(
        &self,
        turn: Option<&SftpTurn>,
        workspace: &str,
        name: &str,
        arguments: &Value,
        cancel: CancellationToken,
        cx: &App,
    ) -> Result<SftpJob, String> {
        let session_id = required_str(arguments, "sessionId")?;
        self.ensure_session_scope(workspace, session_id, cx)?;
        let turn = turn.filter(|t| t.workspace == workspace && t.matches(self, session_id, cx))
            .ok_or(SFTP_EXPIRED)?;
        let reservation = transfer::Reservation::acquire(name, arguments)?;
        let controller = turn.controller.get_or_init(|| Arc::new(self.sftp_controller.isolated_for_turn()));
        let session = self
            .workspace_controller
            .sessions
            .get_session(session_id)
            .ok_or_else(|| format!("Session \"{session_id}\" is not connected."))?;
        let (protocol, host_id) = {
            let session = session.read(cx);
            (session.protocol.clone(), session.host_id.clone())
        };
        let (fs_key, attach) = if protocol == "local" {
            (LOCAL_FS_KEY.to_string(), None)
        } else {
            let host = host_id.as_deref().and_then(|id| self.resolved_session_host("", id));
            let (key, encoding) = remote_filesystem(session_id, arguments, host.as_ref().and_then(|item| item.sftp_encoding))?;
            let connection = turn.targets[session_id].ssh.as_ref()
                .and_then(std::sync::Weak::upgrade)
                .filter(|connection| !connection.is_disconnected())
                .ok_or(SFTP_EXPIRED)?;
            let cached = controller
                .session(&key)
                .ok()
                .and_then(|session| session.ssh_connection());
            let probe_cached = reuse_cached_filesystem(cached.as_ref(), &connection);
            let mut ssh_cfg = self
                .workspace_controller
                .sessions
                .session_launch_spec(session_id)
                .and_then(|spec| spec.ssh_config().cloned())
                .unwrap_or_default();
            ssh_cfg.single_channel_ssh = ssh_cfg.single_channel_ssh || connection.is_single_channel();
            let options = Self::sftp_open_options(host.as_ref(), encoding, &ssh_cfg);
            (key.clone(), Some(SftpAttach {
                connection,
                options,
                replaced: if probe_cached { None } else { controller.take_session(&key) },
                probe_cached,
                attach_lock: turn.attach_lock(&key),
            }))
        };
        Ok(SftpJob {
            _reservation: reservation,
            recheck: None,
            controller: Arc::clone(controller),
            fs_key,
            attach,
            name: name.to_string(),
            arguments: arguments.clone(),
            cancel,
        })
    }

    fn session_status(&self, session_id: &str, cx: &App) -> Option<SessionStatus> {
        self.workspace_controller
            .sessions
            .get_session(session_id)
            .map(|session| session.read(cx).display_status())
    }

    pub(super) fn session_reconnect(&mut self, workspace: &str, session_id: &str, cx: &mut Context<Self>) -> Value {
        if let Err(error) = self.ensure_session_scope(workspace, session_id, cx) {
            return tool_error(error);
        }
        let Some(status) = self.session_status(session_id, cx) else {
            return tool_error(format!("Session \"{session_id}\" is not connected."));
        };
        let acknowledged = match status {
            SessionStatus::Connected => {
                self.catty_reconnect_budget.clear(session_id);
                false
            }
            SessionStatus::Connecting | SessionStatus::Reconnecting => false,
            SessionStatus::Disconnected | SessionStatus::Error => {
                match self.admit_catty_reconnect(session_id, cx) {
                    Ok(started) => started,
                    Err(denied) => return denied,
                }
            }
        };
        json!({
            "ok": true,
            "sessionId": session_id,
            "acknowledged": acknowledged,
            "status": status_name(status),
        })
    }

    pub(super) fn session_close(&mut self, workspace: &str, chat_id: &str, session_id: &str, cx: &mut Context<Self>) -> Value {
        if let Err(error) = self.ensure_session_scope(workspace, session_id, cx) {
            return tool_error(error);
        }
        if let Err(error) = self.catty_opened_sessions.validate(chat_id, session_id) {
            return tool_error(error);
        }
        let Some(tab) = self.session_tab(session_id,cx) else { return tool_error("Session is closed.".to_string()); };
        self.close_terminal_pane(&tab, session_id, cx);
        json!({"ok": true, "sessionId": session_id, "closed": true})
    }

    fn admit_catty_reconnect(&mut self, session_id: &str, cx: &mut Context<Self>) -> Result<bool, Value> {
        let now = Instant::now();
        match self.catty_reconnect_budget.gate(session_id, now) {
            ReconnectGate::Denied => Err(reconnect_denied()),
            ReconnectGate::Wait { retry_after_ms } => Err(reconnect_backoff(retry_after_ms)),
            ReconnectGate::Proceed => {
                let previous = self.catty_reconnect_budget.reserve(session_id, now);
                let started = self.reconnect_terminal_session(session_id, cx);
                if !started {
                    self.catty_reconnect_budget.restore(session_id, previous);
                }
                Ok(started)
            }
        }
    }

    /// Report whether the transport is ready, sharing the reconnect incident budget.
    pub(super) fn poll_session_recover(
        &mut self,
        workspace: &str,
        session_id: &str,
        cx: &mut Context<Self>,
    ) -> Result<RecoverPoll, Value> {
        self.ensure_session_scope(workspace, session_id, cx)
            .map_err(|error| json!({"ok": false, "error": error}))?;
        let Some(status) = self.session_status(session_id, cx) else {
            return Err(json!({"ok": false, "error": format!("Session \"{session_id}\" is not connected.")}));
        };
        if status == SessionStatus::Connected {
            self.catty_reconnect_budget.clear(session_id);
            return Ok(RecoverPoll::Ready);
        }
        if matches!(status, SessionStatus::Connecting | SessionStatus::Reconnecting) {
            return Ok(RecoverPoll::Wait);
        }
        match self.catty_reconnect_budget.gate(session_id, Instant::now()) {
            ReconnectGate::Denied => Err(reconnect_denied()),
            ReconnectGate::Wait { .. } => Ok(RecoverPoll::Wait),
            ReconnectGate::Proceed => {
                let _ = self.admit_catty_reconnect(session_id, cx)?;
                Ok(RecoverPoll::Wait)
            }
        }
    }
}

fn status_name(status: SessionStatus) -> &'static str {
    match status {
        SessionStatus::Connecting => "connecting",
        SessionStatus::Connected => "connected",
        SessionStatus::Reconnecting => "reconnecting",
        SessionStatus::Disconnected => "disconnected",
        SessionStatus::Error => "error",
    }
}

async fn canonical_list_path(
    controller: &LiveSftpController,
    fs_key: &str,
    path: &str,
    cancel: &CancellationToken,
) -> Result<String, TransportError> {
    if path.starts_with('/') {
        return Ok(path.to_string());
    }
    let session = controller.session(fs_key)?;
    let home = until_stopped(cancel, session.home_dir()).await?;
    let joined = join_posix_path(&home, path);
    until_stopped(cancel, session.realpath(&joined)).await
}

/// Sessions a chat opened itself. A workspace member is not enough to close it.
#[derive(Clone, Debug, Default)]
pub(crate) struct OpenedSessionOwnership {
    pub(in crate::shell) activity: super::session_lifetime::ActivityTracker,
    pub(in crate::shell) silent_tabs: HashSet<String>,
    pub(super) sweeping: bool,
    owned: HashMap<String, HashSet<String>>,
}

impl OpenedSessionOwnership {
    pub(in crate::shell) fn is_silent(&self, tab: &str) -> bool {
        self.silent_tabs.contains(tab)
    }
    pub(super) fn register(&mut self, chat_id: &str, session_id: &str) -> bool {
        if chat_id.is_empty() || session_id.is_empty() {
            return false;
        }
        self.owned.entry(chat_id.to_string()).or_default().insert(session_id.to_string());
        true
    }

    pub(super) fn validate(&self, chat_id: &str, session_id: &str) -> Result<(), String> {
        if chat_id.is_empty() {
            return Err("chatSessionId is required.".into());
        }
        if self.owned.get(chat_id).is_some_and(|owned| owned.contains(session_id)) {
            Ok(())
        } else {
            Err(format!("Session \"{session_id}\" was not opened by the current AI scope."))
        }
    }

    pub(super) fn is_external_owned(&self, session_id: &str) -> bool {
        self.owned.iter().any(|(chat, owned)| {
            super::external_scope::is_external_chat(chat) && owned.contains(session_id)
        })
    }

    pub(crate) fn forget_session(&mut self, session_id: &str) {
        self.activity.remove(session_id);
        self.owned.retain(|_, owned| {
            owned.remove(session_id);
            !owned.is_empty()
        });
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ReconnectIncident {
    started_at: Instant,
    attempts: u8,
    next_at: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReconnectGate {
    Proceed,
    Wait { retry_after_ms: u64 },
    Denied,
}

/// One incident per terminal session, shared by reconnect and recovery.
#[derive(Clone, Debug, Default)]
pub(crate) struct ReconnectBudget {
    incidents: HashMap<String, ReconnectIncident>,
}

impl ReconnectBudget {
    pub(crate) fn clear(&mut self, session_id: &str) {
        self.incidents.remove(session_id);
    }

    pub(super) fn gate(&self, session_id: &str, now: Instant) -> ReconnectGate {
        let Some(incident) = self.incidents.get(session_id) else {
            return ReconnectGate::Proceed;
        };
        if incident.attempts >= 3 || now.saturating_duration_since(incident.started_at) >= Duration::from_secs(120) {
            return ReconnectGate::Denied;
        }
        if now < incident.next_at {
            let retry_after_ms = incident.next_at.saturating_duration_since(now).as_millis() as u64;
            return ReconnectGate::Wait { retry_after_ms };
        }
        ReconnectGate::Proceed
    }

    pub(super) fn reserve(&mut self, session_id: &str, now: Instant) -> Option<ReconnectIncident> {
        let previous = self.incidents.get(session_id).copied();
        let incident = ReconnectIncident {
            started_at: previous.map(|item| item.started_at).unwrap_or(now),
            attempts: previous.map(|item| item.attempts).unwrap_or(0) + 1,
            next_at: now + if previous.is_some() { Duration::from_secs(5) } else { Duration::from_secs(2) },
        };
        self.incidents.insert(session_id.to_string(), incident);
        previous
    }

    pub(super) fn restore(&mut self, session_id: &str, previous: Option<ReconnectIncident>) {
        match previous {
            Some(incident) => {
                self.incidents.insert(session_id.to_string(), incident);
            }
            None => {
                self.incidents.remove(session_id);
            }
        }
    }
}

pub(super) fn reconnect_denied() -> Value {
    json!({
        "ok": false,
        "code": "RECONNECT_LIMIT",
        "error": "Recovery budget exhausted. Inspect the session or request user assistance; do not open repeated replacement tabs.",
    })
}

pub(super) fn reconnect_backoff(retry_after_ms: u64) -> Value {
    json!({
        "ok": false,
        "code": "RECONNECT_BACKOFF",
        "retryAfterMs": retry_after_ms,
        "error": "Wait before retrying this session.",
    })
}

pub(super) fn recover_result(session_id: &str, poll: RecoverPoll) -> Value {
    match poll {
        RecoverPoll::Ready => json!({
            "ok": true,
            "sessionId": session_id,
            "ready": true,
            "pending": false,
            "shellReady": null,
            "nextAction": "inspect_shell",
        }),
        RecoverPoll::Wait => json!({
            "ok": true,
            "sessionId": session_id,
            "ready": false,
            "pending": true,
            "shellReady": null,
            "nextAction": "inspect_shell",
        }),
    }
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
