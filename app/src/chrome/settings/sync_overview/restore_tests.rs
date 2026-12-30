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
    merge_restored(&mut state, background.sync_providers.clone(), &start, &start);
    assert!(!provider(&mut state, "webdav").connected);
    state.sync_provider_dialog = None;
    merge_restored(&mut state, background.sync_providers, &start, &start);
    let row = provider(&mut state, "webdav");
    assert!(row.connected);
    assert_eq!(row.creds.webdav_username, "verified");
}
