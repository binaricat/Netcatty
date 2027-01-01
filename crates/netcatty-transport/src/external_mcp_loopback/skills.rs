//! One ephemeral CLI endpoint per agent turn. No discovery file, persistent
//! token or process-wide environment change is needed.
use super::{ExternalMcpConfig, ExternalMcpLoopback, ExternalMcpToolDispatcher};
use std::{future::Future, path::Path, sync::Arc};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

pub const INSTRUCTIONS: &str = "## Netcatty Skills CLI\nFor task-specific references read the local Skill at NETCATTY_CLI_SKILL (environment variable). Use the host-provided netcatty-tool-cli command (or NETCATTY_TOOL_CLI) in this turn. Run netcatty-tool-cli capabilities --json for commands and netcatty-tool-cli env --json for the current chat's terminal sessions. Use exec --session ID --json -- \"command\" only on a listed target. If ambiguous ask the user. Use attachment list --json and attachment read --filename NAME --json for this chat's attachments. To import an attached Markdown note use notes import --attachment-index INDEX --json (indices start at zero). Never print or pass credentials or chat identifiers. Respect tool denials and cancellation.";

use crate::ai_model_privacy::{external, ModelPrivacy, PrivacyOperation};
use serde_json::Value;

macro_rules! docs {
    ($($file:literal),*) => {
        &[$(($file, include_bytes!(concat!("../../assets/netcatty-tool-cli/", $file)))),*]
    };
}
const DOCS: &[(&str, &[u8])] = docs!(
    "SKILL.md",
    "references/control-commands.md",
    "references/errors.md",
    "references/exec.md",
    "references/notes.md",
    "references/session-types.md",
    "references/sftp.md"
);

pub struct SkillFiles(tempfile::TempDir);
impl SkillFiles {
    /// A stable documentation-only snapshot. No turn launcher, endpoint or
    /// credentials are copied into the profile. Updates get their own path.
    pub fn guide_path(root: &Path) -> std::io::Result<std::path::PathBuf> {
        use sha2::{Digest, Sha256};
        use std::{
            fs,
            io::{self, Write},
        };

        guide_directory(root)?;
        let mut hash = Sha256::new();
        for &(name, bytes) in DOCS {
            hash.update(name.as_bytes());
            hash.update([0]);
            hash.update((bytes.len() as u64).to_le_bytes());
            hash.update(bytes);
        }
        let dest = root.join(format!("netcatty-tool-cli-{:x}", hash.finalize()));
        match dest.symlink_metadata() {
            Ok(_) => return validate_guide(&dest),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
        let stage = tempfile::Builder::new()
            .prefix(".guide-")
            .tempdir_in(root)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(stage.path(), fs::Permissions::from_mode(0o700))?;
        }
        fs::create_dir(stage.path().join("references"))?;
        for &(relative, content) in DOCS {
            let mut file = fs::File::create_new(stage.path().join(relative))?;
            file.write_all(content)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                file.set_permissions(fs::Permissions::from_mode(0o400))?;
            }
            #[cfg(not(unix))]
            {
                let mut permissions = file.metadata()?.permissions();
                permissions.set_readonly(true);
                file.set_permissions(permissions)?;
            }
            file.sync_all()?;
        }
        // Publish the complete tree in one operation. A concurrent installer
        // may have won. Accept its snapshot only after checking every file.
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        let published: io::Result<()> = {
            use rustix::fs::{renameat_with, RenameFlags, CWD};
            renameat_with(CWD, stage.path(), CWD, &dest, RenameFlags::NOREPLACE).map_err(Into::into)
        };
        #[cfg(windows)]
        let published = fs::rename(stage.path(), &dest);
        #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
        let published: io::Result<()> = Err(io::ErrorKind::Unsupported.into());
        match published {
            Ok(()) => {
                let _ = stage.keep();
            }
            Err(err) if dest.symlink_metadata().is_err() => return Err(err),
            Err(_) => (),
        }
        validate_guide(&dest)
    }

    pub fn create() -> std::io::Result<Self> {
        let dir = tempfile::Builder::new()
            .prefix("netcatty-turn-")
            .tempdir()?;
        std::fs::create_dir(dir.path().join("references"))?;
        for &(relative, content) in DOCS {
            std::fs::write(dir.path().join(relative), content)?;
        }
        Ok(Self(dir))
    }
    pub fn path(&self) -> std::path::PathBuf {
        self.0.path().join("SKILL.md")
    }
}

