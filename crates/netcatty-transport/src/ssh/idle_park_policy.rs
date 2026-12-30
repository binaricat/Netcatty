//! Policy for parking an authenticated SSH transport after the last shell closes
//! (`electron/bridges/sshIdleParkPolicy.cjs`).
//!
//! Some bastions (such as QiZhi `TERM-SSHD`) bind the TCP/SSH connection to the
//! first interactive session: accepting a second session channel on a parked
//! connection and then immediately exiting 0.

/// How long an idle-park reconnect may wait for a reused shell to stay open (ms).
pub const DEFAULT_REUSED_SHELL_LIVENESS_MS: u64 = 350;

/// Strips a leading `SSH-2.0-` or `SSH-1.99-` prefix (case-insensitive) and trims whitespace.
pub fn normalize_remote_ssh_version(remote_ssh_version: &str) -> &str {
    let trimmed = remote_ssh_version.trim();
    let lower = trimmed.as_bytes();
    if lower.len() >= 8 && lower[..8].eq_ignore_ascii_case(b"SSH-2.0-") {
        &trimmed[8..]
    } else if lower.len() >= 9 && lower[..9].eq_ignore_ascii_case(b"SSH-1.99-") {
        &trimmed[9..]
    } else {
        trimmed
    }
}

/// Whether this daemon can host a new interactive shell on a parked transport.
/// Unknown banners return true; those go through a post-open liveness check.
pub fn remote_allows_idle_parked_shell_reuse(remote_ssh_version: &str) -> bool {
    let software = normalize_remote_ssh_version(remote_ssh_version);
    !contains_ascii_ignore_case(software, "TERM-SSHD")
}

/// Idle-park reconnects to unknown banners wait briefly to see if the new shell
/// dies immediately. OpenSSH and Dropbear multiplex cleanly and skip it.
pub fn remote_needs_reused_shell_liveness_check(remote_ssh_version: &str) -> bool {
    if !remote_allows_idle_parked_shell_reuse(remote_ssh_version) {
        return true;
    }
    let software = normalize_remote_ssh_version(remote_ssh_version);
    if software.is_empty() {
        return true;
    }
    if starts_with_openssh(software) || starts_with_ascii_ignore_case(software, "dropbear") {
        return false;
    }
    true
}

/// Idle park is not the only "last shell already left" state: an SFTP or forward
/// lease can keep the transport `live` after the interactive shell returns,
/// recording `pending_shell_reconnect_risk`. Those reconnects need the same
/// settle check as a parked transport.
pub fn should_confirm_reused_shell_liveness(
    is_idle: bool,
    pending_shell_reconnect_risk: bool,
    remote_ssh_version: &str,
) -> bool {
    if !remote_needs_reused_shell_liveness_check(remote_ssh_version) {
        return false;
    }
    is_idle || pending_shell_reconnect_risk
}

/// Clamps caller-configured liveness settle time into `[0, 5000]` ms, defaulting to 350 ms.
pub fn resolve_reused_shell_liveness_ms(value: Option<i64>) -> u64 {
    match value {
        Some(v) if v >= 0 => (v as u64).min(5_000),
        _ => DEFAULT_REUSED_SHELL_LIVENESS_MS,
    }
}

fn contains_ascii_ignore_case(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystack
        .as_bytes()
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

fn starts_with_ascii_ignore_case(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len() && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

fn starts_with_openssh(s: &str) -> bool {
    starts_with_ascii_ignore_case(s, "OpenSSH_") || starts_with_ascii_ignore_case(s, "OpenSSH-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn term_sshd_disallows_idle_park() {
        assert!(!remote_allows_idle_parked_shell_reuse("SSH-2.0-TERM-SSHD-1.0"));
        assert!(!remote_allows_idle_parked_shell_reuse("term-sshd"));
        assert!(remote_allows_idle_parked_shell_reuse("SSH-2.0-OpenSSH_9.6p1"));
        assert!(remote_allows_idle_parked_shell_reuse(""));
    }

    #[test]
    fn openssh_and_dropbear_skip_liveness_check() {
        assert!(!remote_needs_reused_shell_liveness_check("SSH-2.0-OpenSSH_9.6p1 Ubuntu"));
        assert!(!remote_needs_reused_shell_liveness_check("SSH-2.0-OpenSSH-7.4"));
        assert!(!remote_needs_reused_shell_liveness_check("SSH-2.0-dropbear_2022.83"));
        assert!(remote_needs_reused_shell_liveness_check("SSH-2.0-CustomBastion"));
        assert!(remote_needs_reused_shell_liveness_check("SSH-2.0-TERM-SSHD"));
        assert!(remote_needs_reused_shell_liveness_check(""));
    }

    #[test]
    fn should_confirm_liveness_for_idle_or_reconnect_risk_only() {
        assert!(!should_confirm_reused_shell_liveness(false, false, "SSH-2.0-Custom"));
        assert!(should_confirm_reused_shell_liveness(true, false, "SSH-2.0-Custom"));
        assert!(should_confirm_reused_shell_liveness(false, true, "SSH-2.0-Custom"));
        assert!(!should_confirm_reused_shell_liveness(true, true, "SSH-2.0-OpenSSH_9.6"));
    }

    #[test]
    fn resolve_liveness_ms_bounds() {
        assert_eq!(resolve_reused_shell_liveness_ms(None), 350);
        assert_eq!(resolve_reused_shell_liveness_ms(Some(-1)), 350);
        assert_eq!(resolve_reused_shell_liveness_ms(Some(0)), 0);
        assert_eq!(resolve_reused_shell_liveness_ms(Some(9_999)), 5_000);
    }
}
