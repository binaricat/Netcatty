use super::*;

/// Build the command and arguments for spawning Eternal Terminal (`et`) over a local PTY.
pub fn build_et_command(config: &EtConfig) -> (String, Vec<String>) {
    let bin = config
        .et_binary
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "et".to_string());

    let mut args = Vec::new();
    if let Some(ssh_port) = config.ssh_port {
        args.push("--ssh-option".into());
        args.push(format!("Port={ssh_port}"));
    }
    let verify_host_keys = config
        .ssh
        .as_ref()
        .map(|s| s.host_key_policy != crate::types::HostKeyPolicy::AcceptAll)
        .unwrap_or(true);
    let hk_opts = crate::ssh::external_host_key_policy::build_external_host_key_ssh_options(
        None,
        None,
        verify_host_keys,
        crate::ssh::external_host_key_policy::ExternalSshProtocol::Et,
        crate::ssh::external_host_key_policy::ExternalSshOptionStyle::Values,
    );
    for opt in hk_opts {
        args.push("--ssh-option".into());
        args.push(opt);
    }
    args.extend(config.extra_args.iter().cloned());
    args.push(format!(
        "{}@{}:{}",
        config.username, config.hostname, config.et_port
    ));
    (bin, args)
}

pub(super) fn shell_escape_arg(s: &str) -> String {
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '~'))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// Mosh client running inside a managed `portable-pty` session.
pub struct MoshTransport {
    pub(super) inner: LocalPtyTransport,
    pub(super) companion: crate::ssh_companion::RemoteShellCompanion,
}

impl MoshTransport {
    pub async fn connect(
        config: &MoshConfig,
        connection: Arc<crate::ssh::SshClientConnection>,
        progress: &async_channel::Sender<TransportEvent>,
    ) -> Result<Self, TransportError> {
        let inner = crate::roaming::start_mosh(config, &connection, progress).await?;
        let companion = crate::ssh_companion::RemoteShellCompanion::from_connection(
            connection,
            config.ssh.as_deref().cloned(),
            None,
            tokio_util::sync::CancellationToken::new(),
        );
        Ok(Self { inner, companion })
    }
}
#[async_trait]
impl TerminalTransport for MoshTransport {
    fn session_id(&self) -> &str {
        self.inner.session_id()
    }

    fn events(&self) -> async_channel::Receiver<TransportEvent> {
        self.inner.events()
    }

    async fn write(&self, data: Bytes) -> Result<(), TransportError> {
        self.inner.write(data).await
    }

    async fn resize(&self, cols: u16, rows: u16) -> Result<(), TransportError> {
        self.inner.resize(cols, rows).await
    }

    async fn interrupt(&self) -> Result<(), TransportError> {
        self.inner.interrupt().await
    }

    async fn exec_one_shot(&self, command: &str) -> Result<ExecOutput, TransportError> {
        if self.inner.closed.load(Ordering::Acquire) {
            return Err(TransportError::Cancelled);
        }
        self.companion.exec(command).await
    }

    async fn exec_one_shot_with_options(
        &self,
        command: &str,
        options: crate::types::ExecOneShotOptions,
    ) -> Result<ExecOutput, TransportError> {
        if self.inner.closed.load(Ordering::Acquire) {
            return Err(TransportError::Cancelled);
        }
        self.companion.exec_with_options(command, options).await
    }

    async fn close(&self) -> Result<(), TransportError> {
        self.companion.cancel.cancel();
        if !self.inner.closed.load(Ordering::Relaxed) {
            // Give Mosh its native quit sequence so the server can release the UDP session.
            let _ = self.inner.write(Bytes::from_static(b"\x1e.")).await;
            let events = self.inner.events();
            let _ = tokio::time::timeout(std::time::Duration::from_millis(600), async {
                while let Ok(event) = events.recv().await {
                    if matches!(event, TransportEvent::Exited(_)) {
                        break;
                    }
                }
            })
            .await;
        }
        self.inner.close().await
    }
}

/// Eternal Terminal (`et`) client running inside a managed `portable-pty` session.
pub struct EtTransport {
    pub(super) inner: LocalPtyTransport,
    pub(super) companion: crate::ssh_companion::RemoteShellCompanion,
    pub(super) _credentials: crate::roaming::EtCredentials,
}

