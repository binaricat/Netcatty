//! Isolated fixtures for the same five states as ref-sync-cloud.cjs.
use crate::chrome::settings::{
    sync_dialogs::ActiveConflictState, GistHistoryModalState, GistPreview, SettingsWindowView,
    SyncSubTab,
};
use crate::runtime::sync_runtime::SyncProviderConfig;
use netcatty_domain::models::{
    ConflictInfo, SideCounts, SyncChangeEntityKey as Entity, SyncChangeSummary, SyncConflictDetail,
    SyncConflictKind, SyncEntityChangeCounts,
};

pub(super) fn set(view: &mut SettingsWindowView, page: &str) {
    if !view.state.sync_master_key_unlocked {
        view.sync_runtime
            .try_lock()
            .unwrap()
            .unlock_master_key("isolated test fixture")
            .unwrap();
    }
    let s = &mut view.state;
    s.sync_master_key_unlocked = true;
    s.sync_master_key_configured = true;
    let p = &mut s.sync_providers[0];
    assert_eq!(p.id, "github");
    p.connected = true;
    p.account = Some("demo-lab".into());
    s.sync_sub_tab = if page == "sync-cloud-status" {
        SyncSubTab::Status
    } else {
        SyncSubTab::Providers
    };
    s.sync_local_version = 7;
    s.sync_remote_version = 9;
    s.sync_local_updated_at_ms = Some(1741093506000);
    s.sync_remote_updated_at_ms = Some(1741097106000);
    let preview = page == "sync-cloud-preview";
    s.gist_history = (preview || page == "sync-cloud-history").then(|| GistHistoryModalState {
        request_id: uuid::Uuid::new_v4(),
        credential_slot: String::new(),
        provider_idx: 0,
        config: SyncProviderConfig::GithubGist {
            token: String::new(),
            gist_id: None,
            filename: None,
            api_base: Some("http://127.0.0.1:1".into()),
        },
        loading: false,
        restoring: false,
        error: None,
        revisions: [
            ("abcdef1234", "2025-03-04T14:05:06Z"),
            ("c0ffee1234", "2025-03-04T13:05:06Z"),
        ]
        .map(|(id, t)| netcatty_transport::sync::GistRevisionSummary {
            version: id.into(),
            committed_at: t.into(),
            change_stats: None,
        })
        .into(),
        selected_sha: preview.then(|| "abcdef1234".into()),
        preview_summary: preview.then(|| GistPreview {
            device: Some("Cloud Mac".into()),
            version: 9,
            counts: [4, 2, 1, 3, 0],
            ..Default::default()
        }),
    });
    let counts = |local, remote, modified| SyncEntityChangeCounts {
        added: SideCounts { local, remote },
        modified: SideCounts {
            local: modified,
            remote: modified,
        },
        deleted: SideCounts::default(),
    };
    s.sync_active_conflict = (page == "sync-cloud-conflict").then(|| ActiveConflictState {
        provider_idx: 0,
        remote_payload: Default::default(),
        info: ConflictInfo {
            provider: "github".into(),
            local_version: 7,
            remote_version: 9,
            local_updated_at: 1741093506000,
            remote_updated_at: 1741097106000,
            local_device_name: Some("Local Mac".into()),
            remote_device_name: Some("Cloud Mac".into()),
            change_summary: Some(SyncChangeSummary {
                has_local_changes: true,
                has_remote_changes: true,
                has_conflicts: true,
                by_entity: [
                    (Entity::Hosts, counts(2, 1, 1)),
                    (Entity::Notes, counts(0, 2, 0)),
                    (Entity::Settings, counts(0, 0, 1)),
                ]
                .into(),
                conflicts: [Entity::Hosts, Entity::Settings]
                    .map(|entity_type| SyncConflictDetail {
                        entity_type,
                        id: None,
                        kind: SyncConflictKind::BothModified,
                    })
                    .into(),
                ..Default::default()
            }),
        },
    });
}
