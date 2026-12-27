//! Printed archive names and fill-only shell commands (domain/terminalArchives.ts).
use std::ops::Range;

#[derive(Debug, PartialEq, Eq)]
pub struct ArchiveToken {
    /// UTF-8 byte range, including any enclosing quotes.
    pub span: Range<usize>,
    pub path: String,
}

fn format(path: &str) -> Option<&'static str> {
    let lower = path.to_ascii_lowercase();
    [
        (".tar.gz", "tar -xvzf"),
        (".tgz", "tar -xvzf"),
        (".tar.bz2", "tar -xvjf"),
        (".tbz2", "tar -xvjf"),
        (".tar.xz", "tar -xvJf"),
        (".tar", "tar -xvf"),
        (".zip", "unzip"),
    ]
    .into_iter()
    .find_map(|(suffix, cmd)| {
        (lower.len() > suffix.len() && lower.ends_with(suffix)).then_some(cmd)
    })
}

fn safe(path: &str, command: &str) -> bool {
    !path.starts_with('~')
        && !path.split('/').next().unwrap_or("").contains(':')
        && !path.contains(['\\', '!'])
        && !path.chars().any(char::is_control)
        && !(command == "unzip" && path.contains(['*', '?', '[']))
}

fn space(c: char) -> bool {
    c.is_ascii_whitespace() || c == '\x0b'
}

pub fn find_archive_tokens(line: &str) -> Vec<ArchiveToken> {
    let mut tokens = Vec::new();
    let mut chars = line.char_indices().peekable();
    while let Some((start, first)) = chars.next() {
        if space(first) {
            continue;
        }
        let close = match first {
            '\'' => Some('\''),
            '"' => Some('"'),
            '“' => Some('”'),
            '‘' => Some('’'),
            _ => None,
        };
        let path = if let Some(close) = close {
            let Some((end, _)) = chars.clone().find(|(_, c)| *c == close) else {
                while chars.next_if(|(_, c)| !space(*c)).is_some() {}
                continue;
            };
            while chars.next_if(|(i, _)| *i <= end).is_some() {}
            line[start + first.len_utf8()..end].to_string()
        } else {
            let mut path = String::new();
            let mut c = first;
            loop {
                if c == '\\' && chars.next_if(|(_, c)| *c == ' ').is_some() {
                    path.push(' ');
                } else {
                    path.push(c);
                }
                let Some((_, next)) = chars.next_if(|(_, c)| !space(*c)) else {
                    break;
                };
                c = next;
            }
            path
        };
        let end = chars.peek().map_or(line.len(), |(i, _)| *i);
        if format(&path).is_some_and(|cmd| safe(&path, cmd)) {
            tokens.push(ArchiveToken {
                span: start..end,
                path,
            });
        }
    }
    tokens
}

fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

impl ArchiveToken {
    /// Relative names require the directory from two agreeing OSC 7 markers.
    pub fn extract_command(&self, cwd: Option<&str>) -> Option<String> {
        let cmd = format(&self.path)?;
        if !safe(&self.path, cmd) {
            return None;
        }
        let absolute = if self.path.starts_with('/') {
            self.path.clone()
        } else {
            let cwd = cwd.filter(|cwd| cwd.starts_with('/'))?;
            format!("{cwd}/{}", self.path)
        };
        if !safe(&absolute, cmd) {
            return None;
        }
        let mut parts = Vec::new();
        for part in absolute.split('/') {
            match part {
                "" | "." => (),
                ".." => {
                    parts.pop();
                }
                _ => parts.push(part),
            }
        }
        let file = format!("/{}", parts.join("/"));
        let dir = file.rsplit_once('/')?.0;
        let flag = if cmd == "unzip" { "-d" } else { "-C" };
        Some(format!(
            "{cmd} {} {flag} {}",
            quote(&file),
            quote(if dir.is_empty() { "/" } else { dir })
        ))
    }
}

#[cfg(test)]
mod tests;