impl EtTransport {
    pub async fn connect(
        config: &EtConfig,
        ssh: &crate::types::SshConnectConfig,
        connection: Arc<crate::ssh::SshClientConnection>,
        progress: &async_channel::Sender<TransportEvent>,
    ) -> Result<Self, TransportError> {
        let (inner, credentials) =
            crate::roaming::start_managed_et(config, ssh, &connection, progress).await?;
        let companion = crate::ssh_companion::RemoteShellCompanion::from_connection(
            connection,
            Some(ssh.clone()),
            None,
            tokio_util::sync::CancellationToken::new(),
        );
        Ok(Self {
            inner,
            companion,
            _credentials: credentials,
        })
    }
}
#[async_trait]
impl TerminalTransport for EtTransport {
    fn session_id(&self) -> &str {
        self.inner.session_id()
    }

    fn events(&self) -> async_channel::Receiver<TransportEvent> {
        self.inner.events()
    }

    async fn write(&self, data: Bytes) -> Result<(), TransportError> {
        self.inner.write(data).await
    }

    async fn resize(&self, cols: u16, rows: u16) -> Result<(), TransportError> {
        self.inner.resize(cols, rows).await
    }

    async fn interrupt(&self) -> Result<(), TransportError> {
        self.inner.interrupt().await
    }

    async fn exec_one_shot(&self, command: &str) -> Result<ExecOutput, TransportError> {
        if self.inner.closed.load(Ordering::Acquire) {
            return Err(TransportError::Cancelled);
        }
        self.companion.exec(command).await
    }

    async fn exec_one_shot_with_options(
        &self,
        command: &str,
        options: crate::types::ExecOneShotOptions,
    ) -> Result<ExecOutput, TransportError> {
        if self.inner.closed.load(Ordering::Acquire) {
            return Err(TransportError::Cancelled);
        }
        self.companion.exec_with_options(command, options).await
    }

    async fn close(&self) -> Result<(), TransportError> {
        self.companion.cancel.cancel();
        self.inner.close().await
    }
}

// ---------------------------------------------------------------------------
// Dedicated Netcatty Temp Directory Utilities (`electron/bridges/tempDirBridge.cjs`)
// ---------------------------------------------------------------------------

