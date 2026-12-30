use super::*;

#[test]
fn saved_login_errors_are_distinct_from_cloud_snapshot_decryption() {
    use netcatty_domain::DomainError;

    let missing = DomainError::SavedCredentialsUnavailable;
    for locale in ["zh-CN", "zh-TW", "en", "ru", "es", "ar", "ko"] {
        let m = Messages::for_locale(locale);
        let key = "cloudSync.webdav.savedCredentialsRequireHttps";
        let warning = failure(&DomainError::SavedWebDavRequiresHttps.to_string(), m);
        assert_ne!(m.text(key), key);
        assert_eq!(warning, m.text(key));
        assert_eq!(failure(&warning, m), warning);
        assert!(warning.contains("HTTPS") && warning.contains("HTTP"));
        assert_ne!(warning, m.text("cloudSync.conflict.decryptFailed"));
        assert_eq!(
            failure(&missing.to_string(), m),
            m.text("cloudSync.provider.savedCredentialsUnavailable")
        );
        assert_ne!(
            failure(&missing.to_string(), m),
            m.text("cloudSync.conflict.decryptFailed")
        );
        assert_eq!(
            failure(&DomainError::DecryptionFailed.to_string(), m),
            m.text("cloudSync.conflict.decryptFailed")
        );
    }
}

#[test]
fn service_errors_show_localized_reason_without_untrusted_response_bodies() {
    for locale in ["zh-CN", "zh-TW", "en", "ru", "es", "ar"] {
        let m = Messages::for_locale(locale);
        let local = netcatty_domain::DomainError::Storage(
            "Cannot safely read or update the Netcatty desktop profile.".into(),
        );
        let shown = failure(&local.to_string(), m);
        assert_eq!(shown, m.text("cloudSync.localProfileError"));
        assert_eq!(failure(&shown, m), shown);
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
