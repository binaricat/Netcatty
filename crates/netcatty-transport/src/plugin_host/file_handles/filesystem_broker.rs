//! Secure plugin filesystem broker matching Electron `filesystemBroker.cjs`:
//! - `filesystem.readFile`, `filesystem.stat`, `filesystem.writeFile`, `filesystem.readDirectory`
//! - Lexical path normalization + `realpath` + `O_NOFOLLOW` + `(dev, ino)` pre/post verification
//! - Protected host audit/conversation/plugin directory denial
//! - 1,000-entry `en`-collated cap for `readDirectory` via secure directory handle adapter
//! - Existing regular-file + explicit `overwrite: true` guard for `writeFile`

mod dir_handle;

#[allow(unused_imports)]
pub use dir_handle::{
    DirectoryEntry, DirectoryEntryKind, FileIdentity, OsSecureDirectoryAdapter,
    SecureDirectoryAdapter, SecureDirectoryHandle,
};

use std::fs::{self, OpenOptions};
use std::io::{Read as _, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use icu_collator::{options::CollatorOptions, Collator, CollatorBorrowed};
use icu_locale_core::locale;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

#[cfg(test)]
use super::FileAccess;
use crate::plugin_host::package::invalid;
use crate::types::TransportError;

#[allow(dead_code)]
pub(crate) const FILESYSTEM_DIRECTORY_ENUMERATION_FEATURE: &str =
    "filesystem.directory-enumeration";
pub const MAX_FILESYSTEM_BYTES: usize = 128 * 1024;
pub const MAX_DIRECTORY_ENTRIES: usize = 1_000;
pub const MAX_PATH_LEN: usize = 8_192;

static EN_COLLATOR: LazyLock<CollatorBorrowed<'static>> = LazyLock::new(|| {
    Collator::try_new(locale!("en").into(), CollatorOptions::default())
        .expect("built-in ICU en collator")
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilesystemResourceKind {
    Exact,
    Directory,
}

impl FilesystemResourceKind {
    #[cfg(test)]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Directory => "directory",
        }
    }
}

/// Active permission & scope context bound to one plugin filesystem call.
#[derive(Clone)]
pub struct FilesystemAuthContext {
    pub permission: String,
    pub resource_kind: FilesystemResourceKind,
    pub resources: Vec<String>,
    pub expires_at_ms: Option<i64>,
    pub cancel: CancellationToken,
    pub revoked: Arc<AtomicBool>,
    clock_override_ms: Option<i64>,
}

impl FilesystemAuthContext {
    pub fn new(
        permission: impl Into<String>,
        resource_kind: FilesystemResourceKind,
        resource: impl Into<String>,
        expires_at_ms: Option<i64>,
        cancel: CancellationToken,
    ) -> Self {
        Self {
            permission: permission.into(),
            resource_kind,
            resources: vec![resource.into()],
            expires_at_ms,
            cancel,
            revoked: Arc::new(AtomicBool::new(false)),
            clock_override_ms: None,
        }
    }

    #[cfg(test)]
    /// Build an exact-path authorization context tied to an existing `FileAccess` lease.
    pub fn from_file_access(
        access: &FileAccess,
        permission: impl Into<String>,
        expires_at_ms: Option<i64>,
    ) -> Result<Self, TransportError> {
        if !access.valid() {
            return Err(TransportError::PermissionDenied(
                "File handle unavailable".into(),
            ));
        }
        let path_str = access
            .path()
            .to_str()
            .ok_or_else(|| invalid("Plugin filesystem path must be valid UTF-8"))?;
        let normalized = normalize_absolute_path(path_str)?;
        Ok(Self {
            permission: permission.into(),
            resource_kind: FilesystemResourceKind::Exact,
            resources: vec![normalized],
            expires_at_ms,
            cancel: access.stop.clone(),
            revoked: Arc::new(AtomicBool::new(false)),
            clock_override_ms: None,
        })
    }

    #[cfg(test)]
    pub fn revoke(&self) {
        self.revoked.store(true, Ordering::Release);
        self.cancel.cancel();
    }

