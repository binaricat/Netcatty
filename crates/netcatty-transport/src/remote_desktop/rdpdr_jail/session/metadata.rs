//! Electron's drive bridge reports millisecond timestamps as Windows FILETIME
//! and rounds allocation to 4 KiB independently of the logical file length.
use ironrdp_rdpdr::pdu::efs::{FileAttributes, FileBasicInformation, NtStatus};
use std::fs::{File, FileTimes, Metadata};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const EPOCH: i64 = 116_444_736_000_000_000;

fn ticks(nanos: i128) -> i64 {
    (nanos / 1_000_000 * 10_000 + i128::from(EPOCH)).clamp(0, i128::from(i64::MAX)) as i64
}

fn filetime(time: std::io::Result<SystemTime>) -> i64 {
    let Ok(time) = time else {
        return 0;
    };
    ticks(match time.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_nanos() as i128,
        Err(e) => -(e.duration().as_nanos() as i128),
    })
}

#[cfg(unix)]
fn change_time(meta: &Metadata) -> i64 {
    use std::os::unix::fs::MetadataExt;
    ticks(i128::from(meta.ctime()) * 1_000_000_000 + i128::from(meta.ctime_nsec()))
}

#[cfg(windows)]
fn change_time(meta: &Metadata) -> i64 {
    // Node's Windows ctime falls back to the creation timestamp.
    filetime(meta.created())
}

pub(super) fn creation_time(meta: &Metadata) -> i64 {
    let created = filetime(meta.created());
    if created > EPOCH {
        created
    } else {
        change_time(meta)
    }
}

pub(super) fn basic(meta: &Metadata, name: &str, read_only: bool) -> FileBasicInformation {
    let mut attrs = if meta.is_dir() {
        FileAttributes::FILE_ATTRIBUTE_DIRECTORY
    } else {
        FileAttributes::FILE_ATTRIBUTE_ARCHIVE
    };
    if name.starts_with('.') && name != "." && name != ".." {
        attrs |= FileAttributes::FILE_ATTRIBUTE_HIDDEN;
    }
    if read_only || meta.permissions().readonly() {
        attrs |= FileAttributes::FILE_ATTRIBUTE_READONLY;
    }
    FileBasicInformation {
        creation_time: creation_time(meta),
        last_access_time: filetime(meta.accessed()),
        last_write_time: filetime(meta.modified()),
        change_time: change_time(meta),
        file_attributes: attrs,
    }
}

pub(super) fn sizes(meta: &Metadata) -> (i64, i64) {
    if meta.is_dir() {
        return (0, 0);
    }
    let len = i64::try_from(meta.len()).unwrap_or(i64::MAX);
    (len, len.saturating_add(4095) & !4095)
}

fn system_time(value: i64) -> Option<SystemTime> {
    if value < EPOCH {
        return None;
    }
    let diff = (value - EPOCH) as u64;
    UNIX_EPOCH.checked_add(Duration::new(
        diff / 10_000_000,
        ((diff % 10_000_000) * 100) as u32,
    ))
}

pub(super) fn set_basic(file: &File, info: &FileBasicInformation) -> NtStatus {
    // Windows uses 0 and -1 to leave a field unchanged. Always update by
    // handle so a rename cannot redirect the operation to a replacement.
    let mut times = FileTimes::new();
    let accessed = system_time(info.last_access_time);
    let modified = system_time(info.last_write_time);
    if accessed.is_none() && modified.is_none() {
        return NtStatus::SUCCESS;
    }
    if let Some(t) = accessed {
        times = times.set_accessed(t);
    }
    if let Some(t) = modified {
        times = times.set_modified(t);
    }
    match file.set_times(times) {
        Ok(()) => NtStatus::SUCCESS,
        Err(_) => NtStatus::ACCESS_DENIED,
    }
}
