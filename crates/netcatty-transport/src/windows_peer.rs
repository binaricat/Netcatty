//! Windows user boundary shared by the Explorer and MCP named pipes.
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

pub fn same_user(pid: u32) -> io::Result<()> {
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