    #[cfg(test)]
    pub(crate) fn with_clock_ms(mut self, now_ms: i64) -> Self {
        self.clock_override_ms = Some(now_ms);
        self
    }

    fn now_ms(&self) -> i64 {
        self.clock_override_ms.unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0)
        })
    }

    pub fn assert_active(&self) -> Result<(), TransportError> {
        if self.revoked.load(Ordering::Acquire) {
            return Err(TransportError::PermissionDenied(
                "Plugin filesystem permission was revoked".into(),
            ));
        }
        if self.cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        if let Some(expires) = self.expires_at_ms {
            if self.now_ms() >= expires {
                return Err(TransportError::PermissionDenied(
                    "Plugin filesystem authorization expired".into(),
                ));
            }
        }
        Ok(())
    }

    pub fn assert_authorized(
        &self,
        expected_permission: &str,
        expected_kind: FilesystemResourceKind,
        candidate: &str,
    ) -> Result<(), TransportError> {
        self.assert_active()?;
        if self.permission != expected_permission
            || self.resource_kind != expected_kind
            || self.resources.len() != 1
            || self.resources[0] != candidate
        {
            return Err(TransportError::PermissionDenied(
                "Plugin filesystem path changed after authorization".into(),
            ));
        }
        Ok(())
    }
}

/// Normalize an absolute path lexically (resolving `.` / `..` and dropping trailing separators),
/// matching Electron `assertAbsolutePath` (`filesystemBroker.cjs:15-29`).
pub fn normalize_absolute_path(raw: &str) -> Result<String, TransportError> {
    if raw.is_empty() || raw.len() > MAX_PATH_LEN || raw.contains('\0') {
        return Err(invalid("Plugin filesystem path must be absolute"));
    }
    let path = Path::new(raw);
    if !path.is_absolute() {
        return Err(invalid("Plugin filesystem path must be absolute"));
    }
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if normalized.parent().is_some() {
                    normalized.pop();
                }
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
        .to_str()
        .map(ToOwned::to_owned)
        .ok_or_else(|| invalid("Plugin filesystem path must be valid UTF-8"))
}

fn resolve_existing_path(requested: &str) -> Result<(String, FileIdentity), TransportError> {
    let canonical = fs::canonicalize(requested)?;
    let meta = fs::symlink_metadata(&canonical)?;
    if meta.file_type().is_symlink() {
        return Err(invalid(
            "Plugin filesystem path cannot resolve to a symbolic link",
        ));
    }
    let canonical_str = canonical
        .to_str()
        .ok_or_else(|| invalid("Plugin filesystem path must be valid UTF-8"))?
        .to_owned();
    Ok((canonical_str, FileIdentity::from_metadata(&meta)))
}

fn resolve_write_path(requested: &str) -> Result<(String, FileIdentity), TransportError> {
    match resolve_existing_path(requested) {
        Ok((canonical, id)) => {
            if !id.is_file {
                return Err(invalid("Plugin filesystem write target is not a file"));
            }
            Ok((canonical, id))
        }
        Err(TransportError::Io(_)) if !Path::new(requested).exists() => Err(invalid(
            "Plugin filesystem writes require an existing regular file",
        )),
        Err(other) => Err(other),
    }
}

fn assert_same_opened_file(opened: FileIdentity, other: FileIdentity) -> Result<(), TransportError> {
    if !opened.is_file || !other.is_file || opened.dev != other.dev || opened.ino != other.ino {
        return Err(TransportError::PermissionDenied(
            "Plugin filesystem target changed after it was opened".into(),
        ));
    }
    Ok(())
}

fn assert_same_opened_directory(
    expected: FileIdentity,
    current: FileIdentity,
) -> Result<(), TransportError> {
    if !expected.is_dir
        || !current.is_dir
        || expected.dev != current.dev
        || expected.ino != current.ino
    {
        return Err(TransportError::PermissionDenied(
            "Plugin filesystem directory changed after authorization".into(),
        ));
    }
    Ok(())
}

