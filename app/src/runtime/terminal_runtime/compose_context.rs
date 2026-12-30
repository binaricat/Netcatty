mod listings;
use netcatty_terminal::{
    autocomplete::{clamp_path_listing_limit, PathEntryKind, PathListingRequest},
    compose_context::{valid_posix_path, ComposeContext, DirectoryReadError},
    ComposeDirectoryEntry,
};
use netcatty_transport::{
    local_pty::{probe_git_snapshot, probe_local_cwd, LocalPtyTransport},
    scp_protocol::shell_quote_posix,
    sftp::RusshSftpSession,
    ssh::{bounded_exec::BoundedExecOptions, SshClientConnection},
    SftpEntryKind, SftpSession,
};
use parking_lot::RwLock;
#[cfg(test)]
use std::path::Path;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use std::time::Duration;
use tokio::runtime::Handle;

#[derive(Default)]
pub(super) struct SessionContextSource {
    pub(super) session_id:String,
    pub(super) listings: std::sync::OnceLock<Arc<listings::Listings>>,
    pub(super) local: RwLock<Option<Arc<LocalPtyTransport>>>,
    pub(super) ssh: RwLock<Option<Arc<SshClientConnection>>>,
    pub(super) revision: AtomicU64,
}

impl SessionContextSource {
    pub(super) fn invalidate_input(&self) {
        self.revision.fetch_add(1, Ordering::AcqRel);
    }
    pub(super) fn can_write(&self, revision: u64) -> bool {
        self.revision.load(Ordering::Acquire) == revision && self.shell_foreground()
    }
    pub(super) fn shell_foreground(&self) -> bool {
        if let Some(local) = self.local.read().as_ref() {
            return local.shell_foreground();
        }
        self.ssh.read().is_some()
    }
    pub(super) async fn matches_directory(&self, cwd: &str) -> bool {
        if !valid_posix_path(cwd) {
            return false;
        }
        let local = self.local.read().clone();
        if let Some(pty) = local {
            if let Some(pid) = pty.pid() {
                return probe_local_cwd(pid).await.as_deref() == Some(cwd);
            }
            return false;
        }
        let ssh = self.ssh.read().clone();
        if let Some(ssh) = ssh {
            return ssh.terminal_cwd_for_session(&self.session_id).await.as_deref() == Some(cwd);
        }
        false
    }
    pub(super) fn completion_paths(
        &self,
        rt: &Handle,
        request: PathListingRequest,
    ) -> Option<async_channel::Receiver<Vec<(String, PathEntryKind)>>> {
        let local = self.local.read().clone();
        let ssh = self.ssh.read().clone().filter(|ssh| ssh.allows_directory_probe());
        let owner: Arc<dyn Send + Sync> = match (&local, &ssh) {
            (Some(pty), _) => pty.clone(),
            (_, Some(connection)) => connection.clone(),
            _ => return None,
        };
        let owner = Arc::downgrade(&owner);
        let listings = self.listings.get_or_init(Default::default).clone();
        let (tx, rx) = async_channel::bounded(1);
        let session_id = self.session_id.clone();
        rt.spawn(async move {
            let rows = if let Some(pty) = local {
                // Resolve relative input from the live PTY before sharing a
                // listing. Neither prompt output nor a stale cwd is trusted.
                let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
                #[cfg(windows)]
                let resolve = windows_completion_directory(&pty, &session_id, &request.directory);
                #[cfg(not(windows))]
                let resolve = local_completion_directory(&pty, &request.directory);
                let Ok(Some(path)) = tokio::time::timeout_at(deadline, resolve).await else {
                    let _ = tx.send(Vec::new()).await;
                    return;
                };
                let query = PathListingRequest { directory: path, ..request };
                listings.read(owner, query, move |query| Box::pin(async move {
                    let read = local_path_entries(&query.directory, &query);
                    tokio::time::timeout_at(deadline, read).await.ok().flatten()
                })).await
            } else {
                listings.read(owner, request, move |query| Box::pin(async move {
                    ssh_completion_paths(ssh.as_deref()?, &session_id, query).await
                })).await
            };
            let _ = tx.send(rows).await;
        });
        Some(rx)
    }
    pub(super) fn read_local_worktree<T, F, Fut>(&self, rt: &Handle, cwd: String, root: String, read: F)
        -> Option<async_channel::Receiver<Option<T>>>
    where
        T: Send + 'static,
        F: FnOnce(String, String) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = Option<T>> + Send,
    {
        let pid = self.local.read().as_ref()?.pid()?;
        let (tx, rx) = async_channel::bounded(1);
        rt.spawn(async move {
            let result = if probe_local_cwd(pid).await.as_ref() == Some(&cwd) {
                read(cwd, root).await
            } else { None };
            let _ = tx.send(result).await;
        });
        Some(rx)
    }

