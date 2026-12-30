//! Stable, opt-in discovery for externally configured stdio clients. Never
//! serialize the current bearer into the client configuration or on disk.
use super::ExternalMcpLoopback;
use std::{
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, Read},
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt},
        net::UnixStream,
    },
    path::PathBuf,
    time::Duration,
};
use tokio::{io::AsyncWriteExt, net::UnixListener};
use uuid::Uuid;
use zeroize::Zeroizing;

fn directory() -> PathBuf {
    PathBuf::from(format!(
        "/tmp/netcatty-mcp-{}",
        rustix::process::geteuid().as_raw()
    ))
}

fn validate(dir: &std::path::Path) -> io::Result<()> {
    let meta = dir.symlink_metadata()?;
    if !meta.is_dir()
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.mode() & 0o077 != 0
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

pub(super) struct Registration {
    id: Uuid,
    path: PathBuf,
    _owner: File,
}

impl Drop for Registration {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

impl ExternalMcpLoopback {
    pub fn register_client_profile(
        &self,
        id: Uuid,
        runtime: &tokio::runtime::Handle,
    ) -> io::Result<()> {
        // Publish the socket and its HTTP address in the same server generation.
        let _lifecycle = self.lifecycle.lock();
        let mut slot = self.registration.write();
        let addr = self
            .address()
            .filter(|a| a.ip().is_loopback())
            .ok_or(io::ErrorKind::NotConnected)?;
        if let Some(existing) = slot.as_ref() {
            if existing.id == id {
                return Ok(());
            }
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let dir = directory();
        match DirBuilder::new().mode(0o700).create(&dir) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        validate(&dir)?;
        let path = dir.join(id.to_string());
        let owner = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path.with_extension("lock"))?;
        if !owner.metadata()?.is_file() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        owner.try_lock()?;
        if let Ok(meta) = path.symlink_metadata() {
            if !meta.file_type().is_socket() {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            fs::remove_file(&path)?;
        }
        let _entered = runtime.enter();
        let listener = UnixListener::bind(&path)?;
        let cancel = self.child_token();
        let token = self.token.clone();
        runtime.spawn(async move {
            loop {
                let incoming = tokio::select! {
                    biased;
                    _ = cancel.cancelled() => break,
                    accepted = listener.accept() => accepted,
                };
                let Ok((mut socket, _)) = incoming else { break };
                if !socket
                    .peer_cred()
                    .is_ok_and(|peer| peer.uid() == rustix::process::geteuid().as_raw())
                {
                    continue;
                }
                let reply = Zeroizing::new(format!("{}\n{}", addr.port(), token.read().as_str()));
                let _ = tokio::time::timeout(
                    Duration::from_secs(1),
                    socket.write_all(reply.as_bytes()),
                )
                .await;
            }
        });
        *slot = Some(Registration {
            id,
            path,
            _owner: owner,
        });
        Ok(())
    }
}

pub(super) fn resolve(profile: &str) -> io::Result<(u16, String)> {
    let id = Uuid::parse_str(profile).map_err(|_| io::ErrorKind::InvalidInput)?;
    let dir = directory();
    validate(&dir)?;
    let socket = UnixStream::connect(dir.join(id.to_string()))?;
    socket.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut reply = Zeroizing::new(String::new());
    socket.take(128).read_to_string(&mut reply)?;
    let (port, token) = reply.split_once('\n').ok_or(io::ErrorKind::InvalidData)?;
    if token.len() != 64 || !token.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok((
        port.parse().map_err(|_| io::ErrorKind::InvalidData)?,
        token.to_owned(),
    ))
}

#[cfg(test)]
#[path = "discovery_tests.rs"]
mod tests;