fn path_is_within(parent: &Path, candidate: &Path) -> bool {
    candidate == parent || candidate.starts_with(parent)
}

fn path_variants(entry: &Path) -> Result<Vec<PathBuf>, TransportError> {
    let lexical = if entry.is_absolute() {
        let mut out = PathBuf::new();
        for c in entry.components() {
            match c {
                Component::CurDir => {}
                Component::ParentDir => {
                    if out.parent().is_some() {
                        out.pop();
                    }
                }
                other => out.push(other.as_os_str()),
            }
        }
        out
    } else {
        std::env::current_dir()?.join(entry)
    };
    let mut variants = vec![lexical.clone()];
    match fs::canonicalize(&lexical) {
        Ok(canonical) if canonical != lexical => variants.push(canonical),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    Ok(variants)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Utf8,
    Base64,
}

impl Encoding {
    fn parse(raw: Option<&Value>, label: &str) -> Result<Self, TransportError> {
        match raw {
            None => Ok(Self::Utf8),
            Some(v) => match v.as_str() {
                Some("utf8") => Ok(Self::Utf8),
                Some("base64") => Ok(Self::Base64),
                _ => Err(invalid(format!("Plugin filesystem {label} encoding is invalid"))),
            },
        }
    }

    fn encode(self, bytes: &[u8]) -> String {
        match self {
            Self::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
            Self::Base64 => BASE64.encode(bytes),
        }
    }

    fn decode(self, raw: &str) -> Result<Vec<u8>, TransportError> {
        match self {
            Self::Utf8 => Ok(raw.as_bytes().to_vec()),
            Self::Base64 => {
                let bytes = BASE64
                    .decode(raw)
                    .map_err(|_| invalid("Plugin filesystem base64 data is not canonical"))?;
                if BASE64.encode(&bytes) != raw {
                    return Err(invalid("Plugin filesystem base64 data is not canonical"));
                }
                Ok(bytes)
            }
        }
    }
}

struct ReadParams {
    path: String,
    encoding: Encoding,
    max_bytes: usize,
}

struct WriteParams {
    path: String,
    bytes: Vec<u8>,
    overwrite: bool,
}

fn parse_path_param(params: &Value) -> Result<String, TransportError> {
    let obj = params
        .as_object()
        .ok_or_else(|| invalid("Plugin filesystem parameters are invalid"))?;
    let raw = obj
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("Plugin filesystem path must be absolute"))?;
    normalize_absolute_path(raw)
}

fn parse_read_params(params: &Value) -> Result<ReadParams, TransportError> {
    let obj = params
        .as_object()
        .ok_or_else(|| invalid("Plugin filesystem read parameters are invalid"))?;
    let path = parse_path_param(params)?;
    let encoding = Encoding::parse(obj.get("encoding"), "read")?;
    let max_bytes = match obj.get("maxBytes") {
        None => MAX_FILESYSTEM_BYTES,
        Some(v) => {
            let n = v
                .as_u64()
                .ok_or_else(|| invalid("Plugin filesystem read limit is invalid"))?;
            if !(1..=MAX_FILESYSTEM_BYTES as u64).contains(&n) {
                return Err(invalid("Plugin filesystem read limit is invalid"));
            }
            n as usize
        }
    };
    Ok(ReadParams {
        path,
        encoding,
        max_bytes,
    })
}

fn parse_write_params(params: &Value) -> Result<WriteParams, TransportError> {
    let obj = params
        .as_object()
        .ok_or_else(|| invalid("Plugin filesystem write parameters are invalid"))?;
    let path = parse_path_param(params)?;
    let encoding = Encoding::parse(obj.get("encoding"), "write")?;
    let data = obj
        .get("data")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("Plugin filesystem write data is invalid"))?;
    let bytes = encoding.decode(data)?;
    if bytes.len() > MAX_FILESYSTEM_BYTES {
        return Err(invalid("Plugin filesystem write is too large"));
    }
    let overwrite = match obj.get("overwrite") {
        None => false,
        Some(v) => v
            .as_bool()
            .ok_or_else(|| invalid("Plugin filesystem overwrite flag is invalid"))?,
    };
    Ok(WriteParams {
        path,
        bytes,
        overwrite,
    })
}