    pub(super) fn request(
        self: &Arc<Self>,
        rt: &Handle,
        cwd: Option<String>,
        directories: bool,
    ) -> Option<async_channel::Receiver<ComposeContext>> {
        let local = self.local.read().clone();
        let ssh = self.ssh.read().clone();
        if local.is_none() && ssh.is_none() {
            return None;
        }
        let (tx, rx) = async_channel::bounded(1);
        let session_id=self.session_id.clone();
        let source = Arc::downgrade(self);
        let revision = self.revision.load(Ordering::Acquire);
        let mut snapshot = local.as_ref().and_then(|pty| pty.win32_cwd(&session_id));
        rt.spawn(async move {
            let mut result = ComposeContext::default();
            if let Some(pty) = local {
                if cfg!(windows) {
                    // The first prompt and the prompt following Set-Location can trail the request.
                    for _ in 0..40 {
                        if snapshot.is_some() || tx.is_closed() || !pty.has_directory_source() {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        snapshot = pty.win32_cwd(&session_id);
                    }
                    if let Some(snapshot) = snapshot {
                        let path = snapshot.cwd().to_owned();
                        result = win32_listing(&path, directories, move || {
                            source.upgrade().is_some_and(|s| {
                                s.revision.load(Ordering::Acquire) == revision
                                    && s.local.read().as_ref().is_some_and(|live| {
                                        live.win32_cwd_is_current(&session_id, &snapshot)
                                    })
                            })
                        }).await;
                    }
                } else if let Some(pid) = pty.pid() {
                    if let Some(path) = probe_local_cwd(pid).await.filter(|s| valid_posix_path(s)) {
                        result.home = dirs::home_dir().and_then(|p| p.to_str().map(str::to_owned));
                        let (git, entries) = tokio::join!(probe_git_snapshot(&path, false), async {
                            if directories {
                                Some(local_dirs(&path).await)
                            } else {
                                None
                            }
                        });
                        if let Some(listing) = entries { result.set_listing(listing); }
                        result.worktree = git.worktree_root;
                        result.branch = git.git_branch;
                        result.detached=git.git_detached;
                        result.cwd = Some(path);
                    }
                }
            } else if let Some(ssh) = ssh {
                let Some(path) = ssh
                    .terminal_cwd_for_session(&session_id)
                    .await
                    .or(cwd.filter(|s| valid_posix_path(s)))
                else {
                    let _ = tx.send(result).await;
                    return;
                };
                if directories {
                    match RusshSftpSession::open(ssh, Default::default()).await {
                        Ok(sftp) => {
                            result.home = sftp.realpath(".").await.ok();
                            let listing = sftp.list(&path).await.map(|rows| rows.into_iter()
                                .filter(|e| e.kind == SftpEntryKind::Directory || e.link_target == Some(SftpEntryKind::Directory))
                                .filter_map(|e| entry(&path, e.name))
                                .collect());
                            result.set_listing(listing.map_err(directory_read_error));
                            let _ = sftp.close().await;
                        }
                        Err(error) => result.directory_error = Some(directory_read_error(error)),
                    }
                }
                result.cwd = Some(path);
            }
            let _ = tx.send(result).await;
        });
        Some(rx)
    }
}

#[cfg(windows)]
async fn windows_completion_directory(pty: &LocalPtyTransport, session: &str, directory: &str) -> Option<String> {
    if directory.starts_with(['/', '\\', '~']) || directory.contains(':') || directory.chars().any(char::is_control) {
        return None;
    }
    let base = pty.completion_cwd(session).await?;
    let path = std::path::Path::new(&base).join(directory);
    path.to_str().map(str::to_owned)
}

#[cfg(not(windows))]
async fn local_completion_directory(pty: &LocalPtyTransport, directory: &str) -> Option<String> {
    if directory.starts_with('/') {
        Some(directory.to_owned())
    } else if directory == "~" || directory.starts_with("~/") {
        let home = dirs::home_dir()?;
        join_shell_path(home.to_str()?, directory.strip_prefix("~/").unwrap_or_default())
    } else {
        let cwd = probe_local_cwd(pty.pid()?).await?;
        join_shell_path(&cwd, directory)
    }
}

/// Electron local:listdir uses directory entries, following a symlink only to
/// decide whether a folders-only query can include it. A link retains its own
/// kind so completion won't append a slash or expand it as a directory.
async fn local_path_entries(
    path: &str,
    request: &PathListingRequest,
) -> Option<Vec<(String, PathEntryKind)>> {
    let mut reader = tokio::fs::read_dir(path).await.ok()?;
    let prefix = request.prefix.to_lowercase();
    let limit = clamp_path_listing_limit(request.limit);
    let mut rows = Vec::new();
    while let Some(entry) = reader.next_entry().await.ok()? {
        let Ok(name) = entry.file_name().into_string() else { continue };
        if name.contains(char::is_control) || !name.to_lowercase().starts_with(&prefix) {
            continue;
        }
        let Ok(ty) = entry.file_type().await else { continue };
        let kind = if ty.is_dir() {
            PathEntryKind::Directory
        } else if ty.is_symlink() && request.folders_only {
            if !tokio::fs::metadata(entry.path()).await.is_ok_and(|m| m.is_dir()) {
                continue;
            }
            PathEntryKind::DirectorySymlink
        } else if ty.is_symlink() {
            PathEntryKind::Symlink
        } else if !request.folders_only {
            PathEntryKind::File
        } else {
            continue;
        };
        rows.push((name, kind));
    }
    // Node readdir returns names in lexical order before the result limit.
    rows.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    rows.truncate(limit);
    sort_path_entries(&mut rows);
    Some(rows)
}

async fn ssh_completion_paths(
    ssh: &SshClientConnection,
    session_id: &str,
    request: PathListingRequest,
) -> Option<Vec<(String, PathEntryKind)>> {
    let PathListingRequest { directory, cwd, prefix, folders_only, limit } = request;
    let path = if directory == "~" || directory == "~/" {
        r#""$HOME""#.to_owned()
    } else if let Some(relative) = directory.strip_prefix("~/") {
        format!(r#""$HOME"/{}"#, shell_quote_posix(relative).ok()?)
    } else if directory.starts_with('/') {
        shell_quote_posix(&directory).ok()?
    } else {
        let cwd = tokio::time::timeout(
            Duration::from_secs(3),
            ssh.terminal_cwd_for_session(session_id),
        )
        .await
        .ok()
        .flatten()
        .or_else(|| cwd.filter(|path| valid_posix_path(path)))?;
        shell_quote_posix(&join_shell_path(&cwd, &directory)?).ok()?
    };
    let limit = clamp_path_listing_limit(limit);
    let prefix = if prefix.is_empty() {
        "''".to_owned()
    } else {
        shell_quote_posix(&prefix.to_lowercase()).ok()?
    };
    // Preserve literal names and filter on the server before applying the listing limit.
    let command = format!(
        r#"find -H {path} -mindepth 1 -maxdepth 1 -exec sh -c '
            prefix="$1"
            folders_only="$2"
            limit="$3"
            shift 3
            count=0
            for path do
                name=${{path##*/}}
                case "$name" in
                    *[[:cntrl:]]*) continue ;;
                esac
                if [ -n "$prefix" ]; then
                    lower_name=$(printf "%s" "$name" | tr "[:upper:]" "[:lower:]")
                    case "$lower_name" in "$prefix"*) ;; *) continue ;; esac
                fi
                if [ -d "$path" ]; then
                    if [ -L "$path" ]; then kind=directory-symlink; else kind=directory; fi
                elif [ "$folders_only" -eq 1 ]; then
                    continue
                elif [ -L "$path" ]; then
                    kind=symlink
                else
                    kind=file
                fi
                printf "%s\0%s\0" "$name" "$kind"
                count=$((count + 1))
                if [ "$count" -ge "$limit" ]; then break; fi
            done
        ' sh {prefix} {folders_only} {limit} {{}} +"#,
        folders_only = u8::from(folders_only),
    );
    let output = ssh
        .exec_bounded(
            &command,
            BoundedExecOptions {
                opening_timeout: Duration::from_secs(3),
                run_timeout: Duration::from_secs(3),
                max_output_bytes: 1024 * 1024,
                invalidate_on_open_timeout: false,
                invalidate_transport_on_abort: false,
                require_exit_status: true,
                ..Default::default()
            },
        )
        .await
        .ok()?;
    if output.exit_code != Some(0) || output.exit_signal.is_some() {
        return None;
    }
    let mut fields = output.stdout.split_terminator('\0');
    let mut rows = Vec::new();
    while let Some(name) = fields.next() {
        let kind = match fields.next()? {
            "directory" => PathEntryKind::Directory,
            "directory-symlink" => PathEntryKind::DirectorySymlink,
            "symlink" => PathEntryKind::Symlink,
            "file" => PathEntryKind::File,
            _ => return None,
        };
        if name.is_empty() || name.contains('/') || name.contains(char::is_control) {
            return None;
        }
        rows.push((name.to_owned(), kind));
        if rows.len() == limit {
            break;
        }
    }
    sort_path_entries(&mut rows);
    Some(rows)
}

fn sort_path_entries(rows: &mut [(String, PathEntryKind)]) {
    let rank = |kind| -> u8 {
        match kind {
            PathEntryKind::Directory => 0,
            PathEntryKind::DirectorySymlink | PathEntryKind::Symlink => 1,
            PathEntryKind::File => 2,
        }
    };
    rows.sort_by(|(a, ka), (b, kb)| {
        rank(*ka).cmp(&rank(*kb)).then_with(|| netcatty_domain::collation::compare_base(a, b))
    });
}

/// Keep the terminal's POSIX namespace on every client OS, including literal backslashes.
fn join_shell_path(base: &str, path: &str) -> Option<String> {
    if path.starts_with('/') { return Some(path.to_owned()); }
    if !valid_posix_path(base) { return None; }
    if path.is_empty() { return Some(base.to_owned()); }
    Some(format!("{}/{}", base.trim_end_matches('/'), path))
}

fn entry(cwd: &str, name: String) -> Option<ComposeDirectoryEntry> {
    if name == "."
        || name == ".."
        || name.contains('/')
        || name.is_empty()
    {
        return None;
    }
    Some(ComposeDirectoryEntry {
        path: join_shell_path(cwd, &name)?,
        hidden: name.starts_with('.'),
        name,
    })
}
fn directory_read_error(error: netcatty_transport::TransportError) -> DirectoryReadError {
    match error {
        netcatty_transport::TransportError::PermissionDenied(_) => DirectoryReadError::Denied,
        _ => DirectoryReadError::Failed,
    }
}

pub(super) fn powershell_directory(target: &str) -> bytes::Bytes {
    use base64::{engine::general_purpose::STANDARD, Engine};
    // Keep arbitrary file names out of PowerShell's parser, including smart quotes.
    let encoded = STANDARD.encode(target.as_bytes());
    format!("Set-Location -LiteralPath ([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{encoded}')))\r").into()
}

async fn win32_listing(path: &str, directories: bool, current: impl Fn() -> bool + Send + Sync + 'static) -> ComposeContext {
    let mut result = ComposeContext::default();
    if !current() { return result; }
    result.win32_current = Some(Arc::new(current));
    result.cwd = Some(path.to_owned());
    if directories {
        result.set_listing(read_dirs(path, true).await);
    }
    result.checked()
}

async fn local_dirs(path: &str) -> Result<Vec<ComposeDirectoryEntry>, DirectoryReadError> {
    read_dirs(path, false).await
}

async fn read_dirs(path: &str, win32: bool) -> Result<Vec<ComposeDirectoryEntry>, DirectoryReadError> {
    let classify = |error: std::io::Error| {
        if error.kind() == std::io::ErrorKind::PermissionDenied { DirectoryReadError::Denied } else { DirectoryReadError::Failed }
    };
    let mut dirs = tokio::fs::read_dir(path).await.map_err(classify)?;
    let mut rows = Vec::new();
    while let Some(d) = dirs.next_entry().await.map_err(classify)? {
        if win32 {
            let Ok(name) = d.file_name().into_string() else { continue };
            if !name.ends_with(['.', ' ']) && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
                && !name.chars().any(char::is_control) && d.file_type().await.is_ok_and(|t| t.is_dir()) {
                rows.push(ComposeDirectoryEntry {
                    path: format!("{}\\{name}", path.trim_end_matches('\\')),
                    hidden: name.starts_with('.'), name,
                });
            }
            continue;
        }
        if !tokio::fs::metadata(d.path())
            .await
            .is_ok_and(|m| m.is_dir())
        {
            continue;
        }
        if let Some(row) = d
            .file_name()
            .into_string()
            .ok()
            .and_then(|n| entry(path, n))
        {
            rows.push(row)
        }
    }
    rows.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then(a.name.cmp(&b.name))
    });
    Ok(rows)
}

