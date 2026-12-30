use super::{read_frame, write_frame, LaunchIntent};
use std::{
    fs::File,
    io::{self, Read, Write},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{
        LocalFree, ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND, ERROR_NO_DATA, ERROR_PIPE_BUSY,
        ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE,
        INVALID_HANDLE_VALUE,
    },
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            SDDL_REVISION_1,
        },
        GetTokenInformation, TokenUser, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    },
    Storage::FileSystem::{
        CreateFileW, FlushFileBuffers, FILE_FLAG_FIRST_PIPE_INSTANCE, OPEN_EXISTING,
        PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
    },
    System::{
        Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId,
            PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
        },
        Threading::{
            GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
        },
    },
};

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

fn user_sid(process: HANDLE) -> io::Result<String> {
    // SAFETY: process is live for the call; token is initialized on success and
    // its sole owner closes it. GetTokenInformation's buffer is pointer-aligned.
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = OwnedHandle::from_raw_handle(token);
        let mut size = 0;
        GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut size);
        let mut buffer = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size,
            &mut size,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let mut text = null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut text) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut length = 0;
        while *text.add(length) != 0 {
            length += 1;
        }
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        LocalFree(text.cast());
        Ok(sid)
    }
}

fn identity(profile: u64) -> io::Result<(Vec<u16>, String)> {
    // SAFETY: the pseudo handle is valid for this process and must not be closed.
    let sid = user_sid(unsafe { GetCurrentProcess() })?;
    Ok((
        wide(&format!(r"\\.\pipe\netcatty-explorer-{profile:016x}-{sid}")),
        sid,
    ))
}

pub(crate) struct Server(File);

impl Server {
    pub(crate) fn bind(profile: u64) -> io::Result<Self> {
        let (name, sid) = identity(profile)?;
        // A protected DACL grants only the current user access, including when
        // the profile directory is on shared/removable media.
        let sddl = wide(&format!("D:P(A;;GA;;;{sid})"));
        // SAFETY: all pointers are live through their calls. Windows copies the
        // descriptor on creation; LocalFree releases it even if creation fails.
        unsafe {
            let mut descriptor = null_mut();
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let attributes = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            };
            let handle = CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                4096,
                4096,
                0,
                &attributes,
            );
            let error = io::Error::last_os_error();
            LocalFree(descriptor);
            if handle == INVALID_HANDLE_VALUE {
                return Err(error);
            }
            Ok(Self(File::from_raw_handle(handle)))
        }
    }

    pub(crate) fn listen(
        mut self,
        send: async_channel::Sender<Vec<LaunchIntent>>,
    ) -> io::Result<()> {
        loop {
            // SAFETY: this thread owns the synchronous pipe handle. A client can
            // connect between bind and this call (ERROR_PIPE_CONNECTED).
            if unsafe { ConnectNamedPipe(self.0.as_raw_handle(), null_mut()) } == 0 {
                let error = io::Error::last_os_error();
                match error.raw_os_error().map(|code| code as u32) {
                    Some(ERROR_PIPE_CONNECTED) => {}
                    Some(ERROR_NO_DATA | ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED) => {
                        // SAFETY: reset our pipe after a client exits before accept.
                        unsafe {
                            DisconnectNamedPipe(self.0.as_raw_handle());
                        }
                        continue;
                    }
                    _ => return Err(error),
                }
            }
            match read_frame(&mut self.0) {
                Ok(intents) => {
                    if send.send_blocking(intents).is_err() {
                        return Ok(());
                    }
                    // Acknowledge only after ownership passes to the primary.
                    if self.0.write_all(&[1]).is_ok() {
                        // SAFETY: wait for the client to read the acknowledgement
                        // before DisconnectNamedPipe discards unread pipe data.
                        unsafe {
                            FlushFileBuffers(self.0.as_raw_handle());
                        }
                    }
                }
                Err(_) => eprintln!("Invalid launch intent message"),
            }
            // SAFETY: reuse our single pipe instance for the next launch.
            unsafe {
                DisconnectNamedPipe(self.0.as_raw_handle());
            }
        }
    }
}

pub(crate) fn forward(profile: u64, intents: &[LaunchIntent]) -> io::Result<()> {
    let (name, sid) = identity(profile)?;
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut pipe = loop {
        // SAFETY: name is terminated; this is an existing synchronous pipe. The
        // identification level prevents the server from impersonating the client.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                null(),
                OPEN_EXISTING,
                SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                null_mut(),
            )
        };
        if handle != INVALID_HANDLE_VALUE {
            // SAFETY: take sole ownership of the newly opened pipe handle.
            break unsafe { File::from_raw_handle(handle) };
        }
        let error = io::Error::last_os_error();
        if !matches!(error.raw_os_error(), Some(code) if code == ERROR_FILE_NOT_FOUND as i32 || code == ERROR_PIPE_BUSY as i32)
            || Instant::now() >= deadline
        {
            return Err(error);
        }
        // primary.lock can precede pipe creation during startup. Retry only the
        // connection, never a message that might already have been dispatched.
        std::thread::sleep(Duration::from_millis(50));
    };
    // Authenticate the server before sending credentials: another Windows user
    // must not be able to pre-create this predictable pipe name and receive them.
    // SAFETY: the pipe is live; OpenProcess returns an owned handle. PID and
    // token buffers remain valid through each call and ownership closes handles.
    unsafe {
        let mut pid = 0;
        if GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) == 0 {
            return Err(io::Error::last_os_error());
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return Err(io::Error::last_os_error());
        }
        let process = OwnedHandle::from_raw_handle(process);
        if user_sid(process.as_raw_handle())? != sid {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Launch pipe user mismatch",
            ));
        }
    }
    write_frame(&mut pipe, intents)?;
    let mut ack = [0];
    pipe.read_exact(&mut ack)?;
    if ack != [1] {
        return Err(super::invalid_frame());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipe_delivers_multiple_launches_and_rejects_duplicate_server() {
        let profile = u64::from(std::process::id());
        let server = Server::bind(profile).unwrap();
        assert!(Server::bind(profile).is_err());
        // Connect and exit before the listener calls ConnectNamedPipe.
        let (name, _) = identity(profile).unwrap();
        // SAFETY: name is terminated and the successful handle is owned below.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                null(),
                OPEN_EXISTING,
                SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                null_mut(),
            )
        };
        assert_ne!(handle, INVALID_HANDLE_VALUE);
        // SAFETY: take sole ownership and close the client before listening.
        drop(unsafe { File::from_raw_handle(handle) });
        let (tx, rx) = async_channel::bounded(2);
        std::thread::spawn(move || server.listen(tx).unwrap());
        for _ in 0..2 {
            forward(
                profile,
                &[LaunchIntent {
                    raw_url: "ssh://user:fixture@example.com".into(),
                    tab_name: Some("tab".into()),
                    via_command_line: true,
                }],
            )
            .unwrap();
            let intents = rx.recv_blocking().unwrap();
            assert_eq!(intents.len(), 1);
            assert_eq!(intents[0].raw_url, "ssh://user:fixture@example.com");
            assert_eq!(intents[0].tab_name.as_deref(), Some("tab"));
            assert!(intents[0].via_command_line);
        }
    }

    #[test]
    fn secondary_waits_briefly_for_primary_pipe_startup() {
        let profile = u64::from(std::process::id()) + (1 << 32);
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            Server::bind(profile).unwrap().listen(tx).unwrap();
        });
        forward(profile, &[]).unwrap();
        assert!(rx.recv_blocking().unwrap().is_empty());
    }
}
