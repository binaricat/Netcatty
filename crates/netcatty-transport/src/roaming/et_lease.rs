use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, openat, statat, unlinkat};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

pub(super) const PREFIX: &str = "et-nc-v1-";
const LEASE: &str = ".owner";

// Bind the lease to the actual directory and bootstrap files, not just their names.
fn inventory(dir: &File) -> io::Result<(String, Vec<String>)> {
    let meta = dir.metadata()?;
    if meta.uid() != rustix::process::geteuid().as_raw() || meta.mode() & 0o777 != 0o700 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut files = Vec::new();
    let mut entries = Vec::new();
    for entry in Dir::read_from(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_str().map_err(|_| io::ErrorKind::InvalidData)?;
        if matches!(name, "." | ".." | LEASE) { continue; }
        let st = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
        if st.st_uid != meta.uid() || st.st_nlink != 1 || FileType::from_raw_mode(st.st_mode) != FileType::RegularFile {
            return Err(io::ErrorKind::InvalidData.into());
        }
        // ET creates its diagnostic logs after the lease is published.
        if !(name.starts_with("etclient-") && name.ends_with(".log")) {
            entries.push((name.to_owned(), st.st_ino));
        }
        files.push(name.to_owned());
    }
    entries.sort();
    Ok((serde_json::to_string(&(meta.dev(), meta.ino(), entries))?, files))
}

pub(super) fn claim(files: &super::BootstrapFiles<'_>) -> io::Result<File> {
    let dir = File::options().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW).open(files.dir)?;
    let meta = dir.metadata()?;
    let mut entries = Vec::new();
    for (name, file, _) in &files.pending {
        entries.push((name, file.metadata()?.ino()));
    }
    entries.sort();
    let manifest = serde_json::to_string(&(meta.dev(), meta.ino(), entries))?;
    if inventory(&dir)?.0 != manifest {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut owner = File::from(openat(&dir, LEASE, OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC, Mode::RUSR | Mode::WUSR)?);
    owner.lock()?;
    owner.write_all(manifest.as_bytes())?;
    Ok(owner)
}

fn reap_one(path: &Path) -> io::Result<()> {
    let dir = File::options().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW).open(path)?;
    let owner = File::from(openat(&dir, LEASE, OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC, Mode::empty())?);
    let m = owner.metadata()?;
    if !m.is_file() || m.uid() != rustix::process::geteuid().as_raw() || m.nlink() != 1 || m.mode() & 0o777 != 0o600 || owner.try_lock().is_err() {
        return Ok(());
    }
    let (manifest, files) = inventory(&dir)?;
    let mut saved = String::new();
    (&owner).take(manifest.len() as u64 + 1).read_to_string(&mut saved)?;
    if saved != manifest { return Ok(()); }
    for name in files {
        unlinkat(&dir, name.as_str(), AtFlags::empty())?;
    }
    unlinkat(&dir, LEASE, AtFlags::empty())?;
    let current = fs::symlink_metadata(path)?;
    let pinned = dir.metadata()?;
    if (current.dev(), current.ino()) == (pinned.dev(), pinned.ino()) {
        fs::remove_dir(path)?;
    }
    Ok(())
}

pub(super) fn reap(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else { return };
    for entry in entries.flatten() {
        if entry.file_name().as_encoded_bytes().starts_with(PREFIX.as_bytes()) {
            // Unknown, busy or inaccessible sessions must not prevent a new connection.
            let _ = reap_one(&entry.path());
        }
    }
}