#[cfg(test)]
mod win32_tests {
    use super::*;
    use netcatty_transport::{LocalPtyConfig, TerminalTransport};

    // These headless adapters have no terminal engine to answer ConPTY's
    // inherited-cursor handshake. Do not inject anything until it asks.
    #[cfg(windows)]
    fn answer_cursor_queries(pty: &Arc<LocalPtyTransport>) {
        let events = pty.events();
        let weak = Arc::downgrade(pty);
        tokio::spawn(async move {
            let mut pending = Vec::new();
            while let Ok(event) = events.recv().await {
                if let netcatty_transport::TransportEvent::Output(bytes) = event {
                    pending.extend_from_slice(&bytes);
                    if pending.windows(4).any(|w| w == b"\x1b[6n") {
                        let Some(pty) = weak.upgrade() else { break };
                        if pty.write("\x1b[1;1R".into()).await.is_err() { break; }
                        pending.clear();
                    }
                    pending.drain(..pending.len().saturating_sub(3));
                }
            }
        });
    }

    #[cfg(windows)]
    async fn relative_names(source: &SessionContextSource, directory: &str) -> Vec<String> {
        let request = PathListingRequest {
            directory: directory.into(), cwd: Some(r"Z:\untrusted".into()), prefix: String::new(),
            folders_only: true, limit: 20,
        };
        source.completion_paths(&Handle::current(), request).unwrap().recv().await.unwrap()
            .into_iter().map(|(name, _)| name).collect()
    }

