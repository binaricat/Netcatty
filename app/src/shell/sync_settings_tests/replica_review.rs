use super::*;
use crate::runtime::{
    cloud_connections::{self, Connection, SyncProviderCredentials},
    sync_runtime::{SyncProviderConfig, SyncRuntime},
};
use crate::shell::ui_test_support::scroll_click;
use netcatty_domain::models::{Host, SyncPayload, WebDavAuthType};

#[::core::prelude::v1::test]
fn paused_replica_sync_is_not_a_provider_failure() {
    use crate::chrome::settings::SettingsWindowView;
    use crate::shell::ui_test_support::wait;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(root.path());
    app.background_executor.allow_parking();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let handle = main.update(|w, cx| shell.update(cx, |s, cx| {
        let vault = s.vault_runtime.as_mut().unwrap();
        let mut rt = s.sync_runtime.try_lock().unwrap();
        let pass = "pause fixture";
        let key = rt.unlock_master_key(pass).unwrap();
        let plan = futures::executor::block_on(rt.prepare_migration(
            &vec![], &vault.cloud_payload().unwrap(), pass, &key,
        )).unwrap();
        rt.initialize_replica(&plan, vault, &key).unwrap();
        rt.pause_replica(&key, true).unwrap();
        drop(rt);
        cloud_connections::remember(s.settings_runtime.as_mut().unwrap(), vault, "webdav",
            &SyncProviderCredentials {
                webdav_url: format!("http://{}", listener.local_addr().unwrap()),
                webdav_path: "dav/vault".into(),
                webdav_auth: WebDavAuthType::Token,
                webdav_token: "fixture".into(),
                ..Default::default()
            }, Connection { name: "WebDAV".into(), ..Default::default() },
        ).unwrap();
        s.open_settings(w, cx);
        s.settings_window(cx).unwrap()
    }));
    let view = main.update(|_, cx| handle.update(cx, |root, _, cx| {
        root.downcast::<gpui_kit::base::Root>().unwrap().read(cx).view()
            .clone().downcast::<SettingsWindowView>().unwrap()
    }).unwrap());
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-sync");
    scroll_click(&mut ui, "sync-provider-sync-webdav");
    wait(&mut ui, "paused sync finished", |ui| ui.read(|cx| {
        !view.read(cx).state.sync_providers.iter().any(|p| p.busy)
    }));
    ui.read(|cx| {
        let state = &view.read(cx).state;
        assert_eq!(state.sync_last_status, netcatty_ui::i18n::Messages::current(cx).text("cloudSync.convergent.paused"));
    });
    assert!(ui.debug_bounds("sync-provider-error").is_none());
    assert!(ui.debug_bounds("sync-provider-paused").is_some());
    listener.set_nonblocking(true).unwrap();
    assert_eq!(listener.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
    drop(listener);
    scroll_click(&mut ui, "sync-subtab-seg-status");
    assert!(ui.debug_bounds("sync-replica-error").is_none());
    scroll_click(&mut ui, "sync-convergent");
    wait(&mut ui, "resumed", |ui| ui.read(|cx| view.read(cx).state.sync_convergent_enabled));
    scroll_click(&mut ui, "sync-subtab-seg-providers");
    assert!(ui.debug_bounds("sync-provider-paused").is_none());
    scroll_click(&mut ui, "sync-provider-sync-webdav");
    wait_for_control(&mut ui, "sync-provider-error");
    scroll_click(&mut ui, "sync-subtab-seg-status");
    wait_for_control(&mut ui, "sync-replica-error");
    scroll_click(&mut ui, "sync-convergent");
    wait(&mut ui, "paused again", |ui| ui.read(|cx| !view.read(cx).state.sync_convergent_enabled));
    assert!(ui.debug_bounds("sync-replica-error").is_some());
    scroll_click(&mut ui, "sync-subtab-seg-providers");
    assert!(ui.debug_bounds("sync-provider-error").is_some());
    assert!(ui.debug_bounds("sync-provider-paused").is_some());
}

#[::core::prelude::v1::test]
fn replica_review_cancel_then_confirm_publishes_only_the_reviewed_deletions() {
    let io = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let (endpoint, body) =
        io.block_on(crate::runtime::sync_runtime::tests::spawn_mock_gist_server());
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(root.path());
    app.background_executor.allow_parking();
    let (runtime, mut vault) = main.update(|_, cx| {
        shell.update(cx, |s, _| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let hosts = (0..4)
                .map(|id| Host {
                    id: format!("host-{id}"),
                    label: format!("Host {id}"),
                    hostname: "fixture.invalid".into(),
                    ..Default::default()
                })
                .collect();
            vault
                .replace_payload(SyncPayload {
                    hosts,
                    ..Default::default()
                })
                .unwrap();
            cloud_connections::remember(
                s.settings_runtime.as_mut().unwrap(),
                vault,
                "webdav",
                &SyncProviderCredentials {
                    webdav_url: endpoint.clone(),
                    webdav_path: "dav/vault".into(),
                    webdav_auth: WebDavAuthType::Token,
                    webdav_token: "fixture".into(),
                    ..Default::default()
                },
                Connection {
                    name: "WebDAV".into(),
                    ..Default::default()
                },
            )
            .unwrap();
            (s.sync_runtime.clone(), vault.reopen().unwrap())
        })
    });
    let providers = vec![SyncRuntime::build_provider(&SyncProviderConfig::WebDav {
        base_url: endpoint,
        remote_path: "dav/vault".into(),
        username: None,
        password: None,
        token: Some("fixture".into()),
        digest: false,
        bearer_scope: None,
        allow_insecure: false,
    })
    .unwrap()];
    let pass = "replica fixture";
    io.block_on(async {
        let mut rt = runtime.lock().await;
        let key = rt.unlock_master_key(pass).unwrap();
        let plan = rt
            .prepare_migration(&providers, &vault.cloud_payload().unwrap(), pass, &key)
            .await
            .unwrap();
        rt.initialize_replica(&plan, &mut vault, &key).unwrap();
        rt.sync_replica(&providers, &mut vault, pass, &key)
            .await
            .unwrap();
        for id in 0..3 {
            assert!(vault.delete_host(&format!("host-{id}")).unwrap());
        }
        assert!(rt
            .sync_replica(&providers, &mut vault, pass, &key)
            .await
            .is_err());
        assert_eq!(rt.replica_review.as_ref().unwrap().finding.lost, 3);
    });
    let saved = body.lock().clone().unwrap();
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let view = main.update(|_, cx| {
        handle
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<crate::chrome::settings::SettingsWindowView>()
                    .unwrap()
            })
            .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-sync");
    wait_for_control(&mut ui, "sync-blocked-banner");
    scroll_click(&mut ui, "sync-blocked-force-push-btn");
    wait_for_control(&mut ui, "sync-force-push-confirm");
    click(&mut ui, "sync-force-push-cancel");
    assert!(ui.debug_bounds("sync-blocked-banner").is_some());
    assert_eq!(body.lock().as_ref(), Some(&saved));
    ui.update(|_, cx| {
        view.update(cx, |v, _| {
            let row = v
                .state
                .sync_providers
                .iter_mut()
                .find(|p| p.id == "webdav")
                .unwrap();
            row.creds.webdav_token = "untested draft".into();
        })
    });
    scroll_click(&mut ui, "sync-blocked-force-push-btn");
    click(&mut ui, "sync-force-push-confirm");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(35);
    loop {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if ui.debug_bounds("sync-blocked-banner").is_none() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "confirmation did not finish"
        );
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
    assert_ne!(body.lock().as_ref(), Some(&saved));
    assert_eq!(
        vault.reopen().unwrap().cloud_payload().unwrap().hosts.len(),
        1
    );
    assert!(runtime.try_lock().unwrap().replica_review.is_none());
    main.update(|_, cx| {
        let v = view.read(cx);
        let row = v
            .state
            .sync_providers
            .iter()
            .find(|p| p.id == "webdav")
            .unwrap();
        assert_eq!(row.creds.webdav_token, "untested draft");
        let saved = cloud_connections::list(shell.read(cx).settings_runtime.as_ref().unwrap());
        let credentials = vault
            .cloud_credentials::<SyncProviderCredentials>(&saved["webdav"].credential_slot)
            .unwrap()
            .unwrap();
        assert_eq!(credentials.webdav_token, "fixture");
    });
}
