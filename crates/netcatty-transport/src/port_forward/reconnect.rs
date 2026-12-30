//! Follow the same error classifications as domain/portForwardingReconnect.ts.
//! Check the raw message, not the display prefix of the transport error.
use super::TransportError;
use regex::RegexSet;
use std::sync::LazyLock;

pub(super) fn backoff_seconds(attempt: u32) -> u64 {
    (3u64 << attempt.saturating_sub(1).min(5)).min(60)
}

pub(super) fn retryable(e: &TransportError) -> bool {
    let message = match e {
        TransportError::Connect(s) | TransportError::Timeout(s) | TransportError::Io(s) => s,
        _ => return false,
    };
    // A generic SSH tcpip-forward rejection does not distinguish a transient
    // remote bind failure from a policy denial. Only stop on explicit causes.
    static PERMANENT: LazyLock<RegexSet> = LazyLock::new(|| {
        regex::RegexSetBuilder::new([
        r"all configured authentication methods failed|\bauthentication failed\b|too many authentication failures|\bpermission denied\b",
        r"\bERR_PASSPHRASE_CANCELLED\b|passphrase.*cancel+ed|cancel+ed.*passphrase|\bbad passphrase\b|no passphrase given",
        r"cannot parse privatekey|does not contain a private key|\bunsupported key\b",
        r"host denied \(verification failed\)|host key rejected|host key verification failed|host key mismatch|\bERR_HOST_KEY_UNVERIFIED\b",
        r"\b(EADDRINUSE|EACCES|EADDRNOTAVAIL)\b|address already in use|cannot assign requested address",
        r"saved proxy for .* is missing|proxy identity for .* is (missing|incomplete)|missing jump host configuration",
        r"cannot be decrypted on this device|unknown forwarding type",
        r"^(rule not found|rule host is not configured|host not found)$",
        r"(proxy or jump host|host authentication) configuration is not ready",
    ]).case_insensitive(true).build().expect("static forwarding error patterns")
    });
    !PERMANENT.is_match(message.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnect_backoff_caps_and_does_not_overflow() {
        assert_eq!(
            [0, 1, 2, 3, 4, 5, 6, u32::MAX].map(backoff_seconds),
            [3, 3, 6, 12, 24, 48, 60, 60]
        );
    }

    #[test]
    fn reconnect_does_not_retry_permanent_auth_bind_or_config_errors() {
        for error in [
            "All configured authentication methods failed",
            "Too many authentication failures",
            "Host denied (verification failed)",
            "Host key mismatch",
            "ERR_HOST_KEY_UNVERIFIED",
            "listen EACCES",
            "EADDRNOTAVAIL",
            "Cannot parse privateKey",
            "No passphrase given",
            "Passphrase prompt canceled",
            "ERR_PASSPHRASE_CANCELLED",
            "saved proxy for test is missing",
            "Proxy identity for db is incomplete",
            "Missing jump host configuration",
            "Cannot be decrypted on this device",
            "Unknown forwarding type",
            " Host not found ",
            "Host authentication configuration is not ready",
        ] {
            assert!(
                !retryable(&TransportError::Connect(error.into())),
                "{error}"
            );
        }
        for error in [
            "network unreachable",
            "Connection reset by peer",
            "Temporary DNS failure: host not found",
            "Connection refused",
        ] {
            assert!(retryable(&TransportError::Io(error.into())), "{error}");
        }
        assert!(!retryable(&TransportError::Cancelled));
    }
}
