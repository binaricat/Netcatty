//! OSC 7337 permits preset IDs and a remote path only. No commands, arguments or local paths.
use base64::{
    engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD},
    Engine,
};
use gpui_kit::{App, EntityId};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Osc7337Target {
    pub path: String,
    pub editor: Option<&'static str>,
    pub kind: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Osc7337Origin {
    pub source: EntityId,
    pub attempt: u64,
    pub host_key: String,
    pub editor: String,
    pub kind: &'static str,
}

pub type Osc7337Handler = Arc<dyn Fn(&str, EntityId, u64, Osc7337Target, &mut App) + Send + Sync>;

fn percent_decode(input: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut bytes = input.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let hi = (bytes.next()? as char).to_digit(16)?;
            let lo = (bytes.next()? as char).to_digit(16)?;
            out.push((hi * 16 + lo) as u8);
        } else {
            out.push(byte);
        }
    }
    String::from_utf8(out).ok()
}

fn valid(path: &str) -> bool {
    !path.is_empty() && path.encode_utf16().count() <= 2048 && !path.contains(char::is_control)
}

fn normalize(raw: &str, cwd: Option<&str>) -> Option<String> {
    if !valid(raw) {
        return None;
    }
    let absolute = |p: &str| p.starts_with('/') || p == "~" || p.starts_with("~/");
    let windows =
        matches!(raw.as_bytes(),[letter,b':',b'/'|b'\\',..] if letter.is_ascii_alphabetic());
    let path = if windows {
        raw.replace('\\', "/")
    } else if absolute(raw) {
        raw.to_owned()
    } else {
        let base = cwd.filter(|base| absolute(base) && valid(base))?;
        format!("{base}/{raw}")
    };
    let (root, body) = if windows {
        path.split_at(2)
    } else if path.starts_with('~') {
        path.split_at(1)
    } else {
        ("", path.as_str())
    };
    let mut parts = Vec::new();
    for part in body.split('/') {
        match part {
            "." | "" => {}
            ".." => {
                if parts.pop().is_none() && root == "~" {
                    return None;
                }
            }
            _ => parts.push(part),
        }
    }
    let suffix = parts.join("/");
    let result = if windows {
        format!("/{root}/{suffix}")
    } else if root == "~" && suffix.is_empty() {
        "~".to_owned()
    } else {
        format!("{root}/{suffix}")
    };
    valid(&result).then_some(result)
}

pub(super) fn parse(data: &str, cwd: Option<&str>) -> Option<Osc7337Target> {
    if data.len() > 4096 || data.contains(char::is_control) {
        return None;
    }
    let mut fields = data.split(';');
    if fields.next()? != "open-editor" {
        return None;
    }
    let mut editor = None;
    let mut kind = "auto";
    let mut path = None;
    let mut seen = 0;
    for field in fields.filter(|f| !f.is_empty()) {
        let (key, val) = field.split_once('=')?;
        let bit = match key {
            "v" if val == "1" => 1,
            "editor" => {
                editor = match val {
                    "" | "default" => None,
                    _ => Some(
                        ["zed", "vscode", "cursor", "windsurf", "custom"]
                            .into_iter()
                            .find(|id| *id == val)?,
                    ),
                };
                2
            }
            "kind" => {
                kind = ["auto", "file", "dir"].into_iter().find(|id| *id == val)?;
                4
            }
            "path" => {
                path = Some(percent_decode(val)?);
                8
            }
            "path_b64" => {
                let bytes = URL_SAFE_NO_PAD
                    .decode(val)
                    .or_else(|_| URL_SAFE.decode(val))
                    .ok()?;
                path = Some(String::from_utf8(bytes).ok()?);
                8
            }
            _ => return None,
        };
        if seen & bit != 0 {
            return None;
        }
        seen |= bit;
    }
    Some(Osc7337Target {
        path: normalize(&path?, cwd)?,
        editor,
        kind,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn osc7337_electron_payloads_and_cwd() {
        let encoded = URL_SAFE_NO_PAD.encode("项目/../目录 A");
        let target = parse(
            &format!("open-editor;v=1;editor=cursor;kind=dir;path_b64={encoded}"),
            Some("/var/log"),
        )
        .unwrap();
        assert_eq!(
            target,
            Osc7337Target {
                path: "/var/log/目录 A".into(),
                editor: Some("cursor"),
                kind: "dir"
            }
        );
        let target = parse("open-editor;path=%2Fetc%2Fa%3Bb+%20x", None).unwrap();
        assert_eq!(target.path, "/etc/a;b+ x");
        assert_eq!((target.editor, target.kind), (None, "auto"));
        assert_eq!(
            parse(r"open-editor;path=C:\src\..\test", None)
                .unwrap()
                .path,
            "/C:/test"
        );
        assert_eq!(
            parse("open-editor;path=../file", Some("~/src"))
                .unwrap()
                .path,
            "~/file"
        );
    }
    #[test]
    fn osc7337_rejects_malformed_unsafe_and_ambiguous_requests() {
        for payload in [
            "/etc/file",
            "open-editor;path=x",
            "open-editor;path=~/../x",
            "open-editor;path=/x%0a",
            "open-editor;path=/x%00",
            "open-editor;path=/x%a",
            "open-editor;path_b64=//8",
            "open-editor;path_b64=_w",
            "open-editor;v=2;path=/x",
            "open-editor;path=/x;command=bad",
            "open-editor;editor=bin;path=/x",
            "open-editor;path=/x;kind=bad",
            "open-editor;path=/x;path_b64=L3k",
            "open-editor;path=/a;path=/b",
        ] {
            assert!(parse(payload, None).is_none(), "{payload}");
        }
        assert!(parse(&format!("open-editor;path=/{}", "a".repeat(2048)), None).is_none());
        assert!(parse(&format!("open-editor;path=/{}", "%61".repeat(1400)), None).is_none());
        assert!(parse("open-editor;path=x", Some("/a\nb")).is_none());
    }
}
