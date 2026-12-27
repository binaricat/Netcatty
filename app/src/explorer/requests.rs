use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    pub path: Option<PathBuf>,
    pub shell: Option<String>,
}

impl Request {
    pub(crate) fn valid(&self) -> bool {
        (self.shell.is_some() || self.path.is_some())
            && self.shell.as_deref().is_none_or(|v| {
                !v.is_empty() && v.encode_utf16().count() <= 4096 && !v.contains(char::is_control)
            })
            && self
                .path
                .as_ref()
                .is_none_or(|p| p.is_absolute() && p.is_dir())
    }
}

fn value(raw: &str) -> &str {
    let raw = raw.trim();
    for quote in ['"', '\''] {
        if let Some(s) = raw.strip_prefix(quote).and_then(|s| s.strip_suffix(quote)) {
            return s.trim();
        }
    }
    raw
}

fn normalize(token: &str) -> &str {
    let raw = value(token);
    let path = if raw.len() > 1 && !raw.ends_with("..") {
        raw.strip_suffix('.').unwrap_or(raw)
    } else {
        raw
    };
    if matches!(path.as_bytes(),[drive,b':',b'/'|b'\\'] if drive.is_ascii_alphabetic())
        || path.len() <= 1
    {
        return path;
    }
    path.trim_end_matches(['/', '\\'])
}

fn resolve(input: &str, base: &Path) -> Option<PathBuf> {
    let path = if input == "~" {
        dirs::home_dir()?
    } else if let Some(suffix) = input.strip_prefix("~/") {
        dirs::home_dir()?.join(suffix)
    } else {
        base.join(input)
    };
    let path = std::path::absolute(path).ok()?;
    let metadata = path.metadata().ok()?;
    if metadata.is_dir() {
        Some(path)
    } else if metadata.is_file() {
        Some(path.parent()?.into())
    } else {
        None
    }
}

const PATH: &str = "--open-terminal-path";
const SHELL: &str = "--open-terminal-shell";
fn flag(s: &str) -> bool {
    matches!(s.split_once('=').map_or(s, |p| p.0), PATH | SHELL)
}

pub(super) fn parse(args: &[String], base: &Path) -> Vec<Request> {
    let mut requests = vec![];
    let mut current = Request::default();
    let flush = |current: &mut Request, items: &mut Vec<Request>| {
        let mut req = std::mem::take(current);
        if let Some(path) = req.path.as_ref() {
            let Some(path) = path.to_str().and_then(|v| resolve(v, base)) else {
                return;
            };
            req.path = Some(path);
        }
        if req.valid() {
            items.push(req)
        }
    };
    let mut iter = args.iter().map(String::as_str).peekable();
    while let Some(arg) = iter.next() {
        if !flag(arg) {
            continue;
        }
        let (key, raw) = arg
            .split_once('=')
            .unwrap_or_else(|| (arg, iter.next_if(|s| !flag(s)).unwrap_or("")));
        if (key == PATH && current.path.is_some()) || (key == SHELL && current.shell.is_some()) {
            flush(&mut current, &mut requests)
        }
        if key == PATH {
            let path = normalize(raw);
            if !path.is_empty() {
                current.path = Some(path.into())
            }
        } else {
            let shell = value(raw);
            if !shell.is_empty()
                && shell.encode_utf16().count() <= 4096
                && !shell.contains(char::is_control)
            {
                current.shell = Some(shell.into())
            }
        }
    }
    flush(&mut current, &mut requests);
    requests
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explorer_windows_tokens_and_ordered_requests() {
        assert_eq!(normalize(r#""C:\.""#), r"C:\");
        assert_eq!(normalize(r"'C:\A B.'"), r"C:\A B");
        assert_eq!(normalize(r"\\server\share\."), r"\\server\share");
        assert_eq!(normalize(".."), "..");
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("资料 A");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("file"), b"").unwrap();
        let parsed = parse(
            &[
                "--",
                "--open-terminal-path=资料 A.",
                SHELL,
                "pwsh",
                PATH,
                "资料 A/file",
                PATH,
                "missing",
                SHELL,
                "cmd",
                SHELL,
                "pwsh",
            ]
            .map(str::to_owned),
            root.path(),
        );
        assert_eq!(
            parsed,
            vec![
                Request {
                    path: Some(dir.clone()),
                    shell: Some("pwsh".into())
                },
                Request {
                    path: Some(dir),
                    shell: None
                },
                Request {
                    path: None,
                    shell: Some("pwsh".into())
                },
            ]
        );
    }
}
