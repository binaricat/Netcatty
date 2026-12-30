use super::PathJailError;
use rustix::fs::{Mode, OFlags};
use std::os::fd::{AsFd, OwnedFd};
use std::path::Path;

pub(super) fn open_root(path: &Path) -> Result<OwnedFd, PathJailError> {
    #[cfg(target_os = "linux")]
    let root = rustix::fs::openat2(
        rustix::fs::CWD,
        path,
        OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
        rustix::fs::ResolveFlags::NO_SYMLINKS,
    );
    #[cfg(target_os = "macos")]
    let root = {
        // Apple's temp directory lives under the /var -> /private/var alias.
        let actual = path
            .strip_prefix("/var")
            .map(|rest| Path::new("/private/var").join(rest))
            .unwrap_or_else(|_| path.to_owned());
        rustix::fs::open(
            &actual,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOFOLLOW_ANY,
            Mode::empty(),
        )
    };
    root.map_err(|_| PathJailError::Denied)
}

pub(super) fn open_child(
    parent: impl AsFd,
    relative: &str,
    flags: OFlags,
    mode: Mode,
) -> Result<OwnedFd, PathJailError> {
    let flags = flags | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOCTTY;
    #[cfg(target_os = "linux")]
    let fd = {
        use rustix::fs::ResolveFlags;
        rustix::fs::openat2(
            parent,
            relative,
            flags,
            mode,
            ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
        )
    };
    #[cfg(target_os = "macos")]
    let fd = {
        // Paths are parsed into relative segments before this call. No symlinks
        // may be followed, including in intermediate directories.
        use rustix::fs::{fstat, openat};
        let device = fstat(&parent).map_err(|_| PathJailError::Denied)?.st_dev;
        let fd = openat(parent, relative, flags | OFlags::NOFOLLOW_ANY, mode);
        if let Ok(child) = &fd {
            if fstat(child).map_err(|_| PathJailError::Denied)?.st_dev != device {
                return Err(PathJailError::Denied);
            }
        }
        fd
    };
    fd.map_err(|err| match err {
        rustix::io::Errno::EXIST => PathJailError::Collision,
        rustix::io::Errno::NOENT => PathJailError::NotFound,
        _ => PathJailError::Denied,
    })
}