pub const MANAGED_TEMP_MARKER: &str = ".netcatty-managed-temp";
pub const TOOL_OUTPUT_SIGNING_KEY_FILE: &str = ".tool-output-signing-key";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TempDirIdentity {
    pub dev: u64,
    pub ino: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TempDirInfo {
    pub path: PathBuf,
    pub is_custom: bool,
    pub default_path: PathBuf,
    pub total_size: u64,
    pub file_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TempDirClearResult {
    pub deleted_count: usize,
    pub failed_count: usize,
    pub bytes_freed: u64,
}

pub(super) fn is_preserved_temp_entry(name: &str) -> bool {
    name == MANAGED_TEMP_MARKER || name == TOOL_OUTPUT_SIGNING_KEY_FILE
}

#[derive(Default)]
pub(super) struct TempDirPreferenceState {
    pub(super) custom_temp_dir: Option<PathBuf>,
    pub(super) preference_file: Option<PathBuf>,
    pub(super) cached_temp_dir: Option<PathBuf>,
    pub(super) cached_identity: Option<TempDirIdentity>,
}

pub(super) static TEMP_DIR_STATE: Mutex<TempDirPreferenceState> = Mutex::new(TempDirPreferenceState {
    custom_temp_dir: None,
    preference_file: None,
    cached_temp_dir: None,
    cached_identity: None,
});

pub(super) const TEMP_DIR_PREF_FILE: &str = "temp-dir-pref.json";
pub(super) const CUSTOM_TEMP_SUBDIR: &str = "Netcatty";

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TempDirPreferenceJson {
    pub(super) custom_temp_dir: Option<String>,
}

pub(super) fn normalize_lexical_path(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    out.components().next_back(),
                    None | Some(Component::RootDir | Component::Prefix(_))
                ) {
                    out.pop();
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub(super) fn resolve_managed_temp_subdir(input: &Path) -> Result<PathBuf, TransportError> {
    let raw = input.to_str().ok_or_else(|| {
        TransportError::Protocol("Please enter a valid UTF-8 directory path.".to_string())
    })?;
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err(TransportError::Protocol(
            "Please enter an absolute directory path.".to_string(),
        ));
    }
    let candidate = Path::new(trimmed);
    if !candidate.is_absolute() {
        return Err(TransportError::Protocol(
            "Please enter an absolute directory path.".to_string(),
        ));
    }
    let normalized = normalize_lexical_path(candidate);
    if normalized.file_name().and_then(|n| n.to_str()) == Some(CUSTOM_TEMP_SUBDIR) {
        Ok(normalized)
    } else {
        Ok(normalized.join(CUSTOM_TEMP_SUBDIR))
    }
}

/// Validate a user-chosen temp directory root (`tempDirBridge.cjs:301-331`):
/// - Requires an absolute path without NUL bytes.
/// - Places managed files under `<selected>/Netcatty` (unless already ending in `Netcatty`).
/// - Rejects symlinked ancestors before creating any directories.
/// - Refuses to adopt a pre-existing non-empty directory missing `.netcatty-managed-temp`.
/// - Enforces `0o700` ownership/permissions and creates `.netcatty-managed-temp`.
pub fn validate_temp_root(input: &Path) -> Result<(PathBuf, TempDirIdentity), TransportError> {
    let dir = resolve_managed_temp_subdir(input)?;

    let mut existing = dir.as_path();
    while !existing.exists() {
        let Some(parent) = existing.parent() else {
            break;
        };
        if parent == existing {
            break;
        }
        existing = parent;
    }
    if existing.exists() {
        let meta = std::fs::symlink_metadata(existing)?;
        if meta.file_type().is_symlink() {
            return Err(TransportError::Protocol(
                "Temporary directory must not traverse symbolic links.".to_string(),
            ));
        }
        let real_existing = std::fs::canonicalize(existing)?;
        let normalized_existing = normalize_lexical_path(existing);
        if real_existing != normalized_existing {
            return Err(TransportError::Protocol(
                "Temporary directory must not traverse symbolic links.".to_string(),
            ));
        }
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)?;
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(&dir)?;

    let mut has_entries = false;
    let mut has_marker = false;
    for entry in std::fs::read_dir(&dir)? {
        let entry = entry?;
        has_entries = true;
        if entry.file_name().to_str() == Some(MANAGED_TEMP_MARKER) {
            let marker_meta = std::fs::symlink_metadata(entry.path())?;
            if marker_meta.is_file() && !marker_meta.file_type().is_symlink() {
                has_marker = true;
            }
        }
    }
    if has_entries && !has_marker {
        return Err(TransportError::Protocol(
            "Existing Netcatty directory is not empty and is not managed by Netcatty.".to_string(),
        ));
    }

    let identity = assert_safe_temp_dir(&dir, None)?;
    if !has_marker {
        let marker_path = dir.join(MANAGED_TEMP_MARKER);
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&marker_path) {
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                let marker_meta = std::fs::symlink_metadata(&marker_path)?;
                if !marker_meta.is_file() || marker_meta.file_type().is_symlink() {
                    return Err(TransportError::Protocol(
                        "Invalid managed temp marker file.".to_string(),
                    ));
                }
            }
            Err(err) => return Err(err.into()),
        }
    }

    Ok((dir, identity))
}

pub(super) fn write_temp_dir_preference_file(
    pref_path: &Path,
    custom: Option<&Path>,
) -> Result<(), TransportError> {
    if let Some(parent) = pref_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let payload = TempDirPreferenceJson {
        custom_temp_dir: custom.map(|p| p.to_string_lossy().into_owned()),
    };
    let encoded = serde_json::to_vec_pretty(&payload)
        .map_err(|e| TransportError::Io(format!("Failed to serialize temp directory preference: {e}")))?;
    let parent = pref_path.parent().ok_or_else(|| {
        TransportError::Protocol("Temp directory preference path has no parent.".to_string())
    })?;
    let mut pending = tempfile::NamedTempFile::new_in(parent)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(pending.path(), std::fs::Permissions::from_mode(0o600))?;
    }
    pending.write_all(&encoded)?;
    pending.flush()?;
    pending.persist(pref_path).map_err(|e| e.error)?;
    Ok(())
}

