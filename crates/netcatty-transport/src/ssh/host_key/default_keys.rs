//! Default identity discovery, matching sshAuthHelper.cjs. Only paths survive
//! the scan. The login flow opens a key when the server permits publickey.
use std::{fs, io::Read, path::Path};
use zeroize::Zeroizing;

pub(super) fn discover() -> Vec<String> {
    dirs::home_dir()
        .map(|home| scan(&home.join(".ssh")))
        .unwrap_or_default()
}

fn scan(dir: &Path) -> Vec<String> {
    let Ok(files) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut keys: Vec<_> = files
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let suffix = name.strip_prefix("id_")?;
            if suffix.is_empty()
                || !suffix
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            {
                return None;
            }
            let encrypted = key_header(&entry.path())?;
            let rank = match name.as_str() {
                "id_ed25519" => 0,
                "id_ecdsa" => 1,
                "id_rsa" => 2,
                _ => 3,
            };
            Some((encrypted, rank, name))
        })
        .collect();
    // Try usable keys before prompting for a locked default identity.
    keys.sort_unstable();
    keys.into_iter()
        .filter_map(|(_, _, name)| dir.join(name).to_str().map(str::to_owned))
        .collect()
}

fn key_header(path: &Path) -> Option<bool> {
    if !path.is_file() {
        return None;
    }
    // Avoid loading unrelated large id_* files or retaining key material.
    let mut buf = Zeroizing::new([0u8; 1024]);
    let n = fs::File::open(path).ok()?.read(&mut *buf).ok()?;
    let header = std::str::from_utf8(&buf[..n])
        .ok()?
        .trim_start_matches(['\u{feff}', ' ', '\t', '\r', '\n']);
    let first = header.lines().next()?;
    if first.starts_with("PuTTY-User-Key-File-") {
        return header.lines().find_map(|line| {
            line.strip_prefix("Encryption:")
                .map(|mode| mode.trim() != "none")
        });
    }
    if !first.starts_with("-----BEGIN ") || !first.contains("PRIVATE KEY-----") {
        return None;
    }
    if let Some(body) = header.strip_prefix("-----BEGIN OPENSSH PRIVATE KEY-----") {
        // Only the public cipher-name header is needed, never the private payload.
        use base64::Engine;
        let mut encoded = [0; 32];
        let mut chars = body.bytes().filter(|b| !b.is_ascii_whitespace());
        for b in &mut encoded {
            *b = chars.next()?;
        }
        let mut prefix = [0; 24];
        base64::engine::general_purpose::STANDARD
            .decode_slice(encoded, &mut prefix)
            .ok()?;
        if !prefix.starts_with(b"openssh-key-v1\0") {
            return None;
        }
        return Some(!prefix[15..].starts_with(b"\0\0\0\x04none"));
    }
    Some(
        first.contains("ENCRYPTED")
            || header.contains("DEK-Info:")
            || (header.contains("Proc-Type:") && header.contains("ENCRYPTED")),
    )
}

#[cfg(test)]
#[path = "default_keys_tests.rs"]
mod tests;