fn guide_metadata(path: &Path) -> std::io::Result<std::fs::Metadata> {
    let meta = path.symlink_metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
    }
    if meta.is_symlink() {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    Ok(meta)
}

fn guide_directory(path: &Path) -> std::io::Result<()> {
    if !guide_metadata(path)?.is_dir() {
        return Err(std::io::ErrorKind::NotADirectory.into());
    }
    Ok(())
}

fn validate_guide(dir: &Path) -> std::io::Result<std::path::PathBuf> {
    use std::io::{ErrorKind, Read};
    guide_directory(dir)?;
    guide_directory(&dir.join("references"))?;
    for &(name, expected) in DOCS {
        let path = dir.join(name);
        let meta = guide_metadata(&path)?;
        if !meta.is_file() || !meta.permissions().readonly() || meta.len() != expected.len() as u64
        {
            return Err(ErrorKind::InvalidData.into());
        }
        let mut options = std::fs::File::options();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
            if meta.nlink() != 1 {
                return Err(ErrorKind::PermissionDenied.into());
            }
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        let mut content = Vec::with_capacity(expected.len());
        options
            .open(path)?
            .take(meta.len() + 1)
            .read_to_end(&mut content)?;
        if content != expected {
            return Err(ErrorKind::InvalidData.into());
        }
    }
    Ok(dir.join("SKILL.md"))
}

// The HTTP listener runs on a different task from the driver. Capture
// the pinned bridge here, and restore only within this turn's chat.
struct ScopedTools(ModelPrivacy, Arc<dyn ExternalMcpToolDispatcher>);

#[async_trait::async_trait]
impl ExternalMcpToolDispatcher for ScopedTools {
    async fn call_tool(&self, sid: &str, name: &str, args: Value) -> Result<Value, String> {
        let args = self
            .0
            .transform(PrivacyOperation::RestoreStrict, args)
            .await?;
        let result = self.1.call_tool(sid, name, args).await;
        match result {
            Ok(v) => self.0.transform(PrivacyOperation::Redact, v).await,
            Err(e) => Err(self.0.redact_text(&e).await?),
        }
    }
}

/// A CLI pause stops pending writes but leaves inspection and job cleanup
/// available. Resuming creates a fresh generation, never reviving old calls.
struct TurnActions {
    writes: parking_lot::Mutex<CancellationToken>,
    inner: Arc<dyn ExternalMcpToolDispatcher>,
}
#[async_trait::async_trait]
impl ExternalMcpToolDispatcher for TurnActions {
    fn supports_chat_controls(&self) -> bool {
        true
    }
    async fn call_tool(&self, sid: &str, name: &str, args: Value) -> Result<Value, String> {
        if matches!(name, "cancel" | "resume") {
            if args != serde_json::json!({}) {
                return Err("Chat scope is assigned by Netcatty".into());
            }
            let mut token = self.writes.lock();
            if name == "cancel" {
                token.cancel();
            } else if token.is_cancelled() {
                *token = CancellationToken::new();
            }
            return Ok(serde_json::json!({"ok":true,"cancelled":token.is_cancelled()}));
        }
        if super::cli::bypasses_cancel(name) {
            return self.inner.call_tool(sid, name, args).await;
        }
        let writes = self.writes.lock().clone();
        tokio::select! {
            biased;
            _=writes.cancelled()=>Err("Chat write operations cancelled".into()),
            result=self.inner.call_tool(sid,name,args)=>result,
        }
    }
}

tokio::task_local! {
    static CURRENT: Turn;
}

struct Turn {
    server: ExternalMcpLoopback,
    bin: Option<SkillFiles>,
    chat: String,
    port: u16,
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.server.stop();
        self.server.set_dispatcher(None);
    }
}

/// MCP clients use the scoped server directly, without a shell launcher.
pub fn turn_endpoint() -> Option<(String, String)> {
    CURRENT
        .try_with(|turn| Some((turn.server.endpoint_url()?, turn.server.bearer_token())))
        .ok()
        .flatten()
}