fn assert_secure_write_mode(params: &WriteParams) -> Result<(), TransportError> {
    if !params.overwrite {
        return Err(invalid(
            "Plugin filesystem writes require explicit overwrite of an existing file",
        ));
    }
    Ok(())
}

/// Core filesystem broker for `filesystem.{readFile,stat,writeFile,readDirectory}`.
pub struct PluginFilesystemBroker {
    protected_directories: Vec<PathBuf>,
    protected_read_directories: Vec<PathBuf>,
    protected_files: Vec<PathBuf>,
    directory_adapter: Option<Arc<dyn SecureDirectoryAdapter>>,
}

impl Default for PluginFilesystemBroker {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginFilesystemBroker {
    pub fn new() -> Self {
        Self {
            protected_directories: Vec::new(),
            protected_read_directories: Vec::new(),
            protected_files: Vec::new(),
            directory_adapter: None,
        }
    }

    /// Construct a broker that blocks reads and writes inside the host plugin/audit/log storage.
    pub fn for_plugins_root(plugins_root: &Path) -> Self {
        let protected = vec![
            plugins_root.to_path_buf(),
            plugins_root.join("audit"),
            plugins_root.join("logs"),
            plugins_root.join("data"),
        ];
        Self {
            protected_directories: protected.clone(),
            protected_read_directories: protected,
            protected_files: Vec::new(),
            directory_adapter: None,
        }
    }

    #[cfg(test)]
    pub fn with_protected_directories(mut self, dirs: impl IntoIterator<Item = PathBuf>) -> Self {
        self.protected_directories.extend(dirs);
        self
    }

    #[cfg(test)]
    pub fn with_protected_read_directories(
        mut self,
        dirs: impl IntoIterator<Item = PathBuf>,
    ) -> Self {
        self.protected_read_directories.extend(dirs);
        self
    }

    #[cfg(test)]
    pub fn with_protected_files(mut self, files: impl IntoIterator<Item = PathBuf>) -> Self {
        self.protected_files.extend(files);
        self
    }

    pub fn with_os_directory_adapter(mut self) -> Self {
        self.directory_adapter = Some(Arc::new(OsSecureDirectoryAdapter));
        self
    }

    #[cfg(test)]
    pub fn with_directory_adapter(mut self, adapter: Arc<dyn SecureDirectoryAdapter>) -> Self {
        self.directory_adapter = Some(adapter);
        self
    }

    #[cfg(test)]
    pub fn supports_directory_enumeration(&self) -> bool {
        self.directory_adapter.is_some()
    }

    #[cfg(test)]
    pub(crate) fn describe_read_authorization(
        &self,
        params: &Value,
        resource_kind: FilesystemResourceKind,
    ) -> Result<Value, TransportError> {
        let path = parse_path_param(params)?;
        Ok(json!({
            "permission": "filesystem.read",
            "resources": [path],
            "resourceKinds": [resource_kind.as_str()],
            "reason": format!("Read {path}"),
            "operationId": format!("filesystem.read:{path}"),
        }))
    }

    #[cfg(test)]
    pub(crate) fn describe_write_authorization(
        &self,
        params: &Value,
    ) -> Result<Value, TransportError> {
        let parsed = parse_write_params(params)?;
        assert_secure_write_mode(&parsed)?;
        Ok(json!({
            "permission": "filesystem.write",
            "resources": [parsed.path],
            "resourceKinds": [FilesystemResourceKind::Exact.as_str()],
            "reason": format!("Write {}", parsed.path),
            "operationId": format!("filesystem.write:{}", parsed.path),
        }))
    }

    fn assert_readable(&self, candidate: &str) -> Result<(), TransportError> {
        let candidate_path = Path::new(candidate);
        for dir in &self.protected_read_directories {
            for parent in path_variants(dir)? {
                if path_is_within(&parent, candidate_path) {
                    return Err(TransportError::PermissionDenied(
                        "Private host storage is protected".into(),
                    ));
                }
            }
        }
        Ok(())
    }

