use super::*;
use crate::chrome::settings::{
    build_sync_provider_config, GistHistoryModalState, SettingsState, SyncProviderCredentials,
};

#[test]
fn labels_time_and_manual_errors_follow_each_locale() {
    let state = SettingsState::default();
    for locale in ["zh-CN", "zh-TW", "en", "es", "ru", "ar"] {
        let m = Messages::for_locale(locale);
        for p in &state.sync_providers {
            assert_eq!(
                provider_subtitle(p, true, None, None, m),
                m.text("cloudSync.provider.notConnected")
            );
            let err = build_sync_provider_config(&p.id, &p.creds).err().unwrap();
            let text = provider_error(&p.id, &p.name, &err, m);
            assert_ne!(text, err);
            assert!(!text.is_empty() && !text.contains('{'));
            assert_eq!(provider_subtitle(p, true, None, Some(&text), m), text);
        }
        assert_eq!(last_sync(None, 1, m), m.text("cloudSync.lastSync.never"));
        assert_eq!(
            last_sync(Some(1), 60_000, m),
            m.text("cloudSync.lastSync.justNow")
        );
        assert_eq!(
            last_sync(Some(1), 60_001, m),
            m.format("cloudSync.lastSync.minutesAgo", &[("minutes", "1")])
        );
        assert_eq!(
            last_sync(Some(1), 3_600_001, m),
            crate::chrome::settings::sync_dialogs::format_sync_timestamp_ms(Some(1), &m)
        );
    }
}

#[test]
fn single_provider_guard_honors_pending_connections_and_initialized_mirrors() {
    let mut s = SettingsState::default();
    s.sync_providers[0].busy = true;
    assert!(blocked(&s, true, &s.sync_providers[1]));
    s.sync_providers[0].busy = false;
    s.sync_providers[0].connected = true;
    assert!(blocked(&s, false, &s.sync_providers[1]));
    assert!(!blocked(&s, false, &s.sync_providers[0]));
    assert!(!blocked(&s, true, &s.sync_providers[1]));
}

#[test]
fn restoration_requires_preview_for_the_same_listed_revision() {
    let c = SyncProviderCredentials {
        github_token: "unused_fixture".into(),
        ..Default::default()
    };
    let mut h = GistHistoryModalState {
        request_id: uuid::Uuid::new_v4(),
        credential_slot: String::new(),
        provider_idx: 0,
        config: build_sync_provider_config("github", &c).unwrap(),
        loading: false,
        revisions: vec![netcatty_transport::sync::GistRevisionSummary {
            version: "123".into(),
            committed_at: "".into(),
            change_stats: None,
        }],
        selected_sha: Some("123".into()),
        preview_summary: None,
        restoring: false,
        error: None,
    };
    assert!(!h.can_restore("123"));
    h.preview_summary = Some(Default::default());
    assert!(h.can_restore("123"));
    assert!(!h.can_restore("456"));
    h.restoring = true;
    assert!(!h.can_restore("123"));
    h.restoring = false;
    h.revisions.clear();
    assert!(!h.can_restore("123"));
}