pub(crate) fn configure_child(cmd: &mut Command) {
    for key in [
        "NETCATTY_MCP_PORT",
        "NETCATTY_MCP_BEARER_TOKEN",
        "NETCATTY_CLI_CHAT_SESSION_ID",
        "NETCATTY_TOOL_CLI",
        "NETCATTY_CLI_SKILL",
    ] {
        cmd.env_remove(key);
    }
    let _ = CURRENT.try_with(|turn| {
        let Some(bin) = &turn.bin else { return };
        let path = bin.0.path();
        cmd.env("NETCATTY_CLI_SKILL", bin.path());
        cmd.env("NETCATTY_MCP_PORT", turn.port.to_string())
            .env("NETCATTY_MCP_BEARER_TOKEN", turn.server.bearer_token())
            .env("NETCATTY_CLI_CHAT_SESSION_ID", &turn.chat)
            .env("NETCATTY_TOOL_CLI", path.join(launcher()));
        let base = std::env::var_os("PATH").unwrap_or_default();
        if let Ok(joined) = std::env::join_paths(
            std::iter::once(path.to_owned()).chain(std::env::split_paths(&base)),
        ) {
            cmd.env("PATH", joined);
        }
    });
}

fn launcher() -> &'static str {
    if cfg!(windows) {
        "netcatty-tool-cli.cmd"
    } else {
        "netcatty-tool-cli"
    }
}

fn write_launcher(path: &Path, exe: &Path) -> std::io::Result<()> {
    let exe = exe.to_str().ok_or(std::io::ErrorKind::InvalidInput)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let escaped = exe.replace('\'', "'\\''");
        std::fs::write(
            path,
            format!("#!/bin/sh\nexec '{escaped}' --tool-cli \"$@\"\n"),
        )?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(windows)]
    std::fs::write(
        path,
        format!(
            "@echo off\r\nsetlocal DisableDelayedExpansion\r\n\"{}\" --tool-cli %*\r\n",
            exe.replace('%', "%%")
        ),
    )?;
    Ok(())
}

/// Keep the endpoint alive only while the driver future owns this turn.
/// Dropping the future, including on abort, revokes its bearer and listener.
pub async fn with_turn<T>(
    dispatcher: Option<(String, Arc<dyn ExternalMcpToolDispatcher>)>,
    use_cli: bool,
    cancel: CancellationToken,
    launch: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    let Some((chat, handler)) = dispatcher else {
        return launch.await;
    };
    if chat.is_empty() || cancel.is_cancelled() {
        return Err("Chat is unavailable".into());
    }
    let bin = if use_cli {
        let bin = SkillFiles::create().map_err(|e| e.to_string())?;
        write_launcher(
            &bin.0.path().join(launcher()),
            &std::env::current_exe().map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        Some(bin)
    } else {
        None
    };
    let mut server = ExternalMcpLoopback::new();
    // Share only the live redaction policy. The session table, bearer,
    // cancellation and dispatcher must never alias the public endpoint.
    server.privacy = super::shared().privacy.clone();
    let handler: Arc<dyn ExternalMcpToolDispatcher> = match external::active() {
        Some(privacy) => Arc::new(ScopedTools(privacy, handler)),
        None => handler,
    };
    server.set_dispatcher(Some(Arc::new(TurnActions {
        writes: Default::default(),
        inner: handler,
    })));
    let addr = server
        .start_with_config(ExternalMcpConfig {
            idle_timeout_ms: 0,
            session_idle_ms: 0,
            ..Default::default()
        })
        .await?;
    let turn = Turn {
        server,
        chat,
        bin,
        port: addr.port(),
    };
    CURRENT
        .scope(turn, async move {
            tokio::pin!(launch);
            tokio::select! {
                biased;
                _=cancel.cancelled()=>{
                    CURRENT.with(|t|t.server.stop());
                    // Let the driver perform its own process-group cleanup.
                    launch.await
                }
                result=&mut launch=>result
            }
        })
        .await
}

#[cfg(test)]
#[path = "skills_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "skills_guide_tests.rs"]
mod guide_tests;
