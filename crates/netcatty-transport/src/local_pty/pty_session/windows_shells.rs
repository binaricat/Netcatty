use super::LocalShellInfo;
use std::ffi::OsStr;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::Duration;
use wait_timeout::ChildExt;
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE},
};

pub(super) fn discover() -> Vec<LocalShellInfo> {
    static CACHE: OnceLock<Vec<LocalShellInfo>> = OnceLock::new();
    CACHE.get_or_init(discover_installed).clone()
}

fn shell(id: &str, name: &str, path: PathBuf, args: &[&str]) -> LocalShellInfo {
    LocalShellInfo {
        id: id.into(),
        name: name.into(),
        path: path.to_string_lossy().into_owned(),
        args: args.iter().map(|s| (*s).to_owned()).collect(),
        is_default: false,
    }
}

fn env_path(name: &str, fallback: &str) -> PathBuf {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| fallback.into())
}

fn on_path(name: &str) -> Option<PathBuf> {
    let where_exe = env_path("SystemRoot", r"C:\Windows").join(r"System32\where.exe");
    let found = probe_lines(&where_exe, &[name]);
    let dirs = std::env::var_os("PATH").unwrap_or_default();
    let candidates = found
        .map(|lines| lines.into_iter().map(PathBuf::from).collect::<Vec<_>>())
        .unwrap_or_else(|| {
            std::env::split_paths(&dirs)
                .map(|dir| dir.join(name))
                .filter(|p| p.symlink_metadata().is_ok())
                .collect()
        });
    let alias_dir = std::env::var_os("LOCALAPPDATA")
        .map(|dir| PathBuf::from(dir).join(r"Microsoft\WindowsApps"));
    let mut alias = None;
    for candidate in candidates {
        if alias_dir.as_ref().is_some_and(|dir| {
            candidate.parent().is_some_and(|parent| {
                parent
                    .to_string_lossy()
                    .replace('/', "\\")
                    .eq_ignore_ascii_case(&dir.to_string_lossy().replace('/', "\\"))
            })
        }) {
            alias.get_or_insert(candidate);
        } else if candidate.is_file() {
            return Some(candidate);
        }
    }
    alias
}

fn registry_path(key: &str, field: &str) -> Option<PathBuf> {
    let value: String = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(key)
        .ok()?
        .get_value(field)
        .ok()?;
    Some(PathBuf::from(value))
}

fn probe_lines(exe: &Path, args: &[&str]) -> Option<Vec<String>> {
    let mut child = Command::new(exe)
        .args(args)
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let pipe = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut bytes = vec![];
        pipe.take(65537).read_to_end(&mut bytes).ok()?;
        (bytes.len() <= 65536).then_some(bytes)
    });
    let status = child.wait_timeout(Duration::from_secs(5));
    if !matches!(status, Ok(Some(_))) {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    if !status.ok().flatten()?.success() {
        return None;
    }
    let bytes = reader.join().ok()??;
    let text = if bytes.contains(&0) {
        let units: Vec<_> = bytes
            .chunks_exact(2)
            .map(|v| u16::from_le_bytes([v[0], v[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    let names: Vec<_> = text
        .lines()
        .map(|s| s.trim_matches('\u{feff}').trim())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    (!names.is_empty()).then_some(names)
}

fn wsl_registry_names() -> Vec<String> {
    let Ok(key) = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Lxss")
    else {
        return vec![];
    };
    key.enum_keys()
        .flatten()
        .filter_map(|k| {
            let name: String = key
                .open_subkey(k)
                .ok()?
                .get_value("DistributionName")
                .ok()?;
            (!name.is_empty()).then_some(name)
        })
        .collect()
}

fn discover_installed() -> Vec<LocalShellInfo> {
    let system = env_path("SystemRoot", r"C:\Windows").join("System32");
    let programs = env_path("ProgramFiles", r"C:\Program Files");
    let cmd = std::env::var_os("ComSpec")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .unwrap_or_else(|| "cmd.exe".into());
    let mut shells = vec![shell("cmd", "CMD", cmd, &[])];
    let ps = on_path("powershell.exe").or_else(|| {
        Some(system.join(r"WindowsPowerShell\v1.0\powershell.exe")).filter(|p| p.is_file())
    });
    if let Some(path) = ps {
        shells.push(shell(
            "powershell",
            "Windows PowerShell",
            path,
            &["-NoLogo"],
        ));
    }
    let pwsh = on_path("pwsh.exe")
        .or_else(|| {
            registry_path(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\pwsh.exe",
                "",
            )
            .filter(|p| p.is_file())
        })
        .or_else(|| Some(programs.join(r"PowerShell\7\pwsh.exe")).filter(|p| p.is_file()));
    if let Some(path) = pwsh {
        shells.push(shell("pwsh", "PowerShell 7", path, &["-NoLogo"]));
    }
    let wsl = system.join("wsl.exe");
    if wsl.is_file() {
        for name in probe_lines(&wsl, &["-l", "-q"]).unwrap_or_else(wsl_registry_names) {
            let slug: String = name
                .to_lowercase()
                .encode_utf16()
                .map(|c| match char::from_u32(c.into()) {
                    Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' => c,
                    _ => '-',
                })
                .collect();
            shells.push(shell(
                &format!("wsl-{slug}"),
                &format!("{name} (WSL)"),
                wsl.clone(),
                &["-d", &name],
            ));
        }
    }
    let bash = OsStr::new(r"bin\bash.exe");
    let git = [
        registry_path(r"SOFTWARE\GitForWindows", "InstallPath"),
        Some(programs.join("Git")),
        Some(env_path("ProgramFiles(x86)", r"C:\Program Files (x86)").join("Git")),
    ]
    .into_iter()
    .flatten()
    .map(|p| p.join(bash))
    .find(|p| p.is_file());
    if let Some(path) = git {
        shells.push(shell("git-bash", "Git Bash", path, &["--login", "-i"]));
    }
    let cygwin = registry_path(r"SOFTWARE\Cygwin\setup", "rootdir")
        .or_else(|| registry_path(r"SOFTWARE\WOW6432Node\Cygwin\setup", "rootdir"))
        .map(|p| p.join(bash))
        .filter(|p| p.is_file())
        .or_else(|| Some(PathBuf::from(r"C:\cygwin64\bin\bash.exe")).filter(|p| p.is_file()));
    if let Some(path) = cygwin {
        shells.push(shell("cygwin", "Cygwin", path, &["--login", "-i"]));
    }
    let default = ["pwsh", "powershell", "cmd"]
        .iter()
        .find_map(|id| shells.iter().position(|s| s.id == *id))
        .unwrap_or(0);
    shells[default].is_default = true;
    shells
}