    fn assert_writable(&self, candidate: &str) -> Result<(), TransportError> {
        let candidate_path = Path::new(candidate);
        for file in &self.protected_files {
            if path_variants(file)?
                .iter()
                .any(|variant| variant == candidate_path)
            {
                return Err(TransportError::PermissionDenied(
                    "Host audit storage is protected".into(),
                ));
            }
        }
        for dir in &self.protected_directories {
            for parent in path_variants(dir)? {
                if path_is_within(&parent, candidate_path) {
                    return Err(TransportError::PermissionDenied(
                        "Host audit storage is protected".into(),
                    ));
                }
            }
        }
        Ok(())
    }

    pub(crate) fn read_file(
        &self,
        params: &Value,
        ctx: &FilesystemAuthContext,
    ) -> Result<Value, TransportError> {
        let parsed = parse_read_params(params)?;
        self.assert_readable(&parsed.path)?;
        ctx.assert_authorized("filesystem.read", FilesystemResourceKind::Exact, &parsed.path)?;
        let (canonical, stats) = resolve_existing_path(&parsed.path)?;
        self.assert_readable(&canonical)?;
        ctx.assert_authorized("filesystem.read", FilesystemResourceKind::Exact, &canonical)?;
        if !stats.is_file {
            return Err(invalid("Plugin filesystem read target is not a file"));
        }
        if stats.len > parsed.max_bytes as u64 {
            return Err(invalid("Plugin filesystem file is too large"));
        }

        let mut opts = OpenOptions::new();
        opts.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.custom_flags(libc::O_NOFOLLOW);
        }
        let file = opts.open(&canonical)?;
        let opened_stats = FileIdentity::from_metadata(&file.metadata()?);
        let path_stats = FileIdentity::from_metadata(&fs::metadata(&canonical)?);
        assert_same_opened_file(opened_stats, stats)?;
        assert_same_opened_file(opened_stats, path_stats)?;
        if opened_stats.len > parsed.max_bytes as u64 {
            return Err(invalid("Plugin filesystem file changed or is too large"));
        }
        let current = fs::canonicalize(&canonical)?
            .to_str()
            .ok_or_else(|| invalid("Plugin filesystem path must be valid UTF-8"))?
            .to_owned();
        self.assert_readable(&current)?;
        ctx.assert_authorized("filesystem.read", FilesystemResourceKind::Exact, &current)?;

        let mut buf = Vec::new();
        file.take(parsed.max_bytes as u64 + 1)
            .read_to_end(&mut buf)?;
        if buf.len() > parsed.max_bytes {
            return Err(invalid("Plugin filesystem file changed or is too large"));
        }
        ctx.assert_active()?;
        Ok(json!({ "data": parsed.encoding.encode(&buf) }))
    }

    pub(crate) fn stat(
        &self,
        params: &Value,
        ctx: &FilesystemAuthContext,
    ) -> Result<Value, TransportError> {
        let path = parse_path_param(params)?;
        self.assert_readable(&path)?;
        ctx.assert_authorized("filesystem.read", FilesystemResourceKind::Exact, &path)?;
        let (canonical, stats) = resolve_existing_path(&path)?;
        self.assert_readable(&canonical)?;
        ctx.assert_authorized("filesystem.read", FilesystemResourceKind::Exact, &canonical)?;
        ctx.assert_active()?;
        let kind = if stats.is_file {
            "file"
        } else if stats.is_dir {
            "directory"
        } else {
            "other"
        };
        Ok(json!({
            "kind": kind,
            "size": stats.len.min((1u64 << 53) - 1),
            "modifiedAt": stats.modified_ms,
        }))
    }

