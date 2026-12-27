//! Verify security metadata before publishing any recovery copy. Never reopen
//! a source LOCK file: closing that second descriptor drops the process lock.
use super::*;
use std::ffi::{CStr, c_void};
use std::os::macos::fs::MetadataExt as _;
use std::os::unix::fs::PermissionsExt;

unsafe extern "C" {
    fn acl_get_fd(fd: libc::c_int) -> *mut c_void;
    fn acl_size(acl: *mut c_void) -> libc::ssize_t;
    fn acl_copy_ext(buf: *mut c_void, acl: *mut c_void, size: libc::ssize_t) -> libc::ssize_t;
    fn acl_free(acl: *mut c_void) -> libc::c_int;
}

fn acl(file: &File) -> io::Result<Vec<u8>> {
    // SAFETY: the descriptor stays open; the returned ACL belongs to this
    // call and is freed once, after serializing into a buffer of acl_size.
    unsafe {
        let ptr = acl_get_fd(file.as_raw_fd());
        if ptr.is_null() {
            let e = Error::last_os_error();
            return if e.raw_os_error() == Some(libc::ENOENT) {
                Ok(Vec::new())
            } else {
                Err(e)
            };
        }
        let size = acl_size(ptr);
        let mut bytes = vec![0u8; size.max(0) as usize];
        let result = if size <= 0 || acl_copy_ext(bytes.as_mut_ptr().cast(), ptr, size) < 0 {
            Err(Error::last_os_error())
        } else {
            Ok(bytes)
        };
        acl_free(ptr);
        result
    }
}

pub(in crate::macos_recovery) fn private(path: &Path) -> io::Result<()> {
    let dir = File::open(path)?;
    dir.set_permissions(fs::Permissions::from_mode(0o700))?;
    if !acl(&dir)?.is_empty() {
        return Err(Error::other(
            "Recovery folder inherited an ACL; no profile data copied",
        ));
    }
    Ok(())
}

fn attributes(file: &File) -> io::Result<Vec<Vec<u8>>> {
    let mut names = vec![0u8; 65536];
    // SAFETY: the kernel writes at most names.len() bytes to this live buffer.
    let len =
        unsafe { libc::flistxattr(file.as_raw_fd(), names.as_mut_ptr().cast(), names.len(), 0) };
    if len < 0 {
        return Err(Error::last_os_error());
    }
    let mut result = Vec::new();
    for name in names[..len as usize].split_inclusive(|&b| b == 0) {
        let key = CStr::from_bytes_with_nul(name).map_err(Error::other)?;
        // macOS assigns provenance to the creating process, not the payload.
        if key.to_bytes() == b"com.apple.provenance" {
            continue;
        }
        result.push(name.to_vec());
    }
    result.sort();
    Ok(result)
}

fn attribute(file: &File, name: &CStr) -> io::Result<Vec<u8>> {
    let fd = file.as_raw_fd();
    // SAFETY: first query the size, then pass a bounded live output buffer.
    unsafe {
        let n = libc::fgetxattr(fd, name.as_ptr(), std::ptr::null_mut(), 0, 0, 0);
        if n < 0 {
            return Err(Error::last_os_error());
        }
        if n > 16 * 1024 * 1024 {
            return Err(Error::other("Profile attribute too large to verify"));
        }
        let mut value = vec![0u8; n as usize];
        if libc::fgetxattr(
            fd,
            name.as_ptr(),
            value.as_mut_ptr().cast(),
            value.len(),
            0,
            0,
        ) != n
        {
            return Err(Error::other("Cannot verify profile attribute"));
        }
        Ok(value)
    }
}

pub(super) fn preserve(input: &File, output: &File) -> io::Result<()> {
    let src = input.metadata()?;
    let dst = output.metadata()?;
    if src.uid() != dst.uid()
        || src.gid() != dst.gid()
        || src.mode() & 0o7000 != 0
        || src.st_flags()
            & (libc::UF_IMMUTABLE | libc::UF_APPEND | libc::SF_IMMUTABLE | libc::SF_APPEND)
            != 0
    {
        return Err(Error::other(
            "Cannot safely preserve profile ownership or special mode",
        ));
    }
    let names = attributes(input)?;
    let original = acl(input)?;
    // SAFETY: both descriptors remain open. Copy only ACLs and attributes;
    // data and the existing exclusive lock are managed by the caller.
    if (!names.is_empty() || !original.is_empty())
        && unsafe {
            libc::fcopyfile(
                input.as_raw_fd(),
                output.as_raw_fd(),
                std::ptr::null_mut(),
                libc::COPYFILE_ACL | libc::COPYFILE_XATTR,
            )
        } != 0
    {
        return Err(Error::last_os_error());
    }
    output.set_permissions(src.permissions())?;
    let saved = output.metadata()?;
    if src.mode() != saved.mode()
        || src.uid() != saved.uid()
        || src.gid() != saved.gid()
        || original != acl(output)?
        || names != attributes(output)?
    {
        return Err(Error::other(
            "Profile permissions, ACL or attribute names changed during copy",
        ));
    }
    for name in names {
        let key = CStr::from_bytes_with_nul(&name).map_err(Error::other)?;
        if attribute(input, key)? != attribute(output, key)? {
            return Err(Error::other(
                "Profile extended attribute changed during copy; original retained",
            ));
        }
    }
    output.sync_all()
}
