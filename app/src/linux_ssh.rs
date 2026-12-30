//! User-scoped freedesktop registration and delivery to the first running shell.
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::Write,
    os::unix::{fs::MetadataExt, net::UnixDatagram},
    path::Path,
    process::Command,
};

const ID: &str = "netcatty-gpui-ssh.desktop";
const MIME: &str = "x-scheme-handler/ssh";
const JMS_MIME: &str = "x-scheme-handler/jms";
const TELNET_MIME: &str = "x-scheme-handler/telnet";
const MIMES: [&str; 3] = [MIME, JMS_MIME, TELNET_MIME];
const HEADER: &str = "[Desktop Entry]\nX-Netcatty-SSH=true\n";

fn desktop(exe: &Path) -> Result<String> {
    let path = exe.to_str().context("Non-UTF-8 executable path")?;
    ensure!(
        exe.is_absolute() && !path.contains(['\n', '\r', '\0']),
        "Invalid executable path"
    );
    let mut quoted = String::new();
    for c in path.chars() {
        match c {
            '%' => quoted.push('%'),
            '\\' => quoted.push_str(r"\\\"),
            '"' | '`' | '$' => quoted.push_str(r"\\"),
            _ => (),
        }
        quoted.push(c);
    }
    Ok(format!(
        "{HEADER}Type=Application\nName=Netcatty SSH\nNoDisplay=true\nExec=\"{quoted}\" --open-ssh %u\nMimeType={MIME};{JMS_MIME};{TELNET_MIME};\n"
    ))
}

// Preserve other handlers in their original order, including a replacement default.
fn associations(text: &str, enable: bool) -> String {
    let mut out = String::new();
    let mut defaults = false;
    let mut section = None;
    let mut inserted = [false; 3];
    for line in text.split_inclusive('\n') {
        if line.trim().starts_with('[') {
            defaults = line.trim() == "[Default Applications]";
            out.push_str(line);
            if defaults {
                section = Some(out.len());
            }
            continue;
        }
        if defaults {
            let matched = line.split_once('=').and_then(|(key, list)| {
                let idx = MIMES.iter().position(|m| *m == key.trim())?;
                Some((idx, list))
            });
            let Some((idx, list)) = matched else {
                out.push_str(line);
                continue;
            };
            let mime = MIMES[idx];
            if !enable && !list.split(';').any(|s| s.trim() == ID) {
                out.push_str(line);
                continue;
            }
            let mut ids: Vec<_> = list
                .split(';')
                .map(str::trim)
                .filter(|id| !id.is_empty() && *id != ID)
                .collect();
            if enable && !inserted[idx] {
                ids.insert(0, ID);
                inserted[idx] = true;
            }
            if !ids.is_empty() {
                out.push_str(&format!("{mime}={};\n", ids.join(";")));
            }
        } else {
            out.push_str(line);
        }
    }
    if enable {
        let mut entries = String::new();
        for (idx, mime) in MIMES.iter().enumerate() {
            if !inserted[idx] {
                entries.push_str(&format!("{mime}={ID};\n"));
            }
        }
        if !entries.is_empty() {
            if let Some(mut offset) = section {
                if !out[..offset].ends_with('\n') {
                    out.insert(offset, '\n');
                    offset += 1;
                }
                out.insert_str(offset, &entries);
            } else {
                out.push_str(&format!("\n[Default Applications]\n{entries}"));
            }
        }
    }
    out
}

fn read(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn replace(path: &Path, value: Option<&str>) -> Result<()> {
    if let Some(text) = value {
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        tmp.write_all(text.as_bytes())?;
        tmp.persist(path)?;
    } else if path.try_exists()? {
        fs::remove_file(path)?;
    }
    Ok(())
}

pub fn is_default() -> Result<bool> {
    let output = Command::new("gio")
        .env("LC_ALL", "C")
        .args(["mime", MIME])
        .output()?;
    ensure!(output.status.success(), "Cannot query the SSH handler");
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .next()
        .is_some_and(|l| l.split_whitespace().last() == Some(ID)))
}

pub fn register(enable: bool) -> Result<()> {
    if enable {
        runtime_dir()?;
    }
    let file = dirs::data_dir()
        .context("No data directory")?
        .join("applications")
        .join(ID);
    let mime = dirs::config_dir()
        .context("No config directory")?
        .join("mimeapps.list");
    ensure!(
        !file.is_symlink() && !mime.is_symlink(),
        "Refusing to replace a linked desktop configuration"
    );
    let old = read(&file)?;
    ensure!(
        old.as_ref().is_none_or(|s| s.starts_with(HEADER)),
        "Another application owns the desktop entry"
    );
    let before = read(&mime)?;
    let next = associations(before.as_deref().unwrap_or_default(), enable);
    let entry = if enable {
        Some(desktop(&std::env::current_exe()?)?)
    } else {
        None
    };
    replace(&file, entry.as_deref())?;
    let changed = before.as_deref().unwrap_or_default() != next;
    let result = (|| -> Result<()> {
        if changed {
            ensure!(
                read(&mime)? == before,
                "Desktop associations changed. Retry."
            );
            replace(&mime, Some(&next))?;
        }
        ensure!(
            is_default()? == enable,
            "Desktop did not accept the SSH handler change"
        );
        Ok(())
    })();
    if result.is_err() {
        replace(&file, old.as_deref())?;
        if changed && read(&mime)?.as_deref() == Some(next.as_str()) {
            replace(&mime, before.as_deref())?;
        }
    }
    result
}

pub struct Inbox(UnixDatagram, fs::File);

fn runtime_dir() -> Result<std::path::PathBuf> {
    let dir = dirs::runtime_dir().context("No XDG runtime directory")?;
    let meta = dir.metadata()?;
    ensure!(
        meta.uid() == fs::metadata("/proc/self")?.uid() && meta.mode() & 0o077 == 0,
        "Expected a private runtime directory"
    );
    Ok(dir)
}

pub fn start() -> Result<Option<Inbox>> {
    let dir = runtime_dir()?;
    let path = dir.join("netcatty-ssh.sock");
    let mut args = std::env::args_os().skip(1);
    let incoming = if args.next().as_deref() == Some(std::ffi::OsStr::new("--open-ssh")) {
        let url = args
            .next()
            .and_then(|v| v.into_string().ok())
            .context("Missing SSH URL")?;
        ensure!(valid(&url) && args.next().is_none(), "Invalid SSH URL");
        Some(url)
    } else {
        None
    };
    let lock = fs::File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(dir.join("netcatty-ssh.lock"))?;
    match lock.try_lock() {
        Ok(()) => {
            if path.try_exists()? {
                fs::remove_file(&path)?;
            }
            Ok(Some(Inbox(UnixDatagram::bind(path)?, lock)))
        }
        Err(std::fs::TryLockError::WouldBlock) => {
            if let Some(url) = incoming {
                UnixDatagram::unbound()?.send_to(url.as_bytes(), path)?;
                std::process::exit(0);
            }
            Ok(None)
        }
        Err(e) => Err(e.into()),
    }
}

fn valid(url: &str) -> bool {
    url.len() <= 8192
        && (url
            .get(..6)
            .is_some_and(|s| s.eq_ignore_ascii_case("ssh://") || s.eq_ignore_ascii_case("jms://"))
            || url
                .get(..9)
                .is_some_and(|s| s.eq_ignore_ascii_case("telnet://")))
}

impl Inbox {
    pub fn receive(self) -> async_channel::Receiver<String> {
        let (tx, rx) = async_channel::bounded(16);
        std::thread::spawn(move || {
            let Self(socket, _lock) = self;
            let mut buf = [0; 8193];
            while let Ok(n) = socket.recv(&mut buf) {
                if let Ok(url) = std::str::from_utf8(&buf[..n]) {
                    if valid(url) && tx.send_blocking(url.to_owned()).is_err() {
                        break;
                    }
                }
            }
        });
        rx
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restores_previous_and_keeps_replacement() {
        let old = "[Default Applications]\nx-scheme-handler/ssh=other.desktop;\n[Added Associations]\ntext/plain=editor.desktop;\n";
        let on = associations(old, true);
        assert_eq!(associations(&on, true), on);
        assert_eq!(associations(&on, false), old);
        let replaced = on.replace(&format!("{ID};"), "new.desktop;");
        assert_eq!(associations(&replaced, false), replaced);
    }

    #[test]
    fn inserts_only_in_defaults() {
        let text =
            "[Default Applications]\n[Added Associations]\nx-scheme-handler/ssh=other.desktop;\n";
        assert_eq!(associations(&associations(text, true), false), text);
        assert_eq!(
            associations("[Default Applications]", true),
            format!("[Default Applications]\n{MIME}={ID};\n{JMS_MIME}={ID};\n{TELNET_MIME}={ID};\n")
        );
    }
    #[test]
    fn single_url_argument() {
        let entry = desktop(Path::new("/opt/a b%u/app")).unwrap();
        assert!(entry.contains("Exec=\"/opt/a b%%u/app\" --open-ssh %u\n"));
        assert!(entry.contains("MimeType=x-scheme-handler/ssh;x-scheme-handler/jms;x-scheme-handler/telnet;\n"));
        assert!(desktop(Path::new("/a\nExec=bad")).is_err());
        assert!(valid("ssh://alice@example.com"));
        assert!(valid("SSH://alice@example.com:2222"));
        assert!(valid("jms://eyJ0b2tlbiI6InRlc3QifQ=="));
        assert!(valid("JMS://eyJ0b2tlbiI6InRlc3QifQ=="));
        assert!(valid("telnet://router.local:2323"));
        assert!(valid("TELNET://router.local"));
        assert!(!valid("http://example.com"));
        assert!(!valid("javascript:alert(1)"));
    }
}
