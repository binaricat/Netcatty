//! Install only the bundled Netcatty MCP skill. Checking never creates files,
//! discovers binaries or launches a client.
use crate::runtime::mcp_clients::{Client, Status};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
};

pub(crate) const CONTENT: &str = include_str!("../../assets/skills/netcatty-mcp/SKILL.md");
const MARKER: &str = "managed-by: netcatty";
const MAX_BYTES: u64 = 1024 * 1024;
const SKILL_PATH: &str = "skills/netcatty-mcp/SKILL.md";

pub fn check(client: Client, home: &Path) -> Status {
    run(client, home, false)
}

pub fn install(client: Client, home: &Path) -> Status {
    run(client, home, true)
}

fn run(client: Client, home: &Path, write: bool) -> Status {
    let (folder, key) = match client {
        Client::Codex => (".agents", None),
        Client::Claude => (".claude", Some("CLAUDE_CONFIG_DIR")),
        Client::Grok => (".grok", Some("GROK_HOME")),
        Client::Cursor | Client::Other => return Status::Missing,
    };
    let override_dir = if cfg!(any(test, feature = "ui-tests")) {
        None
    } else {
        key.and_then(|k| std::env::var(k).ok())
    };
    let result = location(home, folder, override_dir.as_deref()).and_then(|path| {
        let existing = inspect(&path)?;
        if existing.as_deref() == Some(CONTENT.as_bytes()) {
            return Ok(Status::Configured);
        }
        if !write {
            return Ok(Status::Ready);
        }
        publish(&path, existing)?;
        Ok(Status::Configured)
    });
    result.unwrap_or_else(|status| status)
}

fn location(home: &Path, default: &str, configured: Option<&str>) -> Result<PathBuf, Status> {
    if !home.is_absolute() || !managed(CONTENT.as_bytes()) {
        return Err(Status::Error);
    }
    let root = match configured.map(str::trim).filter(|v| !v.is_empty()) {
        None => home.join(default),
        Some(value) => {
            let path = Path::new(value);
            home.join(path.strip_prefix("~").unwrap_or(path))
        }
    };
    if !root.is_absolute() || root.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(Status::Conflict);
    }
    if cfg!(any(test, feature = "ui-tests")) {
        let tmp = std::env::temp_dir()
            .canonicalize()
            .map_err(|_| Status::Error)?;
        let resolved = home.canonicalize().map_err(|_| Status::Error)?;
        if resolved == tmp || !resolved.starts_with(&tmp) || !root.starts_with(home) {
            return Err(Status::Conflict);
        }
    }
    Ok(root.join(SKILL_PATH))
}

// A sentence in a user's instructions mentioning our marker is not ownership.
fn managed(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let mut lines = text.lines();
    if lines.next() != Some("---") {
        return false;
    }
    let mut metadata = false;
    let mut found = false;
    for line in lines {
        if line == "---" {
            return found;
        }
        if !line.starts_with(char::is_whitespace) {
            metadata = line.trim_end() == "metadata:";
        } else if metadata && line.trim_end().strip_prefix("  ") == Some(MARKER) {
            found = true;
        }
    }
    false
}

fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Exclude junctions as well as symbolic links.
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.file_type().is_symlink()
}

fn directory(path: &Path, create: bool) -> Result<bool, Status> {
    // Check the client root, skills/ and netcatty-mcp/ individually. Never
    // follow an alias into an unrelated client's skill directory.
    let root = path.ancestors().nth(3).ok_or(Status::Error)?;
    for dir in [
        root,
        path.ancestors().nth(2).unwrap(),
        path.parent().unwrap(),
    ] {
        if create {
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            if let Err(err) = builder.recursive(dir == root).create(dir) {
                if err.kind() != io::ErrorKind::AlreadyExists {
                    return Err(Status::Error);
                }
            }
        }
        match fs::symlink_metadata(dir) {
            Ok(meta) if meta.is_dir() && !linked(&meta) => (),
            Ok(_) => return Err(Status::Conflict),
            Err(e) if !create && e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(_) => return Err(Status::Error),
        }
    }
    Ok(true)
}

fn inspect(path: &Path) -> Result<Option<Vec<u8>>, Status> {
    if !directory(path, false)? {
        return Ok(None);
    }
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && !linked(&meta) && meta.len() <= MAX_BYTES => (),
        Ok(_) => return Err(Status::Conflict),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Status::Error),
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|_| Status::Error)?;
    if bytes.len() as u64 > MAX_BYTES || !managed(&bytes) {
        return Err(Status::Conflict);
    }
    Ok(Some(bytes))
}

fn publish(path: &Path, previous: Option<Vec<u8>>) -> Result<(), Status> {
    directory(path, true)?;
    let mut staged = tempfile::NamedTempFile::new_in(path.parent().ok_or(Status::Error)?)
        .map_err(|_| Status::Error)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        staged
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|_| Status::Error)?;
    }
    staged
        .write_all(CONTENT.as_bytes())
        .and_then(|_| staged.as_file().sync_all())
        .map_err(|_| Status::Error)?;
    // Re-check after staging. A concurrent edit does not authorize replacement.
    if inspect(path)? != previous {
        return Err(Status::Conflict);
    }
    let result = if previous.is_some() {
        staged.persist(path)
    } else {
        staged.persist_noclobber(path)
    };
    result.map(|_| ()).map_err(|e| match e.error.kind() {
        io::ErrorKind::AlreadyExists => Status::Conflict,
        _ => Status::Error,
    })
}

#[cfg(test)]
#[path = "mcp_skill_tests.rs"]
mod tests;
