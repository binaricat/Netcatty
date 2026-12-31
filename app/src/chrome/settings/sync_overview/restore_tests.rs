use super::*;

fn provider<'a>(state: &'a mut SettingsState, id: &str) -> &'a mut CloudProviderState {
    state.sync_providers.iter_mut().find(|p| p.id == id).unwrap()
}

fn slots(slot: &str) -> BTreeMap<String, Connection> {
    ["webdav", "s3"].into_iter().map(|id| (id.to_owned(), Connection {
        credential_slot: slot.to_owned(), ..Default::default()
    })).collect()
}

#[test]
fn restore_drafts_missing_or_failed_logins_do_not_clear_fields() {
    let mut state = SettingsState::default();
    let draft = &mut provider(&mut state, "webdav").creds;
    draft.webdav_url = "http://example.invalid/dav".into();
    draft.webdav_username = "fixture".into();
    provider(&mut state, "s3").creds.s3_bucket = "bucket".into();
    let mut background = SettingsState::default();
    provider(&mut background, "webdav").last_error = Some("restore blocked".into());
    merge_restored(&mut state, background.sync_providers, &slots("one"), &slots("one"));
    let row = provider(&mut state, "webdav");
    assert!(!row.connected);
    assert_eq!(row.last_error.as_deref(), Some("restore blocked"));
    assert_eq!(row.creds.webdav_url, "http://example.invalid/dav");
    assert_eq!(row.creds.webdav_username, "fixture");
    assert!(row.creds.webdav_password.is_empty());
    assert_eq!(provider(&mut state, "s3").creds.s3_bucket, "bucket");
}

#[test]
fn restore_drafts_show_late_failure_after_cancel_only_for_the_current_login() {
    let start = slots("one");
    let mut background = SettingsState::default();
    let reason = netcatty_domain::storage::DesktopSync::WEBDAV_HTTP_RESTORE;
    provider(&mut background, "webdav").last_error = Some(reason.into());
    for (current, saved, expected) in [
        (slots("one"), false, Some(reason)),
        (slots("one"), true, None),
        (slots("other"), false, None),
        (BTreeMap::new(), false, None),
    ] {
        let mut state = SettingsState::default();
        state.sync_provider_dialog = Some("webdav".into());
        provider(&mut state, "webdav").creds.webdav_username = "editing".into();
        merge_restored(&mut state, background.sync_providers.clone(), &start, &start);
        let row = provider(&mut state, "webdav");
        assert!(row.last_error.is_none());
        assert_eq!(row.creds.webdav_username, "editing");
        row.connected = saved;
        state.sync_provider_dialog = None;
        reconcile_pending(&mut state, "webdav", &current);
        let row = provider(&mut state, "webdav");
        assert_eq!(row.last_error.as_deref(), expected);
        assert_eq!(row.connected, saved);
        assert_eq!(row.creds.webdav_username, "editing");
    }
}

#[test]
fn restore_drafts_only_apply_current_success_outside_open_dialog() {
    let mut background = SettingsState::default();
    let row = provider(&mut background, "webdav");
    row.connected = true;
    row.creds.webdav_username = "verified".into();
    let mut state = SettingsState::default();
    let start = slots("one");
    for current in [BTreeMap::new(), slots("two")] {
        merge_restored(&mut state, background.sync_providers.clone(), &start, &current);
        assert!(!provider(&mut state, "webdav").connected);
    }
    state.sync_provider_dialog = Some("webdav".into());
    provider(&mut state, "webdav").creds.webdav_username = "editing".into();
    merge_restored(&mut state, background.sync_providers.clone(), &start, &start);
    assert!(!provider(&mut state, "webdav").connected);
    assert_eq!(provider(&mut state, "webdav").creds.webdav_username, "editing");
    state.sync_provider_dialog = None;
    reconcile_pending(&mut state, "webdav", &start);
    let row = provider(&mut state, "webdav");
    assert!(row.connected);
    assert_eq!(row.creds.webdav_username, "verified");
}

#[test]
fn restore_drafts_do_not_resurrect_replaced_or_removed_logins_after_dismissal() {
    for current in [BTreeMap::new(), slots("other"), slots("one")] {
        let mut state = SettingsState::default();
        let mut background = SettingsState::default();
        provider(&mut background, "s3").connected = true;
        state.sync_provider_dialog = Some("s3".into());
        merge_restored(&mut state, background.sync_providers, &slots("one"), &slots("one"));
        state.sync_provider_dialog = None;
        let saved = current.get("s3").is_some_and(|c| c.credential_slot == "one");
        let row = provider(&mut state, "s3");
        row.connected = saved;
        row.creds.s3_bucket = "new".into();
        reconcile_pending(&mut state, "s3", &current);
        assert!(state.pending_provider_restore.is_none());
        let row = provider(&mut state, "s3");
        assert_eq!(row.connected, saved);
        assert_eq!(row.creds.s3_bucket, "new");
    }
}