    #[test]
    fn win32_cwd_literal_path_command() {
        assert_eq!(&powershell_directory(r"C:\Lab\Child A")[..],
            b"Set-Location -LiteralPath ([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('QzpcTGFiXENoaWxkIEE=')))\r");
    }

    #[tokio::test]
    async fn win32_cwd_listing_rechecks_before_read_and_adoption() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_str().unwrap();
        std::fs::create_dir(temp.path().join("Lab 子")).unwrap();
        std::fs::write(temp.path().join("file"), b"x").unwrap();
        #[cfg(unix)]
        for name in ["bad:", "bad.", "bad ", "a\\b", "bad\n"] {
            std::fs::create_dir(temp.path().join(name)).unwrap();
        }
        let calls = AtomicU64::new(0);
        let reply = win32_listing(root, true, move || calls.fetch_add(1, Ordering::Relaxed) < 2).await;
        let rows = reply.directories.as_ref().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].path, format!("{root}\\Lab 子"));
        assert!(reply.worktree.is_none() && reply.branch.is_none());
        assert!(reply.checked().directories.is_none());
        let missing = temp.path().join("missing");
        let refused = win32_listing(missing.to_str().unwrap(), true, || false).await;
        assert!(refused.cwd.is_none() && refused.directory_error.is_none());
        let calls = AtomicU64::new(0);
        assert!(win32_listing(root, true, move || calls.fetch_add(1, Ordering::Relaxed) == 0).await.cwd.is_none());
    }

    #[tokio::test]
    async fn win32_cwd_request_ignores_unconfirmed_hint() {
        let temp = tempfile::tempdir().unwrap();
        let source = Arc::new(SessionContextSource { session_id: "lab".into(), ..Default::default() });
        let pty = Arc::new(LocalPtyTransport::spawn_local_session(LocalPtyConfig {
            session_id: "lab".into(),
            #[cfg(windows)]
            program: Some(std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
                .join(r"System32\cmd.exe").display().to_string()),
            #[cfg(windows)]
            args: vec!["/D".into()], // Skip machine and user AutoRun commands.
            #[cfg(not(windows))]
            program: Some("/bin/sh".into()),
            cwd: Some(temp.path().to_str().unwrap().into()),
            ..Default::default()
        }).unwrap());
        assert!(pty.win32_cwd("lab").is_none());
        *source.local.write() = Some(pty.clone());
        let reply = source.request(&Handle::current(), Some(r"C:\unconfirmed".into()), true).unwrap().recv().await.unwrap();
        assert!(reply.win32_current.is_none());
        assert_ne!(reply.cwd.as_deref(), Some(r"C:\unconfirmed"));
        if cfg!(windows) { assert!(reply.cwd.is_none() && reply.directories.is_none()); }
        #[cfg(windows)]
        assert!(relative_names(&source, ".").await.is_empty());
        pty.close().await.unwrap();
    }

    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn win32_cwd_git_bash_tracks_cd_without_using_prompt_text() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(temp.path().join("Lab 子/next")).unwrap();
        let adapter = super::super::LiveTerminalAdapter::new_with_hooks(Handle::current(), "lab".into(), None);
        let source = &adapter.compose_source;
        let pty = Arc::new(LocalPtyTransport::spawn_local_session(LocalPtyConfig {
            session_id: "lab".into(),
            program: Some(std::path::PathBuf::from(std::env::var_os("ProgramFiles").unwrap())
                .join(r"Git\bin\bash.exe").display().to_string()),
            args: vec!["--noprofile".into(), "--norc".into(), "-i".into()],
            env: [("HOME".into(), temp.path().display().to_string()), ("INPUTRC".into(), "/dev/null".into()),
                ("HISTFILE".into(), "/dev/null".into()), ("LC_ALL".into(), "C.UTF-8".into())].into_iter().collect(),
            cwd: Some(temp.path().to_owned()), ..Default::default()
        }).unwrap());
        *source.local.write() = Some(pty.clone());
        adapter.attach_transport(pty.clone());
        answer_cursor_queries(&pty);
        for expected in ["Lab 子", "next"] {
            if expected == "next" {
                pty.write("cd 'Lab 子'; printf '\\033]7;file:///Z:/wrong\\007'\r".into()).await.unwrap();
            }
            tokio::time::timeout(Duration::from_secs(12), async {
                while relative_names(source, ".").await != [expected] {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }).await.expect(expected);
        }
        pty.close().await.unwrap();
        assert!(relative_names(source, ".").await.is_empty());
    }

    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    #[ignore = "requires Windows ConPTY and Windows PowerShell"]
    async fn win32_cwd_native_prompt_request() {
        use netcatty_terminal::TerminalByteSink;
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir(temp.path().join("Lab 子")).unwrap();
        std::fs::create_dir(temp.path().join("Lab 子").join("next")).unwrap();
        let adapter = super::super::LiveTerminalAdapter::new_with_hooks(Handle::current(), "lab".into(), None);
        let source = &adapter.compose_source;
        let pty = Arc::new(LocalPtyTransport::spawn_local_session(LocalPtyConfig {
            session_id: "lab".into(),
            program: Some(std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
                .join(r"System32\WindowsPowerShell\v1.0\powershell.exe").display().to_string()),
            args: vec!["-NoProfile".into()],
            env: ["HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "TMP", "TEMP", "XDG_CONFIG_HOME"]
                .into_iter().map(|key| (key.into(), temp.path().display().to_string())).collect(),
            cwd: Some(temp.path().to_owned()), ..Default::default()
        }).unwrap());
        *source.local.write() = Some(pty.clone());
        adapter.attach_transport(pty.clone());
        answer_cursor_queries(&pty);
        tokio::time::timeout(Duration::from_secs(15), async {
            while pty.win32_cwd("lab").is_none() {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        }).await.unwrap();
        assert!(pty.win32_cwd("other").is_none());
        assert_eq!(std::path::Path::new(pty.win32_cwd("lab").unwrap().cwd()), temp.path());
        assert!(relative_names(source, ".").await.contains(&"Lab 子".to_string()));
        assert_eq!(relative_names(source, "Lab 子/").await, ["next"]);
        for path in [r"\\host\share", "//host/share", "C:other", "/c/other"] {
            assert!(relative_names(source, path).await.is_empty());
        }
        let reply = source.request(&Handle::current(), None, true).unwrap().recv().await.unwrap();
        assert!(reply.worktree.is_none() && reply.branch.is_none());
        let child = reply.directories.as_ref().unwrap().iter().find(|row| row.name == "Lab 子").unwrap().path.clone();
        let receipt = adapter.change_powershell_directory(child.clone(), reply.win32_current.clone().unwrap()).unwrap();
        assert!(receipt.recv().await.unwrap());
        assert!(reply.checked().directories.is_none());
        let next = adapter.request_compose_context(None, true).unwrap().recv().await.unwrap();
        assert_eq!(next.cwd, Some(child));
        assert!(next.directories.unwrap().iter().any(|row| row.name == "next"));
        pty.write("cd ./n".into()).await.unwrap();
        assert_eq!(relative_names(source, ".").await, ["next"]);
        pty.close().await.unwrap();
        assert!(pty.win32_cwd("lab").is_none());
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::super::LiveTerminalAdapter;
    use super::*;
    use netcatty_terminal::{
        compose_context::{change_directory, delete_draft, scope_draft, switch_branch},
        TerminalByteSink, TerminalEngine,
    };
    use netcatty_transport::{LocalPtyConfig, TerminalTransport, TransportEvent};
    use std::{fs, process::Command, time::Duration};

    struct TestDir(std::path::PathBuf);
    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[tokio::test]
    async fn local_completion_includes_dotfiles_and_uses_base_collation() {
        let root = tempfile::tempdir().unwrap();
        for name in [".config", "dir"] {
            fs::create_dir(root.path().join(name)).unwrap();
        }
        for name in [".env", "éclair", "file10", "file2", "zebra"] {
            fs::write(root.path().join(name), b"").unwrap();
        }
        let path = root.path().to_str().unwrap();
        let request = PathListingRequest {
            directory: path.into(), cwd: None, prefix: String::new(), folders_only: false, limit: 100,
        };
        let rows = local_path_entries(path, &request).await.unwrap();
        // APFS may expose decomposed filenames.
        assert_eq!(rows[0].0, ".config");
        assert_eq!(rows[1].0, "dir");
        assert_eq!(rows[2].0, ".env");
        assert!(rows[3].0.ends_with("clair"));
        assert_eq!(rows[4..].iter().map(|r| r.0.as_str()).collect::<Vec<_>>(),
            ["file10", "file2", "zebra"]);
    }

    #[tokio::test]
    async fn local_completion_preserves_links_and_filters_before_limiting() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        fs::create_dir(dir.join("kit-dir")).unwrap();
        fs::write(dir.join("kit-a"), b"").unwrap();
        fs::write(dir.join("abc"), b"").unwrap();
        symlink("kit-dir", dir.join("kit-b")).unwrap();
        symlink("kit-a", dir.join("kit-c")).unwrap();
        symlink("missing", dir.join("kit-d")).unwrap();
        let path = dir.to_str().unwrap();
        let mut request = PathListingRequest {
            directory: path.into(), cwd: None, prefix: "KIT".into(), folders_only: true, limit: 2,
        };
        let rows = local_path_entries(path, &request).await.unwrap();
        assert!(rows == [("kit-dir".into(), PathEntryKind::Directory),
                         ("kit-b".into(), PathEntryKind::DirectorySymlink)]);
        request.folders_only = false;
        request.limit = 5;
        let rows = local_path_entries(path, &request).await.unwrap();
        assert!(rows == [("kit-dir".into(), PathEntryKind::Directory),
                         ("kit-b".into(), PathEntryKind::Symlink),
                         ("kit-c".into(), PathEntryKind::Symlink),
                         ("kit-d".into(), PathEntryKind::Symlink),
                         ("kit-a".into(), PathEntryKind::File)]);
    }

    #[tokio::test]
    async fn directory_read_distinguishes_permission_missing_and_empty() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("folder");
        let path = folder.to_str().unwrap();
        assert_eq!(local_dirs(path).await.unwrap_err(), DirectoryReadError::Failed);
        fs::create_dir(&folder).unwrap();
        assert!(local_dirs(path).await.unwrap().is_empty());

        fs::set_permissions(&folder, fs::Permissions::from_mode(0o111)).unwrap();
        let can_bypass_permissions = fs::read_dir(&folder).is_ok();
        let result = local_dirs(path).await;
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
        if !can_bypass_permissions {
            assert_eq!(result.unwrap_err(), DirectoryReadError::Denied);
        }
        fs::create_dir(folder.join("actual child")).unwrap();
        assert_eq!(local_dirs(path).await.unwrap()[0].name, "actual child");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn compose_reads_and_changes_the_live_pty_directory_and_worktree() {
        let temp = TestDir(
            std::env::temp_dir().join(format!("netcatty-compose-{}", uuid::Uuid::new_v4())),
        );
        fs::create_dir(&temp.0).unwrap();
        let root = temp.0.canonicalize().unwrap();
        let root = root.to_str().unwrap();
        let repo = |args: &[&str]| {
            assert!(
                Command::new("git")
                    .arg("-C")
                    .arg(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "{args:?}"
            )
        };
        repo(&["init", "-b", "main"]);
        repo(&["config", "user.email", "fixture@example.invalid"]);
        repo(&["config", "user.name", "Fixture"]);
        fs::write(Path::new(root).join("tracked"), "first\nsecond\n").unwrap();
        repo(&["add", "tracked"]);
        repo(&["commit", "-qm", "fixture"]);
        repo(&["branch", "other"]);
        repo(&["branch", "obsolete"]);
        fs::write(Path::new(root).join("tracked"), "new\nsecond\nthird\n").unwrap();
        fs::write(
            Path::new(root).join("untracked\nfile"),
            "ignored in line totals\n",
        )
        .unwrap();
        let child = Path::new(root).join("child's dir");
        fs::create_dir(&child).unwrap();
        fs::create_dir(Path::new(root).join(".hidden")).unwrap();
        std::os::unix::fs::symlink(&child, Path::new(root).join("linked")).unwrap();

        let pty = Arc::new(
            LocalPtyTransport::spawn(LocalPtyConfig {
                session_id: "compose-integration".into(),
                program: Some("/bin/sh".into()),
                env: vec![("PS1".into(), "fixture$ ".into())],
                cwd: Some(root.into()),
                ..Default::default()
            })
            .unwrap(),
        );
        let adapter = LiveTerminalAdapter::new(Handle::current());
        *adapter.compose_source.local.write() = Some(pty.clone());
        adapter.attach_transport(pty.clone());
        let engine = Arc::new(TerminalEngine::new(160, 32, 512));
        let pump_engine = engine.clone();
        let events = pty.events();
        let pump = tokio::spawn(async move {
            while let Ok(evt) = events.recv().await {
                if let TransportEvent::Output(bytes) = evt {
                    pump_engine.feed_bytes(&bytes);
                }
            }
        });
        let wait_for = |check: Box<dyn Fn() -> bool>| async move {
            tokio::time::timeout(Duration::from_secs(5), async {
                while !check() {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            })
            .await
            .expect("shell reached expected state");
        };
        wait_for(Box::new(|| {
            engine.idle_prompt_visible() && adapter.shell_foreground()
        }))
        .await;
        let list_here = |prefix: &str| {
            adapter.compose_source.completion_paths(&Handle::current(), PathListingRequest {
                directory: ".".into(), cwd: Some("/stale".into()), prefix: prefix.into(),
                folders_only: false, limit: 100,
            }).unwrap()
        };
        let read = |dirs| adapter.request_compose_context(None, dirs).unwrap();
        let context = read(true).recv().await.unwrap();
        assert_eq!(context.cwd.as_deref(), Some(root));
        assert_eq!(context.branch.as_deref(), Some("main"));
        assert_eq!(context.worktree.as_deref(), Some(root));
        assert_eq!(adapter.request_git_changes(root.into(), root.into()).unwrap().recv().await.unwrap(), Some((3, 2, 1)));
        let rows = context.directories.unwrap();
        assert!(rows.iter().any(|r| r.name == "linked"));
        assert!(rows.iter().any(|r| r.name == ".hidden" && r.hidden));
        assert!(rows.iter().all(|r| r.name != "tracked"));
        let send = |cwd: &str, cmd: String| {
            adapter
                .send_context_command(cwd.to_owned(), format!("{cmd}\r").into())
                .unwrap()
        };
        assert!(!send("/stale", String::from("exit")).recv().await.unwrap());
        assert!(send(root, switch_branch(root, "other").unwrap())
            .recv()
            .await
            .unwrap());
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if read(false).recv().await.unwrap().branch.as_deref() == Some("other") {
                    break;
                }
            }
        })
        .await
        .unwrap();
        // Git can publish its updated ref before returning the terminal to the shell.
        wait_for(Box::new(|| engine.idle_prompt_visible() && adapter.shell_foreground())).await;
        let draft = delete_draft("obsolete").unwrap();
        let branches = || adapter.request_git_branches(root.into(), root.into()).unwrap();
        assert!(branches().recv().await.unwrap().unwrap().contains(&"obsolete".into()));
        assert!(send(root, scope_draft(root, &draft).unwrap())
            .recv()
            .await
            .unwrap());
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if !branches().recv().await.unwrap().unwrap()
                    .contains(&"obsolete".into())
                {
                    break;
                }
            }
        })
        .await
        .unwrap();
        wait_for(Box::new(|| engine.idle_prompt_visible() && adapter.shell_foreground())).await;
        let entries = list_here("").recv().await.unwrap();
        assert!(entries.iter().any(|(name, _)| name == ".hidden"));
        assert!(list_here(".hi").recv().await.unwrap() == [(".hidden".into(), PathEntryKind::Directory)]);
        assert!(
            send(root, change_directory(child.to_str().unwrap()).unwrap())
                .recv()
                .await
                .unwrap()
        );
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if read(false).recv().await.unwrap().cwd.as_deref() == child.to_str() {
                    break;
                }
            }
        })
        .await
        .unwrap();
        assert!(list_here("").recv().await.unwrap().is_empty());
        adapter.send_bytes("sleep 1\r".into());
        wait_for(Box::new(|| !adapter.shell_foreground())).await;
        assert!(adapter
            .send_context_command(child.to_string_lossy().into_owned(), "exit\r".into())
            .is_none());
        adapter.close();
        pump.abort();
    }
}
