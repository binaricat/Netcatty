//! Visible POSIX prompt cwd for path completion (04e-076).
fn usable(token: &str) -> bool {
    token.starts_with('/') || token == "~" || token.starts_with("~/")
}

fn extract(prompt: &str) -> Option<&str> {
    let prompt = prompt.trim_end();
    let body = prompt.strip_suffix(['#', '$', '%', '>']).unwrap_or(prompt);
    // Match user@host:/cwd and bracketed [user@host /cwd] before looking
    // through individual tokens of decorated prompts.
    // A prefix may contain colons (time or IPv6), as may the path.
    // Use the first colon introducing a usable path in the final token.
    let last = body.rsplit(char::is_whitespace).next()?;
    for (index, _) in last.match_indices(':') {
        let path = &last[index + 1..];
        if usable(path) && !path.contains(']') {
            return Some(path);
        }
    }
    if let Some((_, path)) = body.strip_suffix(']').and_then(|s| s.rsplit_once(char::is_whitespace)) {
        if usable(path) && !path.contains(']') {
            return Some(path);
        }
    }
    if usable(last) && !last.contains(']') {
        return Some(last);
    }
    body.split_whitespace()
        .rev()
        .map(|s| s.trim_start_matches(['(', '[', '{', ':']).trim_end_matches([')', ']', '}', ':']))
        .find(|s| usable(s))
}

/// Only pin paths for remote listings. A local PTY has a verified process
/// directory, and terminal output must never redirect a local filesystem read.
pub(crate) fn listing_base(prompt: &str, os: &str, protocol: &str) -> Option<String> {
    if protocol == "local" || os == "windows" {
        return None;
    }
    let path = extract(prompt)?;
    // shouldPreferRemoteShellCwd keeps Linux ~ prompts relative to the
    // server-side shell. Absolute prompt paths take precedence over OSC 7.
    if path.chars().any(char::is_control) || (os == "linux" && !path.starts_with('/')) {
        return None;
    }
    Some(path.to_owned())
}
