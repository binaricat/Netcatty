//! Application updates never stage, replace or recover user data.
use std::fs::{self, File};
use std::io::{self, Error};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

#[path = "upgrade_macos/install.rs"]
pub(crate) mod install;

pub(crate) const SUPERVISED: &str = "--confirm-app-update";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LaunchFailure {
    Startup,
    UnverifiedBuild,
    MissingProfile,
    InterruptedRestore,
    Storage,
    Update,
}

pub(crate) fn check_application() -> Result<bool, LaunchFailure> {
    let exe = std::env::current_exe()
        .and_then(|path| path.canonicalize())
        .map_err(|_| LaunchFailure::Startup)?;
    if !exe.ends_with(install::MAIN) {
        return Ok(false);
    }
    let app = exe.ancestors().nth(3).ok_or(LaunchFailure::Startup)?;
    install::validate_bundle(app).map_err(|_| LaunchFailure::UnverifiedBuild)?;
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new(SUPERVISED)) {
        // The installer holds both bundle locks until the first usable window.
        channel()
            .and_then(|socket| socket.peer_addr())
            .map_err(|_| LaunchFailure::Update)?;
        return Ok(true);
    }
    static BUNDLE: std::sync::OnceLock<File> = std::sync::OnceLock::new();
    let lock = File::open(app).map_err(|_| LaunchFailure::Startup)?;
    lock.try_lock_shared().map_err(|_| LaunchFailure::Startup)?;
    let _ = BUNDLE.set(lock);
    Ok(false)
}

fn channel() -> io::Result<UnixStream> {
    Ok(UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?))
}

pub(crate) fn commit_healthy() -> Result<(), String> {
    use std::io::Write;
    channel()
        .and_then(|mut socket| socket.write_all(b"1"))
        .map_err(|e| e.to_string())
}
