use std::path::{Path, PathBuf};
use windows_sys::Win32::{
    Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
    System::Diagnostics::ToolHelp::*,
};

pub(crate) struct GitBash {
    shell: PathBuf,
    wrapper: bool,
}

impl GitBash {
    pub(crate) fn for_program(program: &str) -> Option<Self> {
        let root = PathBuf::from(std::env::var_os("ProgramFiles")?).join("Git");
        let shell = root.join(r"usr\bin\bash.exe");
        let wrapper = Path::new(program) == root.join(r"bin\bash.exe");
        (wrapper || Path::new(program) == shell).then_some(Self { shell, wrapper })
    }

    pub(crate) async fn cwd(&self, pid: u32) -> Option<String> {
        let pid = if self.wrapper { bash_child(pid)? } else { pid };
        // MSYS PIDs differ from Win32 PIDs. Resolve the live shell through MSYS
        // procfs, without running a command in the terminal or parsing its output.
        let output = tokio::process::Command::new(&self.shell)
            .env_clear()
            .env("SystemRoot", std::env::var_os("SystemRoot")?)
            .env("LC_ALL", "C.UTF-8")
            .current_dir(self.shell.parent()?)
            .creation_flags(0x08000000)
            .kill_on_drop(true)
            .args([
                "--noprofile",
                "--norc",
                "-c",
                r#"
                for f in /proc/[0-9]*/winpid; do
                    [[ $(<"$f") == "$1" ]] || continue
                    cd -P "${f%/*}/cwd" && builtin pwd -W
                    exit
                done
                exit 1"#,
                "cwd",
                &pid.to_string(),
            ])
            .output()
            .await
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let path = std::str::from_utf8(&output.stdout)
            .ok()?
            .strip_suffix('\n')?
            .replace('/', "\\");
        super::valid(&path).then_some(path)
    }
}

// Git's bin/bash.exe is a launcher. Only accept its unique direct Bash child.
fn bash_child(parent: u32) -> Option<u32> {
    // SAFETY: the snapshot is owned here, the buffer has the required size,
    // and no pointers into it escape the iteration.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut entry = PROCESSENTRY32W::default();
        entry.dwSize = std::mem::size_of_val(&entry) as u32;
        let mut found = None;
        let name: Vec<_> = "bash.exe\0".encode_utf16().collect();
        let mut ok = Process32FirstW(snapshot, &mut entry);
        while ok != 0 {
            if entry.th32ParentProcessID == parent && entry.szExeFile.starts_with(&name) {
                if found.is_some() {
                    found = None;
                    break;
                }
                found = Some(entry.th32ProcessID);
            }
            ok = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
        found
    }
}