    pub(crate) fn write_file(
        &self,
        params: &Value,
        ctx: &FilesystemAuthContext,
    ) -> Result<Value, TransportError> {
        let parsed = parse_write_params(params)?;
        assert_secure_write_mode(&parsed)?;
        self.assert_writable(&parsed.path)?;
        ctx.assert_authorized("filesystem.write", FilesystemResourceKind::Exact, &parsed.path)?;
        let (canonical, stats) = resolve_write_path(&parsed.path)?;
        self.assert_writable(&canonical)?;
        ctx.assert_authorized("filesystem.write", FilesystemResourceKind::Exact, &canonical)?;
        ctx.assert_active()?;

        let mut opts = OpenOptions::new();
        opts.write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        let mut file = opts.open(&canonical)?;
        let current = fs::canonicalize(&canonical)?
            .to_str()
            .ok_or_else(|| invalid("Plugin filesystem path must be valid UTF-8"))?
            .to_owned();
        ctx.assert_authorized("filesystem.write", FilesystemResourceKind::Exact, &current)?;
        let opened_stats = FileIdentity::from_metadata(&file.metadata()?);
        let path_stats = FileIdentity::from_metadata(&fs::metadata(&canonical)?);
        assert_same_opened_file(opened_stats, stats)?;
        assert_same_opened_file(opened_stats, path_stats)?;
        self.assert_writable(&canonical)?;
        ctx.assert_active()?;

        file.set_len(0)?;
        file.write_all(&parsed.bytes)?;
        file.sync_all()?;
        ctx.assert_active()?;
        Ok(Value::Null)
    }

    pub(crate) fn read_directory(
        &self,
        params: &Value,
        ctx: &FilesystemAuthContext,
    ) -> Result<Value, TransportError> {
        let Some(adapter) = &self.directory_adapter else {
            return Err(TransportError::Unsupported(
                "Secure plugin directory enumeration is unavailable on this runtime".into(),
            ));
        };
        let path = parse_path_param(params)?;
        self.assert_readable(&path)?;
        ctx.assert_authorized("filesystem.read", FilesystemResourceKind::Directory, &path)?;
        let (canonical, stats) = resolve_existing_path(&path)?;
        self.assert_readable(&canonical)?;
        ctx.assert_authorized(
            "filesystem.read",
            FilesystemResourceKind::Directory,
            &canonical,
        )?;
        if !stats.is_dir {
            return Err(invalid(
                "Plugin filesystem directory target is not a directory",
            ));
        }

        let handle = adapter.open_directory(Path::new(&canonical))?;
        assert_same_opened_directory(stats, handle.stat()?)?;
        let mut entries = handle.read_entries(MAX_DIRECTORY_ENTRIES)?;
        assert_same_opened_directory(stats, handle.stat()?)?;
        let post_path_stats = FileIdentity::from_metadata(&fs::metadata(&canonical)?);
        assert_same_opened_directory(stats, post_path_stats)?;
        ctx.assert_active()?;

        entries.sort_by(|left, right| {
            EN_COLLATOR
                .compare(&left.name, &right.name)
                .then_with(|| left.name.cmp(&right.name))
        });

        Ok(json!({
            "entries": entries
                .into_iter()
                .map(|entry| json!({
                    "name": entry.name,
                    "kind": entry.kind.as_str(),
                }))
                .collect::<Vec<_>>(),
        }))
    }

    /// Single-entrypoint dispatcher for QJS RPC wiring (`filesystem.{readFile,stat,writeFile,readDirectory}`).
    pub(crate) fn dispatch_rpc(
        &self,
        method: &str,
        params: &Value,
        ctx: &FilesystemAuthContext,
    ) -> Result<Value, TransportError> {
        match method {
            "filesystem.readFile" => self.read_file(params, ctx),
            "filesystem.stat" => self.stat(params, ctx),
            "filesystem.writeFile" => self.write_file(params, ctx),
            "filesystem.readDirectory" => self.read_directory(params, ctx),
            _ => Err(TransportError::Unsupported(format!(
                "Unsupported filesystem method: {method}"
            ))),
        }
    }
}

#[cfg(test)]
#[path = "filesystem_broker_tests.rs"]
mod tests;
