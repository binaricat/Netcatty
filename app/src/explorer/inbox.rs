//! The per-profile lock publishes only a pipe address. Even Explorer arguments
//! can be password operands, so no part of a launch is ever spooled to disk.
use super::requests::Request;
use netcatty_domain::launch_args::{collect_launch_intents, LaunchIntent};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions},
    time::timeout,
};
use windows_sys::Win32::System::Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId};

const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_BYTES: usize = 1024 * 1024;
pub(super) struct Batch {
    pub requests: Vec<Request>,
    pub intents: Vec<LaunchIntent>,
}

fn file(path: &Path) -> io::Result<File> {
    File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

fn address(id: uuid::Uuid) -> String {
    format!(r"\\.\pipe\netcatty-launch-{id}")
}

/// Start accepting before profile authorization or GPUI startup. Cold links
/// are already collected by boot_workspace, so enqueue only cold Explorer work.
pub(super) fn start(
    dir: &Path,
    argv: &[String],
    cwd: &Path,
) -> io::Result<Option<async_channel::Receiver<Batch>>> {
    // Resolve relative Explorer paths in the caller. A flag-shaped password
    // must not also be interpreted as a request to open a local terminal.
    let mut explorer = argv.to_vec();
    netcatty_domain::launch_args::redact_launch_passwords(&mut explorer);
    let requests = super::requests::parse(explorer.get(1..).unwrap_or_default(), cwd);
    fs::create_dir_all(dir)?;
    let mut guard = file(&dir.join("requests.lock"))?;
    guard.lock()?;
    let lease = file(&dir.join("primary.lock"))?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    match lease.try_lock() {
        Ok(()) => {
            let id = uuid::Uuid::new_v4();
            let name = address(id);
            let pipe = {
                let _entered = runtime.enter();
                ServerOptions::new()
                    .first_pipe_instance(true)
                    .reject_remote_clients(true)
                    .create(&name)?
            };
            guard.set_len(0)?;
            guard.write_all(&std::process::id().to_le_bytes())?;
            guard.write_all(id.as_bytes())?;
            let (tx, rx) = async_channel::bounded(32);
            if !requests.is_empty() {
                let _ = tx.try_send(Batch {
                    requests,
                    intents: vec![],
                });
            }
            std::thread::Builder::new().spawn(move || {
                let _lease = lease;
                runtime.block_on(async {
                    tokio::select! {
                        _ = tx.closed() => (),
                        _ = listen(pipe, &name, &tx) => {
                            eprintln!("Launch listener stopped");
                            // Keep the lease while this profile is still in use.
                            tx.closed().await;
                        }
                    }
                });
            })?;
            Ok(Some(rx))
        }
        Err(fs::TryLockError::WouldBlock) => {
            runtime.block_on(async {
                timeout(TIMEOUT, forward(&mut guard, requests, argv)).await
            })??;
            Ok(None)
        }
        Err(fs::TryLockError::Error(e)) => Err(e),
    }
}

async fn forward(guard: &mut File, requests: Vec<Request>, argv: &[String]) -> io::Result<()> {
    let mut pid = [0; 4];
    let mut id = [0; 16];
    guard.read_exact(&mut pid)?;
    guard.read_exact(&mut id)?;
    let mut pipe = ClientOptions::new().open(address(uuid::Uuid::from_bytes(id)))?;
    let mut server = 0;
    // SAFETY: pipe owns the handle and server is a live output slot.
    if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut server) } == 0
        || server != u32::from_le_bytes(pid)
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    same_user(server)?;
    let data = serde_json::to_vec(&(requests, argv)).map_err(|_| io::ErrorKind::InvalidInput)?;
    if data.len() > MAX_BYTES {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    pipe.write_u32(data.len() as u32).await?;
    pipe.write_all(&data).await?;
    if pipe.read_u8().await? != 1 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

async fn listen(
    mut pipe: NamedPipeServer,
    name: &str,
    tx: &async_channel::Sender<Batch>,
) -> io::Result<()> {
    loop {
        pipe.connect().await?;
        // Make the next instance available before acknowledging this writer.
        let next = ServerOptions::new()
            .reject_remote_clients(true)
            .create(name)?;
        let _ = timeout(TIMEOUT, receive(&mut pipe, tx)).await;
        pipe = next;
    }
}

async fn receive(pipe: &mut NamedPipeServer, tx: &async_channel::Sender<Batch>) -> io::Result<()> {
    let mut pid = 0;
    // SAFETY: the connected pipe and output slot remain live for the call.
    if unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut pid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    same_user(pid)?;
    let len = pipe.read_u32().await? as usize;
    if len > MAX_BYTES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut data = vec![0; len];
    pipe.read_exact(&mut data).await?;
    let (requests, argv): (Vec<Request>, Vec<String>) =
        serde_json::from_slice(&data).map_err(|_| io::ErrorKind::InvalidData)?;
    let intents = collect_launch_intents(&argv);
    tx.try_send(Batch { requests, intents })
        .map_err(|_| io::ErrorKind::WouldBlock)?;
    pipe.write_u8(1).await?;
    pipe.flush().await
}

fn same_user(pid: u32) -> io::Result<()> {
    use windows_sys::Win32::{
        Security::{
            EqualSid, GetTokenInformation, TokenUser, SECURITY_MAX_SID_SIZE, TOKEN_QUERY,
            TOKEN_USER,
        },
        System::Threading::{
            GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
        },
    };
    #[repr(C)]
    #[derive(Default)]
    struct User {
        info: TOKEN_USER,
        // The SID pointer returned by GetTokenInformation points into this buffer.
        sid: [u32; SECURITY_MAX_SID_SIZE as usize / 4],
    }
    // SAFETY: owned handles close once, and neither output buffer moves until
    // EqualSid has consumed both embedded pointers. No impersonation needed.
    unsafe {
        let peer = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if peer.is_null() {
            return Err(io::Error::last_os_error());
        }
        let peer = OwnedHandle::from_raw_handle(peer);
        let mut local = User::default();
        let mut remote = User::default();
        for (process, user) in [
            (GetCurrentProcess(), &mut local),
            (peer.as_raw_handle(), &mut remote),
        ] {
            let mut token = std::ptr::null_mut();
            if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
                return Err(io::Error::last_os_error());
            }
            let token = OwnedHandle::from_raw_handle(token);
            let mut len = 0;
            if GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                std::ptr::from_mut(user).cast(),
                std::mem::size_of::<User>() as u32,
                &mut len,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        if EqualSid(local.info.User.Sid, remote.info.User.Sid) == 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_launch_preserves_order_and_policy_without_spooling_secrets() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let open = |dir: &Path, args: &[&str]| {
            let argv = std::iter::once("Netcatty.exe")
                .chain(args.iter().copied())
                .map(str::to_owned)
                .collect::<Vec<_>>();
            start(dir, &argv, dir).unwrap()
        };
        let rx = open(root.path(), &["ssh://cold"]).unwrap();
        let isolated = open(other.path(), &[]).unwrap();
        assert!(rx.is_empty()); // boot_workspace owns cold links
        for args in [
            &[
                "ssh://user:sentinel@host:2222",
                "telnet://second",
                "jms://third",
            ][..],
            &[
                "-newtab",
                "gateway",
                "-ssh",
                "-pw",
                "--open-terminal-shell=sentinel",
                "user@host",
                "-P",
                "2222",
            ],
            &["-title", "ignored", "-ssh", "user@host"],
            &[
                "/SSH2",
                "/L",
                "user",
                "/PASSWORD",
                "sentinel",
                "/N",
                "CRT",
                "host",
            ],
            &[
                "--",
                "--open-terminal-path=.",
                "--open-terminal-shell",
                "pwsh",
            ],
            &[],
        ] {
            assert!(open(root.path(), args).is_none());
        }
        let links = rx.try_recv().unwrap().intents;
        assert_eq!(links.len(), 3);
        assert!(links.iter().all(|i| !i.via_command_line));
        assert!(links[0].raw_url.ends_with("@host:2222"));
        assert!(links[1].raw_url.starts_with("telnet:"));
        assert!(links[2].raw_url.starts_with("jms:"));
        for title in [Some("gateway"), None, Some("CRT")] {
            let batch = rx.try_recv().unwrap();
            assert!(batch.requests.is_empty());
            assert_eq!(batch.intents.len(), 1);
            assert!(batch.intents[0].via_command_line);
            assert_eq!(batch.intents[0].tab_name.as_deref(), title);
        }
        let explorer = rx.try_recv().unwrap();
        assert!(explorer.intents.is_empty());
        assert_eq!(explorer.requests.len(), 1);
        assert_eq!(explorer.requests[0].path.as_deref(), Some(root.path()));
        assert_eq!(explorer.requests[0].shell.as_deref(), Some("pwsh"));
        let wake = rx.try_recv().unwrap();
        assert!(wake.intents.is_empty() && wake.requests.is_empty());
        assert!(rx.is_empty() && isolated.is_empty());
        assert!(!root.path().join("terminal-requests.json").exists());
        let bytes = fs::read(root.path().join("requests.lock")).unwrap();
        assert!(!bytes.windows(8).any(|s| s == b"sentinel"));
    }
}