/// Configure and load persisted custom temporary directory preferences from `<user_data_dir>/temp-dir-pref.json`
/// (`tempDirBridge.cjs:347-361`).
pub fn configure_temp_dir_preference(
    user_data_dir: &Path,
) -> Result<Option<PathBuf>, TransportError> {
    let pref_path = user_data_dir.join(TEMP_DIR_PREF_FILE);
    let loaded = match std::fs::read(&pref_path) {
        Ok(bytes) => {
            let parsed: TempDirPreferenceJson = serde_json::from_slice(&bytes).map_err(|e| {
                TransportError::Protocol(format!("Invalid temp directory preference JSON: {e}"))
            })?;
            match parsed.custom_temp_dir {
                Some(raw) if !raw.trim().is_empty() => Some(validate_temp_root(Path::new(&raw))?),
                _ => None,
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(err.into()),
    };

    let mut state = TEMP_DIR_STATE.lock();
    state.preference_file = Some(pref_path);
    match loaded {
        Some((dir, identity)) => {
            state.custom_temp_dir = Some(dir.clone());
            state.cached_temp_dir = Some(dir.clone());
            state.cached_identity = Some(identity);
            Ok(Some(dir))
        }
        None => {
            state.custom_temp_dir = None;
            state.cached_temp_dir = None;
            state.cached_identity = None;
            Ok(None)
        }
    }
}

/// Validate, persist, and activate a custom temporary directory (`tempDirBridge.cjs:388-395`).
pub fn set_custom_temp_dir(input: &Path) -> Result<PathBuf, TransportError> {
    let (dir, identity) = validate_temp_root(input)?;
    let _ = assert_safe_temp_dir(&dir, Some(identity))?;
    let mut state = TEMP_DIR_STATE.lock();
    if let Some(pref_path) = state.preference_file.as_deref() {
        write_temp_dir_preference_file(pref_path, Some(&dir))?;
    }
    state.custom_temp_dir = Some(dir.clone());
    state.cached_temp_dir = Some(dir.clone());
    state.cached_identity = Some(identity);
    Ok(dir)
}

/// Reset any persisted custom temporary directory back to `default_netcatty_temp_dir()`
/// (`tempDirBridge.cjs:397-405`).
pub fn reset_custom_temp_dir() -> Result<PathBuf, TransportError> {
    let default_dir = default_netcatty_temp_dir();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&default_dir)?;
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(&default_dir)?;
    let identity = assert_safe_temp_dir(&default_dir, None)?;
    let mut state = TEMP_DIR_STATE.lock();
    if let Some(pref_path) = state.preference_file.as_deref() {
        write_temp_dir_preference_file(pref_path, None)?;
    }
    state.custom_temp_dir = None;
    state.cached_temp_dir = Some(default_dir.clone());
    state.cached_identity = Some(identity);
    Ok(default_dir)
}

pub fn custom_temp_dir() -> Option<PathBuf> {
    TEMP_DIR_STATE.lock().custom_temp_dir.clone()
}

/// Verify that `temp_dir` is a real non-symlink directory owned by the current user,
/// matches any cached `(dev, ino)` identity, enforces `0o700`, and does not traverse
/// symbolic links (`tempDirBridge.cjs:461-476`).
pub fn assert_safe_temp_dir(
    temp_dir: &Path,
    expected_identity: Option<TempDirIdentity>,
) -> Result<TempDirIdentity, TransportError> {
    let meta = std::fs::symlink_metadata(temp_dir)?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return Err(TransportError::Protocol(
            "Netcatty temp path is not a safe directory.".to_string(),
        ));
    }

    #[cfg(unix)]
    let identity = {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let uid = meta.uid();
        let current_uid = rustix::process::geteuid().as_raw();
        if uid != current_uid {
            return Err(TransportError::Protocol(
                "Netcatty temp directory is not owned by the current user.".to_string(),
            ));
        }
        let id = TempDirIdentity {
            dev: meta.dev(),
            ino: meta.ino(),
        };
        if let Some(expected) = expected_identity {
            if id != expected {
                return Err(TransportError::Protocol(
                    "Netcatty temp directory identity changed during this process.".to_string(),
                ));
            }
        }
        std::fs::set_permissions(temp_dir, std::fs::Permissions::from_mode(0o700))?;
        id
    };
    #[cfg(not(unix))]
    let identity = {
        let id = TempDirIdentity { dev: 0, ino: 0 };
        if let Some(expected) = expected_identity {
            if id != expected {
                return Err(TransportError::Protocol(
                    "Netcatty temp directory identity changed during this process.".to_string(),
                ));
            }
        }
        id
    };

    if let (Some(parent), Some(base)) = (temp_dir.parent(), temp_dir.file_name()) {
        let expected_real = std::fs::canonicalize(parent)?.join(base);
        let actual_real = std::fs::canonicalize(temp_dir)?;
        if actual_real != expected_real {
            return Err(TransportError::Protocol(
                "Netcatty temp directory must not traverse symbolic links.".to_string(),
            ));
        }
    }

    Ok(identity)
}

