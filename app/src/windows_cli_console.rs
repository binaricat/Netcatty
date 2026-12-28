//! A desktop GUI must never allocate or attach a console at normal launch.
//! Explicit console CLI modes still support direct use from cmd/PowerShell,
//! while inherited stdin/stdout/stderr pipes and files keep their original handles.

use std::{ffi::OsString, path::Path, ptr};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
        SetLastError,
    },
    Storage::FileSystem::{
        CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TYPE_UNKNOWN, GetFileType,
        OPEN_EXISTING,
    },
    System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetConsoleCP, GetStdHandle, STD_ERROR_HANDLE,
        STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
    },
};

fn is_console_cli(args: &[OsString]) -> bool {
    args.get(1).and_then(|arg| arg.to_str()).is_some_and(|arg| {
        matches!(
            arg,
            "--tool-cli" | "--mcp-stdio" | "--check-bundled-assets" | "--ssh-bridge-proxy"
        )
    }) || args.iter().skip(1).any(|arg| arg == "--preview-electron")
        || args
            .first()
            .and_then(|arg| Path::new(arg).file_name())
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("netcatty-ssh-proxy"))
}

fn usable(handle: HANDLE) -> bool {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return false;
    }
    // FILE_TYPE_UNKNOWN can also describe a valid handle. In that case the
    // Windows error code is zero. Never discard a valid inherited pipe/file.
    unsafe {
        SetLastError(0);
        GetFileType(handle) != FILE_TYPE_UNKNOWN || GetLastError() == 0
    }
}

pub(super) fn attach_for_cli() {
    // The FIDO askpass helper's output belongs only to its redirected pipe;
    // do not expose an authentication response to a parent console.
    if std::env::var_os("NETCATTY_FIDO_ASKPASS_PIPE").is_some()
        || !is_console_cli(&std::env::args_os().collect::<Vec<_>>())
    {
        return;
    }
    const KINDS: [u32; 3] = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE];
    let inherited = KINDS.map(|kind| unsafe { GetStdHandle(kind) });
    if inherited.iter().copied().all(usable) {
        return;
    }
    // Attach only to an existing parent console. No AllocConsole and no new
    // window for GUI launches, or for a helper invoked with redirected stdio.
    if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) == 0 && GetConsoleCP() == 0 } {
        return;
    }
    for (index, (kind, original)) in KINDS.into_iter().zip(inherited).enumerate() {
        if usable(original) {
            // AttachConsole may replace standard handles; keep any valid
            // inherited redirection exactly as supplied by the caller.
            unsafe { SetStdHandle(kind, original) };
            continue;
        }
        if usable(unsafe { GetStdHandle(kind) }) {
            continue;
        }
        // With STARTF_USESTDHANDLES, AttachConsole can leave absent handles
        // unset. Fill just those slots from the already-attached console.
        let name: Vec<u16> = (if index == 0 { "CONIN$" } else { "CONOUT$" })
            .encode_utf16()
            .chain([0])
            .collect();
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                ptr::null(),
                OPEN_EXISTING,
                0,
                ptr::null_mut(),
            )
        };
        if usable(handle) && unsafe { SetStdHandle(kind, handle) } == 0 {
            unsafe { CloseHandle(handle) };
        }
        // On success the standard handle stays open for this CLI process.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(args: &[&str]) -> bool {
        is_console_cli(&args.iter().map(OsString::from).collect::<Vec<_>>())
    }

    #[test]
    fn only_explicit_console_cli_modes_can_attach() {
        for command in [
            "--tool-cli",
            "--mcp-stdio",
            "--check-bundled-assets",
            "--ssh-bridge-proxy",
            "--preview-electron",
        ] {
            assert!(mode(&["Netcatty.exe", command]));
        }
        assert!(mode(&["Netcatty.exe", "--other", "--preview-electron"]));
        assert!(mode(&["netcatty-ssh-proxy.exe", "qa.netcatty"]));
        for args in [
            &["Netcatty.exe"][..],
            &["Netcatty.exe", "--updated"],
            &["Netcatty.exe", "--open-ssh", "ssh://example.invalid"],
            &["netcatty-et-askpass.exe", "prompt"],
        ] {
            assert!(!mode(args));
        }
    }
}
