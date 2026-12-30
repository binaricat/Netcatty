//! Best-effort, process-ordered writes. Only a sanitized line enters this queue.
use parking_lot::Mutex;
use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub(super) const FILE: &str = "ai-title-regeneration.jsonl";
const MAX_BYTES: u64 = 256 * 1024;
const MAX_PENDING: usize = 512;

struct Pending {
    queue: VecDeque<(PathBuf, String)>,
    active: bool,
}
static WRITES: Mutex<Pending> = Mutex::new(Pending {
    queue: VecDeque::new(),
    active: false,
});

pub(super) fn enqueue(runtime: &tokio::runtime::Handle, root: &Path, line: String) {
    let mut writes = WRITES.lock();
    if writes.queue.len() + usize::from(writes.active) >= MAX_PENDING {
        return;
    }
    writes.queue.push_back((root.to_owned(), line));
    if writes.active {
        return;
    }
    writes.active = true;
    drop(writes);
    runtime.spawn_blocking(|| loop {
        let item = {
            let mut writes = WRITES.lock();
            let Some(item) = writes.queue.pop_front() else {
                writes.active = false;
                return;
            };
            item
        };
        let _ = append(&item.0, &item.1, MAX_BYTES);
    });
}

fn regular(meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return false;
        }
    }
    meta.file_type().is_file()
}

pub(super) fn append(root: &Path, line: &str, limit: u64) -> io::Result<()> {
    let bytes = line.len() as u64;
    if bytes > limit || !root.is_absolute() || !root.is_dir() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let dir = root.join("diagnostics");
    let mkdir = fs::DirBuilder::new();
    #[cfg(unix)]
    let mkdir = {
        let mut mkdir = mkdir;
        use std::os::unix::fs::DirBuilderExt;
        mkdir.mode(0o700);
        mkdir
    };
    if let Err(error) = mkdir.create(&dir) {
        if error.kind() != io::ErrorKind::AlreadyExists {
            return Err(error);
        }
    }
    if !fs::symlink_metadata(&dir)?.file_type().is_dir() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let file = dir.join(FILE);
    match fs::symlink_metadata(&file) {
        Ok(meta) if !regular(&meta) => return Err(io::ErrorKind::InvalidInput.into()),
        Ok(meta) if meta.len().saturating_add(bytes) > limit => {
            let backup = dir.join(format!("{FILE}.1"));
            if fs::symlink_metadata(&backup).is_ok_and(|meta| !regular(&meta)) {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            fs::rename(&file, backup)?;
        }
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut opts = OpenOptions::new();
    opts.append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let mut opened = opts.open(file)?;
    if !regular(&opened.metadata()?) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    opened.write_all(line.as_bytes())
}
