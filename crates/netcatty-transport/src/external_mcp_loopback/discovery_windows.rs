//! A profile identifies a local pipe, never a persisted port or bearer.
use super::ExternalMcpLoopback;
use crate::windows_peer::same_user;
use std::{io, os::windows::io::AsRawHandle, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::{ClientOptions, ServerOptions},
    time::timeout,
};
use uuid::Uuid;
use windows_sys::Win32::System::Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId};
use zeroize::Zeroizing;

fn name(id: Uuid) -> String {
    format!(r"\\.\pipe\netcatty-mcp-{id}")
}

pub(super) struct Registration {
    id: Uuid,
    cancel: tokio_util::sync::CancellationToken,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Registration {
    fn drop(&mut self) {
        // Release the pipe before a new generation binds, even on runtime teardown.
        self.cancel.cancel();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl ExternalMcpLoopback {
    pub fn register_client_profile(
        &self,
        id: Uuid,
        runtime: &tokio::runtime::Handle,
    ) -> io::Result<()> {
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
        let _entered = runtime.enter();
        let mut options = ServerOptions::new();
        options.reject_remote_clients(true).access_inbound(false);
        let mut pipe = options.first_pipe_instance(true).create(name(id))?;
        options.first_pipe_instance(false);
        let cancel = self.child_token();
        let stopped = cancel.clone();
        let token = self.token.clone();
        let handle = runtime.clone();
        let worker = std::thread::Builder::new().spawn(move || {
            handle.block_on(async move {
                loop {
                    let accepted = tokio::select! {
                        biased;
                        _ = stopped.cancelled() => break,
                        result = pipe.connect() => result,
                    };
                    // Keep the name reserved while the client drains this reply.
                    let Ok(next) = options.create(name(id)) else {
                        break;
                    };
                    let mut pid = 0;
                    // SAFETY: the pipe owns the handle and pid is a live output slot.
                    if accepted.is_ok()
                        && unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut pid) } != 0
                        && same_user(pid).is_ok()
                    {
                        let reply =
                            Zeroizing::new(format!("{}\n{}", addr.port(), token.read().as_str()));
                        tokio::select! {
                            biased;
                            _ = stopped.cancelled() => break,
                            _ = timeout(Duration::from_secs(1), pipe.write_all(reply.as_bytes())) => (),
                        }
                    }
                    pipe = next;
                }
            });
        })?;
        *slot = Some(Registration {
            id,
            cancel,
            worker: Some(worker),
        });
        Ok(())
    }
}

pub(super) async fn resolve(profile: &str) -> io::Result<(u16, String)> {
    let id = Uuid::parse_str(profile).map_err(|_| io::ErrorKind::InvalidInput)?;
    // Concurrent clients can arrive between accept and creation of the next instance.
    // A missing or revoked profile must still fail immediately.
    let pipe = timeout(Duration::from_secs(1), async {
        loop {
            match ClientOptions::new().write(false).open(name(id)) {
                Err(e)
                    if e.raw_os_error()
                        == Some(windows_sys::Win32::Foundation::ERROR_PIPE_BUSY as i32) =>
                {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                result => break result,
            }
        }
    })
    .await??;
    let mut pid = 0;
    // SAFETY: the pipe owns the handle and pid is a live output slot.
    if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    same_user(pid)?;
    let mut reply = Zeroizing::new(String::new());
    timeout(
        Duration::from_secs(2),
        pipe.take(128).read_to_string(&mut reply),
    )
    .await??;
    let (port, token) = reply.split_once('\n').ok_or(io::ErrorKind::InvalidData)?;
    if token.len() != 64 || !token.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok((
        port.parse().map_err(|_| io::ErrorKind::InvalidData)?,
        token.to_owned(),
    ))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn profile_follows_rotation_and_releases_the_pipe_on_stop() {
    let first = ExternalMcpLoopback::new();
    let second = ExternalMcpLoopback::new();
    let id = Uuid::new_v4();
    let key = id.to_string();
    let handle = tokio::runtime::Handle::current();
    let port = first.start().await.unwrap().port();
    second.start().await.unwrap();
    first.register_client_profile(id, &handle).unwrap();
    assert!(second.register_client_profile(id, &handle).is_err());
    assert!(resolve(&Uuid::new_v4().to_string()).await.is_err());
    assert_eq!(resolve(&key).await.unwrap().0, port);
    let original = first.bearer_token();
    first.rotate_token();
    let current = resolve(&key).await.unwrap().1;
    assert!(current != original && current == first.bearer_token());
    first.stop();
    assert!(resolve(&key).await.is_err());
    second.register_client_profile(id, &handle).unwrap();
    assert!(resolve(&key).await.unwrap().1 == second.bearer_token());
    second.stop();
}