/// Return Netcatty GPUI's default private temporary directory (`<cache_dir>/netcatty-gpui/temp`).
pub fn default_netcatty_temp_dir() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("netcatty-gpui")
        .join("temp")
}

/// Return Netcatty GPUI's dedicated temporary directory, honoring `NETCATTY_TEMP_DIR`
/// when overridden for tests, then any persisted custom temp directory configured via
/// `configure_temp_dir_preference`/`set_custom_temp_dir`, and otherwise falling back to
/// `default_netcatty_temp_dir()`. Never writes directly to `os.tmpdir()` root.
pub fn netcatty_temp_dir() -> PathBuf {
    if let Ok(override_dir) = std::env::var("NETCATTY_TEMP_DIR") {
        let trimmed = override_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Some(custom) = custom_temp_dir() {
        return custom;
    }
    default_netcatty_temp_dir()
}

/// Ensure the active `netcatty_temp_dir()` exists and passes `assert_safe_temp_dir`,
/// validating `(dev, ino)` identity across calls (`tempDirBridge.cjs:414-455`).
pub fn safe_netcatty_temp_dir() -> Result<PathBuf, TransportError> {
    if let Ok(override_dir) = std::env::var("NETCATTY_TEMP_DIR") {
        let trimmed = override_dir.trim();
        if !trimmed.is_empty() {
            let dir = PathBuf::from(trimmed);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(&dir)?;
            }
            #[cfg(not(unix))]
            std::fs::create_dir_all(&dir)?;
            assert_safe_temp_dir(&dir, None)?;
            return Ok(dir);
        }
    }
    let (dir, expected_identity, custom_dir) = {
        let state = TEMP_DIR_STATE.lock();
        (
            state
                .cached_temp_dir
                .clone()
                .or_else(|| state.custom_temp_dir.clone())
                .unwrap_or_else(default_netcatty_temp_dir),
            state.cached_identity,
            state.custom_temp_dir.clone(),
        )
    };
    if let Some(expected) = expected_identity {
        match assert_safe_temp_dir(&dir, Some(expected)) {
            Ok(_) => return Ok(dir),
            Err(TransportError::Io(msg)) if msg.contains("No such file") || msg.contains("not found") => {}
            Err(TransportError::Protocol(msg)) if msg.contains("identity changed") => {}
            Err(err) => return Err(err),
        }
    }
    let (validated_dir, identity) = if let Some(custom) = custom_dir {
        validate_temp_root(&custom)?
    } else {
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&dir)?;
        }
        #[cfg(not(unix))]
        std::fs::create_dir_all(&dir)?;
        let identity = assert_safe_temp_dir(&dir, None)?;
        (dir, identity)
    };
    let mut state = TEMP_DIR_STATE.lock();
    state.cached_temp_dir = Some(validated_dir.clone());
    state.cached_identity = Some(identity);
    Ok(validated_dir)
}

/// Compute temp directory usage (`total_size`, `file_count`) without following symlinks and
/// skipping `.netcatty-managed-temp` and `.tool-output-signing-key` (`tempDirBridge.cjs:490-538`).
pub fn get_temp_dir_info_for(
    temp_dir: &Path,
    default_path: &Path,
    is_custom: bool,
) -> TempDirInfo {
    let mut total_size = 0u64;
    let mut file_count = 0usize;

    if let Ok(top_entries) = std::fs::read_dir(temp_dir) {
        let mut pending: Vec<PathBuf> = Vec::new();
        for entry in top_entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if is_preserved_temp_entry(&name) {
                continue;
            }
            pending.push(entry.path());
        }
        while let Some(current) = pending.pop() {
            let Ok(meta) = std::fs::symlink_metadata(&current) else {
                continue;
            };
            if meta.file_type().is_symlink() || meta.is_file() {
                total_size = total_size.saturating_add(meta.len());
                file_count += 1;
            } else if meta.is_dir() {
                if let Ok(children) = std::fs::read_dir(&current) {
                    for child in children.flatten() {
                        pending.push(child.path());
                    }
                }
            }
        }
    }

    TempDirInfo {
        path: temp_dir.to_path_buf(),
        is_custom,
        default_path: default_path.to_path_buf(),
        total_size,
        file_count,
    }
}

