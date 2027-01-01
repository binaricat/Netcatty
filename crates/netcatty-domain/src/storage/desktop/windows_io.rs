//! Windows Chromium files are opened without write/delete sharing. Take an
//! exclusive handle on LOCK, and reject links, junctions and reparse points.
use super::*;
mod credentials;
pub(super) use credentials::{decrypt_field, encrypt_field, new_profile_key};
#[cfg(test)]
pub(super) use credentials::legacy_password_fixture;
use std::os::windows::{
    ffi::OsStrExt,
    fs::{MetadataExt, OpenOptionsExt},
    io::AsRawHandle,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileInformationByHandle, MoveFileExW, BY_HANDLE_FILE_INFORMATION,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
    MOVEFILE_WRITE_THROUGH,
};

pub(super) fn protection_available(state: &[u8]) -> bool {
    credentials::cipher(state).is_ok()
}

pub(super) fn check_directory(path: &Path) -> Result<(), ()> {
    let meta = fs::symlink_metadata(path).map_err(|_| ())?;
    if meta.is_dir() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
        Ok(())
    } else {
        Err(())
    }
}

fn info(file: &File) -> Result<BY_HANDLE_FILE_INFORMATION, ()> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: file owns a live handle for the duration of the call. info is
    // writable and has the exact Win32 output layout.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(());
    }
    Ok(info)
}

fn checked_file(path: &Path, share: u32, wait: bool) -> Result<File, ()> {
    access_file(path, share, wait, false)
}

pub(super) fn append_log(path: &Path) -> Result<File, ()> {
    use std::io::{Seek, SeekFrom};
    // Append-only handles cannot truncate a rejected batch. This handle
    // excludes other writers, so EOF stays stable until the write.
    let mut file = access_file(path, 0, false, true)?;
    file.seek(SeekFrom::End(0)).map_err(|_| ())?;
    Ok(file)
}

fn access_file(path: &Path, share: u32, wait: bool, write: bool) -> Result<File, ()> {
    if !path.is_absolute() {
        return Err(());
    }
    // Chromium opens LOCK without sharing. Only a sharing violation is a
    // handoff; missing files, denied access and reparse points are errors.
    let start = std::time::Instant::now();
    let file = loop {
        for dir in path.ancestors().skip(1) {
            check_directory(dir)?;
        }
        match File::options().read(true).write(write).share_mode(share)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path) {
            Ok(file) => break file,
            Err(error) if wait && error.raw_os_error() == Some(32) && start.elapsed().as_secs() < 120 => {
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            Err(_) => return Err(()),
        }
    };
    let metadata = info(&file)?;
    if metadata.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || metadata.nNumberOfLinks != 1
        || !file.metadata().map_err(|_| ())?.is_file()
    {
        return Err(());
    }
    Ok(file)
}

pub(super) fn open(path: &Path) -> Result<File, ()> {
    checked_file(path, FILE_SHARE_READ, false)
}
pub(super) fn lock_database(path: &Path) -> Result<File, ()> {
    checked_file(path, 0, false)
}
pub(super) fn wait_for_database(path: &Path) -> Result<File, ()> {
    checked_file(path, 0, true)
}

pub(super) fn move_new(from: &Path, to: &Path) -> Result<(), DomainError> {
    fn wide(path: &Path) -> Result<Vec<u16>, DomainError> {
        let mut text: Vec<_> = path.as_os_str().encode_wide().collect();
        if text.contains(&0) {
            return Err(invalid());
        }
        text.push(0);
        Ok(text)
    }
    let from = wide(from)?;
    let to = wide(to)?;
    // SAFETY: both paths remain NUL-terminated and live. No REPLACE_EXISTING
    // flag: never overwrite a native profile saved by a competing process.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
        return Err(invalid());
    }
    Ok(())
}
