use super::*;

#[test]
fn service_errors_show_http_restore_policy_not_a_cloud_decryption_error() {
    use netcatty_domain::{DomainError, storage::DesktopSync};
    let denied = DomainError::SyncBlocked(DesktopSync::WEBDAV_HTTP_RESTORE.into());
    for locale in ["zh-CN", "zh-TW", "en", "ru", "es", "ar", "ko"] {
        let m = Messages::for_locale(locale);
        let shown = failure(&denied.to_string(), m);
        assert_eq!(shown, m.text("cloudSync.webdav.restoreHttps"));
        assert!(shown.contains("HTTPS"));
        assert_eq!(failure(&shown, m), shown);
        assert_eq!(failure(&DomainError::DecryptionFailed.to_string(), m),
            m.text("cloudSync.conflict.decryptFailed"));
    }
}

#[test]
fn service_errors_show_localized_reason_without_untrusted_response_bodies() {
    for locale in ["zh-CN", "zh-TW", "en", "ru", "es", "ar", "ko"] {
        let m = Messages::for_locale(locale);
        let secret = netcatty_domain::DomainError::SecretStore("private decrypt HTTP 401".into());
        let expected = m.text("cloudSync.provider.localCredentials");
        assert_eq!(failure(save_error(&secret), m), expected);
        assert_eq!(failure(&secret.to_string(), m), expected);
        assert_eq!(failure(expected, m), expected);
        let local = netcatty_domain::DomainError::Storage(
            "Cannot safely read or update the Netcatty desktop profile.".into(),
        );
        let shown = failure(&local.to_string(), m);
        assert_eq!(shown, m.text("cloudSync.localProfileError"));
        assert_eq!(failure(&shown, m), shown);
        let empty = netcatty_domain::DomainError::SyncBlocked(
            "Local vault is empty. Use Download to restore it.".into(),
        );
        let reason = m.text("sync.autoSync.emptyVaultManual");
        assert_eq!(failure(&empty.to_string(), m), reason);
        assert_eq!(failure(reason, m), reason);
        for (raw, key) in [
            ("Cloud GET HTTP 403", "cloudSync.task.forbidden"),
            (
                "WebDAV snapshot changed (HTTP 412)",
                "cloudSync.task.changed",
            ),
            (
                "Drive upload stopped: no strong ETag for this backup. Review both copies.",
                "cloudSync.task.unverifiedDrive",
            ),
            (
                "WebDAV conditional PUT could not be verified. Upload stopped; check server support.",
                "cloudSync.webdav.validation.conditionalPut",
            ),
            ("OAuth HTTP 401", "cloudSync.task.credentials"),
            ("Status code: 503", "cloudSync.task.service"),
            ("GET status 429", "cloudSync.task.rateLimit"),
            ("certificate expired", "cloudSync.task.tls"),
            ("connection refused", "cloudSync.task.network"),
            (
                "invalid password or tampered ciphertext",
                "cloudSync.conflict.decryptFailed",
            ),
            ("OneDrive session expired, please reconnect.", "cloudSync.task.sessionExpired"),
            ("OneDrive token refresh failed: temporarily_unavailable", "cloudSync.task.refreshFailed"),
            ("Drive push failed: HTTP 507", "cloudSync.task.quota"),
            ("storage error: protocol error: expected value at line 1 column 1", "cloudSync.task.invalidResponse"),
            ("unrecognized server failure", "cloudSync.task.unknown"),
        ] {
            let shown = failure(
                &format!("{raw} https://demo:private@test.invalid/?token=private\n<x>"),
                m,
            );
            assert!(shown.starts_with(m.text(key)), "{shown}");
            assert!(!shown.contains("private") && !shown.contains("test.invalid"));
            if raw.contains("412") {
                assert!(shown.contains("412"));
            }
        }
    }
}