pub fn get_temp_dir_info() -> TempDirInfo {
    let default_path = default_netcatty_temp_dir();
    let current = netcatty_temp_dir();
    let is_custom = custom_temp_dir().is_some() || current != default_path;
    get_temp_dir_info_for(&current, &default_path, is_custom)
}

/// Compute total recursive byte size of a directory using `lstat` (never following symlinks,
/// skipping preserved Netcatty marker files). Returns `0` if directory does not exist.
pub fn dir_size_bytes(path: &Path) -> Result<u64, TransportError> {
    if !path.exists() {
        return Ok(0);
    }
    Ok(get_temp_dir_info_for(path, path, false).total_size)
}

/// Return the total disk size in bytes currently used inside `netcatty_temp_dir()`.
pub fn temp_dir_size_bytes() -> Result<u64, TransportError> {
    dir_size_bytes(&netcatty_temp_dir())
}

pub(super) fn is_active_workspace_temp_for_live_pid(name: &str) -> bool {
    let Some(rest) = name.split_once("_active-workspace-").map(|(_, r)| r) else {
        return false;
    };
    let Some((pid_str, _)) = rest.split_once('-') else {
        return false;
    };
    let Ok(pid) = pid_str.parse::<u32>() else {
        return false;
    };
    if pid == std::process::id() {
        return true;
    }
    #[cfg(unix)]
    {
        if pid == 0 {
            return false;
        }
        if Path::new(&format!("/proc/{pid}")).exists() {
            return true;
        }
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(windows)]
    {
        if pid == 0 {
            return false;
        }
        const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
        const STILL_ACTIVE: u32 = 259;
        #[link(name = "kernel32")]
        extern "system" {
            fn OpenProcess(
                dw_desired_access: u32,
                b_inherit_handle: i32,
                dw_process_id: u32,
            ) -> *mut std::ffi::c_void;
            fn GetExitCodeProcess(
                h_process: *mut std::ffi::c_void,
                lp_exit_code: *mut u32,
            ) -> i32;
            fn CloseHandle(h_object: *mut std::ffi::c_void) -> i32;
        }
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return false;
            }
            let mut exit_code: u32 = 0;
            let ok = GetExitCodeProcess(handle, &mut exit_code);
            CloseHandle(handle);
            ok != 0 && exit_code == STILL_ACTIVE
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        false
    }
}

/// Remove files, symlinks (without following them), and subdirectories inside `path`,
/// preserving `.netcatty-managed-temp`, `.tool-output-signing-key`, and active workspace
/// staging directories owned by live processes (`tempDirBridge.cjs:544-591`).
pub fn clear_dir_contents_detailed(path: &Path) -> Result<TempDirClearResult, TransportError> {
    if !path.exists() {
        return Ok(TempDirClearResult {
            deleted_count: 0,
            failed_count: 0,
            bytes_freed: 0,
        });
    }
    assert_safe_temp_dir(path, None)?;
    let before = get_temp_dir_info_for(path, path, false).total_size;
    let mut deleted_count = 0usize;
    let mut failed_count = 0usize;
    for entry in std::fs::read_dir(path)? {
        let Ok(entry) = entry else {
            failed_count += 1;
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_preserved_temp_entry(&name) || is_active_workspace_temp_for_live_pid(&name) {
            continue;
        }
        let p = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&p) else {
            failed_count += 1;
            continue;
        };
        let res = if meta.file_type().is_symlink() || meta.is_file() {
            std::fs::remove_file(&p)
        } else if meta.is_dir() {
            std::fs::remove_dir_all(&p)
        } else {
            std::fs::remove_file(&p)
        };
        if res.is_ok() {
            deleted_count += 1;
        } else {
            failed_count += 1;
        }
    }
    let after = get_temp_dir_info_for(path, path, false).total_size;
    Ok(TempDirClearResult {
        deleted_count,
        failed_count,
        bytes_freed: before.saturating_sub(after),
    })
}

/// Remove all files and subdirectories inside `path`, keeping `path` and Netcatty markers intact.
/// Returns the approximate number of bytes freed.
pub fn clear_dir_contents(path: &Path) -> Result<u64, TransportError> {
    Ok(clear_dir_contents_detailed(path)?.bytes_freed)
}

/// Clear all files inside Netcatty's dedicated temporary directory, returning bytes freed.
pub fn clear_temp_dir() -> Result<u64, TransportError> {
    clear_dir_contents(&netcatty_temp_dir())
}

